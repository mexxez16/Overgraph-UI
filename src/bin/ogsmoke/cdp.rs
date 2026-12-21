//! Launch Chrome and control it via the DevTools protocol (replacement for the Node CDP client).
//!
//! The client is synchronous (`tungstenite` over `std::net::TcpStream`) — the Smoke-Test runs
//! sequentially anyway, which removes the entire async stack.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use tungstenite::{Message, WebSocket};

/// The page size every check measures against (CSS pixels).
pub const VIEW_W: i64 = 1280;
pub const VIEW_H: i64 = 800;

pub struct Chrome {
    child: Child,
    profile: std::path::PathBuf,
    pub headful: bool,
}

impl Drop for Chrome {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Chrome still writes to the profile on exit — cleanup must not fail the test
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}

/// Get a free port from the operating system (open a listener and close it again).
pub fn free_port() -> std::io::Result<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = l.local_addr()?.port();
    drop(l);
    Ok(port)
}

/// Launch Chrome headful (when `DISPLAY` is set) or headless, and wait for the page target.
pub fn launch(base_url: &str, connect: &str) -> Result<(Chrome, String), String> {
    let port = free_port().map_err(|e| format!("no free port: {e}"))?;
    let profile = std::env::temp_dir().join(format!("ogui-smoke-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&profile);
    std::fs::create_dir_all(&profile).map_err(|e| format!("profile directory: {e}"))?;
    let headful = std::env::var_os("DISPLAY").is_some();
    let bin = std::env::var("CHROME_BIN").unwrap_or_else(|_| "google-chrome".to_string());
    let url = format!("{base_url}?connect={}", urlencode(connect));

    let mut args: Vec<String> = Vec::new();
    if !headful {
        args.push("--headless=new".into());
        args.push("--disable-gpu".into());
        args.push("--enable-unsafe-swiftshader".into());
        args.push("--use-angle=swiftshader".into());
    }
    args.extend([
        format!("--user-data-dir={}", profile.display()),
        format!("--remote-debugging-port={port}"),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--window-position=0,0".into(),
        "--window-size=1280,900".into(),
        "--disable-extensions".into(),
        url,
    ]);

    let child = Command::new(&bin)
        .args(&args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Chrome ({bin}) could not be started: {e}"))?;
    let chrome = Chrome { child, profile, headful };

    // wait for CDP (60 × 250 ms)
    let mut last_err = String::new();
    for _ in 0..60 {
        match super::serve::http_get(port, "/json") {
            Ok(body) => match serde_json::from_str::<Value>(&body) {
                Ok(v) => {
                    if let Some(page) = v
                        .as_array()
                        .and_then(|a| a.iter().find(|t| t.get("type").and_then(|x| x.as_str()) == Some("page")))
                    {
                        if let Some(ws) = page.get("webSocketDebuggerUrl").and_then(|x| x.as_str()) {
                            return Ok((chrome, ws.to_string()));
                        }
                    }
                    last_err = "no page target".to_string();
                }
                Err(e) => last_err = format!("CDP JSON: {e}"),
            },
            Err(e) => last_err = format!("CDP not reachable: {e}"),
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(format!("Chrome did not report a page target ({last_err})"))
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' | b'/' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}


/// Socket whose read timeout arrives as `TimedOut`.
///
/// Important: `tungstenite` treats `WouldBlock` internally as "nothing there yet" and keeps
/// reading in an endless loop — a read timeout on the TcpStream would therefore never take
/// effect (observed: the smoke test hung for minutes without output). `TimedOut`, by contrast,
/// is passed through, so every CDP call can keep its time limit.
struct TimedStream {
    inner: TcpStream,
}

impl Read for TimedStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.inner.read(buf) {
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "no CDP response"))
            }
            other => other,
        }
    }
}

impl Write for TimedStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.inner.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// CDP connection: one page, one socket, sequential calls.
pub struct Cdp {
    socket: WebSocket<TimedStream>,
    next_id: u64,
    /// Dialog messages in order (`window.confirm`), plus whether they were accepted.
    pub dialogs: Vec<String>,
    /// Should dialogs be accepted? Default: decline.
    pub accept_dialogs: bool,
    pub exceptions: Vec<String>,
    pub console_errors: Vec<String>,
    /// Requests the page sent (`METHOD URL`), in order. Diagnostics for "one click, two POSTs"
    /// questions — the network is the only place that answers them.
    pub requests: Vec<String>,
}

impl Cdp {
    pub fn connect(ws_url: &str) -> Result<Cdp, String> {
        // Do the handshake ourselves over the wrapper: `tungstenite::connect` returns a finished
        // WebSocket without time limits, and wrapping it afterwards would only work via a
        // second handshake. Host/port come from the ws:// URL.
        let rest = ws_url
            .strip_prefix("ws://")
            .ok_or_else(|| format!("not a ws:// URL: {ws_url}"))?;
        let authority = rest.split('/').next().unwrap_or("");
        let (host, port) = match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse::<u16>().map_err(|e| format!("port: {e}"))?),
            None => (authority.to_string(), 80),
        };
        let inner = TcpStream::connect((host.as_str(), port)).map_err(|e| format!("TCP {authority}: {e}"))?;
        // Short limit for reading: each attempt returns after 250 ms, the overall limit
        // is enforced by `call`. Writing may wait longer (large DOM responses).
        let _ = inner.set_read_timeout(Some(Duration::from_millis(250)));
        let _ = inner.set_write_timeout(Some(Duration::from_secs(30)));
        let stream = TimedStream { inner };
        let (socket, _resp) =
            tungstenite::client::client(ws_url, stream).map_err(|e| format!("WS handshake: {e}"))?;
        Ok(Cdp {
            socket,
            next_id: 0,
            dialogs: Vec::new(),
            accept_dialogs: false,
            exceptions: Vec::new(),
            console_errors: Vec::new(),
            requests: Vec::new(),
        })
    }

    /// Read one message and process events.
    ///
    /// `Ok(None)` means: nothing arrived within the socket limit — the caller decides whether
    /// to keep waiting. That was exactly what was missing before: `tungstenite` swallows
    /// `WouldBlock` and reads on endlessly, so a hanging browser blocked the test without
    /// any message.
    fn read_message(&mut self) -> Result<Option<Value>, String> {
        loop {
            let msg = match self.socket.read() {
                Ok(m) => m,
                Err(tungstenite::Error::Io(e)) if e.kind() == std::io::ErrorKind::TimedOut => return Ok(None),
                Err(e) => return Err(format!("WS read: {e}")),
            };
            let text = match msg {
                Message::Text(t) => t.to_string(),
                Message::Binary(b) => String::from_utf8_lossy(&b).to_string(),
                Message::Ping(p) => {
                    let _ = self.socket.send(Message::Pong(p));
                    continue;
                }
                Message::Close(_) => return Err("WebSocket closed".to_string()),
                _ => continue,
            };
            let v: Value = serde_json::from_str(&text).map_err(|e| format!("CDP JSON broken: {e}"))?;
            if v.get("id").is_some() {
                return Ok(Some(v));
            }
            self.handle_event(&v);
        }
    }

    fn handle_event(&mut self, v: &Value) {
        let method = v.get("method").and_then(|m| m.as_str()).unwrap_or("");
        match method {
            "Page.javascriptDialogOpening" => {
                let msg = v
                    .pointer("/params/message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("(no text)")
                    .to_string();
                self.dialogs.push(msg);
                let accept = self.accept_dialogs;
                // Reply without waiting for the id (events have none)
                let id = self.next_id;
                self.next_id += 1;
                let payload = json!({
                    "id": id,
                    "method": "Page.handleJavaScriptDialog",
                    "params": { "accept": accept }
                });
                let _ = self.socket.send(Message::Text(payload.to_string().into()));
            }
            "Network.requestWillBeSent" => {
                let m = v.pointer("/params/request/method").and_then(|x| x.as_str()).unwrap_or("");
                let u = v.pointer("/params/request/url").and_then(|x| x.as_str()).unwrap_or("");
                // The body names the database — without it "two POSTs" stays a guess.
                let body = v
                    .pointer("/params/request/postData")
                    .and_then(|x| x.as_str())
                    .map(|b| format!(" :: {}", b.chars().take(60).collect::<String>()))
                    .unwrap_or_default();
                self.requests.push(format!("{m} {u}{body}"));
            }
            "Runtime.exceptionThrown" => {
                let d = v
                    .pointer("/params/exceptionDetails/exception/description")
                    .and_then(|x| x.as_str())
                    .or_else(|| v.pointer("/params/exceptionDetails/text").and_then(|x| x.as_str()))
                    .unwrap_or("unknown exception")
                    .to_string();
                self.exceptions.push(d);
            }
            "Runtime.consoleAPICalled" => {
                let kind = v.pointer("/params/type").and_then(|x| x.as_str()).unwrap_or("");
                if kind == "error" || kind == "assert" {
                    let mut parts: Vec<String> = Vec::new();
                    if let Some(args) = v.pointer("/params/args").and_then(|a| a.as_array()) {
                        for a in args {
                            if let Some(s) = a.get("value").and_then(|x| x.as_str()) {
                                parts.push(s.to_string());
                            } else if let Some(s) = a.get("description").and_then(|x| x.as_str()) {
                                parts.push(s.to_string());
                            }
                        }
                    }
                    self.console_errors.push(parts.join(" "));
                }
            }
            _ => {}
        }
    }

    /// CDP call; returns the `result` object.
    ///
    /// Hard overall limit: the socket timeout alone is not enough, because incoming events
    /// restart it on every read — a permanently chattering browser would otherwise keep the
    /// call open indefinitely (exactly that left a smoke run hanging for minutes without
    /// any message).
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = json!({ "id": id, "method": method, "params": params });
        self.socket
            .send(Message::Text(payload.to_string().into()))
            .map_err(|e| format!("WS send ({method}): {e}"))?;
        let start = std::time::Instant::now();
        let mut events = 0u32;
        loop {
            if start.elapsed() > std::time::Duration::from_secs(90) {
                return Err(format!("{method}: no response after 90 s ({events} events in the meantime)"));
            }
            match self.read_message()? {
                None => continue, // socket time limit expired, overall limit keeps running
                Some(v) => {
                    if v.get("id").and_then(|x| x.as_u64()) == Some(id) {
                        if let Some(err) = v.get("error") {
                            return Err(format!("{method}: {err}"));
                        }
                        return Ok(v.get("result").cloned().unwrap_or(Value::Null));
                    }
                    events += 1;
                    // late response to an internal call: discard
                }
            }
        }
    }

    /// Evaluate JS in the page context and return the value as JSON.
    pub fn eval(&mut self, expr: &str) -> Result<Value, String> {
        let res = self.call(
            "Runtime.evaluate",
            json!({
                "expression": expr,
                "returnByValue": true,
                "awaitPromise": true,
                "userGesture": true,
            }),
        )?;
        if let Some(details) = res.get("exceptionDetails") {
            let text = details
                .pointer("/exception/description")
                .and_then(|x| x.as_str())
                .or_else(|| details.get("text").and_then(|x| x.as_str()))
                .unwrap_or("exception in expression");
            return Err(text.to_string());
        }
        Ok(res.get("result").and_then(|r| r.get("value")).cloned().unwrap_or(Value::Null))
    }

    /// Screenshot as Base64 PNG (frames are forced in the process).
    pub fn screenshot_b64(&mut self, clip: Option<(f64, f64, f64, f64)>) -> Result<String, String> {
        let params = match clip {
            Some((x, y, w, h)) => json!({
                "format": "png",
                "clip": { "x": x, "y": y, "width": w, "height": h, "scale": 1 }
            }),
            None => json!({ "format": "png" }),
        };
        let res = self.call("Page.captureScreenshot", params)?;
        Ok(res.get("data").and_then(|d| d.as_str()).unwrap_or("").to_string())
    }

    /// Mouse event (real input, including `offsetX/Y` and modifiers).
    pub fn mouse(&mut self, kind: &str, x: f64, y: f64, click_count: u32, modifiers: u32, button: &str) -> Result<(), String> {
        self.call(
            "Input.dispatchMouseEvent",
            json!({
                "type": kind,
                "x": x,
                "y": y,
                "button": button,
                "clickCount": click_count,
                "modifiers": modifiers,
            }),
        )?;
        Ok(())
    }

    /// Basic setup as in the Node smoke test: enable Page/Runtime/Log, bring window to front.
    pub fn setup(&mut self) -> Result<(), String> {
        self.call("Page.enable", json!({}))?;
        self.call("Runtime.enable", json!({}))?;
        // Requests are recorded so a check can prove "one click = one POST".
        let _ = self.call("Network.enable", json!({}));
        self.set_viewport();
        let _ = self.call("Log.enable", json!({}));
        // Intercept file selection: without this, `DOM.setFileInputFiles` opens a native dialog
        // in a visible window that blocks the renderer — the test then hangs without
        // a message (observed with the GEXF import).
        let _ = self.call("Page.setInterceptFileChooserDialog", json!({ "enabled": true }));
        let _ = self.call("Page.bringToFront", json!({}));
        Ok(())
    }

    /// Size the page deterministically: measurements must not depend on the screen the browser
    /// happens to open on. On a smaller display the window was 351px tall and nine layout
    /// checks failed for that reason alone. `hidpi_probe` overrides this temporarily (dpr 2)
    /// and calls it again afterwards.
    pub fn set_viewport(&mut self) {
        let _ = self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width": VIEW_W,
                "height": VIEW_H,
                "deviceScaleFactor": 1,
                "mobile": false
            }),
        );
    }
}

