//! Commands of other programs on this computer: a connection brings one JSON object and gets
//! one back, for instance `{"type":"get_state"}`.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use asciicker_viewer::{Error, Result};
use serde::Serialize;
use serde_json::{Value, json};

use crate::app::App;
use crate::frames::{Metadata, Place, Preview};
use crate::picture::View;

pub const PORT: u16 = 9877;
const TIME_LIMIT: Duration = Duration::from_secs(10);
const MAX_REQUEST: usize = 1 << 16;

#[derive(Debug)]
pub struct Request {
    pub command: Value,
    answer: Sender<Value>,
}

impl Request {
    pub fn answer(self, value: Value) {
        // The client may be gone.
        let _ = self.answer.send(value);
    }
}

/// Listen on this computer only. `wake` is called when a request waits in the channel.
pub fn listen(
    port: u16,
    wake: impl Fn() + Clone + Send + 'static,
) -> std::io::Result<(Receiver<Request>, SocketAddr)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    let address = listener.local_addr()?;
    let (requests, receiver) = channel();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (requests, wake) = (requests.clone(), wake.clone());
            thread::spawn(move || {
                if let Err(error) = serve(stream, &requests, &wake) {
                    println!("Client error: {error}");
                }
            });
        }
    });
    Ok((receiver, address))
}

fn serve(
    mut stream: TcpStream,
    requests: &Sender<Request>,
    wake: &impl Fn(),
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(TIME_LIMIT))?;
    let answer = match read_command(&mut stream)? {
        None => return Ok(()),
        Some(Err(error)) => json!({"error": error.to_string()}),
        Some(Ok(command)) => {
            let (answer, answers) = channel();
            let request = Request { command, answer };
            // The editor is closing if it does not take the request.
            let _ = requests.send(request);
            wake();
            answers.recv_timeout(TIME_LIMIT).unwrap_or_else(|_| {
                json!({"error": format!("UI operation timed out after {:.1}s", TIME_LIMIT.as_secs_f32())})
            })
        }
    };
    stream.write_all(answer.to_string().as_bytes())
}

/// The client does not close its side, so the end of the command is the end of the object.
fn read_command(stream: &mut TcpStream) -> std::io::Result<Option<serde_json::Result<Value>>> {
    let mut text = Vec::new();
    let mut part = [0; 4096];
    loop {
        let count = match stream.read(&mut part) {
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            count => count?,
        };
        text.extend_from_slice(&part[..count]);
        let command = serde_json::from_slice(&text);
        let is_incomplete = command.as_ref().is_err_and(serde_json::Error::is_eof);
        if !is_incomplete || count == 0 || text.len() > MAX_REQUEST {
            return Ok((!text.is_empty()).then_some(command));
        }
    }
}

/// The number of a command, which may be written as text.
fn number(command: &Value, name: &str, default: i64) -> Result<i64> {
    let value = match command.get(name) {
        None => Some(default),
        Some(Value::Bool(value)) => Some((*value).into()),
        Some(Value::String(text)) => text.trim().parse().ok(),
        Some(value) => value.as_i64().or(value.as_f64().map(|value| value as i64)),
    };
    value.ok_or_else(|| Error(format!("{name} is not a number")))
}

fn flag(command: &Value, name: &str, default: bool) -> bool {
    match command.get(name) {
        None => default,
        Some(value) => match value {
            Value::Null => false,
            Value::Bool(value) => *value,
            Value::Number(value) => value.as_f64() != Some(0.0),
            Value::String(text) => !text.is_empty(),
            Value::Array(list) => !list.is_empty(),
            Value::Object(map) => !map.is_empty(),
        },
    }
}

impl App {
    pub fn answer(&mut self, command: &Value) -> Value {
        let result = match command.get("type").and_then(Value::as_str) {
            Some("get_state") => return self.state(),
            Some("reload") => {
                let result = self.reload();
                return match self.tell(result) {
                    Some(()) => json!({"status": "ok", "message": "Reload scheduled"}),
                    None => json!({"error": self.message}),
                };
            }
            Some("get_preview_frame") => self.preview(command, |preview, place, scale| {
                Ok(json!({"frame": preview.report(place, scale)?}))
            }),
            Some("get_preview_sequence") => self.preview(command, |preview, place, scale| {
                to_json(preview.sequence(place, scale)?)
            }),
            Some("analyze_sequence") => self.preview(command, |preview, place, _| {
                to_json(preview.analyze(place)?)
            }),
            _ => return json!({"error": "Unknown command"}),
        };
        match result {
            Ok(data) => json!({"status": "ok", "data": data}),
            Err(error) => json!({"error": error.to_string()}),
        }
    }

    fn state(&self) -> Value {
        let Some(document) = &self.document else {
            return json!({"status": "empty", "filepath": null});
        };
        json!({
            "status": "loaded",
            "filepath": document.path,
            "layer_count": document.sheet().layers.len(),
            "metadata": document.sheet().atlas().map(Metadata::from),
        })
    }

    /// Something about a frame together with what it is a frame of.
    fn preview(
        &self,
        command: &Value,
        ask: impl FnOnce(Preview, Place, Option<usize>) -> Result<Value>,
    ) -> Result<Value> {
        let place = Place {
            animation: number(command, "anim_idx", 0)?,
            frame: number(command, "frame_idx", 0)?,
            angle: number(command, "angle_idx", 0)?,
            projection: number(command, "proj", 0)?,
        };
        let scale = number(command, "scale", 2)?;
        let scale = usize::try_from(scale).unwrap_or(1).max(1);
        let scale = flag(command, "include_image", true).then_some(scale);
        let Some(document) = &self.document else {
            return Err(Error("No XP loaded".into()));
        };
        let sheet = document.sheet();
        let preview = Preview {
            view: View::new(sheet, &self.visible),
        };
        let mut data = json!({
            "filepath": document.path,
            "metadata": sheet.atlas().map(Metadata::from),
        });
        let answer = ask(preview, place, scale)?;
        if let (Some(data), Value::Object(answer)) = (data.as_object_mut(), answer) {
            data.extend(answer);
        }
        Ok(data)
    }
}

fn to_json(value: impl Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|error| Error(error.to_string()))
}
