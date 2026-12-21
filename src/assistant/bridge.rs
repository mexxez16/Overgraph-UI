//! Tool catalog of the Assistant — one source for Schema, Prompt and execution.
//!
//! Until now the tools existed in three separate places: as an `ALLOWED_TOOLS` list in the
//! Sidecar, as a hand-written JSON schema string and as prose in the system Prompt. Three sources
//! that drift apart. Now there is one catalog ([`TOOLS`]); the JSON schema, the Prompt list and
//! the Allowlist are generated from it.
//!
//! Three surfaces on which a tool can run:
//! - [`Surface::Docs`] — embedded documentation, purely local, without side effects.
//! - [`Surface::Ui`] — graph view and toolbar; runs in the browser via existing `pub fn`.
//! - [`Surface::Db`] — database; runs in the Sidecar against the engine.
//!
//! Pure logic (catalog, validation, GQL generation, approval decision), host-testable.

use crate::assistant::config::{Mode, MAX_QUERY_BYTES};
use crate::query::json::Json;

/// How invasive a tool is. Determines which mode asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    /// Reads only.
    Read,
    /// Changes the view (focus, chain, Layout, visibility, page, editor content).
    UiMutation,
    /// Changes the stored graph.
    GraphMutation,
    /// Deletes data or structure.
    Destructive,
}

impl Risk {
    pub fn id(self) -> &'static str {
        match self {
            Risk::Read => "read",
            Risk::UiMutation => "ui",
            Risk::GraphMutation => "graph",
            Risk::Destructive => "destructive",
        }
    }
}

/// Where a tool is executed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Docs,
    Ui,
    Db,
}

/// Argument type — determines the JSON schema and the validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Str,
    Int,
    Num,
    Bool,
    StrList,
    IntList,
    /// List of objects (`find_nodes.where`); checked for content in [`gql_for`].
    ObjList,
}

impl Kind {
    fn schema(self) -> &'static str {
        match self {
            Kind::Str => r#"{"type":"string"}"#,
            Kind::Int => r#"{"type":"integer"}"#,
            Kind::Num => r#"{"type":"number"}"#,
            Kind::Bool => r#"{"type":"boolean"}"#,
            Kind::StrList => r#"{"type":"array","items":{"type":"string"}}"#,
            Kind::IntList => r#"{"type":"array","items":{"type":"integer"}}"#,
            Kind::ObjList => r#"{"type":"array","items":{"type":"object"}}"#,
        }
    }

    fn accepts(self, v: &Json) -> bool {
        match (self, v) {
            (Kind::Str, Json::Str(_)) => true,
            (Kind::Int, Json::Num(f)) => f.fract() == 0.0,
            (Kind::Num, Json::Num(_)) => true,
            (Kind::Bool, Json::Bool(_)) => true,
            (Kind::StrList, Json::Arr(a)) => a.iter().all(|x| matches!(x, Json::Str(_))),
            (Kind::IntList, Json::Arr(a)) => a.iter().all(|x| matches!(x, Json::Num(v) if v.fract() == 0.0)),
            (Kind::ObjList, Json::Arr(a)) => a.iter().all(|x| matches!(x, Json::Obj(_))),
            _ => false,
        }
    }
}

/// An argument of a tool.
pub struct Param {
    pub name: &'static str,
    pub kind: Kind,
    pub required: bool,
    pub desc: &'static str,
}

/// A tool.
pub struct ToolSpec {
    pub name: &'static str,
    pub desc: &'static str,
    pub params: &'static [Param],
    pub risk: Risk,
    pub surface: Surface,
}

const fn p(name: &'static str, kind: Kind, required: bool, desc: &'static str) -> Param {
    Param { name, kind, required, desc }
}

// ---------------------------------------------------------------- Catalog

const LIMIT: Param = p("limit", Kind::Int, false, "Maximum rows to return (default 100, cap 500)");

/// All tools. Order = order in the Prompt.
pub const TOOLS: &[ToolSpec] = &[
    // -- View (browser, in-process)
    ToolSpec {
        name: "view_stats",
        desc: "Current view state: node/edge counts, visible counts, focus, chain, zoom, label toggles.",
        params: &[],
        risk: Risk::Read,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "view_focus",
        desc: "Focus the view on one node and its neighbourhood (dims everything else).",
        params: &[p("id", Kind::Int, true, "Node id"), p("hops", Kind::Int, false, "Neighbourhood depth, 1-3, default 1")],
        risk: Risk::UiMutation,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "view_clear_focus",
        desc: "Remove focus and path highlighting.",
        params: &[],
        risk: Risk::UiMutation,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "view_chain",
        desc: "Highlight the shortest chain between two nodes, including direction arrows.",
        params: &[p("from", Kind::Int, true, "Start node id"), p("to", Kind::Int, true, "End node id")],
        risk: Risk::UiMutation,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "view_chain_step",
        desc: "Walk through a highlighted chain hop by hop (0 = show all hops).",
        params: &[p("step", Kind::Int, true, "0 for all, 1..n for a single hop")],
        risk: Risk::UiMutation,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "view_chain_pattern",
        desc: "Find chains that follow an edge-type sequence in the loaded graph.",
        params: &[
            p("types", Kind::StrList, true, "Edge types in order, e.g. [\"PREREQUISITE\",\"ASSESSED_BY\"]"),
            LIMIT,
        ],
        risk: Risk::Read,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "view_search",
        desc: "Search loaded nodes by label or key substring.",
        params: &[p("q", Kind::Str, true, "Search text"), LIMIT],
        risk: Risk::Read,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "node_info",
        desc: "All properties of one loaded node.",
        params: &[p("id", Kind::Int, true, "Node id")],
        risk: Risk::Read,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "view_layout",
        desc: "Apply a layout to the current graph.",
        params: &[p("kind", Kind::Str, true, "force | layered | spiral")],
        risk: Risk::UiMutation,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "view_toggle",
        desc: "Switch a view option on or off.",
        params: &[
            p("what", Kind::Str, true, "edges | axes | labels | edge_labels | aggregate | physics | isolate"),
            p("on", Kind::Bool, true, "true to show/enable, false to hide/disable"),
        ],
        risk: Risk::UiMutation,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "view_select",
        desc: "Select nodes in the view (replaces the current selection).",
        params: &[p("ids", Kind::IntList, true, "Node ids")],
        risk: Risk::UiMutation,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "view_fit",
        desc: "Zoom to fit the whole graph.",
        params: &[],
        risk: Risk::UiMutation,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "view_zoom",
        desc: "Zoom relative to the current level.",
        params: &[p("factor", Kind::Num, true, ">1 zooms in, <1 zooms out")],
        risk: Risk::UiMutation,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "view_export",
        desc: "Download the current view as PNG or JSON.",
        params: &[p("format", Kind::Str, true, "png | json")],
        risk: Risk::UiMutation,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "ui_page",
        desc: "Open a page of the application.",
        params: &[p("page", Kind::Str, true, "query | schema | analyse | io | library | dbs | settings | appearance")],
        risk: Risk::UiMutation,
        surface: Surface::Ui,
    },
    ToolSpec {
        name: "ui_editor",
        desc: "Put a query into the GQL editor without running it. The user decides to run.",
        params: &[p("gql", Kind::Str, true, "GQL statement")],
        risk: Risk::UiMutation,
        surface: Surface::Ui,
    },
    // -- Database (Sidecar)
    ToolSpec {
        name: "graph_stats",
        desc: "Node and edge counts of the database.",
        params: &[],
        risk: Risk::Read,
        surface: Surface::Db,
    },
    ToolSpec {
        name: "get_schema",
        desc: "Node labels and edge types of the database.",
        params: &[],
        risk: Risk::Read,
        surface: Surface::Db,
    },
    ToolSpec {
        name: "find_nodes",
        desc: "Typed node search. Values are bound as parameters; the statement is generated for you.",
        params: &[
            p("label", Kind::Str, false, "Node label (from get_schema)"),
            p(
                "where",
                Kind::ObjList,
                false,
                "Predicates: [{prop, op, value}] with op in =, <>, <, <=, >, >=, CONTAINS, STARTS WITH, ENDS WITH",
            ),
            LIMIT,
        ],
        risk: Risk::Read,
        surface: Surface::Db,
    },
    ToolSpec {
        name: "neighbors",
        desc: "Typed neighbourhood of one node. Values are bound as parameters.",
        params: &[
            p("id", Kind::Int, true, "Node id"),
            p("direction", Kind::Str, false, "out | in | both (default both)"),
            p("types", Kind::StrList, false, "Edge types to keep"),
            LIMIT,
        ],
        risk: Risk::Read,
        surface: Surface::Db,
    },
    ToolSpec {
        name: "run_gql",
        desc: "Raw read-only GQL, exactly one statement, max 8 KiB. Mutations are rejected by the gate.",
        params: &[p("gql", Kind::Str, true, "One read-only GQL statement")],
        risk: Risk::Read,
        surface: Surface::Db,
    },
    ToolSpec {
        name: "explain_query",
        desc: "Run a read-only GQL statement and return execution stats (rows, db_hits, elapsed).",
        params: &[p("gql", Kind::Str, true, "One read-only GQL statement")],
        risk: Risk::Read,
        surface: Surface::Db,
    },
    // -- Documentation (browser, local)
    ToolSpec {
        name: "docs_index",
        desc: "List the embedded documents and their chapters. Start here for anything about Overgraph.",
        params: &[],
        risk: Risk::Read,
        surface: Surface::Docs,
    },
    ToolSpec {
        name: "docs_get",
        desc: "Read one chapter of an embedded document.",
        params: &[
            p("doc", Kind::Str, true, "api | gql | overgraph | ui"),
            p("section", Kind::Str, true, "Chapter heading, e.g. \"Traversal\""),
        ],
        risk: Risk::Read,
        surface: Surface::Docs,
    },
    ToolSpec {
        name: "docs_search",
        desc: "Full-text search across the embedded documents.",
        params: &[p("q", Kind::Str, true, "Search text"), p("limit", Kind::Int, false, "Max hits, default 10")],
        risk: Risk::Read,
        surface: Surface::Docs,
    },
];

pub fn spec(name: &str) -> Option<&'static ToolSpec> {
    TOOLS.iter().find(|t| t.name == name)
}

/// Names of all tools of this surface (for Allowlists and the Prompt).
pub fn names_for(surface: Surface) -> Vec<&'static str> {
    TOOLS.iter().filter(|t| t.surface == surface).map(|t| t.name).collect()
}

/// A tool is only known if it is in the catalog — everything else is 403.
pub fn check_tool(name: &str) -> Result<&'static ToolSpec, String> {
    spec(name).ok_or_else(|| format!("403 tool not allowed: {name}"))
}

/// JSON schema of all tools in the provider API format.
pub fn schema_json() -> String {
    let mut out = String::from("[");
    for (i, t) in TOOLS.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(r#"{"type":"function","function":{"name":""#);
        out.push_str(t.name);
        out.push_str(r#"","description":""#);
        out.push_str(&crate::query::json::escape(t.desc));
        out.push_str(r#"","parameters":{"type":"object","properties":{"#);
        for (j, a) in t.params.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                r#""{}":{{"description":"{}",{}}}"#,
                a.name,
                crate::query::json::escape(a.desc),
                &a.kind.schema()[1..a.kind.schema().len() - 1]
            ));
        }
        out.push_str(r#"},"required":["#);
        let req: Vec<&str> = t.params.iter().filter(|a| a.required).map(|a| a.name).collect();
        out.push_str(&req.iter().map(|r| format!("\"{r}\"")).collect::<Vec<_>>().join(","));
        out.push_str("]}}}");
    }
    out.push(']');
    out
}

/// Checks the arguments against the catalog: unknown keys, missing required fields, types.
/// Without this check the schema text is mere prose.
pub fn validate(name: &str, args: &Json) -> Result<(), String> {
    let t = check_tool(name)?;
    let obj = match args {
        Json::Obj(m) => m,
        Json::Null => return if t.params.iter().any(|p| p.required) {
            Err(format!("400 {name}: arguments required"))
        } else {
            Ok(())
        },
        _ => return Err(format!("400 {name}: arguments must be an object")),
    };
    for (k, v) in obj {
        let Some(decl) = t.params.iter().find(|p| p.name == k) else {
            return Err(format!("400 {name}: unknown argument '{k}'"));
        };
        if !decl.kind.accepts(v) {
            return Err(format!("400 {name}: argument '{k}' has the wrong type"));
        }
    }
    for a in t.params.iter().filter(|p| p.required) {
        if obj.iter().all(|(k, v)| !(k == a.name) || matches!(v, Json::Null)) {
            return Err(format!("400 {name}: missing argument '{}'", a.name));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- GQL generation

/// Value of a bound parameter. Deliberately a separate type (no engine dependency) so that
/// generation also runs in the browser and in host tests.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    StrList(Vec<String>),
}

/// Result of generation: statement with `$` placeholders plus the values.
#[derive(Clone, Debug, PartialEq)]
pub struct Prepared {
    pub gql: String,
    pub params: Vec<(String, Value)>,
}

/// Allowed comparison operators — the model text is never passed through.
const OPS: [&str; 9] = ["=", "<>", "<", "<=", ">", ">=", "CONTAINS", "STARTS WITH", "ENDS WITH"];

/// A GQL identifier (Label, Property, type). Everything else is rejected, not escaped.
pub fn is_ident(s: &str) -> bool {
    let mut cs = s.chars();
    match cs.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    cs.all(|c| c.is_ascii_alphanumeric() || c == '_') && s.len() <= 64
}

fn int_of(v: Option<&Json>, default: i64) -> i64 {
    match v {
        Some(Json::Num(f)) if f.is_finite() => *f as i64,
        _ => default,
    }
}

fn limit_of(args: &Json) -> i64 {
    int_of(args.get("limit"), 100).clamp(1, crate::assistant::config::MAX_ROWS as i64)
}

fn scalar_param(v: &Json) -> Option<Value> {
    match v {
        Json::Str(s) => Some(Value::Str(s.clone())),
        Json::Num(f) if f.is_finite() => Some(Value::Float(*f)),
        Json::Bool(b) => Some(Value::Bool(*b)),
        Json::Null => Some(Value::Str(String::new())),
        _ => None,
    }
}

/// Generates the statement for a typed DB tool. Returns `Err` for everything that does not
/// map unambiguously to one of the two forms — no guessing here.
///
/// Only `find_nodes` and `neighbors` generate text; `run_gql`/`explain_query` bring their own
/// and are checked exclusively by the Gate.
pub fn gql_for(name: &str, args: &Json) -> Result<Prepared, String> {
    let mut params: Vec<(String, Value)> = Vec::new();
    match name {
        "find_nodes" => {
            let label = args.get("label").and_then(|v| v.as_str()).unwrap_or("").trim();
            let mut pattern = String::from("MATCH (n");
            if !label.is_empty() {
                if !is_ident(label) {
                    return Err(format!("400 find_nodes: not a label: {label}"));
                }
                pattern.push(':');
                pattern.push_str(label);
            }
            pattern.push(')');
            let mut where_parts: Vec<String> = Vec::new();
            if let Some(Json::Arr(items)) = args.get("where") {
                for (i, it) in items.iter().enumerate() {
                    let prop = it.get("prop").and_then(|v| v.as_str()).unwrap_or("").trim();
                    let op = it.get("op").and_then(|v| v.as_str()).unwrap_or("=").trim();
                    if !is_ident(prop) {
                        return Err(format!("400 find_nodes: not a property: {prop}"));
                    }
                    let op = OPS
                        .iter()
                        .find(|o| o.eq_ignore_ascii_case(op))
                        .copied()
                        .ok_or_else(|| format!("400 find_nodes: operator not allowed: {op}"))?;
                    let Some(value) = it.get("value").and_then(scalar_param) else {
                        return Err("400 find_nodes: where[].value must be a scalar".into());
                    };
                    let key = format!("p{i}");
                    where_parts.push(format!("n.{prop} {op} ${key}"));
                    params.push((key, value));
                }
            }
            params.push(("limit".into(), Value::Int(limit_of(args))));
            let mut gql = pattern;
            if !where_parts.is_empty() {
                gql.push_str(" WHERE ");
                gql.push_str(&where_parts.join(" AND "));
            }
            gql.push_str(" RETURN n LIMIT $limit");
            Ok(Prepared { gql, params })
        }
        "neighbors" => {
            let id = int_of(args.get("id"), -1);
            if id < 0 {
                return Err("400 neighbors: missing argument 'id'".into());
            }
            let dir = args.get("direction").and_then(|v| v.as_str()).unwrap_or("both").to_ascii_lowercase();
            let arrow = match dir.as_str() {
                "out" => "-[r]->",
                "in" => "<-[r]-",
                "both" => "-[r]-",
                other => return Err(format!("400 neighbors: direction must be out, in or both, got {other}")),
            };
            let mut where_parts = vec!["id(a) = $id".to_string()];
            if let Some(Json::Arr(items)) = args.get("types") {
                let mut types = Vec::new();
                for t in items {
                    let Some(t) = t.as_str() else { continue };
                    if !is_ident(t) {
                        return Err(format!("400 neighbors: not an edge type: {t}"));
                    }
                    types.push(t.to_string());
                }
                if !types.is_empty() {
                    where_parts.push("type(r) IN $types".to_string());
                    params.push(("types".into(), Value::StrList(types)));
                }
            }
            params.push(("id".into(), Value::Int(id)));
            params.push(("limit".into(), Value::Int(limit_of(args))));
            Ok(Prepared {
                gql: format!(
                    "MATCH (a){arrow}(b) WHERE {} RETURN r, b LIMIT $limit",
                    where_parts.join(" AND ")
                ),
                params,
            })
        }
        other => Err(format!("400 {other}: no generated statement")),
    }
}

/// Classifies a brought-along statement. The caller uses this to decide about approval,
/// before the Gate is even asked.
pub fn classify_gql(gql: &str) -> Risk {
    let up = gql.to_ascii_uppercase();
    let destructive = ["DETACH DELETE", "DROP ", "ALTER ", "DELETE "]
        .iter()
        .any(|k| up.contains(k));
    if destructive {
        Risk::Destructive
    } else if crate::db::gql_gate::is_mutation_gql(gql) {
        Risk::GraphMutation
    } else {
        Risk::Read
    }
}

/// Effective risk of a concrete call: the declared risk, raised by brought-along
/// statements. `run_gql` with `DETACH DELETE` is therefore `Destructive`, not `Read`.
pub fn risk_of(name: &str, args: &Json) -> Risk {
    let declared = spec(name).map(|t| t.risk).unwrap_or(Risk::Destructive);
    let by_text = args
        .get("gql")
        .and_then(|v| v.as_str())
        .map(classify_gql)
        .unwrap_or(Risk::Read);
    declared.max(by_text)
}

/// Does this call need write access to the DB? Everything from a graph mutation (`CREATE`, `MERGE`,
/// `SET`, `DELETE`, also inside a brought-along Query) writes; pure read tools do not.
pub fn is_write_call(name: &str, args: &Json) -> bool {
    spec(name).map(|t| t.surface) == Some(Surface::Db) && risk_of(name, args) >= Risk::GraphMutation
}

/// Length and single-statement limit for brought-along Queries.
pub fn check_query_text(gql: &str) -> Result<(), String> {
    if gql.trim().is_empty() {
        return Err("400 missing argument: gql".into());
    }
    if gql.len() > MAX_QUERY_BYTES {
        return Err(format!("400 query too long: {} bytes (cap {MAX_QUERY_BYTES})", gql.len()));
    }
    if gql.contains('\0') {
        return Err("400 query contains a null byte".into());
    }
    crate::db::gql_gate::check_single_statement(gql)
}

// ---------------------------------------------------------------- Approval

/// Result of the approval decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Runs without asking.
    Auto,
    /// Is presented; without approval nothing runs.
    Ask,
}

/// Additional knowledge that influences the decision (currently the row count of a change).
#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    pub rows: usize,
}

/// How many rows a graph change in mode [`Mode::SmartApprove`] may affect at most.
pub const SMART_APPROVE_ROWS: usize = 5;

/// The one rule that describes all four modes. Pure function, no state.
pub fn decide(mode: Mode, risk: Risk, facts: Facts) -> Decision {
    // Documentation is local, without side effects and without data access: it always runs.
    // (Otherwise the Assistant would be unusable in mode `Ask`.)
    match risk {
        Risk::Read => match mode {
            // Reading is harmless, but it can carry data from the DB into a remote context —
            // in the strictest mode it is therefore presented once per call.
            Mode::Ask => Decision::Ask,
            _ => Decision::Auto,
        },
        Risk::UiMutation => match mode {
            Mode::Ask | Mode::AcceptEdits => Decision::Ask,
            Mode::SmartApprove | Mode::AutoApprove => Decision::Auto,
        },
        Risk::GraphMutation => match mode {
            Mode::SmartApprove if facts.rows <= SMART_APPROVE_ROWS => Decision::Auto,
            Mode::AutoApprove => Decision::Auto,
            _ => Decision::Ask,
        },
        Risk::Destructive => Decision::Ask,
    }
}

/// Like [`decide`], but the documentation surface always skips the confirmation.
pub fn decide_call(mode: Mode, surface: Surface, risk: Risk, facts: Facts) -> Decision {
    if surface == Surface::Docs {
        return Decision::Auto;
    }
    decide(mode, risk, facts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::config::MAX_ROWS;

    fn args(s: &str) -> Json {
        crate::query::json::parse(s).unwrap()
    }

    #[test]
    fn katalog_ist_eindeutig_und_vollstaendig_verdrahtet() {
        let mut seen = Vec::new();
        for t in TOOLS {
            assert!(!seen.contains(&t.name), "duplicate: {}", t.name);
            seen.push(t.name);
            assert!(!t.desc.is_empty(), "{} without a description", t.name);
            assert!(!t.desc.contains("Du "), "{}: prompt language is English", t.name);
        }
        assert!(TOOLS.len() >= 24, "catalog too small: {}", TOOLS.len());
        for s in [Surface::Ui, Surface::Db, Surface::Docs] {
            assert!(!names_for(s).is_empty(), "{s:?} without tools");
        }
    }

    #[test]
    fn schema_json_ist_gueltig_und_deckt_den_katalog() {
        let s = schema_json();
        let j = crate::query::json::parse(&s).unwrap();
        let arr = j.as_arr().unwrap();
        assert_eq!(arr.len(), TOOLS.len());
        for t in arr {
            let f = t.get("function").unwrap();
            assert!(spec(f.get("name").unwrap().as_str().unwrap()).is_some());
            assert_eq!(f.get("parameters").unwrap().get("type").unwrap().as_str(), Some("object"));
        }
    }

    #[test]
    fn validierung_lehnt_unbekannte_und_falsch_typisierte_argumente_ab() {
        assert!(validate("view_focus", &args(r#"{"id":1}"#)).is_ok());
        assert!(validate("view_focus", &args(r#"{"id":1,"shell":"rm -rf /"}"#)).is_err());
        assert!(validate("view_focus", &args(r#"{"id":"1"}"#)).is_err());
        assert!(validate("view_focus", &args(r#"{}"#)).is_err());
        assert!(validate("view_stats", &args(r#"{}"#)).is_ok());
        assert!(validate("view_stats", &Json::Null).is_ok(), "no required fields");
        assert!(validate("gibtsnicht", &args(r#"{}"#)).is_err());
        assert!(check_tool("shell").is_err());
    }

    #[test]
    fn find_nodes_bindet_werte_als_parameter() {
        let p = gql_for(
            "find_nodes",
            &args(r#"{"label":"Person","where":[{"prop":"name","op":"=","value":"Ada'} DROP"}],"limit":7}"#),
        )
        .unwrap();
        assert_eq!(p.gql, "MATCH (n:Person) WHERE n.name = $p0 RETURN n LIMIT $limit");
        assert!(
            !p.gql.contains("Ada") && !p.gql.contains("DROP"),
            "value must not appear in the statement: {}",
            p.gql
        );
        assert_eq!(p.params[0], ("p0".to_string(), Value::Str("Ada'} DROP".to_string())));
        assert_eq!(p.params[1], ("limit".to_string(), Value::Int(7)));
    }

    #[test]
    fn find_nodes_lehnt_label_property_und_operator_injection_ab() {
        assert!(gql_for("find_nodes", &args(r#"{"label":"Person) DETACH DELETE (n"}"#)).is_err());
        assert!(gql_for("find_nodes", &args(r#"{"where":[{"prop":"a b","value":1}]}"#)).is_err());
        assert!(gql_for("find_nodes", &args(r#"{"where":[{"prop":"x","op":"OR 1=1","value":1}]}"#)).is_err());
        // Limits are clamped instead of passed through
        let p = gql_for("find_nodes", &args(r#"{"limit":999999}"#)).unwrap();
        assert_eq!(p.params.last().unwrap(), &("limit".to_string(), Value::Int(MAX_ROWS as i64)));
    }

    #[test]
    fn neighbors_richtungen_und_typen() {
        assert_eq!(
            gql_for("neighbors", &args(r#"{"id":42}"#)).unwrap().gql,
            "MATCH (a)-[r]-(b) WHERE id(a) = $id RETURN r, b LIMIT $limit"
        );
        assert_eq!(
            gql_for("neighbors", &args(r#"{"id":42,"direction":"out"}"#)).unwrap().gql,
            "MATCH (a)-[r]->(b) WHERE id(a) = $id RETURN r, b LIMIT $limit"
        );
        let p = gql_for("neighbors", &args(r#"{"id":42,"types":["KNOWS","WORKS_AT"]}"#)).unwrap();
        assert_eq!(p.gql, "MATCH (a)-[r]-(b) WHERE id(a) = $id AND type(r) IN $types RETURN r, b LIMIT $limit");
        assert_eq!(
            p.params[0],
            ("types".to_string(), Value::StrList(vec!["KNOWS".into(), "WORKS_AT".into()]))
        );
        assert!(gql_for("neighbors", &args(r#"{"id":1,"types":["a]->(b) DETACH DELETE (b"]}"#)).is_err());
        assert!(gql_for("neighbors", &args(r#"{"direction":"sideways","id":1}"#)).is_err());
        assert!(gql_for("neighbors", &args(r#"{}"#)).is_err());
        assert!(gql_for("run_gql", &args(r#"{"gql":"MATCH (n) RETURN n"}"#)).is_err());
    }

    #[test]
    fn query_text_grenzen() {
        assert!(check_query_text("MATCH (n) RETURN n").is_ok());
        assert!(check_query_text("").is_err());
        assert!(check_query_text("MATCH (n) RETURN n; MATCH (m) RETURN m").is_err());
        assert!(check_query_text("MATCH (n) RETURN ';'").is_ok(), "semicolon inside a string is allowed");
        assert!(check_query_text(&"x".repeat(MAX_QUERY_BYTES + 1)).is_err());
    }

    #[test]
    fn risiko_wird_durch_mitgebrachten_text_angehoben() {
        assert_eq!(risk_of("run_gql", &args(r#"{"gql":"MATCH (n) RETURN n"}"#)), Risk::Read);
        assert_eq!(risk_of("run_gql", &args(r#"{"gql":"MATCH (n) SET n.x = 1"}"#)), Risk::GraphMutation);
        assert_eq!(
            risk_of("run_gql", &args(r#"{"gql":"MATCH (n) DETACH DELETE n"}"#)),
            Risk::Destructive
        );
        assert_eq!(risk_of("view_focus", &args(r#"{"id":1}"#)), Risk::UiMutation);
        assert_eq!(risk_of("gibtsnicht", &args("{}")), Risk::Destructive, "unknown = strictest level");
    }

    #[test]
    fn schreibrecht_haengt_am_werkzeug_und_am_statement() {
        // Read: no write approval needed
        assert!(!is_write_call("graph_stats", &args("{}")));
        assert!(!is_write_call("find_nodes", &args(r#"{"label":"concept"}"#)));
        assert!(!is_write_call("run_gql", &args(r#"{"gql":"MATCH (n) RETURN n LIMIT 5"}"#)));
        // Mutation: write approval needed, even if the tool itself only declares "read"
        assert!(is_write_call("run_gql", &args(r#"{"gql":"CREATE (n:Person {name:'a'})"}"#)));
        assert!(is_write_call("run_gql", &args(r#"{"gql":"MATCH (n) SET n.x = 1"}"#)));
        assert!(is_write_call("run_gql", &args(r#"{"gql":"MATCH (n) DETACH DELETE n"}"#)));
        // View and docs never write to the DB
        assert!(!is_write_call("view_focus", &args(r#"{"id":1}"#)));
        assert!(!is_write_call("docs_get", &args(r#"{"chapter":"api-reference"}"#)));
        // Unknown tool is not a write-approval question, but 403 (check_tool)
        assert!(!is_write_call("gibtsnicht", &args("{}")));
    }

    #[test]
    fn die_vier_modi_verhalten_sich_wie_beschrieben() {
        use Decision::{Ask, Auto};
        let f = Facts { rows: 1 };
        // Ask asks for everything except documentation
        assert_eq!(decide_call(Mode::Ask, Surface::Db, Risk::Read, f), Ask);
        assert_eq!(decide_call(Mode::Ask, Surface::Ui, Risk::UiMutation, f), Ask);
        assert_eq!(decide_call(Mode::Ask, Surface::Docs, Risk::Read, f), Auto, "Doku laeuft immer");
        // Accept edits: reading and view run
        assert_eq!(decide_call(Mode::AcceptEdits, Surface::Db, Risk::Read, f), Auto);
        assert_eq!(decide_call(Mode::AcceptEdits, Surface::Ui, Risk::UiMutation, f), Ask);
        // Smart approve: UI runs, graph up to the threshold
        assert_eq!(decide_call(Mode::SmartApprove, Surface::Ui, Risk::UiMutation, f), Auto);
        assert_eq!(decide_call(Mode::SmartApprove, Surface::Db, Risk::GraphMutation, f), Auto);
        assert_eq!(
            decide_call(Mode::SmartApprove, Surface::Db, Risk::GraphMutation, Facts { rows: SMART_APPROVE_ROWS + 1 }),
            Ask
        );
        assert_eq!(decide_call(Mode::SmartApprove, Surface::Db, Risk::Destructive, f), Ask);
        // Auto approve: everything except destructive
        assert_eq!(decide_call(Mode::AutoApprove, Surface::Db, Risk::GraphMutation, f), Auto);
        assert_eq!(decide_call(Mode::AutoApprove, Surface::Db, Risk::Destructive, f), Ask);
    }
}
