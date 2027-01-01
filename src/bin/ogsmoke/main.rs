//! Real-browser smoke test for Overgraph UI — Rust version (Round 32).
//!
//! Replaces `scripts/ui-smoke.mjs`: same flow, same checks, but without Node.
//! The test runs headful on `$DISPLAY` (headless only with a warning, because compositing
//! measurements are unreliable there) and speaks the DevTools protocol directly.
//!
//! Usage:  cargo run --release --features smoke --bin ogsmoke -- [--dist target/verify-dist]
//!         [--connect http://127.0.0.1:8091]
//! Without `--connect`/`OGUI_CONNECT`, ogsmoke starts its own sidecar (`overgraphd` next to
//! this binary) on a scratch root and imports a synthetic graph — no external sidecar and
//! no external test data needed. An explicit `--connect` uses that sidecar as-is; it must
//! then provide the smoke dataset `default/ogui-smoke` itself.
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
            eprintln!("FEHLER: {e}");
            std::process::exit(1);
        }
    };
    if !chrome.headful {
        eprintln!("NOTE: no DISPLAY — headless. Compositing measurements are unreliable there.");
    }
    let client = match cdp::Cdp::connect(&ws_url) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("FEHLER: {e}");
            std::process::exit(1);
        }
    };
    let mut h = Harness::new(client);
    if let Err(e) = h.cdp.setup() {
        eprintln!("ERROR: CDP setup: {e}");
        std::process::exit(1);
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
