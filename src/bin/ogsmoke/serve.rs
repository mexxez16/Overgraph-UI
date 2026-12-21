//! Static server for the built `target/verify-dist` (replacement for `serveDist` in the old
//! Node smoke test). GET only, local only, only files inside the dist directory.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

pub struct DistServer {
    pub port: u16,
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        "json" => "application/json",
        "png" => "image/png",
        _ => "application/octet-stream",
    }
}

/// Percent-decoding of the request URL (`%20` etc.) — sufficient for file names.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn handle(mut stream: TcpStream, dist: &Path) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    // "GET /path?query HTTP/1.1"
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    if method != "GET" {
        let _ = stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
        return;
    }
    let path_only = target.split('?').next().unwrap_or("/");
    let rel = percent_decode(path_only);
    let mut file = dist.join(rel.trim_start_matches('/'));
    if rel == "/" || rel.is_empty() {
        file = dist.join("index.html");
    }
    // Prevent escaping the dist directory
    let canonical_dist = dist.canonicalize().unwrap_or_else(|_| dist.to_path_buf());
    let canonical_file = file.canonicalize().unwrap_or_else(|_| file.clone());
    if !canonical_file.starts_with(&canonical_dist) {
        let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
        return;
    }
    match std::fs::read(&canonical_file) {
        Ok(body) => {
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                mime(&file),
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
        Err(_) => {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 9\r\nconnection: close\r\n\r\nnot found");
        }
    }
}

/// Start the server on a free port; runs in its own threads until process end.
pub fn start(dist: PathBuf) -> std::io::Result<DistServer> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let dist = dist.clone();
            std::thread::spawn(move || handle(stream, &dist));
        }
    });
    Ok(DistServer { port })
}

/// Small HTTP GET for DevTools endpoints (`/json`, `/json/version`).
pub fn http_get(port: u16, path: &str) -> std::io::Result<String> {
    http_get_origin(port, path, "")
}

/// `http_get` with an `Origin` header — the Sidecar answers only requests that carry a local
/// origin (403 otherwise), so a probe without one measures nothing.
pub fn http_get_origin(port: u16, path: &str, origin: &str) -> std::io::Result<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(std::time::Duration::from_millis(1500)))?;
    let extra = if origin.is_empty() {
        String::new()
    } else {
        format!("origin: {origin}\r\n")
    };
    write!(stream, "GET {path} HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\n{extra}connection: close\r\n\r\n")?;
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("content-length:") {
            content_length = rest.trim().parse::<usize>().ok();
        }
        head.push_str(&line);
    }
    let mut body = Vec::new();
    match content_length {
        Some(len) => {
            let mut buf = vec![0u8; len];
            use std::io::Read;
            let mut read = 0;
            while read < len {
                let n = reader.read(&mut buf[read..])?;
                if n == 0 {
                    break;
                }
                read += n;
            }
            body.extend_from_slice(&buf[..read]);
        }
        None => {
            use std::io::Read;
            let _ = reader.read_to_end(&mut body);
        }
    }
    Ok(String::from_utf8_lossy(&body).to_string())
}
