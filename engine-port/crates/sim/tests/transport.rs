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
        // Refused connections are closed without a word.
        stream
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        let open = !matches!(stream.read(&mut [0]), Ok(0));
        streams.push(stream);
        open
    };
    let direct = [0; 3].map(|_| connect(""));
    assert_eq!(direct, [true, true, false]);
    let forwarded = [0; 5].map(|_| connect("X-Forwarded-For: 10.1.2.3, 10.9.9.9\r\n"));
    assert_eq!(forwarded, [true, true, true, true, false]);
    assert!(connect("X-Forwarded-For: 10.1.2.4\r\n"));
    let slots: Vec<u16> = (0..7).map(|_| expect_connected(&mut server)).collect();
    assert_eq!(slots, [0, 1, 2, 3, 4, 5, 6]);
    drop(streams);
    for _ in 0..7 {
        expect_disconnected(&mut server);
    }
    assert!(server.poll().is_none());
}
