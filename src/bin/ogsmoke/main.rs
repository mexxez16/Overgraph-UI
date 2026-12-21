//! Real-browser smoke test for Overgraph UI — Rust version (Round 32).
//!
//! Replaces `scripts/ui-smoke.mjs`: same flow, same checks, but without Node.
//! The test runs headful on `$DISPLAY` (headless only with a warning, because compositing
//! measurements are unreliable there) and speaks the DevTools protocol directly.
//!
//! Usage:  cargo run --release --features smoke --bin ogsmoke -- [--dist target/verify-dist]
//!         [--connect http://127.0.0.1:8091]
//! Exit code 0 = all green, 1 = finding.

mod cdp;
mod checks;
mod harness;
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
    let connect = arg_of("--connect", &std::env::var("OGUI_CONNECT").unwrap_or_else(|_| "http://127.0.0.1:8091".to_string()));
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
