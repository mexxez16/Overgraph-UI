//! Real-browser smoke test for Overgraph UI — Rust version (Round 32).
//!
//! Replaces `scripts/ui-smoke.mjs`: same flow, same checks, but without Node.
//! The test runs headful on `$DISPLAY` (headless only with a warning, because compositing
//! measurements are unreliable there) and speaks the DevTools protocol directly.
//!
//! Usage:  cargo run --release --features smoke --bin ogsmoke -- [--dist target/verify-dist]
//!         [--connect http://127.0.0.1:8091] [--shot <file.png>]
//! Without `--connect`/`OGUI_CONNECT`, ogsmoke starts its own sidecar (`overgraphd` next to
//! this binary) on a scratch root and imports a synthetic graph — no external sidecar and
//! no external test data needed. An explicit `--connect` uses that sidecar as-is; it must
//! then provide the smoke dataset `default/ogui-smoke` itself.
//! `--shot <file>` captures the loaded UI as a PNG (2x device scale) and exits without
//! running the checks — used to regenerate the README screenshot.
//! Exit code 0 = all green, 1 = finding.

mod cdp;
mod checks;
mod harness;
mod provision;
mod serve;

use harness::Harness;
use std::path::PathBuf;

fn arg_of(name: &str, fallback: &str) -> String {
    let args: Vec<String> = std::env::args().collect();
    match args.iter().position(|a| a == name) {
        Some(i) if args.len() > i + 1 => args[i + 1].clone(),
        _ => fallback.to_string(),
    }
}

fn main() {
    let dist = PathBuf::from(arg_of("--dist", "dist"));
    // Sidecar: an explicit --connect / OGUI_CONNECT uses an external sidecar as-is;
    // otherwise ogsmoke starts its own on a scratch root and provisions a synthetic graph.
    let external = std::env::args().any(|a| a == "--connect") || std::env::var("OGUI_CONNECT").is_ok();
    let (_sidecar, connect) = if external {
        (
            None,
            arg_of(
                "--connect",
                &std::env::var("OGUI_CONNECT").unwrap_or_else(|_| "http://127.0.0.1:8091".to_string()),
            ),
        )
    } else {
        let sc = match provision::start() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("ERROR: sidecar: {e}");
                std::process::exit(1);
            }
        };
        if let Err(e) = provision::provision(&sc.base) {
            eprintln!("ERROR: provision: {e}");
            drop(sc); // exit() runs no destructors — stop the sidecar explicitly
            std::process::exit(1);
        }
        let base = sc.base.clone();
        (Some(sc), base)
    };
    let dist = match dist.canonicalize() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("ERROR: dist directory {} not readable: {e}", dist.display());
            std::process::exit(1);
        }
    };
    if !dist.join("index.html").exists() {
        eprintln!(
            "ERROR: {}/index.html missing — run `trunk build --release` first.",
            dist.display()
        );
        std::process::exit(1);
    }

    let server = match serve::start(dist.clone()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ERROR: static server: {e}");
            std::process::exit(1);
        }
    };
    let base = format!("http://127.0.0.1:{}/", server.port);
    let (chrome, ws_url) = match cdp::launch(&base, &connect) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("ERROR: {e}");
            std::process::exit(1);
        }
    };
    if !chrome.headful {
        eprintln!("NOTE: no DISPLAY — headless. Compositing measurements are unreliable there.");
    }
    let client = match cdp::Cdp::connect(&ws_url) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ERROR: {e}");
            std::process::exit(1);
        }
    };
    let mut h = Harness::new(client);
    if let Err(e) = h.cdp.setup() {
        eprintln!("ERROR: CDP setup: {e}");
        std::process::exit(1);
    }

    // Screenshot mode: capture the loaded UI and exit before running the checks.
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--shot") {
        let Some(path) = args.get(i + 1) else {
            eprintln!("ERROR: --shot needs a file path");
            std::process::exit(1);
        };
        if let Err(e) = capture_shot(&mut h, path) {
            eprintln!("ERROR: screenshot: {e}");
            std::process::exit(1);
        }
        println!("Screenshot written to {path}");
        return;
    }

    checks::run(&mut h, &connect);

    // Panic/exceptions: what the browser reported as errors
    let mut problems = std::mem::take(&mut h.problems);
    problems.extend(chrome_errors(&mut h));
    h.check(problems.is_empty(), "no panic / unhandled exception", &problems.join(" | "));

    let failed = h.failed();
    let total = h.results.len();
    println!("\n{}/{} checks green.", total - failed, total);
    drop(chrome);
    std::process::exit(if failed == 0 { 0 } else { 1 });
}

fn chrome_errors(h: &mut Harness) -> Vec<String> {
    let mut out: Vec<String> = h.cdp.exceptions.iter().map(|e| format!("Exception: {e}")).collect();
    out.extend(h.cdp.console_errors.iter().map(|e| format!("Panic: {e}")));
    out
}

/// Wait for the default query result, let the render loop settle, then capture the
/// viewport as a PNG at 2x device scale.
fn capture_shot(h: &mut Harness, path: &str) -> Result<(), String> {
    let mut loaded = false;
    for _ in 0..120 {
        let counts = h.text(
            "(() => { const e = document.getElementById('graph-counts'); return e ? e.textContent.trim() : ''; })()",
        );
        if counts.chars().count() > 2 {
            loaded = true;
            break;
        }
        Harness::sleep(250);
    }
    if !loaded {
        return Err("UI did not load (no #graph-counts)".to_string());
    }
    Harness::sleep(5000); // render loop and layout settle
    h.cdp.call(
        "Emulation.setDeviceMetricsOverride",
        serde_json::json!({
            "width": cdp::VIEW_W,
            "height": cdp::VIEW_H,
            "deviceScaleFactor": 2,
            "mobile": false
        }),
    )?;
    Harness::sleep(1000);
    let b64 = h.cdp.screenshot_b64(None)?;
    let png = base64_decode(&b64)?;
    std::fs::write(path, &png).map_err(|e| format!("write {path}: {e}"))?;
    Ok(())
}

/// Minimal Base64 decoder (standard alphabet, with padding) — avoids a new dependency.
fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    fn val(b: u8) -> Result<u32, String> {
        match b {
            b'A'..=b'Z' => Ok((b - b'A') as u32),
            b'a'..=b'z' => Ok((b - b'a') as u32 + 26),
            b'0'..=b'9' => Ok((b - b'0') as u32 + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("invalid base64 byte: {}", b as char)),
        }
    }
    let bytes: Vec<u8> = s.bytes().filter(|b| !b" \n\r\t".contains(b)).collect();
    if !bytes.len().is_multiple_of(4) {
        return Err("base64 length not a multiple of 4".to_string());
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let pad = chunk.iter().filter(|&&b| b == b'=').count();
        let v0 = val(chunk[0])?;
        let v1 = val(chunk[1])?;
        let v2 = if pad >= 2 { 0 } else { val(chunk[2])? };
        let v3 = if pad >= 1 { 0 } else { val(chunk[3])? };
        let n = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Ok(out)
}
