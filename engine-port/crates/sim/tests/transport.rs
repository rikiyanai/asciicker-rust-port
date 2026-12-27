//! The transports against each other, and the WebSocket server against bytes as C++ clients send
//! them.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use asciicker_sim::protocol::*;
use asciicker_sim::transport::*;

const PATIENCE: Duration = Duration::from_secs(10);

fn server(max_players: usize) -> WsServer {
    WsServer::bind(WsServerConfig {
        addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        max_players,
        keepalive: true,
        limits: Limits::default(),
        page: None,
    })
    .unwrap()
}

/// With one short limit; the others stay longer than the patience of these tests.
fn hasty_server(keepalive: bool, shorten: impl FnOnce(&mut Limits)) -> WsServer {
    let mut limits = Limits {
        handshake: 2 * PATIENCE,
        stall: 2 * PATIENCE,
        ..Limits::default()
    };
    shorten(&mut limits);
    WsServer::bind(WsServerConfig {
        addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        max_players: 2,
        keepalive,
        limits,
        page: None,
    })
    .unwrap()
}

fn client(server: &WsServer) -> WsClient {
    WsClient::connect(&server.local_addr().to_string().parse().unwrap())
}

fn wait_for<T>(mut next: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = next() {
            return value;
        }
        assert!(start.elapsed() < PATIENCE, "nothing came");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn expect_connected(server: &mut dyn ServerTransport) -> u16 {
    match wait_for(|| server.poll()) {
        ServerEvent::Connected { slot } => slot,
        other => panic!("{other:?}"),
    }
}

fn expect_message(server: &mut dyn ServerTransport) -> (u16, Vec<u8>) {
    match wait_for(|| server.poll()) {
        ServerEvent::Message { slot, bytes, .. } => (slot, bytes),
        other => panic!("{other:?}"),
    }
}

fn expect_disconnected(server: &mut dyn ServerTransport) -> u16 {
    match wait_for(|| server.poll()) {
        ServerEvent::Disconnected { slot } => slot,
        other => panic!("{other:?}"),
    }
}

/// What both transports must do in the same way.
fn check_pair(
    server: &mut dyn ServerTransport,
    connect: &mut dyn FnMut() -> Box<dyn ClientTransport>,
) {
    let mut first = connect();
    assert_eq!(wait_for(|| first.poll()), ClientEvent::Connected);
    assert_eq!(expect_connected(server), 0);
    let mut second = connect();
    assert_eq!(expect_connected(server), 1);
    assert_eq!(wait_for(|| second.poll()), ClientEvent::Connected);
    let mut third = connect();
    assert_eq!(
        wait_for(|| third.poll()),
        ClientEvent::Closed(Closed::ServerFull)
    );

    let ack = ClientMessage::Ack(7).encode();
    assert!(second.send(ack.clone()));
    assert_eq!(expect_message(server), (1, ack));
    let large = vec![b'b'; 60_000];
    assert!(server.send(0, large.clone(), Delivery::Snapshot));
    assert_eq!(wait_for(|| first.poll()), ClientEvent::Message(large));

    // The transport answers probes itself.
    let probe = LagProbe {
        stamp: [1, 2, 3],
        trace_seq: 9,
        client_send_us: 10,
    };
    assert!(first.send(ClientMessage::LagProbe(probe).encode()));
    let ClientEvent::Message(answer) = wait_for(|| first.poll()) else {
        panic!("no answer");
    };
    let Ok(ServerMessage::LagAnswer(answer)) = ServerMessage::decode(&answer) else {
        panic!("another answer");
    };
    assert_eq!((answer.stamp, answer.trace_seq), ([1, 2, 3], 9));
    assert!(answer.server_rx_epoch_us > 0);
    assert!(server.poll().is_none());

    // What was sent before a close still arrives, and the slot stays taken until its release.
    assert!(server.send(0, b"last".to_vec(), Delivery::Event));
    server.close(0, close_code::POLICY, "name_duplicate");
    assert_eq!(
        wait_for(|| first.poll()),
        ClientEvent::Message(b"last".to_vec())
    );
    let reason = "name_duplicate".to_owned();
    let code = close_code::POLICY;
    assert_eq!(
        wait_for(|| first.poll()),
        ClientEvent::Closed(Closed::ByServer { code, reason })
    );
    assert_eq!(expect_disconnected(server), 0);
    assert!(!server.send(0, b"late".to_vec(), Delivery::Event));
    assert!(!first.send(b"late".to_vec()));
    let mut early = connect();
    assert_eq!(
        wait_for(|| early.poll()),
        ClientEvent::Closed(Closed::ServerFull)
    );
    server.release(0);
    let mut fourth = connect();
    assert_eq!(expect_connected(server), 0);
    assert_eq!(wait_for(|| fourth.poll()), ClientEvent::Connected);

    drop(second);
    assert_eq!(expect_disconnected(server), 1);
    server.shutdown();
    let reason = "server_shutdown".to_owned();
    let code = close_code::GOING_AWAY;
    assert_eq!(
        wait_for(|| fourth.poll()),
        ClientEvent::Closed(Closed::ByServer { code, reason })
    );
}

#[test]
fn websocket_pair() {
    let mut server = server(2);
    let address: ServerAddress = server.local_addr().to_string().parse().unwrap();
    check_pair(&mut server, &mut || Box::new(WsClient::connect(&address)));
}

#[test]
fn memory_pair() {
    let mut server = MemoryServer::new(2);
    let connector = server.connector();
    check_pair(&mut server, &mut || Box::new(connector.connect()));
}

#[test]
fn full_buffers_drop_snapshots_first() {
    let mut server = MemoryServer::new(1);
    let mut client = server.connector().connect();
    assert_eq!(expect_connected(&mut server), 0);
    let part = vec![0; 50_000];
    let snapshots = (0..10)
        .filter(|_| server.send(0, part.clone(), Delivery::Snapshot))
        .count();
    assert_eq!(snapshots, 4);
    assert!(server.send(0, part.clone(), Delivery::Event));
    assert!(!server.send(0, part.clone(), Delivery::Event));
    assert_eq!(client.poll(), Some(ClientEvent::Connected));
    assert!(client.poll().is_some());
    assert!(server.send(0, part, Delivery::Event));

    for _ in 0..100 {
        client.send(ClientMessage::Ack(1).encode());
    }
    let taken = std::iter::from_fn(|| server.poll()).count();
    assert_eq!(taken, 64);
}

#[test]
fn unreachable_servers_are_reported() {
    let server = server(1);
    let address = server.local_addr().to_string().parse().unwrap();
    drop(server);
    let mut client = WsClient::connect(&address);
    let event = wait_for(|| client.poll());
    assert!(
        matches!(event, ClientEvent::Closed(Closed::Unreachable(_))),
        "{event:?}"
    );
}

fn raw(server: &WsServer) -> TcpStream {
    let stream = TcpStream::connect(server.local_addr()).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    stream
}

/// The request of the C++ native client, with one more header.
fn native_request(header: &str) -> String {
    format!(
        "GET /ws/y8/ HTTP/1.1\r\nHost: localhost\r\n\
         User-Agent: native-asciicker-windows\r\nAccept: */*\r\n\
         Accept-Language: en-US,en;q=0.5\r\nAccept-Encoding: gzip, deflate, br\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: btsPdKGunHdaTPnSSDlfow==\r\n\
         {header}Pragma: no-cache\r\nCache-Control: no-cache\r\n\
         Upgrade: WebSocket\r\nConnection: Upgrade\r\n\r\n"
    )
}

fn read_answer(stream: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
    }
    String::from_utf8(bytes).unwrap()
}

fn read_all(stream: &mut TcpStream) -> Vec<u8> {
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).unwrap();
    bytes
}

#[test]
fn a_native_cpp_client_is_served() {
    let mut server = server(4);
    let mut stream = raw(&server);
    stream.write_all(native_request("").as_bytes()).unwrap();
    let answer = read_answer(&mut stream);
    assert!(answer.starts_with("HTTP/1.1 101 Switching Protocols\r\n"));
    assert!(answer.contains("Sec-WebSocket-Accept: "));
    let slot = expect_connected(&mut server);
    assert_eq!(server.message_limit(slot), 2048);

    // Frames without a mask, in one write and in pieces.
    let ack = ClientMessage::Ack(300).encode();
    let mut frame = vec![0x82, ack.len() as u8];
    frame.extend_from_slice(&ack);
    stream
        .write_all(&[frame.clone(), frame.clone()].concat())
        .unwrap();
    for _ in 0..2 {
        assert_eq!(expect_message(&mut server), (slot, ack.clone()));
    }
    for byte in &frame {
        stream.write_all(&[*byte]).unwrap();
        stream.flush().unwrap();
    }
    assert_eq!(expect_message(&mut server), (slot, ack));

    // Ping and pong, then the short lag probe of old clients.
    stream.write_all(&[0x89, 2, 5, 6]).unwrap();
    let mut pong = [0; 4];
    stream.read_exact(&mut pong).unwrap();
    assert_eq!(pong, [0x8A, 2, 5, 6]);
    server.send(slot, vec![b'x'; 200], Delivery::Event);
    let mut head = [0; 4];
    stream.read_exact(&mut head).unwrap();
    assert_eq!(head, [0x82, 126, 0, 200]);
    let mut body = [0; 200];
    stream.read_exact(&mut body).unwrap();

    // A frame that no client of this game sends.
    stream.write_all(&[0x82, 126, 0x10, 0]).unwrap();
    assert_eq!(expect_disconnected(&mut server), slot);
    assert!(read_all(&mut stream).is_empty());
}

#[test]
fn a_full_server_answers_with_a_close_frame() {
    let mut server = server(1);
    let _client = client(&server);
    expect_connected(&mut server);
    let mut stream = raw(&server);
    stream.write_all(native_request("").as_bytes()).unwrap();
    let bytes = read_all(&mut stream);
    let text = "SORRY, SERVER CURRENTLY AT MAX PLAYERS, PLEASE REFRESH YOUR BROWSER";
    assert_eq!(bytes[..4], [0x88, 2 + text.len() as u8, 0x03, 0xF5]);
    assert_eq!(&bytes[4..], text.as_bytes());

    // Health is told all the same.
    server.set_health(Health {
        ticking: true,
        connected_players: 1,
    });
    let mut stream = raw(&server);
    stream.write_all(b"GET /health HTTP/1.1\r\n\r\n").unwrap();
    let answer = String::from_utf8(read_all(&mut stream)).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
    assert!(answer.contains(
        "\r\n\r\n{\"process_alive\":true,\"tick_rate_hz\":30,\"connected_players\":1,\"memory_mb\":"
    ));
    assert!(!answer.contains("\"map\""), "{answer}");
    let address = server.local_addr().to_string().parse().unwrap();
    assert_eq!(announced_map(&address), None);
    server.announce_map("assets/a3d/numabe/game_map_y8.a3d");
    assert_eq!(
        announced_map(&address).as_deref(),
        Some("assets/a3d/numabe/game_map_y8.a3d")
    );
    server.set_health(Health::default());
    let mut stream = raw(&server);
    stream.write_all(b"GET /health HTTP/1.1\r\n\r\n").unwrap();
    assert!(read_all(&mut stream).starts_with(b"HTTP/1.1 503 "));
}

#[test]
fn wrong_requests_are_explained() {
    let server = server(1);
    let mut stream = raw(&server);
    stream.write_all(b"GET /other HTTP/1.1\r\n\r\n").unwrap();
    let answer = String::from_utf8(read_all(&mut stream)).unwrap();
    assert!(answer.starts_with("HTTP/1.1 400 Bad Request\r\n"));
    assert!(answer.ends_with("\r\n\r\nwebsocket handshake rejected: request_line_mismatch\n"));

    let address = format!("{}/elsewhere", server.local_addr());
    let mut client = WsClient::connect(&address.parse().unwrap());
    let event = wait_for(|| client.poll());
    let expected = "websocket handshake rejected: request_line_mismatch".to_owned();
    assert_eq!(event, ClientEvent::Closed(Closed::Refused(expected)));
}

#[test]
fn an_address_gets_two_connections_and_four_behind_a_proxy() {
    let mut server = server(20);
    let mut streams = Vec::new();
    let mut connect = |header: &str| {
        let mut stream = raw(&server);
        stream.write_all(native_request(header).as_bytes()).unwrap();
        read_answer(&mut stream);
        stream
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        let mut answer = [0; 100];
        let open = match stream.read(&mut answer) {
            Ok(size) => {
                let answer = String::from_utf8_lossy(&answer[..size]);
                assert!(answer.contains("Too many players"), "{answer}");
                false
            }
            Err(_) => true,
        };
        streams.push(stream);
        open
    };
    let direct = [0; 3].map(|_| connect(""));
    assert_eq!(direct, [true, true, false]);
    let forwarded = [0; 5].map(|_| connect("X-Forwarded-For: 10.1.2.3, 10.9.9.9\r\n"));
    assert_eq!(forwarded, [true, true, true, true, false]);
    assert!(connect("X-Forwarded-For: 10.1.2.4\r\n"));
    // Longer addresses are not counted as this computer's.
    assert!(connect("X-Forwarded-For: 2001:db8::7\r\n"));
    let slots: Vec<u16> = (0..8).map(|_| expect_connected(&mut server)).collect();
    assert_eq!(slots, [0, 1, 2, 3, 4, 5, 6, 7]);
    drop(streams);
    for _ in 0..8 {
        expect_disconnected(&mut server);
    }
    assert!(server.poll().is_none());
}

const SHORT: Duration = Duration::from_millis(200);

fn open_raw(server: &mut WsServer) -> TcpStream {
    let mut stream = raw(server);
    stream.write_all(native_request("").as_bytes()).unwrap();
    read_answer(&mut stream);
    expect_connected(server);
    stream
}

#[test]
fn silent_clients_are_pinged_and_dropped() {
    let mut server = hasty_server(true, |limits| {
        limits.ping = SHORT;
        limits.idle = 5 * SHORT;
    });
    let mut stream = open_raw(&mut server);
    let start = Instant::now();
    let received = read_all(&mut stream);
    let waited = start.elapsed();
    assert!((4 * SHORT..12 * SHORT).contains(&waited), "{waited:?}");
    assert!(received.len() >= 4 && received.starts_with(&[0x89, 0, 0x89, 0]));
    assert_eq!(expect_disconnected(&mut server), 0);
}

#[test]
fn clients_that_answer_pings_stay() {
    let mut server = hasty_server(true, |limits| {
        limits.ping = SHORT;
        limits.idle = 5 * SHORT;
    });
    let mut client = client(&server);
    assert_eq!(wait_for(|| client.poll()), ClientEvent::Connected);
    expect_connected(&mut server);
    std::thread::sleep(15 * SHORT);
    assert_eq!(client.poll(), None);
    assert!(server.poll().is_none());
}

#[test]
fn without_keepalive_nobody_is_pinged_or_dropped() {
    let mut server = hasty_server(false, |limits| {
        limits.ping = SHORT;
        limits.idle = SHORT;
    });
    let mut stream = open_raw(&mut server);
    stream.set_read_timeout(Some(5 * SHORT)).unwrap();
    assert!(stream.read(&mut [0; 8]).is_err());
    assert!(server.poll().is_none());
}

#[test]
fn clients_that_take_no_data_are_dropped() {
    let mut server = hasty_server(false, |limits| limits.stall = 2 * SHORT);
    // It never reads, so the buffers of the system fill first and then those of the server.
    let _stream = open_raw(&mut server);
    let message = vec![b'b'; 60_000];
    let event = wait_for(|| {
        server.send(0, message.clone(), Delivery::Event);
        server.poll()
    });
    assert!(matches!(event, ServerEvent::Disconnected { slot: 0 }));
}

#[test]
fn slow_requests_are_refused() {
    let server = hasty_server(true, |limits| limits.handshake = 2 * SHORT);
    // Nothing at all, and a request that comes in small pieces but never ends.
    let mut silent = raw(&server);
    let mut slow = raw(&server);
    let start = Instant::now();
    slow.write_all(b"GET /ws/y8/ HTTP/1.1\r\n").unwrap();
    for _ in 0..3 {
        std::thread::sleep(SHORT / 2);
        slow.write_all(b"A: b\r\n").unwrap();
    }
    for stream in [&mut silent, &mut slow] {
        let answer = String::from_utf8(read_all(stream)).unwrap();
        assert!(answer.contains("recv_timeout"), "{answer}");
    }
    let waited = start.elapsed();
    assert!((2 * SHORT..10 * SHORT).contains(&waited), "{waited:?}");
}

/// A client that never ends its half does not keep its slot.
#[test]
fn closing_does_not_wait_forever() {
    let mut server = hasty_server(false, |limits| limits.close = 2 * SHORT);
    let mut stream = open_raw(&mut server);
    let start = Instant::now();
    server.close(0, close_code::NORMAL, "bye");
    assert_eq!(expect_disconnected(&mut server), 0);
    let waited = start.elapsed();
    assert!((SHORT..10 * SHORT).contains(&waited), "{waited:?}");
    assert_eq!(read_all(&mut stream), b"\x88\x05\x03\xe8bye");
}

fn ask(server: &WsServer, request: &str) -> Vec<u8> {
    let mut stream = TcpStream::connect(server.local_addr()).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).unwrap();
    answer
}

#[test]
fn the_page_and_nothing_else_is_handed_out() {
    let folder = std::env::temp_dir().join(format!("asciicker-page-{}", std::process::id()));
    let page = folder.join("web");
    std::fs::create_dir_all(&page).unwrap();
    std::fs::write(folder.join("secret.txt"), "secret").unwrap();
    std::fs::write(page.join("index.html"), "page").unwrap();
    std::fs::write(page.join("license.txt"), "MIT").unwrap();
    std::fs::write(page.join("game.wasm"), "long").unwrap();
    std::fs::write(page.join("game.wasm.gz"), "gz").unwrap();
    let server = WsServer::bind(WsServerConfig {
        addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        max_players: 2,
        keepalive: true,
        limits: Limits::default(),
        page: Some(page),
    })
    .unwrap();
    let get = |path: &str, headers: &str| {
        let answer = ask(&server, &format!("GET {path} HTTP/1.1\r\n{headers}\r\n"));
        String::from_utf8(answer).unwrap()
    };

    let index = get("/?player=ann", "");
    assert!(index.starts_with("HTTP/1.1 200") && index.ends_with("\r\n\r\npage"));
    assert!(index.contains("Cache-Control: no-cache"));
    // Shown by the browser, not saved as a file.
    assert!(get("/license.txt", "").contains("Content-Type: text/plain; charset=utf-8\r\n"));
    assert!(get("/game.wasm?v=1", "").ends_with("\r\n\r\nlong"));
    let packed = get("/game.wasm?v=1", "Accept-Encoding: gzip, br\r\n");
    assert!(packed.contains("Content-Type: application/wasm\r\n"));
    assert!(packed.contains("immutable"));
    assert!(packed.contains("Content-Encoding: gzip\r\n") && packed.ends_with("\r\n\r\ngz"));
    for path in [
        "/../secret.txt",
        "/%2e%2e/secret.txt",
        "/..\\secret.txt",
        "//",
        "/none",
    ] {
        assert!(get(path, "").starts_with("HTTP/1.1 404"), "{path}");
    }
    assert!(get("/health", "").contains("application/json"));
    assert!(get("/ws/y8/", "Upgrade: websocket\r\n").starts_with("HTTP/1.1 400"));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_full_server_tells_browsers_after_the_handshake() {
    let mut server = server(1);
    let _first = client(&server);
    expect_connected(&mut server);
    let request = |origin: &str| {
        format!(
            "GET /ws/y8/ HTTP/1.1\r\nSec-WebSocket-Version: 13\r\n{origin}\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Upgrade: websocket\r\nConnection: Upgrade\r\n\r\n"
        )
    };
    let native = ask(&server, &request(""));
    assert_eq!(native[0], 0x88);
    let browser = ask(&server, &request("Origin: http://127.0.0.1\r\n"));
    assert!(browser.starts_with(b"HTTP/1.1 101"));
    assert!(browser.ends_with(&native));
}
