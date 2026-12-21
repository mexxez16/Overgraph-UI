//! Import/Export (Plan Step 9): JSON, CSV, GEXF, GraphML — lossless roundtrip.
//!
//! Pure format logic runs on both targets (WASM + Host); the engine glue
//! (`engine_io`) only natively, because the engine is linked only on the host side.
//!
//! Not part of the roundtrip: `created_at`/`updated_at` (managed engine-side).
//! Vectors (`dense`/`sparse`) and Edge validity (`valid_from`/`valid_to`) are included.

use crate::query::json::{self, Json};
use std::collections::BTreeMap;

/// Property value for import/export (mirrors `overgraph::PropValue`).
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    Arr(Vec<Val>),
    Map(BTreeMap<String, Val>),
}

impl Val {
    /// Type name for display/schema.
    pub fn type_name(&self) -> &'static str {
        match self {
            Val::Null => "null",
            Val::Bool(_) => "bool",
            Val::Int(_) => "int",
            Val::UInt(_) => "uint",
            Val::Float(_) => "float",
            Val::Str(_) => "string",
            Val::Bytes(_) => "bytes",
            Val::Arr(_) => "array",
            Val::Map(_) => "map",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NodeRec {
    pub id: u64,
    pub labels: Vec<String>,
    pub key: String,
    pub props: BTreeMap<String, Val>,
    pub weight: f64,
    pub dense: Option<Vec<f32>>,
    pub sparse: Option<Vec<(u32, f32)>>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct EdgeRec {
    pub id: u64,
    pub from: u64,
    pub to: u64,
    pub label: String,
    pub props: BTreeMap<String, Val>,
    pub weight: f64,
    pub valid_from: Option<i64>,
    pub valid_to: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct GraphData {
    pub nodes: Vec<NodeRec>,
    pub edges: Vec<EdgeRec>,
}

/// Maximum key length (mirrors the engine limit for elementKey).
pub const MAX_KEY_LEN: usize = 65_535;

// ---------- JSON ----------

/// Tagged JSON for Val: `{"t":"s","v":"…"}`. Int/UInt as string in `v`
/// (no f64 precision loss), Float as a raw number (Rust Display is shortest-roundtrip);
/// non-finite floats (NaN/±inf) as string — JSON could not hold them otherwise.
pub fn val_to_json(v: &Val) -> String {
    match v {
        Val::Null => "{\"t\":\"n\"}".to_string(),
        Val::Bool(b) => format!("{{\"t\":\"b\",\"v\":{b}}}"),
        Val::Int(i) => format!("{{\"t\":\"i\",\"v\":\"{i}\"}}"),
        Val::UInt(u) => format!("{{\"t\":\"u\",\"v\":\"{u}\"}}"),
        Val::Float(f) => {
            if f.is_finite() {
                format!("{{\"t\":\"f\",\"v\":{f}}}")
            } else {
                format!("{{\"t\":\"f\",\"v\":\"{f}\"}}")
            }
        }
        Val::Str(s) => format!("{{\"t\":\"s\",\"v\":\"{}\"}}", json::escape(s)),
        Val::Bytes(b) => format!("{{\"t\":\"bytes\",\"v\":\"{}\"}}", b64_encode(b)),
        Val::Arr(a) => {
            let inner = a.iter().map(val_to_json).collect::<Vec<_>>().join(",");
            format!("{{\"t\":\"arr\",\"v\":[{inner}]}}")
        }
        Val::Map(m) => {
            let inner = m
                .iter()
                .map(|(k, v)| format!("\"{}\":{}", json::escape(k), val_to_json(v)))
                .collect::<Vec<_>>()
                .join(",");
            format!("{{\"t\":\"map\",\"v\":{{{inner}}}}}")
        }
    }
}

pub fn val_from_json(j: &Json) -> Result<Val, String> {
    let tr = |s: &str| crate::i18n::t(s);
    let t = j.get("t").and_then(|v| v.as_str()).ok_or(tr("val: missing t"))?;
    match t {
        "n" => Ok(Val::Null),
        "b" => match j.get("v") {
            Some(Json::Bool(b)) => Ok(Val::Bool(*b)),
            _ => Err(tr("val b: v missing")),
        },
        "i" => {
            // Num fallback only for exactly integral f64 (L9: no saturating `as`)
            if let Some(Json::Num(f)) = j.get("v") {
                if f.fract() == 0.0 && *f >= i64::MIN as f64 && *f <= i64::MAX as f64 {
                    return Ok(Val::Int(*f as i64));
                }
                return Err(format!("{}: {f}", tr("val i: not exactly an integer")));
            }
            let s = j.get("v").and_then(|v| v.as_str()).ok_or(tr("val i: v missing"))?;
            s.parse::<i64>().map(Val::Int).map_err(|e| format!("val i: {e}"))
        }
        "u" => {
            if let Some(Json::Num(f)) = j.get("v") {
                if f.fract() == 0.0 && *f >= 0.0 && *f <= u64::MAX as f64 {
                    return Ok(Val::UInt(*f as u64));
                }
                return Err(format!("{}: {f}", tr("val u: not exactly an integer/positive")));
            }
            let s = j.get("v").and_then(|v| v.as_str()).ok_or(tr("val u: v missing"))?;
            s.parse::<u64>().map(Val::UInt).map_err(|e| format!("val u: {e}"))
        }
        "f" => match j.get("v") {
            Some(Json::Num(f)) => Ok(Val::Float(*f)),
            Some(Json::Str(s)) => s.parse::<f64>().map(Val::Float).map_err(|e| format!("val f: {e}")),
            _ => Err(tr("val f: v missing")),
        },
        "s" => Ok(Val::Str(j.get("v").and_then(|v| v.as_str()).ok_or(tr("val s: v missing"))?.to_string())),
        "bytes" => {
            let s = j.get("v").and_then(|v| v.as_str()).ok_or(tr("val bytes: v missing"))?;
            b64_decode(s).map(Val::Bytes)
        }
        "arr" => {
            let a = j.get("v").and_then(|v| v.as_arr()).ok_or(tr("val arr: v missing"))?;
            a.iter().map(val_from_json).collect::<Result<Vec<_>, _>>().map(Val::Arr)
        }
        "map" => {
            let m = j.get("v").ok_or(tr("val map: v missing"))?;
            if let Json::Obj(entries) = m {
                let mut out = BTreeMap::new();
                for (k, v) in entries {
                    out.insert(k.clone(), val_from_json(v)?);
                }
                Ok(Val::Map(out))
            } else {
                Err(tr("val map: v is not an object"))
            }
        }
        other => Err(format!("{} {other}", tr("val: unknown type"))),
    }
}

/// f64 as text — lossless even for NaN/inf (Rust Display, parse::<f64> reads it back).
fn fmt_f64(f: f64) -> String {
    format!("{f}")
}

fn opt_i64_json(v: Option<i64>) -> String {
    match v {
        Some(x) => x.to_string(),
        None => "null".to_string(),
    }
}

fn f32_vec_json(v: &Option<Vec<f32>>) -> String {
    match v {
        None => "null".to_string(),
        Some(a) => {
            let inner = a.iter().map(|f| fmt_f64(*f as f64)).collect::<Vec<_>>().join(",");
            format!("[{inner}]")
        }
    }
}

fn sparse_vec_json(v: &Option<Vec<(u32, f32)>>) -> String {
    match v {
        None => "null".to_string(),
        Some(a) => {
            let inner = a.iter().map(|(i, f)| format!("[{i},{}]", fmt_f64(*f as f64))).collect::<Vec<_>>().join(",");
            format!("[{inner}]")
        }
    }
}

pub fn graph_to_json(g: &GraphData) -> String {
    let nodes = g
        .nodes
        .iter()
        .map(|n| {
            let labels = n.labels.iter().map(|l| format!("\"{}\"", json::escape(l))).collect::<Vec<_>>().join(",");
            let props = n
                .props
                .iter()
                .map(|(k, v)| format!("\"{}\":{}", json::escape(k), val_to_json(v)))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "{{\"id\":{},\"labels\":[{labels}],\"key\":\"{}\",\"props\":{{{props}}},\"weight\":{},\"dense\":{},\"sparse\":{}}}",
                n.id,
                json::escape(&n.key),
                val_to_json(&Val::Float(n.weight)),
                f32_vec_json(&n.dense),
                sparse_vec_json(&n.sparse)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let edges = g
        .edges
        .iter()
        .map(|e| {
            let props = e
                .props
                .iter()
                .map(|(k, v)| format!("\"{}\":{}", json::escape(k), val_to_json(v)))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "{{\"id\":{},\"from\":{},\"to\":{},\"label\":\"{}\",\"props\":{{{props}}},\"weight\":{},\"valid_from\":{},\"valid_to\":{}}}",
                e.id,
                e.from,
                e.to,
                json::escape(&e.label),
                val_to_json(&Val::Float(e.weight)),
                opt_i64_json(e.valid_from),
                opt_i64_json(e.valid_to)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("{{\"format\":\"overgraph-ui-graph\",\"version\":2,\"nodes\":[{nodes}],\"edges\":[{edges}]}}")
}

/// id field: required, > 0, unique (M5 — otherwise silent 0/overwriting).
fn req_id(j: &Json, key: &str, seen: &mut std::collections::BTreeSet<u64>) -> Result<u64, String> {
    let tr = |s: &str| crate::i18n::t(s);
    let id = match j.get(key) {
        Some(Json::Num(f)) if *f > 0.0 && f.fract() == 0.0 => *f as u64,
        _ => return Err(format!("{key} {}", tr("is missing or not a positive integer"))),
    };
    if !seen.insert(id) {
        return Err(format!("{key} {id} {}", tr("assigned twice")));
    }
    Ok(id)
}

fn opt_f64_weight(j: &Json) -> Result<f64, String> {
    match j.get("weight") {
        None | Some(Json::Null) => Ok(1.0), // documented Default (engine Default)
        Some(w) => match val_from_json(w) {
            Ok(Val::Float(f)) => Ok(f),
            _ => Err(crate::i18n::t("weight is not a float")),
        },
    }
}

fn opt_f32_vec(j: &Json, key: &str) -> Result<Option<Vec<f32>>, String> {
    let tr = |s: &str| crate::i18n::t(s);
    match j.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Arr(a)) => a
            .iter()
            .map(|x| match x {
                Json::Num(f) => Ok(*f as f32),
                _ => Err(format!("{key}: {}", tr("entry is not a number"))),
            })
            .collect::<Result<Vec<f32>, String>>()
            .map(Some),
        _ => Err(format!("{key} {}", tr("is not an array/null"))),
    }
}

fn opt_sparse_vec(j: &Json, key: &str) -> Result<Option<Vec<(u32, f32)>>, String> {
    let tr = |s: &str| crate::i18n::t(s);
    match j.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Arr(a)) => a
            .iter()
            .map(|x| match x.as_arr() {
                Some(p) if p.len() == 2 => match (&p[0], &p[1]) {
                    (Json::Num(i), Json::Num(f)) => Ok((*i as u32, *f as f32)),
                    _ => Err(format!("{key}: {}", tr("entries are not numbers"))),
                },
                _ => Err(format!("{key}: {}", tr("entry is not an [i,v] pair"))),
            })
            .collect::<Result<Vec<(u32, f32)>, String>>()
            .map(Some),
        _ => Err(format!("{key} {}", tr("is not an array/null"))),
    }
}

/// CSV column: raw JSON array -> Vec<f32> (null -> None)
fn csv_f32_vec(s: &str) -> Result<Option<Vec<f32>>, String> {
    let tr = |s: &str| crate::i18n::t(s);
    match json::parse(s).map_err(|e| format!("dense/sparse: {e}"))? {
        Json::Null => Ok(None),
        Json::Arr(a) => a
            .iter()
            .map(|x| match x {
                Json::Num(f) => Ok(*f as f32),
                _ => Err(tr("dense: entry is not a number")),
            })
            .collect::<Result<Vec<f32>, _>>()
            .map(Some),
        _ => Err(tr("dense: not an array/null")),
    }
}

fn csv_sparse_vec(s: &str) -> Result<Option<Vec<(u32, f32)>>, String> {
    let tr = |s: &str| crate::i18n::t(s);
    match json::parse(s).map_err(|e| format!("sparse: {e}"))? {
        Json::Null => Ok(None),
        Json::Arr(a) => a
            .iter()
            .map(|x| match x.as_arr() {
                Some(p) if p.len() == 2 => match (&p[0], &p[1]) {
                    (Json::Num(i), Json::Num(f)) => Ok((*i as u32, *f as f32)),
                    _ => Err(tr("sparse: entries are not numbers")),
                },
                _ => Err(tr("sparse: entry is not an [i,v] pair")),
            })
            .collect::<Result<Vec<(u32, f32)>, _>>()
            .map(Some),
        _ => Err(tr("sparse: not an array/null")),
    }
}

fn opt_i64(j: &Json, key: &str) -> Result<Option<i64>, String> {
    match j.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Num(f)) => Ok(Some(*f as i64)),
        _ => Err(format!("{key} {}", crate::i18n::t("is not a number/null"))),
    }
}

pub fn graph_from_json(text: &str) -> Result<GraphData, String> {
    let tr = |s: &str| crate::i18n::t(s);
    let j = json::parse(text).map_err(|e| format!("json parse: {e}"))?;
    let nodes_j = j.get("nodes").and_then(|v| v.as_arr()).ok_or(tr("nodes missing"))?;
    let edges_j = j.get("edges").and_then(|v| v.as_arr()).ok_or(tr("edges missing"))?;
    let mut g = GraphData::default();
    let mut seen = std::collections::BTreeSet::new();
    for n in nodes_j {
        let id = req_id(n, "id", &mut seen)?;
        let labels = n
            .get("labels")
            .and_then(|v| v.as_arr())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .ok_or(tr("labels missing"))?;
        let key = n.get("key").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let weight = opt_f64_weight(n)?;
        let dense = opt_f32_vec(n, "dense")?;
        let sparse = opt_sparse_vec(n, "sparse")?;
        let mut props = BTreeMap::new();
        if let Some(Json::Obj(entries)) = n.get("props") {
            for (k, v) in entries {
                props.insert(k.clone(), val_from_json(v)?);
            }
        }
        g.nodes.push(NodeRec { id, labels, key, props, weight, dense, sparse });
    }
    let mut seen_e = std::collections::BTreeSet::new();
    for e in edges_j {
        let id = req_id(e, "id", &mut seen_e)?;
        let from = match e.get("from") {
            Some(Json::Num(f)) if *f > 0.0 => *f as u64,
            _ => return Err(tr("from missing/invalid")),
        };
        let to = match e.get("to") {
            Some(Json::Num(f)) if *f > 0.0 => *f as u64,
            _ => return Err(tr("to missing/invalid")),
        };
        let label = e.get("label").and_then(|v| v.as_str()).ok_or(tr("label missing"))?.to_string();
        let weight = opt_f64_weight(e)?;
        let valid_from = opt_i64(e, "valid_from")?;
        let valid_to = opt_i64(e, "valid_to")?;
        let mut props = BTreeMap::new();
        if let Some(Json::Obj(entries)) = e.get("props") {
            for (k, v) in entries {
                props.insert(k.clone(), val_from_json(v)?);
            }
        }
        g.edges.push(EdgeRec { id, from, to, label, props, weight, valid_from, valid_to });
    }
    Ok(g)
}

// ---------- base64 (without a crate) ----------

const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    if s.len() % 4 == 1 {
        return Err(crate::i18n::t("b64: invalid length"));
    }
    let mut vals = Vec::with_capacity(s.len());
    for c in s.chars() {
        if c == '=' {
            break;
        }
        let v = B64.iter().position(|&b| b as char == c).ok_or_else(|| format!("{} {c}", crate::i18n::t("b64: invalid character")))?;
        vals.push(v as u32);
    }
    let mut out = Vec::with_capacity(vals.len() * 3 / 4);
    for chunk in vals.chunks(4) {
        let mut n: u32 = 0;
        for (i, v) in chunk.iter().enumerate() {
            n |= v << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

// ---------- CSV ----------

/// One file, one `kind` column (13 columns; 9-column legacy is accepted):
/// `kind,id,labels,key,from,to,label,props,weight,dense,sparse,valid_from,valid_to`
/// labels: JSON array (M3 — `;` inside labels is allowed); props/dense/sparse/weight: JSON.
pub fn graph_to_csv(g: &GraphData) -> String {
    let mut out = String::from("kind,id,labels,key,from,to,label,props,weight,dense,sparse,valid_from,valid_to\n");
    for n in &g.nodes {
        let props = n
            .props
            .iter()
            .map(|(k, v)| format!("\"{}\":{}", json::escape(k), val_to_json(v)))
            .collect::<Vec<_>>()
            .join(",");
        let labels = n.labels.iter().map(|l| format!("\"{}\"", json::escape(l))).collect::<Vec<_>>().join(",");
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            csv_field("node"),
            n.id,
            csv_field(&format!("[{labels}]")),
            csv_field(&n.key),
            "",
            "",
            "",
            csv_field(&format!("{{{props}}}")),
            csv_field(&val_to_json(&Val::Float(n.weight))),
            csv_field(&f32_vec_json(&n.dense)),
            csv_field(&sparse_vec_json(&n.sparse)),
            "null",
            "null"
        ));
    }
    for e in &g.edges {
        let props = e
            .props
            .iter()
            .map(|(k, v)| format!("\"{}\":{}", json::escape(k), val_to_json(v)))
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            csv_field("edge"),
            e.id,
            "[]",
            "",
            e.from,
            e.to,
            csv_field(&e.label),
            csv_field(&format!("{{{props}}}")),
            csv_field(&val_to_json(&Val::Float(e.weight))),
            "null",
            "null",
            opt_i64_json(e.valid_from),
            opt_i64_json(e.valid_to)
        ));
    }
    out
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Minimal RFC-4180 parser (quoted fields, "" escape, \n inside fields). Byte-based (UTF-8-safe).
/// A lone `\r` outside quotes is field content; `\r\n` is a line ending (L3).
fn csv_parse(text: &str) -> Result<Vec<Vec<String>>, String> {
    let b = text.as_bytes();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field: Vec<u8> = Vec::new();
    let mut in_quotes = false;
    let mut i = 0;
    let mut field_started = false;
    let flush_field = |field: &mut Vec<u8>, row: &mut Vec<String>| -> Result<(), String> {
        let s = String::from_utf8(std::mem::take(field)).map_err(|_| crate::i18n::t("csv: field is not UTF-8"))?;
        row.push(s);
        Ok(())
    };
    while i < b.len() {
        let c = b[i];
        if in_quotes {
            if c == b'"' {
                if i + 1 < b.len() && b[i + 1] == b'"' {
                    field.push(b'"');
                    i += 2;
                    continue;
                }
                in_quotes = false;
                i += 1;
                continue;
            }
            field.push(c);
            i += 1;
            continue;
        }
        match c {
            b'"' if !field_started => {
                in_quotes = true;
                field_started = true;
                i += 1;
            }
            b',' => {
                flush_field(&mut field, &mut row)?;
                field_started = false;
                i += 1;
            }
            b'\n' => {
                flush_field(&mut field, &mut row)?;
                field_started = false;
                if !(row.len() == 1 && row[0].is_empty()) {
                    rows.push(std::mem::take(&mut row));
                }
                i += 1;
            }
            b'\r' if i + 1 < b.len() && b[i + 1] == b'\n' => {
                // \r\n is treated as a line ending by the following \n
                i += 1;
            }
            _ => {
                field.push(c);
                field_started = true;
                i += 1;
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        flush_field(&mut field, &mut row)?;
        rows.push(row);
    }
    Ok(rows)
}

fn parse_labels(s: &str) -> Result<Vec<String>, String> {
    // M3: labels are a JSON array; legacy fallback: `;`-separated
    if let Ok(Json::Arr(a)) = json::parse(s) {
        return a.iter().map(|x| x.as_str().map(|s| s.to_string()).ok_or_else(|| crate::i18n::t("labels: entry is not a string").to_string())).collect();
    }
    Ok(s.split(';').filter(|x| !x.is_empty()).map(|s| s.to_string()).collect())
}

pub fn graph_from_csv(text: &str) -> Result<GraphData, String> {
    let tr = |s: &str| crate::i18n::t(s);
    let rows = csv_parse(text)?;
    let mut g = GraphData::default();
    let mut it = rows.iter();
    let header = it.next().ok_or(tr("csv: empty"))?;
    if header.first().map(|s| s.as_str()) != Some("kind") {
        return Err(tr("csv: header does not start with kind"));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut seen_e = std::collections::BTreeSet::new();
    for r in it {
        if r.len() != 9 && r.len() != 13 {
            return Err(format!("{} {} {}", tr("csv: row with"), r.len(), tr("fields (expected 9 or 13)")));
        }
        let num = |i: usize| -> Result<u64, String> {
            r.get(i).and_then(|s| s.parse::<u64>().ok()).filter(|v| *v > 0).ok_or_else(|| format!("{}: {i}", tr("csv: column without a positive id")))
        };
        let opt_num = |i: usize| -> Option<u64> { r.get(i).and_then(|s| s.parse::<u64>().ok()) };
        let props = |i: usize| -> Result<BTreeMap<String, Val>, String> {
            let pj = json::parse(&r[i]).map_err(|e| format!("props json: {e}"))?;
            let Json::Obj(entries) = pj else { return Err(tr("props is not an object")) };
            let mut out = BTreeMap::new();
            for (k, v) in entries {
                out.insert(k, val_from_json(&v)?);
            }
            Ok(out)
        };
        let weight = |i: usize| -> Result<f64, String> {
            match json::parse(&r[i]) {
                Ok(w) => match val_from_json(&w) {
                    Ok(Val::Float(f)) => Ok(f),
                    _ => r[i].parse::<f64>().map_err(|e| format!("csv: weight {e}")),
                },
                Err(_) => r[i].parse::<f64>().map_err(|e| format!("csv: weight {e}")),
            }
        };
        let opt_i64_col = |i: usize| -> Result<Option<i64>, String> {
            match r.get(i).map(|s| s.as_str()) {
                None | Some("") | Some("null") => Ok(None),
                Some(s) => s.parse::<i64>().map(Some).map_err(|e| format!("{} {i}: {e}", tr("csv: column"))),
            }
        };
        match r[0].as_str() {
            "node" => {
                let id = num(1)?;
                if !seen.insert(id) {
                    return Err(format!("{} {id}", tr("csv: duplicate node id")));
                }
                g.nodes.push(NodeRec {
                    id,
                    labels: parse_labels(&r[2])?,
                    key: r[3].clone(),
                    props: props(7)?,
                    weight: weight(8)?,
                    dense: if r.len() == 13 { csv_f32_vec(&r[9])? } else { None },
                    sparse: if r.len() == 13 { csv_sparse_vec(&r[10])? } else { None },
                });
            }
            "edge" => {
                let id = num(1)?;
                if !seen_e.insert(id) {
                    return Err(format!("{} {id}", tr("csv: duplicate edge id")));
                }
                let (from, to) = (opt_num(4).ok_or(tr("csv: from missing"))? , opt_num(5).ok_or(tr("csv: to missing"))?);
                if from == 0 || to == 0 {
                    return Err(tr("csv: from/to must be > 0"));
                }
                g.edges.push(EdgeRec {
                    id,
                    from,
                    to,
                    label: r[6].clone(),
                    props: props(7)?,
                    weight: weight(8)?,
                    valid_from: if r.len() == 13 { opt_i64_col(11)? } else { None },
                    valid_to: if r.len() == 13 { opt_i64_col(12)? } else { None },
                });
            }
            other => return Err(format!("csv: unbekannter kind {other}")),
        }
    }
    Ok(g)
}

// ---------- XML helpers ----------

pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

fn val_plain(v: &Val) -> String {
    match v {
        Val::Null => String::new(),
        Val::Bool(b) => b.to_string(),
        Val::Int(i) => i.to_string(),
        Val::UInt(u) => u.to_string(),
        Val::Float(f) => fmt_f64(*f),
        Val::Str(s) => s.clone(),
        Val::Bytes(b) => b64_encode(b),
        Val::Arr(a) => a.iter().map(val_plain).collect::<Vec<_>>().join(","),
        Val::Map(m) => m
            .iter()
            .map(|(k, v)| format!("{}={}", k, val_plain(v)))
            .collect::<Vec<_>>()
            .join(","),
    }
}

fn val_gexf_type(v: &Val) -> &'static str {
    match v {
        Val::Bool(_) => "boolean",
        Val::Int(_) | Val::UInt(_) => "long",
        Val::Float(_) => "double",
        _ => "string",
    }
}

// ---------- GEXF (Export) ----------

pub fn graph_to_gexf(g: &GraphData) -> String {
    let mut node_keys: Vec<String> = Vec::new();
    let mut edge_keys: Vec<String> = Vec::new();
    for n in &g.nodes {
        for k in n.props.keys() {
            if !node_keys.contains(k) {
                node_keys.push(k.clone());
            }
        }
    }
    for e in &g.edges {
        for k in e.props.keys() {
            if !edge_keys.contains(k) {
                edge_keys.push(k.clone());
            }
        }
    }
    // L8: mixed types -> string
    let node_key_type = |k: &str| -> &'static str {
        let mut t = "string";
        for n in &g.nodes {
            if let Some(v) = n.props.get(k) {
                let vt = val_gexf_type(v);
                if t == "string" {
                    t = vt;
                } else if t != vt {
                    return "string";
                }
            }
        }
        t
    };
    let edge_key_type = |k: &str| -> &'static str {
        let mut t = "string";
        for e in &g.edges {
            if let Some(v) = e.props.get(k) {
                let vt = val_gexf_type(v);
                if t == "string" {
                    t = vt;
                } else if t != vt {
                    return "string";
                }
            }
        }
        t
    };
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<gexf xmlns=\"http://gexf.net/1.3\" version=\"1.3\">\n<meta><creator>overgraph-ui</creator></meta>\n<graph mode=\"static\" defaultedgetype=\"directed\">\n",
    );
    out.push_str("<attributes class=\"node\">");
    for (i, k) in node_keys.iter().enumerate() {
        out.push_str(&format!("<attribute id=\"na{i}\" title=\"{}\" type=\"{}\"/>", xml_escape(k), node_key_type(k)));
    }
    out.push_str("</attributes>\n<attributes class=\"edge\">");
    for (i, k) in edge_keys.iter().enumerate() {
        out.push_str(&format!("<attribute id=\"ea{i}\" title=\"{}\" type=\"{}\"/>", xml_escape(k), edge_key_type(k)));
    }
    out.push_str("</attributes>\n<nodes>");
    for n in &g.nodes {
        let labels = n.labels.join(":");
        out.push_str(&format!(
            "<node id=\"{}\" label=\"{}\">",
            n.id,
            xml_escape(&if n.key.is_empty() { labels } else { n.key.clone() })
        ));
        if !n.props.is_empty() {
            out.push_str("<attvalues>");
            for (i, k) in node_keys.iter().enumerate() {
                if let Some(v) = n.props.get(k) {
                    out.push_str(&format!("<attvalue for=\"na{i}\" value=\"{}\"/>", xml_escape(&val_plain(v))));
                }
            }
            out.push_str("</attvalues>");
        }
        out.push_str("</node>");
    }
    out.push_str("</nodes>\n<edges>");
    for e in &g.edges {
        out.push_str(&format!(
            "<edge id=\"{}\" source=\"{}\" target=\"{}\" label=\"{}\">",
            e.id,
            e.from,
            e.to,
            xml_escape(&e.label)
        ));
        if !e.props.is_empty() {
            out.push_str("<attvalues>");
            for (i, k) in edge_keys.iter().enumerate() {
                if let Some(v) = e.props.get(k) {
                    out.push_str(&format!("<attvalue for=\"ea{i}\" value=\"{}\"/>", xml_escape(&val_plain(v))));
                }
            }
            out.push_str("</attvalues>");
        }
        out.push_str("</edge>");
    }
    out.push_str("</edges>\n</graph>\n</gexf>\n");
    out
}

// ---------- GraphML (Export) ----------

pub fn graph_to_graphml(g: &GraphData) -> String {
    // (id, name, is_edge); the Edge label lives under its own key "edge_label" (L7 — no clash with the Prop "label")
    let mut keys: Vec<(String, String, bool)> = Vec::new();
    let add_key = |name: &str, is_edge: bool, keys: &mut Vec<(String, String, bool)>| {
        if !keys.iter().any(|(_, n, e)| n == name && *e == is_edge) {
            let prefix = if is_edge { "e" } else { "d" };
            let count = keys.iter().filter(|(_, _, e)| *e == is_edge).count();
            keys.push((format!("{prefix}{count}"), name.to_string(), is_edge));
        }
    };
    for n in &g.nodes {
        for k in n.props.keys() {
            add_key(k, false, &mut keys);
        }
    }
    add_key("edge_label", true, &mut keys);
    for e in &g.edges {
        for k in e.props.keys() {
            add_key(k, true, &mut keys);
        }
    }
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<graphml xmlns=\"http://graphml.graphdrawing.org/xmlns\">\n");
    for (id, name, is_edge) in &keys {
        let for_attr = if *is_edge { "edge" } else { "node" };
        out.push_str(&format!("<key id=\"{id}\" for=\"{for_attr}\" attr.name=\"{}\" attr.type=\"string\"/>\n", xml_escape(name)));
    }
    out.push_str("<graph id=\"G\" edgedefault=\"directed\">\n");
    for n in &g.nodes {
        out.push_str(&format!("<node id=\"n{}\">", n.id));
        for (id, name, _) in keys.iter().filter(|(_, _, e)| !*e) {
            if let Some(v) = n.props.get(name) {
                out.push_str(&format!("<data key=\"{id}\">{}</data>", xml_escape(&val_plain(v))));
            }
        }
        out.push_str("</node>\n");
    }
    for e in &g.edges {
        out.push_str(&format!("<edge id=\"e{}\" source=\"n{}\" target=\"n{}\">", e.id, e.from, e.to));
        for (id, name, _) in keys.iter().filter(|(_, _, ee)| *ee) {
            let v = if name == "edge_label" {
                Val::Str(e.label.clone())
            } else {
                e.props.get(name).cloned().unwrap_or(Val::Null)
            };
            out.push_str(&format!("<data key=\"{id}\">{}</data>", xml_escape(&val_plain(&v))));
        }
        out.push_str("</edge>\n");
    }
    out.push_str("</graph>\n</graphml>\n");
    out
}

// ---------- Engine glue (host only) ----------

#[cfg(not(target_arch = "wasm32"))]
pub mod engine_io {
    use super::*;
    use overgraph::{DatabaseEngine, GqlExecutionOptions, GqlParams, PropValue, UpsertEdgeOptions, UpsertNodeOptions};

    pub fn val_to_prop(v: &Val) -> PropValue {
        match v {
            Val::Null => PropValue::Null,
            Val::Bool(b) => PropValue::Bool(*b),
            Val::Int(i) => PropValue::Int(*i),
            Val::UInt(u) => PropValue::UInt(*u),
            Val::Float(f) => PropValue::Float(*f),
            Val::Str(s) => PropValue::String(s.clone()),
            Val::Bytes(b) => PropValue::Bytes(b.clone()),
            Val::Arr(a) => PropValue::Array(a.iter().map(val_to_prop).collect()),
            Val::Map(m) => PropValue::Map(m.iter().map(|(k, v)| (k.clone(), val_to_prop(v))).collect()),
        }
    }

    pub fn prop_to_val(p: &PropValue) -> Val {
        match p {
            PropValue::Null => Val::Null,
            PropValue::Bool(b) => Val::Bool(*b),
            PropValue::Int(i) => Val::Int(*i),
            PropValue::UInt(u) => Val::UInt(*u),
            PropValue::Float(f) => Val::Float(*f),
            PropValue::String(s) => Val::Str(s.clone()),
            PropValue::Bytes(b) => Val::Bytes(b.clone()),
            PropValue::Array(a) => Val::Arr(a.iter().map(prop_to_val).collect()),
            PropValue::Map(m) => Val::Map(m.iter().map(|(k, v)| (k.clone(), prop_to_val(v))).collect()),
        }
    }

    /// Read the whole graph from the engine (IDs 1..next_id, gaps via get_node/get_edge).
    pub fn graph_from_engine(e: &DatabaseEngine) -> Result<GraphData, String> {
        let mut g = GraphData::default();
        let next_n = e.next_node_id().map_err(|e| e.to_string())?;
        for id in 1..next_n {
            if let Some(n) = e.get_node(id).map_err(|e| e.to_string())? {
                g.nodes.push(NodeRec {
                    id: n.id,
                    labels: n.labels.clone(),
                    key: n.key.clone(),
                    props: n.props.iter().map(|(k, v)| (k.clone(), prop_to_val(v))).collect(),
                    weight: n.weight as f64,
                    dense: n.dense_vector.clone(),
                    sparse: n.sparse_vector.clone(),
                });
            }
        }
        let next_e = e.next_edge_id().map_err(|e| e.to_string())?;
        for id in 1..next_e {
            if let Some(ev) = e.get_edge(id).map_err(|e| e.to_string())? {
                g.edges.push(EdgeRec {
                    id: ev.id,
                    from: ev.from,
                    to: ev.to,
                    label: ev.label.clone(),
                    props: ev.props.iter().map(|(k, v)| (k.clone(), prop_to_val(v))).collect(),
                    weight: ev.weight as f64,
                    valid_from: if ev.valid_from == 0 { None } else { Some(ev.valid_from) },
                    valid_to: if ev.valid_to == i64::MAX { None } else { Some(ev.valid_to) },
                });
            }
        }
        Ok(g)
    }

    /// Full up-front validation (M1): nothing is written before EVERYTHING
    /// has been checked — unique IDs > 0, keys non-empty and ≤ MAX_KEY_LEN, Edge endpoints
    /// pointing at imported Nodes.
    fn validate(g: &GraphData) -> Result<(), String> {
        let tr = |s: &str| crate::i18n::t(s);
        let mut ids = std::collections::BTreeSet::new();
        for n in &g.nodes {
            if n.id == 0 {
                return Err(tr("node id 0 invalid"));
            }
            if !ids.insert(n.id) {
                return Err(format!("node id {} {}", n.id, tr("duplicated")));
            }
            if n.key.is_empty() {
                return Err(format!("node {} {}", n.id, tr("has an empty key (elementKey is required)")));
            }
            if n.key.len() > MAX_KEY_LEN {
                return Err(format!("node {} {} ({} > {MAX_KEY_LEN})", n.id, tr("key too long"), n.key.len()));
            }
        }
        for e in &g.edges {
            if e.id == 0 {
                return Err(tr("edge id 0 invalid"));
            }
            if !ids.contains(&e.from) || !ids.contains(&e.to) {
                return Err(format!("edge {}: {} ({} -> {})", e.id, tr("from/to not in the imported nodes"), e.from, e.to));
            }
        }
        Ok(())
    }

    /// Find existing Edges (from,to,label) via read-only GQL (M2 — re-import is idempotent).
    fn existing_edge_ids(e: &DatabaseEngine, from: u64, to: u64, label: &str) -> Result<Vec<u64>, String> {
        let lbl = crate::db::edit::sanitize_label(label);
        if lbl != label {
            return Err(format!("edge label {label:?} {}", crate::i18n::t("cannot be mapped to a GQL ident")));
        }
        let gql = format!("MATCH (a)-[r:{lbl}]->(b) WHERE id(a) = {from} AND id(b) = {to} RETURN id(r) AS eid");
        let res = e
            .execute_gql(&gql, &GqlParams::new(), &GqlExecutionOptions { mode: overgraph::types::GqlExecutionMode::ReadOnly, ..Default::default() })
            .map_err(|e| format!("existing_edge_ids: {e}"))?;
        let mut out = Vec::new();
        for row in &res.rows {
            if let Some(overgraph::types::GqlValue::UInt(id)) = row.values.first() {
                out.push(*id);
            }
        }
        Ok(out)
    }

    /// Import the graph into the engine. First validate fully (M1), then upsert Nodes
    /// by elementKey (idempotent), then Edges: existing identical Edges are
    /// deleted and recreated (M2 — re-import is idempotent, no duplicates).
    pub fn import_to_engine(e: &DatabaseEngine, g: &GraphData) -> Result<(usize, usize, BTreeMap<u64, u64>), String> {
        validate(g)?;
        let mut map: BTreeMap<u64, u64> = BTreeMap::new();
        for n in &g.nodes {
            let opts = UpsertNodeOptions {
                props: n.props.iter().map(|(k, v)| (k.clone(), val_to_prop(v))).collect(),
                weight: n.weight as f32,
                dense_vector: n.dense.clone(),
                sparse_vector: n.sparse.clone(),
            };
            let new_id = e.upsert_node(n.labels.clone(), &n.key, opts).map_err(|e| e.to_string())?;
            map.insert(n.id, new_id);
        }
        let mut edge_count = 0usize;
        for ed in &g.edges {
            let (Some(from), Some(to)) = (map.get(&ed.from), map.get(&ed.to)) else {
                return Err(format!("edge {}: from/to not in the imported nodes", ed.id));
            };
            for old in existing_edge_ids(e, *from, *to, &ed.label)? {
                e.delete_edge(old).map_err(|e| e.to_string())?;
            }
            let opts = UpsertEdgeOptions {
                props: ed.props.iter().map(|(k, v)| (k.clone(), val_to_prop(v))).collect(),
                weight: ed.weight as f32,
                valid_from: ed.valid_from,
                valid_to: ed.valid_to,
            };
            e.upsert_edge(*from, *to, &ed.label, opts).map_err(|e| e.to_string())?;
            edge_count += 1;
        }
        Ok((g.nodes.len(), edge_count, map))
    }
}

// ---------- Tests ----------

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_graph() -> GraphData {
        let mut props = BTreeMap::new();
        props.insert("name".to_string(), Val::Str("Knoten \"eins\"; mit Komma\nund Zeile".into()));
        props.insert("alter".to_string(), Val::Int(-42));
        props.insert("big".to_string(), Val::UInt(u64::MAX));
        props.insert("pi".to_string(), Val::Float(std::f64::consts::PI));
        props.insert("nan".to_string(), Val::Float(f64::NAN));
        props.insert("ok".to_string(), Val::Bool(true));
        props.insert("nichts".to_string(), Val::Null);
        props.insert("blob".to_string(), Val::Bytes(vec![0, 1, 2, 250, 255]));
        props.insert("liste".to_string(), Val::Arr(vec![Val::Int(1), Val::Str("zwei".into())]));
        props.insert("map".to_string(), Val::Map(BTreeMap::from([("x".to_string(), Val::Int(7))])));
        let mut eprops = BTreeMap::new();
        eprops.insert("rel".to_string(), Val::Str("a<b>&\"c\"".into()));
        eprops.insert("w".to_string(), Val::Float(0.5));
        GraphData {
            nodes: vec![
                NodeRec { id: 1, labels: vec!["concept".into()], key: "c:1".into(), props, weight: 1.0, dense: Some(vec![1.0, 2.5]), sparse: Some(vec![(3, 0.5)]) },
                NodeRec { id: 2, labels: vec!["a;b".into(), "extra".into()], key: "l;2".into(), props: BTreeMap::new(), weight: f64::NAN, dense: None, sparse: None },
            ],
            edges: vec![EdgeRec { id: 9, from: 1, to: 2, label: "PREREQUISITE".into(), props: eprops, weight: 1.0, valid_from: Some(100), valid_to: None }],
        }
    }

    #[test]
    fn json_roundtrip_lossless() {
        let g = sample_graph();
        let text = graph_to_json(&g);
        let back = graph_from_json(&text).unwrap();
        // NaN != NaN — compare via bit patterns
        let norm = |g: &GraphData| {
            let mut s = format!("{:?}", g);
            s = s.replace("NaN", "NANMARK");
            s
        };
        assert_eq!(norm(&g), norm(&back), "JSON roundtrip: {text}");
    }

    #[test]
    fn csv_roundtrip_lossless() {
        let g = sample_graph();
        let text = graph_to_csv(&g);
        let back = graph_from_csv(&text).unwrap();
        let norm = |g: &GraphData| format!("{:?}", g).replace("NaN", "NANMARK");
        assert_eq!(norm(&g), norm(&back), "CSV roundtrip:\n{text}");
    }

    #[test]
    fn csv_legacy_9_columns_and_semicolon_labels() {
        // legacy row with 9 columns + `;` labels is accepted
        let csv = "kind,id,labels,key,from,to,label,props,weight\nnode,1,\"a;b;c\",k1,,,,{},1\n";
        let g = graph_from_csv(csv).unwrap();
        assert_eq!(g.nodes[0].labels, vec!["a", "b", "c"]);
        // new format: a label with a real `;` stays one label
        let g2 = sample_graph();
        let back = graph_from_csv(&graph_to_csv(&g2)).unwrap();
        assert_eq!(back.nodes[1].labels, vec!["a;b", "extra"]);
    }

    #[test]
    fn csv_parser_handles_quotes_newlines_and_lone_cr() {
        let rows = csv_parse("a,\"b,\"\"c\",\"d\ne\"\r\nx\ry\n").unwrap();
        assert_eq!(rows[0], vec!["a", "b,\"c", "d\ne"]);
        assert_eq!(rows[1], vec!["x\ry"]);
    }

    #[test]
    fn b64_roundtrip() {
        for data in [vec![], vec![0u8], vec![0u8, 1], vec![0u8, 1, 2], vec![255u8; 17], b"hello world".to_vec()] {
            assert_eq!(b64_decode(&b64_encode(&data)).unwrap(), data);
        }
        assert!(b64_decode("A").is_err());
    }

    #[test]
    fn gexf_exports_all_and_escapes() {
        let g = sample_graph();
        let x = graph_to_gexf(&g);
        assert!(x.contains("<node id=\"1\" label=\"c:1\">"));
        assert!(x.contains("<edge id=\"9\" source=\"1\" target=\"2\" label=\"PREREQUISITE\">"));
        assert!(x.contains("a&lt;b&gt;&amp;&quot;c&quot;"), "escaping: {x}");
        assert!(x.contains("title=\"name\""));
        assert!(!x.contains("<node id=\"3\""));
    }

    #[test]
    fn graphml_exports_all_and_escapes() {
        let g = sample_graph();
        let x = graph_to_graphml(&g);
        assert!(x.contains("<node id=\"n1\">"));
        assert!(x.contains("<edge id=\"e9\" source=\"n1\" target=\"n2\">"));
        assert!(x.contains("a&lt;b&gt;&amp;&quot;c&quot;"));
        assert!(x.contains("attr.name=\"edge_label\""));
    }

    #[test]
    fn bad_import_fails_loud_not_silent() {
        assert!(graph_from_json("{\"nodes\":1}").is_err());
        assert!(graph_from_json("not json").is_err());
        // M5: missing/duplicate/0 id -> hard error
        assert!(graph_from_json("{\"nodes\":[{\"id\":0,\"labels\":[],\"key\":\"a\"}],\"edges\":[]}").is_err());
        assert!(graph_from_json("{\"nodes\":[{\"labels\":[],\"key\":\"a\"}],\"edges\":[]}").is_err());
        assert!(graph_from_json("{\"nodes\":[{\"id\":1,\"labels\":[],\"key\":\"a\"},{\"id\":1,\"labels\":[],\"key\":\"b\"}],\"edges\":[]}").is_err());
        // L9: non-integral Num fallback for int -> Err
        assert!(val_from_json(&json::parse("{\"t\":\"i\",\"v\":1.5}").unwrap()).is_err());
        assert!(graph_from_csv("kind,id\nfoo,1\n").is_err());
        assert!(graph_from_csv("wrong,header\nnode,1,x,x,x,x,x,x,x\n").is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn engine_roundtrip_lossless_via_export_import() {
        use super::engine_io::*;
        use overgraph::{DatabaseEngine, DbOptions};
        let _g = crate::ENGINE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir1 = std::env::temp_dir().join(format!("ogui-io-test-a-{}", std::process::id()));
        let dir2 = std::env::temp_dir().join(format!("ogui-io-test-b-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir1);
        let _ = std::fs::remove_dir_all(&dir2);
        let vec_opts = DbOptions {
            create_if_missing: true,
            dense_vector: Some(overgraph::types::DenseVectorConfig {
                dimension: 2,
                metric: overgraph::types::DenseMetric::Cosine,
                hnsw: Default::default(),
            }),
            ..Default::default()
        };
        let e1 = DatabaseEngine::open(&dir1, &vec_opts).unwrap();
        let mut props = std::collections::BTreeMap::new();
        props.insert("name".to_string(), overgraph::PropValue::String("Knoten \"1\"; x".into()));
        props.insert("n".to_string(), overgraph::PropValue::Int(-7));
        props.insert("u".to_string(), overgraph::PropValue::UInt(99));
        props.insert("f".to_string(), overgraph::PropValue::Float(2.5));
        props.insert("b".to_string(), overgraph::PropValue::Bool(true));
        props.insert("arr".to_string(), overgraph::PropValue::Array(vec![overgraph::PropValue::Int(1)]));
        let a = e1
            .upsert_node(vec!["concept".to_string()], "c:1", overgraph::UpsertNodeOptions { props: props.clone(), weight: 1.5, dense_vector: Some(vec![1.0, 2.0]), ..Default::default() })
            .unwrap();
        let b = e1
            .upsert_node(vec!["lesson".to_string()], "l:1", overgraph::UpsertNodeOptions { props, ..Default::default() })
            .unwrap();
        e1.upsert_edge(a, b, "PREREQUISITE", overgraph::UpsertEdgeOptions { weight: 0.5, ..Default::default() }).unwrap();
        let g1 = graph_from_engine(&e1).unwrap();
        assert_eq!(g1.nodes[0].dense, Some(vec![1.0, 2.0]), "dense vector exported");
        // Export -> JSON -> import into a fresh DB -> re-export -> compare (keyed)
        let json_text = graph_to_json(&g1);
        let parsed = graph_from_json(&json_text).unwrap();
        let e2 = DatabaseEngine::open(&dir2, &vec_opts).unwrap();
        let (nn, ne, _map) = import_to_engine(&e2, &parsed).unwrap();
        assert_eq!((nn, ne), (2, 1));
        let g2 = graph_from_engine(&e2).unwrap();
        type NodeKey = (String, Vec<String>, BTreeMap<String, Val>, f64, Option<Vec<f32>>);
        let key = |g: &GraphData| -> Vec<NodeKey> {
            let mut v: Vec<_> = g
                .nodes
                .iter()
                .map(|n| (n.key.clone(), n.labels.clone(), n.props.clone(), n.weight, n.dense.clone()))
                .collect();
            v.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
            v
        };
        assert_eq!(key(&g1), key(&g2), "nodes after roundtrip");
        type EdgeKey = (String, String, String, BTreeMap<String, Val>);
        let ekey = |g: &GraphData| -> Vec<EdgeKey> {
            let node_key = |id: u64| g.nodes.iter().find(|n| n.id == id).map(|n| n.key.clone()).unwrap_or_default();
            let mut v: Vec<_> = g
                .edges
                .iter()
                .map(|e| (node_key(e.from), node_key(e.to), e.label.clone(), e.props.clone()))
                .collect();
            v.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
            v
        };
        assert_eq!(ekey(&g1), ekey(&g2), "edges after roundtrip");
        // M2: re-import into the SAME DB must not duplicate Edges
        let (_n2, _e2c, _) = import_to_engine(&e2, &parsed).unwrap();
        let g2b = graph_from_engine(&e2).unwrap();
        assert_eq!(g2b.edges.len(), 1, "re-import idempotent: edges {} -> {}", g2.edges.len(), g2b.edges.len());
        assert_eq!(key(&g1), key(&g2b), "nodes after re-import");
        // CSV roundtrip via the engine as well
        let csv_text = graph_to_csv(&g1);
        let parsed_csv = graph_from_csv(&csv_text).unwrap();
        let dir3 = std::env::temp_dir().join(format!("ogui-io-test-c-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir3);
        let e3 = DatabaseEngine::open(&dir3, &vec_opts).unwrap();
        import_to_engine(&e3, &parsed_csv).unwrap();
        let g3 = graph_from_engine(&e3).unwrap();
        assert_eq!(key(&g1), key(&g3), "nodes after csv roundtrip");
        assert_eq!(ekey(&g1), ekey(&g3), "edges after csv roundtrip");
        // M1: an invalid import writes NOTHING (edge points at a foreign id)
        let mut bad = parsed.clone();
        bad.edges.push(EdgeRec { id: 99, from: 999, to: 1, label: "X".into(), ..Default::default() });
        let before = graph_from_engine(&e3).unwrap();
        assert!(import_to_engine(&e3, &bad).is_err());
        let after = graph_from_engine(&e3).unwrap();
        assert_eq!(before.nodes.len(), after.nodes.len(), "no partial import");
        let _ = std::fs::remove_dir_all(&dir1);
        let _ = std::fs::remove_dir_all(&dir2);
        let _ = std::fs::remove_dir_all(&dir3);
    }
}
