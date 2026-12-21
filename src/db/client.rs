//! Minimal HTTP/JSON client for the local Sidecar `overgraphd`.
//! Endpoints: `POST /query` with body `{"gql": "..."}`, `GET /stats`.
//!
//! Every request that touches graph data names its database in the `X-OG-Db` header
//! (`projekt/db`, deeper paths allowed). The Sidecar keeps several databases open at once, so
//! two tabs can work on two databases through the same port. Host-level requests (`/projects`,
//! `/db/open`, assistant catalogs) carry no header.

pub async fn post_query(base_url: &str, db: &str, gql: &str) -> Result<String, String> {
    let body = format!("{{\"gql\":\"{}\"}}", json_escape(gql));
    post_json_db(base_url, db, "/query", &body).await
}

pub async fn get_stats(base_url: &str, db: &str) -> Result<String, String> {
    get_db(base_url, db, "/stats").await
}

/// Schema incl. details (labels with counts/properties, indexes, vector) — Plan 9-a.
pub async fn get_schema(base_url: &str, db: &str) -> Result<String, String> {
    get_db(base_url, db, "/schema").await
}

/// Export the complete graph (Plan 9-b): format json|csv|gexf|graphml.
pub async fn get_export(base_url: &str, db: &str, format: &str) -> Result<String, String> {
    get_db(base_url, db, &format!("/export?format={format}")).await
}

/// Databases under the Sidecar root (any depth) plus the ones currently open.
pub async fn get_projects(base_url: &str) -> Result<String, String> {
    get(base_url, "/projects").await
}

/// Attach an existing database folder as a symlink into `group` (the data stays where it is).
pub async fn post_attach(base_url: &str, from: &str, group: &str, name: &str) -> Result<String, String> {
    let body = format!(
        "{{\"from\":\"{}\",\"group\":\"{}\",\"name\":\"{}\"}}",
        json_escape(from),
        json_escape(group),
        json_escape(name)
    );
    post_json(base_url, "/db/attach", &body).await
}

/// Create a group directory (may hold databases deeper down).
pub async fn post_group(base_url: &str, name: &str) -> Result<String, String> {
    post_json(base_url, "/projects", &format!("{{\"name\":\"{}\"}}", json_escape(name))).await
}

/// Create a database — the only way one is ever created.
pub async fn post_db_create(base_url: &str, key: &str) -> Result<String, String> {
    post_json(base_url, "/dbs", &format!("{{\"key\":\"{}\"}}", json_escape(key))).await
}

/// Open a database for this tab. Does not create it and changes no global state.
pub async fn post_db_open(base_url: &str, key: &str) -> Result<String, String> {
    post_json(base_url, "/db/open", &format!("{{\"key\":\"{}\"}}", json_escape(key))).await
}

/// Close a database on the Sidecar (frees the open slot).
pub async fn post_db_close(base_url: &str, key: &str) -> Result<String, String> {
    post_json(base_url, "/db/close", &format!("{{\"key\":\"{}\"}}", json_escape(key))).await
}

/// Directory listing for the folder browser (`path` empty = the sidecar's $HOME).
/// Directories only — the browser cannot see the machine, the sidecar can.
pub async fn get_fs_list(base_url: &str, path: &str) -> Result<String, String> {
    let q = encode_key(path);
    get(base_url, &format!("/fs/list?path={q}")).await
}

/// Vibe model catalog + thinking levels (Sidecar reads $VIBE_HOME).
pub async fn get_assistant_models(base_url: &str) -> Result<String, String> {
    get(base_url, "/assistant/models").await
}

/// Import a graph (Plan 9-b): format json|csv, data = file content.
pub async fn post_import(base_url: &str, db: &str, format: &str, data: &str) -> Result<String, String> {
    let body = format!(
        "{{\"format\":\"{format}\",\"data\":\"{}\"}}",
        json_escape(data)
    );
    post_json_db(base_url, db, "/import", &body).await
}

/// `X-OG-Db` is a header value: keep it a byte string. Spaces ("Test Group 1"), umlauts and
/// everything else outside the unreserved set are percent-encoded; the Sidecar decodes it.
pub fn encode_key(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 8);
    for b in key.as_bytes() {
        let keep = b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-' | b'/');
        if keep {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A rejected request carries a reason in its body (`{"error":"..."}`). Reporting only
/// `HTTP 400` hides it — the user then sees "nothing happened" instead of the cause.
pub fn http_error(base_url: &str, path: &str, status: u16, body: Option<&str>) -> String {
    let reason = body
        .and_then(|b| crate::query::json::parse(b).ok())
        .and_then(|j| j.get("error").and_then(|v| v.as_str()).map(|s| s.to_string()));
    match reason {
        Some(r) => format!("HTTP {status} from {base_url}{path} — {r}"),
        None => format!("HTTP {status} from {base_url}{path}"),
    }
}

pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use wasm_bindgen::prelude::*;
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    /// F13: every request has an upper limit. Without it the UI hangs on a blocked
    /// Sidecar (e.g. a CLI child process) indefinitely and the Assistant stays "busy".
    /// Readable text for a failed `fetch()`. The browser only reports "TypeError: Failed to
    /// fetch" — no status, no reason. That dump used to end up in the status line verbatim;
    /// the real causes are: no Sidecar listening, or a rejected Origin/Host (the 403 then
    /// carries no CORS headers, so the browser masks it as a network error).
    fn unreachable(base_url: &str) -> String {
        format!("{base_url} — nothing answering (is overgraphd running? is this page's origin/port allowed?)")
    }

    fn headers_for(db: Option<&str>) -> Result<web_sys::Headers, String> {
        let headers = web_sys::Headers::new().map_err(|e| format!("headers: {e:?}"))?;
        if let Some(d) = db {
            headers
                .set("X-OG-Db", &crate::db::client::encode_key(d))
                .map_err(|e| format!("set header: {e:?}"))?;
        }
        Ok(headers)
    }

    pub async fn post_json(base_url: &str, path: &str, body: &str) -> Result<String, String> {
        post_json_timeout(base_url, None, path, body, 30_000).await
    }

    pub async fn post_json_db(base_url: &str, db: &str, path: &str, body: &str) -> Result<String, String> {
        post_json_timeout(base_url, Some(db), path, body, 30_000).await
    }

    pub async fn post_json_timeout(
        base_url: &str,
        db: Option<&str>,
        path: &str,
        body: &str,
        ms: i32,
    ) -> Result<String, String> {
        let window = web_sys::window().ok_or("no window")?;
        let headers = headers_for(db)?;
        headers
            .set("Content-Type", "application/json")
            .map_err(|e| format!("set header: {e:?}"))?;
        let opts = web_sys::RequestInit::new();
        opts.set_method("POST");
        opts.set_body(&JsValue::from_str(body));
        opts.set_headers(&headers);
        let abort = web_sys::AbortController::new().ok();
        if let Some(a) = &abort {
            opts.set_signal(Some(&a.signal()));
        }
        let req = web_sys::Request::new_with_str_and_init(&format!("{base_url}{path}"), &opts)
            .map_err(|_| format!("{base_url} — invalid Sidecar address"))?;
        if let Some(a) = abort {
            let cb = wasm_bindgen::closure::Closure::once_into_js(move || a.abort());
            let _ = web_sys::window()
                .ok_or("no window")?
                .set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), ms);
        }
        let resp_val = JsFuture::from(window.fetch_with_request(&req))
            .await
            .map_err(|_| unreachable(base_url))?;
        let resp: web_sys::Response = resp_val.dyn_into().map_err(|_| "not a Response")?;
        let status = resp.status();
        let text = JsFuture::from(resp.text().map_err(|_| format!("{base_url} — response not readable"))?)
            .await
            .map_err(|_| format!("{base_url} — response body interrupted"))?;
        let text = text.as_string().ok_or("response body is not text")?;
        if !resp.ok() {
            return Err(crate::db::client::http_error(base_url, path, status, Some(&text)));
        }
        Ok(text)
    }

    pub async fn get(base_url: &str, path: &str) -> Result<String, String> {
        get_with(base_url, None, path).await
    }

    pub async fn get_db(base_url: &str, db: &str, path: &str) -> Result<String, String> {
        get_with(base_url, Some(db), path).await
    }

    async fn get_with(base_url: &str, db: Option<&str>, path: &str) -> Result<String, String> {
        let window = web_sys::window().ok_or("no window")?;
        let url = format!("{base_url}{path}");
        let resp_val = match db {
            None => JsFuture::from(window.fetch_with_str(&url)).await,
            Some(d) => {
                let headers = headers_for(Some(d))?;
                let opts = web_sys::RequestInit::new();
                opts.set_method("GET");
                opts.set_headers(&headers);
                let req = web_sys::Request::new_with_str_and_init(&url, &opts)
                    .map_err(|_| format!("{base_url} — invalid Sidecar address"))?;
                JsFuture::from(window.fetch_with_request(&req)).await
            }
        }
        .map_err(|_| unreachable(base_url))?;
        let resp: web_sys::Response = resp_val.dyn_into().map_err(|_| "not a Response")?;
        let status = resp.status();
        let text = JsFuture::from(resp.text().map_err(|_| format!("{base_url} — response not readable"))?)
            .await
            .map_err(|_| format!("{base_url} — response body interrupted"))?;
        let text = text.as_string().ok_or("response body is not text")?;
        if !resp.ok() {
            return Err(crate::db::client::http_error(base_url, path, status, Some(&text)));
        }
        Ok(text)
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    fn roundtrip(base_url: &str, request: String) -> Result<String, String> {
        let addr = base_url
            .trim_start_matches("http://")
            .split('/')
            .next()
            .ok_or("bad url")?;
        let mut stream = TcpStream::connect(addr).map_err(|e| format!("connect {addr}: {e}"))?;
        stream
            .write_all(request.as_bytes())
            .map_err(|e| format!("write: {e}"))?;
        let mut buf = Vec::new();
        stream
            .read_to_end(&mut buf)
            .map_err(|e| format!("read: {e}"))?;
        let text = String::from_utf8_lossy(&buf);
        let (head, body) = text.split_once("\r\n\r\n").ok_or_else(|| "malformed response".to_string())?;
        let status: u16 = head
            .split_whitespace()
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        if !(200..300).contains(&status) {
            return Err(crate::db::client::http_error(base_url, "", status, Some(body)));
        }
        Ok(body.to_string())
    }

    fn db_line(db: Option<&str>) -> String {
        match db {
            Some(d) => format!("X-OG-Db: {}\r\n", crate::db::client::encode_key(d)),
            None => String::new(),
        }
    }

    pub async fn post_json(base_url: &str, path: &str, body: &str) -> Result<String, String> {
        post_json_timeout(base_url, None, path, body, 30_000).await
    }

    pub async fn post_json_db(base_url: &str, db: &str, path: &str, body: &str) -> Result<String, String> {
        post_json_timeout(base_url, Some(db), path, body, 30_000).await
    }

    pub async fn post_json_timeout(
        base_url: &str,
        db: Option<&str>,
        path: &str,
        body: &str,
        _ms: i32,
    ) -> Result<String, String> {
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            db_line(db),
            body.len()
        );
        roundtrip(base_url, req)
    }

    pub async fn get(base_url: &str, path: &str) -> Result<String, String> {
        get_with(base_url, None, path).await
    }

    pub async fn get_db(base_url: &str, db: &str, path: &str) -> Result<String, String> {
        get_with(base_url, Some(db), path).await
    }

    async fn get_with(base_url: &str, db: Option<&str>, path: &str) -> Result<String, String> {
        let req = format!("GET {path} HTTP/1.1\r\nHost: x\r\n{}Connection: close\r\n\r\n", db_line(db));
        roundtrip(base_url, req)
    }
}

#[cfg(target_arch = "wasm32")]
pub use imp::{get, get_db, post_json, post_json_db};
/// Only useful in the browser (AbortController): request with a time limit.
#[cfg(target_arch = "wasm32")]
pub use imp::post_json_timeout;
#[cfg(not(target_arch = "wasm32"))]
pub use imp::{get, get_db, post_json, post_json_db};
#[cfg(not(target_arch = "wasm32"))]
pub use imp::post_json_timeout;
