//! Self-provisioned smoke dataset: own Sidecar on a scratch root plus a synthetic graph,
//! so the suite needs no external Sidecar and no external test data.
//!
//! `verify.sh` builds `overgraphd` next to `ogsmoke`; [`start`] launches it on a free port
//! with a fresh root, [`provision`] creates the group `default`, the database
//! `default/ogui-smoke` and imports a synthetic graph. The UI auto-opens the only database
//! on connect and runs its default query — that is what the checks measure against.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// The database the suite expects in the tree (import target, context-menu checks).
pub const DB_KEY: &str = "default/ogui-smoke";
/// Localhost origin for the F1 gate — same value `leerer_sidecar` probes with.
const ORIGIN: &str = "http://127.0.0.1:8090";

pub struct Sidecar {
    child: Child,
    pub base: String,
    root: PathBuf,
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Start `overgraphd` (next to this binary) on a free port with a fresh scratch root.
pub fn start() -> Result<Sidecar, String> {
    let bin = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("overgraphd")))
        .filter(|p| p.exists())
        .ok_or("overgraphd not next to ogsmoke — build it: cargo build --bin overgraphd")?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let root = std::env::temp_dir().join(format!("ogui-smoke-root-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&root).map_err(|e| format!("scratch root: {e}"))?;
    let port = super::cdp::free_port().map_err(|e| format!("no free port: {e}"))?;
    let mut child = Command::new(&bin)
        .arg("--root")
        .arg(&root)
        .arg("--port")
        .arg(port.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("sidecar start: {e}"))?;
    let base = format!("http://127.0.0.1:{port}");
    // Wait until it answers — the probe needs an Origin header, otherwise the gate answers 403.
    let mut up = false;
    for _ in 0..40 {
        if let Ok(body) = super::serve::http_get_origin(port, "/projects", ORIGIN) {
            if body.contains("\"root\"") {
                up = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    if !up {
        // Child's Drop does not kill — stop the sidecar explicitly on the error path.
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&root);
        return Err(format!("sidecar does not answer /projects on port {port}"));
    }
    Ok(Sidecar { child, base, root })
}

/// Create group + database, import the synthetic graph, prove the result via `/stats`.
pub fn provision(base: &str) -> Result<(), String> {
    let (status, body) = http_req("POST", base, "/projects", None, r#"{"name":"default"}"#)?;
    if status != 200 {
        return Err(format!("POST /projects: HTTP {status} {body}"));
    }
    let (status, body) = http_req("POST", base, "/dbs", None, &format!(r#"{{"key":"{DB_KEY}"}}"#))?;
    if status != 200 {
        return Err(format!("POST /dbs: HTTP {status} {body}"));
    }
    let graph = synthetic_graph();
    let body = format!(
        r#"{{"format":"json","data":{}}}"#,
        serde_json::to_string(&graph).map_err(|e| format!("json escape: {e}"))?
    );
    let (status, body) = http_req("POST", base, "/import", Some(DB_KEY), &body)?;
    if status != 200 {
        return Err(format!("POST /import: HTTP {status} {}", &body[..body.len().min(200)]));
    }
    let (status, stats) = http_req("GET", base, "/stats", Some(DB_KEY), "")?;
    if status != 200 || !stats.contains("\"nodes\":3000") {
        return Err(format!("GET /stats after import: HTTP {status} {stats}"));
    }
    Ok(())
}

/// Synthetic graph: 3000 nodes; a `KNOWS` backbone chain over nodes 1..600 (imported first,
/// so the default LIMIT-200 query reads a deterministic slice), then a `LINKS` ring over
/// nodes 601..3000 plus one chord per ring node. Enough nodes for the Barnes-Hut and fps
/// checks, long enough `KNOWS` chains for the pattern search.
fn synthetic_graph() -> String {
    const NODES: u64 = 3000;
    const BACKBONE: u64 = 600;
    let mut s = String::with_capacity(600_000);
    s.push_str("{\"nodes\":[");
    for id in 1..=NODES {
        if id > 1 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"id\":{id},\"key\":\"smoke-{id}\",\"labels\":[\"smoke\"],\"props\":{{\"key\":{{\"t\":\"s\",\"v\":\"smoke-{id}\"}},\"name\":{{\"t\":\"s\",\"v\":\"Node {id}\"}}}}}}"
        ));
    }
    s.push_str("],\"edges\":[");
    let mut eid = 0u64;
    let mut first = true;
    let mut edge = |s: &mut String, from: u64, to: u64, label: &str| {
        eid += 1;
        if !first {
            s.push(',');
        }
        first = false;
        s.push_str(&format!("{{\"id\":{eid},\"from\":{from},\"to\":{to},\"label\":\"{label}\"}}"));
    };
    for i in 1..BACKBONE {
        edge(&mut s, i, i + 1, "KNOWS");
    }
    // Connect the backbone to the ring — one connected component.
    edge(&mut s, BACKBONE, BACKBONE + 1, "LINKS");
    for i in (BACKBONE + 1)..NODES {
        edge(&mut s, i, i + 1, "LINKS");
    }
    edge(&mut s, NODES, BACKBONE + 1, "LINKS");
    let ring = NODES - BACKBONE;
    for i in (BACKBONE + 1)..=NODES {
        let to = BACKBONE + 1 + (i - BACKBONE - 1 + 7) % ring;
        edge(&mut s, i, to, "LINKS");
    }
    s.push_str("]}");
    s
}

/// Minimal HTTP request against the sidecar (F1 gate: localhost Origin required).
/// Returns (status code, body).
fn http_req(method: &str, base: &str, path: &str, db: Option<&str>, body: &str) -> Result<(u16, String), String> {
    let authority = base.strip_prefix("http://").ok_or("base must be http://")?;
    let (host, port) = authority.rsplit_once(':').ok_or("base without port")?;
    let port: u16 = port.parse().map_err(|_| "bad port in base")?;
    let mut stream = TcpStream::connect((host, port)).map_err(|e| format!("connect {authority}: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_millis(10_000)))
        .map_err(|e| format!("timeout: {e}"))?;
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nhost: {authority}\r\norigin: {ORIGIN}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n",
        body.len()
    );
    if let Some(db) = db {
        head.push_str(&format!("x-og-db: {db}\r\n"));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(body.as_bytes()))
        .map_err(|e| format!("write: {e}"))?;
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader.read_line(&mut status_line).map_err(|e| format!("read: {e}"))?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).map_err(|e| format!("read: {e}"))? == 0 {
            break;
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("content-length:") {
            content_length = rest.trim().parse::<usize>().ok();
        }
    }
    let mut buf = Vec::new();
    match content_length {
        Some(len) => {
            let mut taken = 0;
            while taken < len {
                let mut chunk = vec![0u8; (len - taken).min(8192)];
                let n = reader.read(&mut chunk).map_err(|e| format!("read body: {e}"))?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                taken += n;
            }
        }
        None => {
            let _ = reader.read_to_end(&mut buf);
        }
    }
    Ok((status, String::from_utf8_lossy(&buf).to_string()))
}
