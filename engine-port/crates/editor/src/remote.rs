//! Where commands come from: lines on the standard input and requests on a local port.
//!
//! A request on the port is a line with JSON such as
//! `{"id":1,"method":"LOAD_MAP","params":"map.a3d"}`. Its answer is a line too:
//! `{"id":1,"result":"..."}`.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

/// A command and who asked for it.
#[derive(Debug)]
pub struct Command {
    pub line: String,
    client: Option<Client>,
}

#[derive(Debug)]
struct Client {
    /// Without one the client does not want an answer.
    id: Option<i64>,
    method: String,
    answers: Sender<String>,
}

#[derive(Debug, Deserialize)]
struct Request {
    id: Option<i64>,
    #[serde(default)]
    method: String,
    #[serde(default)]
    params: String,
}

impl Command {
    pub fn answer(self, output: &str) {
        let wanted = self.client.and_then(|client| Some((client.id?, client)));
        let Some((id, client)) = wanted else {
            return write_out(output);
        };
        // The client may be gone.
        let _ = client
            .answers
            .send(json!({"id": id, "result": output}).to_string());
        write_out(&format!(
            "[CDP] cmd={} -> {} bytes response\n",
            client.method,
            output.len()
        ));
    }
}

/// Write at once, also if the output is a pipe. It does not matter if nobody reads it anymore.
pub fn write_out(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
}

/// All commands in the order in which they arrive.
#[derive(Debug)]
pub struct Remote {
    sender: Sender<Command>,
    commands: Receiver<Command>,
}

impl Default for Remote {
    fn default() -> Self {
        let (sender, commands) = channel();
        Self { sender, commands }
    }
}

impl Remote {
    /// Take commands from the standard input.
    pub fn read_input(&self) {
        let commands = self.sender.clone();
        thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                if commands.send(Command { line, client: None }).is_err() {
                    return;
                }
            }
        });
    }

    /// Take commands from programs on this computer. Returns the address that it listens at.
    pub fn listen(&self, port: u16) -> std::io::Result<SocketAddr> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let address = listener.local_addr()?;
        let commands = self.sender.clone();
        thread::spawn(move || {
            // One after the other.
            for stream in listener.incoming().flatten() {
                write_out("[CDP] Client connected\n");
                // An error means that the client is gone, too.
                let _ = serve(stream, &commands);
                write_out("[CDP] Client disconnected\n");
            }
        });
        Ok(address)
    }

    /// The next command, if there is one already.
    pub fn next(&self) -> Option<Command> {
        self.commands.try_recv().ok()
    }

    /// Wait for the next command.
    pub fn wait(&self, time: Duration) -> Result<Command, RecvTimeoutError> {
        self.commands.recv_timeout(time)
    }
}

fn serve(stream: TcpStream, commands: &Sender<Command>) -> std::io::Result<()> {
    let (answers, to_send) = channel::<String>();
    let mut output = stream.try_clone()?;
    let writer = thread::spawn(move || {
        for answer in to_send {
            if writeln!(output, "{answer}").is_err() {
                return;
            }
        }
    });
    for line in BufReader::new(stream).lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Request>(&line) else {
            // Nobody is there to read it anymore if this fails.
            let _ = answers.send(json!({"error": "no valid request"}).to_string());
            continue;
        };
        if request.method.is_empty() {
            if let Some(id) = request.id {
                let _ = answers.send(json!({"id": id, "result": "error: no method"}).to_string());
            }
            continue;
        }
        let line = format!("{} {}", request.method, request.params);
        let client = Client {
            id: request.id,
            method: request.method,
            answers: answers.clone(),
        };
        let command = Command {
            line: line.trim_end().into(),
            client: Some(client),
        };
        if commands.send(command).is_err() {
            break;
        }
    }
    drop(answers);
    // It ends when the last command of the client has its answer.
    let _ = writer.join();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_requests() {
        let remote = Remote::default();
        let address = remote.listen(0).unwrap();
        let stream = TcpStream::connect(address).unwrap();
        let mut input = BufReader::new(stream.try_clone().unwrap()).lines();
        let mut output = stream;
        writeln!(output, r#"{{"id":7,"method":"ECHO","params":"a \"b\""}}"#).unwrap();
        writeln!(output, r#"{{"id":8}}"#).unwrap();
        writeln!(output, r#"{{"id":9,"method":"QUIT"}}"#).unwrap();

        let command = remote.wait(Duration::from_secs(10)).unwrap();
        assert_eq!(command.line, r#"ECHO a "b""#);
        assert_eq!(
            input.next().unwrap().unwrap(),
            r#"{"id":8,"result":"error: no method"}"#
        );
        command.answer("first\nsecond\n");
        assert_eq!(
            input.next().unwrap().unwrap(),
            r#"{"id":7,"result":"first\nsecond\n"}"#
        );
        assert_eq!(remote.wait(Duration::from_secs(10)).unwrap().line, "QUIT");
    }
}
