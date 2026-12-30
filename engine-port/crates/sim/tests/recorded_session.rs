//! Plays a session that was recorded with the C++ server (`record_session` in
//! `tests/cpp_server.rs`) to a client session, which must do again what it did then.

use std::collections::VecDeque;
use std::io::Read;
use std::sync::{Arc, Mutex};

use asciicker_sim::client::*;
use asciicker_sim::protocol::*;
use asciicker_sim::transport::*;

fn recording() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/golden/net/numabe/session.txt.gz"
    );
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap())
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

#[derive(Clone, Default)]
struct Replay(Arc<Mutex<Queues>>);

#[derive(Default)]
struct Queues {
    events: VecDeque<ClientEvent>,
    sent: Vec<Vec<u8>>,
}

impl ClientTransport for Replay {
    fn poll(&mut self) -> Option<ClientEvent> {
        self.0.lock().unwrap().events.pop_front()
    }

    fn send(&mut self, message: Vec<u8>) -> bool {
        self.0.lock().unwrap().sent.push(message);
        true
    }

    fn close(&mut self) {}
}

#[test]
fn messages_of_the_cpp_server_keep_their_bytes() {
    let mut tokens = String::new();
    for line in recording().lines() {
        if let Some(hex) = line.strip_prefix("got ") {
            let message = bytes(hex);
            let decoded = ServerMessage::decode(&message).unwrap();
            assert_eq!(decoded.encode(), message, "{decoded:?}");
            let token = char::from(message[0]);
            if !tokens.contains(token) {
                tokens.push(token);
            }
        }
    }
    let mut tokens: Vec<char> = tokens.chars().collect();
    tokens.sort();
    assert_eq!(String::from_iter(tokens), "abdehijklnqrtv");
}

#[test]
fn the_client_does_the_same_again() {
    let recording = recording();
    let replay = Replay::default();
    let transport = replay.clone();
    let mut session = ClientSession::new(
        Box::new(move || Box::new(transport.clone())),
        Contract::numabe(),
        "Ann",
        "witch",
    );
    let mut news = Vec::new();
    let mut longest_step = 0.0f32;
    // A frame of the recording: its time, what arrived in it, what was sent, and the control.
    for frame in recording.split("frame ").skip(1) {
        let mut lines = frame.lines();
        let now: u64 = lines.next().unwrap().parse().unwrap();
        let mut sent = Vec::new();
        let mut control = None;
        for line in lines {
            let (kind, value) = line.split_once(' ').unwrap_or((line, ""));
            let event = match kind {
                "connected" => ClientEvent::Connected,
                "got" => ClientEvent::Message(bytes(value)),
                "sent" => {
                    sent.push(bytes(value));
                    continue;
                }
                _ => {
                    let numbers: Vec<f32> =
                        value.split(' ').map(|word| word.parse().unwrap()).collect();
                    control = Some(Control {
                        force: [numbers[0], numbers[1], numbers[2]],
                        yaw: numbers[3],
                        jump: numbers[4] == 1.0,
                        fly: false,
                        ski: false,
                    });
                    continue;
                }
            };
            replay.0.lock().unwrap().events.push_back(event);
        }
        let before = session.me().map(|me| (me.shown.pos, me.state.life));
        session.update(now);
        if let (Some((from, life)), Some(me)) = (before, session.me())
            && life == me.state.life
        {
            let way = [0, 1, 2].map(|axis| me.shown.pos[axis] - from[axis]);
            longest_step = longest_step.max(way[0].hypot(way[1]).hypot(way[2] / 16.0));
        }
        news.extend(session.take_news());
        session.control(control.unwrap());
        let sent_now = std::mem::take(&mut replay.0.lock().unwrap().sent);
        assert_eq!(sent_now, sent, "at {now}");
    }

    let position = |wanted: &dyn Fn(&News) -> bool| news.iter().position(wanted).unwrap();
    let order = [
        position(&|news| matches!(news, News::Turned(-57.4))),
        position(&|news| matches!(news, News::Died { dead: 0, .. })),
        position(&|news| matches!(news, News::Respawned { player: 0, .. })),
        position(&|news| matches!(news, News::PlayerJoined { id: 1, name } if name == "Bob")),
        position(&|news| matches!(news, News::Said { id: 1, text, .. } if text == b"Follow me")),
        position(&|news| matches!(news, News::PlayerLeft { id: 1, .. })),
    ];
    assert!(order.is_sorted(), "{order:?}");
    assert!(longest_step <= 2.001, "{longest_step}");
    let me = session.me().unwrap();
    assert_eq!(me.state.life, life::ALIVE);
    assert_eq!(
        session.world().appearance(0).unwrap().subject_key,
        "witch_player"
    );
}
