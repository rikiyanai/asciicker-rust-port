use std::fmt;
use std::str::FromStr;

#[cfg(target_arch = "wasm32")]
use super::browser::default_port;

/// The only path servers accept. The C++ client needs it typed; here it may be left out.
const DEFAULT_PATH: &str = "/ws/y8/";

#[cfg(not(target_arch = "wasm32"))]
fn default_port(_host: &str) -> u16 {
    8080
}

/// Where a server is: `[ws://][user@]host[:port][/path]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerAddress {
    pub user: Option<String>,
    pub host: String,
    pub port: u16,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidAddress {
    #[error("the address of the server is missing")]
    NoHost,
    #[error("{0:?} is not a port number")]
    Port(String),
    #[error("encrypted connections (wss) are not supported")]
    Encrypted,
    #[error("the address may not contain spaces or line breaks")]
    Space,
}

impl FromStr for ServerAddress {
    type Err = InvalidAddress;

    fn from_str(text: &str) -> Result<Self, InvalidAddress> {
        let text = text.trim();
        let encrypted = text.strip_prefix("wss://");
        // A browser encrypts by its own rule.
        if encrypted.is_some() && cfg!(not(target_arch = "wasm32")) {
            return Err(InvalidAddress::Encrypted);
        }
        let text = encrypted.or(text.strip_prefix("ws://")).unwrap_or(text);
        let (user, rest) = match text.split_once('@') {
            Some((user, rest)) => (Some(user.to_owned()), rest),
            None => (None, text),
        };
        if rest.contains(|character: char| character.is_whitespace() || character.is_control()) {
            return Err(InvalidAddress::Space);
        }
        let (server, path) = match rest.find('/') {
            Some(slash) => rest.split_at(slash),
            None => (rest, ""),
        };
        let (host, port) = match server.split_once(':') {
            Some((host, port)) => (
                host,
                port.parse()
                    .map_err(|_| InvalidAddress::Port(port.to_owned()))?,
            ),
            None => (server, default_port(server)),
        };
        if host.is_empty() {
            return Err(InvalidAddress::NoHost);
        }
        Ok(Self {
            user: user.filter(|user| !user.is_empty()),
            host: host.to_owned(),
            port,
            path: if matches!(path, "" | "/") {
                DEFAULT_PATH.to_owned()
            } else {
                path.to_owned()
            },
        })
    }
}

impl fmt::Display for ServerAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{}:{}{}", self.host, self.port, self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_completed() {
        let address: ServerAddress = "ann@example.org".parse().unwrap();
        assert_eq!(address.user.as_deref(), Some("ann"));
        assert_eq!(address.to_string(), "example.org:8080/ws/y8/");
        let address: ServerAddress = "ws://10.0.0.1:99/ws/y8/?a=1".parse().unwrap();
        assert_eq!(address.to_string(), "10.0.0.1:99/ws/y8/?a=1");
        assert_eq!(address.user, None);
        assert_eq!(
            "host:x".parse::<ServerAddress>(),
            Err(InvalidAddress::Port("x".into()))
        );
        assert_eq!("ann@".parse::<ServerAddress>(), Err(InvalidAddress::NoHost));
    }
}
