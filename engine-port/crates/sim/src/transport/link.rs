//! A WebSocket connection after its handshake. One thread writes, another one reads.

use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufReader, Cursor, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use super::frame::{self, close_payload, parse_close, read_frame, write_frame};
use super::{Clock, Closed, Delivery};
use crate::protocol::{LagAnswer, ServerMessage};

/// How often a waiting reader looks whether the writer has given up.
const READER_INTERVAL: Duration = Duration::from_millis(100);
const WRITE_CHUNK: usize = 16_384;
/// Waiting answers to pings beyond this are dropped.
const CONTROL_LIMIT: usize = 8192;
const POISONED: &str = "no thread panics with the lock";

/// How long things may take. The defaults are those of the C++ server.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The request of a client, and the answer to it.
    pub handshake: Duration,
    /// Time between two pings.
    pub ping: Duration,
    /// A connection without any traffic for this long is dead.
    pub idle: Duration,
    /// So is one that takes no more data for this long.
    pub stall: Duration,
    /// How long the other side may take to end its half of a closed connection.
    pub close: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            handshake: Duration::from_secs(5),
            ping: Duration::from_secs(30),
            idle: Duration::from_secs(60),
            stall: Duration::from_secs(5),
            close: Duration::from_secs(2),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Server,
    Client,
}

pub struct Link {
    stream: TcpStream,
    side: Side,
    /// Servers ask silent clients for a sign of life.
    pings: bool,
    /// End a connection without traffic.
    idles_out: bool,
    limits: Limits,
    mask_seed: RandomState,
    outbox: Mutex<Outbox>,
    changed: Condvar,
    /// The writer has ended, and why.
    abandoned: OnceLock<String>,
}

#[derive(Default)]
struct Outbox {
    /// Complete frames that wait for the writer.
    frames: Vec<u8>,
    /// Bytes the writer has taken but not yet written.
    in_flight: usize,
    /// Pings and pongs, sent before everything else.
    control: Vec<u8>,
    lag_answers: Vec<LagAnswer>,
    /// Payload of the close frame. Nothing is accepted any more.
    closing: Option<Vec<u8>>,
    /// The reader has ended.
    finished: bool,
}

/// What the other side sends, until it is silent for too long or the writer has ended.
struct Incoming<'a> {
    link: &'a Link,
    last: Instant,
}

impl Read for Incoming<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut stream = &self.link.stream;
        // Windows does not wake a thread that waits for data when another one shuts the socket
        // down, and may lose data when `read` itself runs into its time limit.
        loop {
            let error = match stream.peek(&mut [0]) {
                // Linux does wake it, and it looks as if the other side had ended.
                Ok(0) if self.link.abandoned.get().is_some() => io::ErrorKind::NotConnected.into(),
                Ok(_) => break,
                Err(error) => error,
            };
            let is_waiting = matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
            );
            if let Some(reason) = self.link.abandoned.get() {
                return Err(io::Error::other(reason.clone()));
            }
            if !is_waiting {
                return Err(error);
            }
            if self.link.idles_out && self.last.elapsed() >= self.link.limits.idle {
                return Err(io::Error::other("the other side is silent"));
            }
        }
        self.last = Instant::now();
        stream.read(buffer)
    }
}

impl Link {
    pub fn new(stream: TcpStream, side: Side, keepalive: bool, limits: Limits) -> io::Result<Self> {
        stream.set_read_timeout(Some(READER_INTERVAL))?;
        stream.set_write_timeout(Some(limits.stall))?;
        Ok(Self {
            stream,
            side,
            pings: keepalive && side == Side::Server,
            idles_out: keepalive,
            limits,
            mask_seed: RandomState::new(),
            outbox: Mutex::default(),
            changed: Condvar::new(),
            abandoned: OnceLock::new(),
        })
    }

    pub fn send(&self, message: &[u8], delivery: Delivery) -> bool {
        let mut outbox = self.lock();
        let waiting = outbox.frames.len() + outbox.in_flight;
        if outbox.closing.is_some() || outbox.finished || !delivery.fits(waiting, message.len()) {
            return false;
        }
        self.write(&mut outbox.frames, frame::BINARY, message);
        self.changed.notify_all();
        true
    }

    /// Sends what is waiting and then a close frame.
    pub fn close(&self, code: u16, reason: &str) {
        let mut outbox = self.lock();
        outbox
            .closing
            .get_or_insert_with(|| close_payload(code, reason));
        self.changed.notify_all();
    }

    /// This side has said goodbye.
    pub fn is_closing(&self) -> bool {
        self.lock().closing.is_some()
    }

    pub fn answer_lag(&self, answer: LagAnswer) {
        let mut outbox = self.lock();
        if outbox.lag_answers.len() * size_of::<LagAnswer>() < CONTROL_LIMIT {
            outbox.lag_answers.push(answer);
            self.changed.notify_all();
        }
    }

    /// Reads until the connection ends and says why. `early` was read together with the handshake.
    pub fn read(
        &self,
        early: Vec<u8>,
        limit: usize,
        mut on_message: impl FnMut(Vec<u8>),
    ) -> Closed {
        let mut input = BufReader::new(Cursor::new(early).chain(Incoming {
            link: self,
            last: Instant::now(),
        }));
        let end = loop {
            match read_frame(&mut input, limit) {
                Ok(frame) => match frame.opcode {
                    frame::BINARY | frame::TEXT => {
                        if self.lock().closing.is_none() {
                            on_message(frame.payload);
                        }
                    }
                    frame::PING => self.answer_ping(&frame.payload),
                    frame::CLOSE => {
                        let (code, reason) = parse_close(&frame.payload);
                        self.close(code, "");
                        break Closed::ByServer { code, reason };
                    }
                    _ => {}
                },
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                    break Closed::Lost("the other side is gone".into());
                }
                Err(error) => break Closed::Lost(error.to_string()),
            }
        };
        self.lock().finished = true;
        self.changed.notify_all();
        end
    }

    /// Writes until the connection ends. The clock stamps lag answers.
    pub fn run_writer(&self, clock: &Clock) {
        let mut next_ping = Instant::now() + self.limits.ping;
        let mut previous = LagAnswer::default();
        let mut reason = String::from("it was closed");
        while let Some((mut bytes, answers, closing)) = self.next_output(&mut next_ping) {
            for answer in &answers {
                let (now, epoch) = clock.now();
                let stamped = LagAnswer {
                    server_flush_start_us: now,
                    server_flush_start_epoch_us: epoch,
                    previous_trace_seq: previous.trace_seq,
                    previous_flush_finish_us: previous.server_flush_finish_us,
                    previous_flush_finish_epoch_us: previous.server_flush_finish_epoch_us,
                    ..*answer
                };
                let message = ServerMessage::LagAnswer(stamped).encode();
                let mut frame = Vec::with_capacity(message.len() + 2);
                self.write(&mut frame, frame::BINARY, &message);
                bytes.splice(0..0, frame);
            }
            let written = bytes
                .chunks(WRITE_CHUNK)
                .try_for_each(|chunk| (&self.stream).write_all(chunk));
            if let Some(last) = answers.last() {
                let (now, epoch) = clock.now();
                previous = LagAnswer {
                    server_flush_finish_us: now,
                    server_flush_finish_epoch_us: epoch,
                    ..*last
                };
            }
            if let Err(error) = written {
                reason = format!("nothing can be sent: {error}");
                break;
            }
            if closing {
                let _ = self.stream.shutdown(Shutdown::Write);
                let _ = self
                    .changed
                    .wait_timeout_while(self.lock(), self.limits.close, |outbox| !outbox.finished);
                break;
            }
        }
        let _ = self.abandoned.set(reason);
        let _ = self.stream.shutdown(Shutdown::Both);
    }

    /// Waits for something to write; `None` when the reader has ended. The flag tells that a close
    /// frame is the last part.
    fn next_output(&self, next_ping: &mut Instant) -> Option<(Vec<u8>, Vec<LagAnswer>, bool)> {
        let mut outbox = self.lock();
        outbox.in_flight = 0;
        loop {
            let now = Instant::now();
            if self.pings && now >= *next_ping {
                *next_ping = now + self.limits.ping;
                self.write(&mut outbox.control, frame::PING, &[]);
            }
            let mut bytes = std::mem::take(&mut outbox.control);
            bytes.append(&mut outbox.frames);
            let answers = std::mem::take(&mut outbox.lag_answers);
            let closing = outbox.closing.is_some();
            if let Some(payload) = &outbox.closing {
                self.write(&mut bytes, frame::CLOSE, payload);
            }
            if !bytes.is_empty() || !answers.is_empty() {
                outbox.in_flight = bytes.len();
                return Some((bytes, answers, closing));
            }
            if outbox.finished {
                return None;
            }
            outbox = if self.pings {
                let wait = next_ping.saturating_duration_since(now);
                let woken = self.changed.wait_timeout(outbox, wait);
                woken.expect(POISONED).0
            } else {
                self.changed.wait(outbox).expect(POISONED)
            };
        }
    }

    fn answer_ping(&self, payload: &[u8]) {
        let mut outbox = self.lock();
        if outbox.control.len() + payload.len() < CONTROL_LIMIT {
            self.write(&mut outbox.control, frame::PONG, payload);
            self.changed.notify_all();
        }
    }

    fn write(&self, out: &mut Vec<u8>, opcode: u8, payload: &[u8]) {
        let mask = (self.side == Side::Client).then(|| {
            let random = self.mask_seed.hash_one((out.len(), Instant::now()));
            (random as u32).to_le_bytes()
        });
        write_frame(out, opcode, payload, mask);
    }

    fn lock(&self) -> MutexGuard<'_, Outbox> {
        self.outbox.lock().expect(POISONED)
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn a_lost_connection_tells_why() {
        let end_after = |sent: &[u8]| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut server, _) = listener.accept().unwrap();
            server.write_all(sent).unwrap();
            drop(server);
            let link = Link::new(stream, Side::Client, true, Limits::default()).unwrap();
            link.read(Vec::new(), 100, |_| ())
        };
        // In the middle of a message of 5 bytes, and one of 126 or more where 100 are allowed.
        let gone = Closed::Lost("the other side is gone".into());
        assert_eq!(end_after(&[0x82, 5, 1]), gone);
        let too_large = Closed::Lost("a frame that is too large".into());
        assert_eq!(end_after(&[0x82, 126, 0, 200]), too_large);
    }

    #[test]
    fn a_connection_that_takes_no_more_data_tells_so() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        // Reads nothing, so that the connection fills up.
        let _server = listener.accept().unwrap();
        let limits = Limits {
            stall: Duration::from_millis(200),
            ..Limits::default()
        };
        let link = Link::new(stream, Side::Client, true, limits).unwrap();
        link.lock().frames = vec![0; 50_000_000];
        let end = std::thread::scope(|scope| {
            scope.spawn(|| link.run_writer(&Clock::new()));
            link.read(Vec::new(), 100, |_| ())
        });
        let Closed::Lost(reason) = end else {
            panic!("{end:?}");
        };
        assert!(reason.starts_with("nothing can be sent: "), "{reason}");
    }

    #[test]
    fn a_silent_server_is_given_up() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let _server = listener.accept().unwrap();
        let limits = Limits {
            idle: Duration::from_millis(200),
            ..Limits::default()
        };
        let link = Link::new(stream, Side::Client, true, limits).unwrap();
        let start = Instant::now();
        let end = link.read(Vec::new(), 100, |_| ());
        assert_eq!(end, Closed::Lost("the other side is silent".into()));
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
