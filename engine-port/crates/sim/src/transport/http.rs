//! The HTTP request and answer that open a WebSocket.

use std::io::{self, Read};
use std::net::IpAddr;
use std::time::Instant;

use data_encoding::BASE64;
use sha1_smol::Sha1;

const MAX_HEAD: usize = 16_384;
const MAX_TARGET: usize = 127;
const MAX_KEY: usize = 63;
const PATH: &str = "/ws/y8";
const KEY_SUFFIX: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// Reads up to the empty line. Returns the lines and what came after them.
pub fn read_head(
    stream: &mut impl Read,
    deadline: Instant,
    mut bytes: Vec<u8>,
) -> io::Result<(Vec<String>, Vec<u8>)> {
    let mut searched = 0;
    loop {
        if let Some(at) = bytes[searched..]
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
        {
            let end = searched + at;
            let head = String::from_utf8_lossy(&bytes[..end]);
            let lines = head.split("\r\n").map(str::to_owned).collect();
            return Ok((lines, bytes.split_off(end + 4)));
        }
        searched = bytes.len().saturating_sub(3);
        if bytes.len() > MAX_HEAD {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if Instant::now() > deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let mut chunk = [0; 1024];
        match stream.read(&mut chunk)? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            size => bytes.extend_from_slice(&chunk[..size]),
        }
    }
}

pub fn header<'a>(lines: &'a [String], wanted: &str) -> Option<&'a str> {
    lines.iter().skip(1).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case(wanted).then(|| value.trim())
    })
}

/// What the server keeps of a request it accepts.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Upgrade {
    pub key: String,
    /// Address of the client according to a proxy.
    pub forwarded_for: Option<IpAddr>,
    pub user_agent: String,
    pub is_browser: bool,
}

pub fn is_health_request(lines: &[String]) -> bool {
    lines[0].starts_with("GET /health")
}

/// For a string in JSON.
pub fn escaped(text: &str) -> String {
    let mut out = String::new();
    for char in text.chars() {
        match char {
            '"' | '\\' => out.extend(['\\', char]),
            char if char.is_control() => {}
            char => out.push(char),
        }
    }
    out
}

/// The string that JSON without nesting has under this name.
pub fn text_field(json: &str, name: &str) -> Option<String> {
    let (_, rest) = json.split_once(&format!("\"{name}\":\""))?;
    let mut text = String::new();
    let mut chars = rest.chars();
    loop {
        match chars.next()? {
            '"' => return Some(text),
            '\\' => text.push(chars.next()?),
            char => text.push(char),
        }
    }
}

/// Checks a request as strictly as the C++ server. The error is its word for what is wrong.
pub fn parse_upgrade(lines: &[String], rest: &[u8]) -> Result<Upgrade, &'static str> {
    if !is_websocket_target(&lines[0]) {
        return Err("request_line_mismatch");
    }
    let mut upgrade = Upgrade::default();
    let [
        mut version,
        mut key,
        mut protocol,
        mut connection,
        mut length,
    ] = [false; 5];
    let once = |seen: &mut bool, reason| {
        if std::mem::replace(seen, true) {
            Err(reason)
        } else {
            Ok(())
        }
    };
    for line in &lines[1..] {
        let (name, value) = line.split_once(':').ok_or("recv_error")?;
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "sec-websocket-version" => {
                once(&mut version, "duplicate_ws_version")?;
                if value != "13" {
                    return Err("unsupported_ws_version");
                }
            }
            "sec-websocket-key" => {
                once(&mut key, "duplicate_ws_key")?;
                if value.len() > MAX_KEY {
                    return Err("ws_key_too_long");
                }
                upgrade.key = value.to_owned();
            }
            "upgrade" => {
                once(&mut protocol, "duplicate_upgrade_header")?;
                if !value.eq_ignore_ascii_case("websocket") {
                    return Err("upgrade_header_value_mismatch");
                }
            }
            "connection" => {
                once(&mut connection, "duplicate_connection_header")?;
                let mut tokens = value.split(',');
                if !tokens.any(|token| token.trim().eq_ignore_ascii_case("upgrade")) {
                    return Err("connection_missing_upgrade_token");
                }
            }
            "content-length" => {
                once(&mut length, "duplicate_content_length")?;
                if value != "0" {
                    return Err("unexpected_content_length");
                }
            }
            "x-forwarded-for" => {
                let first = value.split([',', ' ', '\t']).next().unwrap_or_default();
                upgrade.forwarded_for = first.parse().ok().or(upgrade.forwarded_for);
            }
            "origin" => upgrade.is_browser = true,
            "user-agent" => upgrade.user_agent = value.to_owned(),
            _ => {}
        }
    }
    let is_valid = version && key && protocol && connection && rest.is_empty();
    if !is_valid {
        return Err("incomplete_headers");
    }
    Ok(upgrade)
}

/// `GET <path or ws address> HTTP/1.1` with a path of this game.
fn is_websocket_target(line: &str) -> bool {
    let Some(target) = line
        .strip_prefix("GET ")
        .and_then(|line| line.strip_suffix(" HTTP/1.1"))
    else {
        return false;
    };
    if target.len() > MAX_TARGET || target.contains(' ') {
        return false;
    }
    let absolute = target
        .strip_prefix("ws://")
        .or_else(|| target.strip_prefix("wss://"));
    let path = match absolute {
        Some(address) => address.find('/').map_or("", |slash| &address[slash..]),
        None => target,
    };
    path.strip_prefix(PATH)
        .is_some_and(|rest| matches!(rest.as_bytes().first(), None | Some(b'/' | b'?')))
}

pub fn accept_key(key: &str) -> String {
    let mut hash = Sha1::new();
    hash.update(key.as_bytes());
    hash.update(KEY_SUFFIX.as_bytes());
    BASE64.encode(&hash.digest().bytes())
}

pub fn accepted(key: &str) -> String {
    format!(
        "HTTP/1.1 101 Switching Protocols\r\n\
         Upgrade: WebSocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Accept: {}\r\n\r\n",
        accept_key(key)
    )
}

pub fn refused(reason: &str) -> String {
    let body = format!("websocket handshake rejected: {reason}\n");
    answer("400 Bad Request", "Content-Type: text/plain", &body)
}

pub fn answer(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\n{headers}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(request: &str) -> Result<Upgrade, &'static str> {
        let deadline = Instant::now();
        let (lines, rest) = read_head(&mut io::empty(), deadline, request.into()).unwrap();
        parse_upgrade(&lines, &rest)
    }

    /// The request of the C++ native client.
    fn native(path: &str) -> String {
        format!(
            "GET /{path} HTTP/1.1\r\nHost: localhost\r\nUser-Agent: native-asciicker-linux\r\n\
             Accept: */*\r\nAccept-Language: en-US,en;q=0.5\r\nSec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: btsPdKGunHdaTPnSSDlfow==\r\nPragma: no-cache\r\n\
             Cache-Control: no-cache\r\nUpgrade: WebSocket\r\nConnection: Upgrade\r\n\r\n"
        )
    }

    #[test]
    fn requests_are_checked_as_in_cpp() {
        let upgrade = check(&native("ws/y8/")).unwrap();
        assert_eq!(upgrade.key, "btsPdKGunHdaTPnSSDlfow==");
        assert_eq!(upgrade.user_agent, "native-asciicker-linux");
        assert!(check(&native("ws/y8")).is_ok());
        assert!(check(&native("ws/y8?x=1")).is_ok());
        assert_eq!(check(&native("ws/y88")), Err("request_line_mismatch"));
        assert_eq!(check(&native("")), Err("request_line_mismatch"));
        let change = |from: &str, to: &str| check(&native("ws/y8/").replace(from, to));
        assert_eq!(
            change("Version: 13", "Version: 8"),
            Err("unsupported_ws_version")
        );
        assert_eq!(
            change("Connection: Upgrade", "Connection: keep-alive"),
            Err("connection_missing_upgrade_token")
        );
        assert!(change("Connection: Upgrade", "connection: keep-alive, upgrade").is_ok());
        assert_eq!(
            change("Pragma: no-cache", "Upgrade: websocket"),
            Err("duplicate_upgrade_header")
        );
        assert_eq!(
            change("Upgrade: WebSocket\r\n", ""),
            Err("incomplete_headers")
        );
        assert_eq!(
            change("Pragma: no-cache", "Content-Length: 4"),
            Err("unexpected_content_length")
        );
        assert_eq!(
            change("Pragma: no-cache", "X-Forwarded-For: 10.1.2.3, 127.0.0.1")
                .unwrap()
                .forwarded_for,
            Some(IpAddr::from([10, 1, 2, 3]))
        );
        // C++ knows only the shorter addresses and counts all others as one computer.
        assert_eq!(
            change("Pragma: no-cache", "X-Forwarded-For: 2001:db8::7")
                .unwrap()
                .forwarded_for,
            Some("2001:db8::7".parse().unwrap())
        );
    }

    #[test]
    fn names_survive_json() {
        for name in ["assets/a3d/numabe/game_map_y8.a3d", "a \"b\" \\ \u{e4}.a3d"] {
            let json = format!("{{\"uptime_seconds\":4,\"map\":\"{}\"}}\n", escaped(name));
            assert_eq!(text_field(&json, "map").as_deref(), Some(name));
        }
        assert_eq!(text_field("{\"uptime_seconds\":4}", "map"), None);
        assert_eq!(text_field("{\"map\":\"cut", "map"), None);
    }

    /// The example in RFC 6455.
    #[test]
    fn the_key_is_answered_as_in_the_standard() {
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }
}
