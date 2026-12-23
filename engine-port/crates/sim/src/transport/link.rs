//! A WebSocket connection after its handshake. One thread writes, another one reads.

use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufReader, Cursor, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::frame::{self, close_payload, parse_close, read_frame, write_frame};
use super::{Clock, Closed, Delivery};
use crate::protocol::{LagAnswer, ServerMessage};

const PING_INTERVAL: Duration = Duration::from_secs(30);
/// A connection without any traffic for this long is dead.
const IDLE_LIMIT: Duration = Duration::from_secs(60);
/// So is one that takes no more data for this long.
const STALL_LIMIT: Duration = Duration::from_secs(5);
/// How long the other side may take to end its half of a closed connection.
const CLOSE_LIMIT: Duration = Duration::from_secs(2);
const WRITE_CHUNK: usize = 16_384;
/// Waiting answers to pings beyond this are dropped.
const CONTROL_LIMIT: usize = 8192;
const POISONED: &str = "no thread panics with the lock";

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
    mask_seed: RandomState,
    outbox: Mutex<Outbox>,
    changed: Condvar,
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

impl Link {
    pub fn new(stream: TcpStream, side: Side, keepalive: bool) -> io::Result<Self> {
        stream.set_read_timeout(keepalive.then_some(IDLE_LIMIT))?;
        stream.set_write_timeout(Some(STALL_LIMIT))?;
        Ok(Self {
            stream,
            side,
            pings: keepalive && side == Side::Server,
            mask_seed: RandomState::new(),
            outbox: Mutex::default(),
            changed: Condvar::new(),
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
        let mut input = BufReader::new(Cursor::new(early).chain(&self.stream));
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
                Err(_) => break Closed::Lost,
            }
        };
        self.lock().finished = true;
        self.changed.notify_all();
        end
    }

    /// Writes until the connection ends. The clock stamps lag answers.
    pub fn run_writer(&self, clock: &Clock) {
        let mut next_ping = Instant::now() + PING_INTERVAL;
        let mut previous = LagAnswer::default();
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
                .all(|chunk| (&self.stream).write_all(chunk).is_ok());
            if let Some(last) = answers.last() {
                let (now, epoch) = clock.now();
                previous = LagAnswer {
                    server_flush_finish_us: now,
                    server_flush_finish_epoch_us: epoch,
                    ..*last
                };
            }
            if !written {
                break;
            }
            if closing {
                let _ = self.stream.shutdown(Shutdown::Write);
                let _ = self
                    .changed
                    .wait_timeout_while(self.lock(), CLOSE_LIMIT, |outbox| !outbox.finished);
                break;
            }
        }
        // Wakes the reader, if it still waits.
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
                *next_ping = now + PING_INTERVAL;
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
