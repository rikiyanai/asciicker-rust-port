//! Hands out the page of the browser client.

use std::fs;
use std::path::{Path, PathBuf};

/// The answer to a request for a file in `root`; `None` if the request is for something else.
pub fn answer(root: &Path, lines: &[String]) -> Option<Vec<u8>> {
    let target = lines[0].strip_prefix("GET ")?.strip_suffix(" HTTP/1.1")?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let path = match path {
        "/" => "/index.html",
        path => path,
    };
    let Some(file) = find(root, path) else {
        let missing = super::http::answer("404 Not Found", "Content-Type: text/plain", "");
        return Some(missing.into_bytes());
    };
    let mut headers = format!("Content-Type: {}", content_type(&file));
    // The page asks for its other files with a version. Its own address can say what to play.
    headers += match query.starts_with("v=") {
        true => "\r\nCache-Control: max-age=31536000, immutable",
        false => "\r\nCache-Control: no-cache",
    };
    let encodings = super::http::header(lines, "Accept-Encoding").unwrap_or_default();
    let packed = encodings.contains("gzip").then(|| {
        let mut name = file.clone().into_os_string();
        name.push(".gz");
        fs::read(name).ok()
    });
    let body = match packed.flatten() {
        Some(body) => {
            headers += "\r\nContent-Encoding: gzip";
            body
        }
        None => fs::read(file).ok()?,
    };
    let size = body.len();
    let head = format!(
        "HTTP/1.1 200 OK\r\n{headers}\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
    );
    Some([head.into_bytes(), body].concat())
}

/// Only plain names, so that nobody gets out of `root` or sees hidden files.
fn find(root: &Path, path: &str) -> Option<PathBuf> {
    let mut file = root.to_path_buf();
    for name in path.strip_prefix('/')?.split('/') {
        let is_plain = |c: u8| c.is_ascii_alphanumeric() || b"._-".contains(&c);
        if name.is_empty() || name.starts_with('.') || !name.bytes().all(is_plain) {
            return None;
        }
        file.push(name);
    }
    file.is_file().then_some(file)
}

fn content_type(file: &Path) -> &'static str {
    let extension = file.extension().unwrap_or_default().to_str();
    match extension.unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "wasm" => "application/wasm",
        "png" => "image/png",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
