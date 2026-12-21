//! Query runner: executes GQL via the Facade, measures ms, parses the result,
//! maps engine errors to UI hints (e.g. FullScanNotAllowed -> anchor hint).

use super::json::{self, Json};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QueryStats {
    pub rows_returned: usize,
    pub rows_matched: usize,
    pub rows_after_filter: usize,
    pub db_hits: usize,
    pub elapsed_us: Option<u64>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct RunResult {
    pub ok: bool,
    pub ms: f64,
    pub raw: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub rows_returned: usize,
    pub error: Option<String>,
    pub hint: Option<String>,
    /// Extended engine stats (Explain panel, Plan 7)
    pub stats: Option<QueryStats>,
}

/// Engine error -> UI hint.
pub fn map_error(err: &str) -> Option<String> {
    let tr = |s: &str| crate::i18n::t(s);
    if err.contains("FullScanNotAllowed") {
        Some(tr("Anchor missing: full scans are not allowed without a label or property filter — e.g. MATCH (n:Person) …"))
    } else if err.contains("semantic error") {
        Some(tr("GQL semantic error — check syntax/dialect (e.g. CREATE requires elementKey)"))
    } else {
        None
    }
}

fn num_field(j: &json::Json, key: &str) -> Option<f64> {
    match j.get(key) {
        Some(json::Json::Num(f)) => Some(*f),
        _ => None,
    }
}

/// Parses the Sidecar response into a RunResult (ms is set by the caller).
pub fn parse_result(body: &str, ms: f64) -> RunResult {
    let parsed = match json::parse(body) {
        Ok(j) => j,
        Err(e) => {
            return RunResult {
                ok: false,
                ms,
                raw: body.to_string(),
                columns: vec![],
                rows: vec![],
                rows_returned: 0,
                error: Some(format!("{}: {e}", crate::i18n::t("response not parseable"))),
                hint: None,
                stats: None,
            }
        }
    };
    if let Some(err) = parsed.get("error").and_then(|e| e.as_str()) {
        return RunResult {
            ok: false,
            ms,
            raw: body.to_string(),
            columns: vec![],
            rows: vec![],
            rows_returned: 0,
            error: Some(err.to_string()),
            hint: map_error(err),
            stats: None,
        };
    }
    let columns = parsed
        .get("columns")
        .and_then(|c| c.as_arr())
        .map(|a| {
            a.iter()
                .filter_map(|c| c.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let rows: Vec<Vec<String>> = parsed
        .get("rows")
        .and_then(|r| r.as_arr())
        .map(|a| {
            a.iter()
                .filter_map(|row| row.as_arr())
                .map(|cells| cells.iter().map(json_value_display).collect())
                .collect()
        })
        .unwrap_or_default();
    let rows_returned = parsed
        .get("stats")
        .and_then(|s| s.get("rows_returned"))
        .and_then(|n| match n {
            Json::Num(f) => Some(*f as usize),
            _ => None,
        })
        .unwrap_or(rows.len());
    let stats = parsed.get("stats").map(|st| QueryStats {
        rows_returned: num_field(st, "rows_returned").unwrap_or(rows_returned as f64) as usize,
        rows_matched: num_field(st, "rows_matched").unwrap_or(0.0) as usize,
        rows_after_filter: num_field(st, "rows_after_filter").unwrap_or(0.0) as usize,
        db_hits: num_field(st, "db_hits").unwrap_or(0.0) as usize,
        elapsed_us: num_field(st, "elapsed_us").map(|v| v as u64),
        warnings: st
            .get("warnings")
            .and_then(|w| w.as_arr())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default(),
    });
    RunResult {
        ok: true,
        ms,
        raw: body.to_string(),
        columns,
        rows,
        stats,
        rows_returned,
        error: None,
        hint: None,
    }
}

pub fn json_value_display(v: &Json) -> String {
    match v {
        Json::Null => "null".to_string(),
        Json::Bool(b) => b.to_string(),
        Json::Num(f) => {
            if f.fract() == 0.0 {
                format!("{}", *f as i64)
            } else {
                format!("{f}")
            }
        }
        Json::Str(s) => s.clone(),
        Json::Arr(a) => format!("[{}]", a.iter().map(json_value_display).collect::<Vec<_>>().join(", ")),
        Json::Obj(m) => {
            let inner = m
                .iter()
                .map(|(k, v)| format!("{k}: {}", json_value_display(v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{inner}}}")
        }
    }
}

/// Executes a Query via the handle (wasm: fetch; ms via js Date).
pub async fn run(handle: &crate::db::facade::DbHandle, sql: &str) -> RunResult {
    let start = now_ms();
    match handle.query(sql).await {
        Ok(body) => {
            let ms = now_ms() - start;
            parse_result(&body, ms)
        }
        Err(e) => RunResult {
            stats: None,
            ok: false,
            ms: now_ms() - start,
            raw: String::new(),
            columns: vec![],
            rows: vec![],
            rows_returned: 0,
            error: Some(e.clone()),
            hint: map_error(&e),
        },
    }
}

#[cfg(target_arch = "wasm32")]
fn now_ms() -> f64 {
    js_sys::Date::now()
}

#[cfg(not(target_arch = "wasm32"))]
fn now_ms() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ok_result() {
        let r = parse_result(r#"{"columns":["name","age"],"rows":[["Alice",30],["Bob",null]],"stats":{"rows_returned":2,"rows_matched":2}}"#, 12.5);
        assert!(r.ok);
        assert_eq!(r.columns, vec!["name", "age"]);
        assert_eq!(r.rows[0], vec!["Alice".to_string(), "30".to_string()]);
        assert_eq!(r.rows[1][1], "null");
        assert_eq!(r.rows_returned, 2);
        assert!((r.ms - 12.5).abs() < 0.001);
    }

    #[test]
    fn parses_error_with_hint() {
        let r = parse_result(r#"{"error":"FullScanNotAllowed: full scans need an anchor"}"#, 3.0);
        assert!(!r.ok);
        assert!(r.hint.is_some() && r.hint.unwrap().contains("Anchor"));
    }

    #[test]
    fn maps_semantic_error() {
        assert!(map_error("GQL semantic error InvalidReturnExpression").is_some());
        assert!(map_error("some other error").is_none());
    }
}
