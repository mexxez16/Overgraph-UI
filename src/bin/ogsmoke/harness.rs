//! Test harness: `check`, wait loops with forced frames, and evaluation of the measurements.

use regex::Regex;
use std::time::Duration;

pub struct Harness {
    pub cdp: super::cdp::Cdp,
    pub results: Vec<(bool, String)>,
    pub problems: Vec<String>,
    /// Node count of the initial graph (default query on connect). Checks that expect the
    /// initial graph back compare against this instead of a hard-coded number.
    pub initial_nodes: f64,
}

impl Harness {
    pub fn new(cdp: super::cdp::Cdp) -> Self {
        Self { cdp, results: Vec::new(), problems: Vec::new(), initial_nodes: 0.0 }
    }

    pub fn check(&mut self, ok: bool, label: &str, detail: &str) {
        self.results.push((ok, label.to_string()));
        let line = if detail.is_empty() {
            format!("{}  {}", if ok { "PASS" } else { "FAIL" }, label)
        } else {
            format!("{}  {} — {}", if ok { "PASS" } else { "FAIL" }, label, detail)
        };
        println!("{line}");
    }

    /// Force frames: a hidden window pauses rAF, values from the last frame would otherwise
    /// be stale. `Page.captureScreenshot` forces compositing and thereby a frame.
    pub fn frames(&mut self, n: usize) {
        for _ in 0..n {
            let _ = self.cdp.screenshot_b64(None);
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Evaluate JS; errors end up in `problems` and yield `Value::Null`.
    pub fn eval(&mut self, expr: &str) -> serde_json::Value {
        match self.cdp.eval(expr) {
            Ok(v) => v,
            Err(e) => {
                // An expression accessing a missing element is a finding —
                // but not a reason to abort the whole run.
                self.problems.push(format!("eval: {e}"));
                serde_json::Value::Null
            }
        }
    }

    pub fn text(&mut self, expr: &str) -> String {
        match self.cdp.eval(expr) {
            Ok(serde_json::Value::String(s)) => s.trim().to_string(),
            Ok(serde_json::Value::Null) => String::new(),
            Ok(v) => v.to_string(),
            Err(e) => {
                self.problems.push(format!("eval: {e}"));
                String::new()
            }
        }
    }

    pub fn num(&mut self, expr: &str) -> f64 {
        match self.cdp.eval(expr) {
            Ok(serde_json::Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
            Ok(serde_json::Value::Bool(b)) => {
                if b {
                    1.0
                } else {
                    0.0
                }
            }
            Ok(serde_json::Value::String(s)) => s.parse::<f64>().unwrap_or(f64::NAN),
            _ => f64::NAN,
        }
    }

    pub fn sleep(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    pub fn failed(&self) -> usize {
        self.results.iter().filter(|(ok, _)| !ok).count()
    }
}

/// First capture group of a regex as a number.
pub fn capture_num(re: &Regex, hay: &str) -> Option<f64> {
    re.captures(hay).and_then(|c| c.get(1)).and_then(|g| g.as_str().trim().parse::<f64>().ok())
}

