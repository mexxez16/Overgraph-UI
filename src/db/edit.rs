//! Node/Edge editing (Plan 6-a): edit operations as GQL with undo GQL.
//! Pure builders (testable everywhere) + host tests against the real engine with rollback.
//!
//! Dialect (upstream overgraph): CREATE requires `elementKey` in the property map;
//! id(n)/id(r) returns internal IDs; DETACH DELETE for Nodes; SET/REMOVE for properties.

/// String literal for GQL (single quotes, escaping: ' -> \\' and \\ -> \\\\).
pub fn gql_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// Property map for CREATE: `elementKey: 'k', name: 'v', n: 42`.
/// `raw` = false -> string literal; raw = true -> value taken over 1:1 (number/bool).
pub fn props_map(props: &[(String, String, bool)], key: &str) -> String {
    let mut parts: Vec<String> = vec![format!("elementKey: {}", gql_str(key))];
    for (k, v, raw) in props {
        let val = if *raw { v.clone() } else { gql_str(v) };
        parts.push(format!("{k}: {val}"));
    }
    format!("{{{}}}", parts.join(", "))
}

/// CREATE node. Empty labels -> without a label.
pub fn create_node_gql(labels: &[String], props: &[(String, String, bool)], key: &str) -> String {
    let ls = if labels.is_empty() {
        String::new()
    } else {
        labels.iter().map(|l| format!(":{}", sanitize_label(l))).collect::<Vec<_>>().join("")
    };
    format!("CREATE (n{ls} {}) RETURN id(n)", props_map(props, key))
}

/// Delete a Node by internal ID (including Edges).
pub fn delete_node_gql(id: u64) -> String {
    format!("MATCH (n) WHERE id(n) = {id} DETACH DELETE n")
}

/// Delete an Edge by internal ID.
pub fn delete_edge_gql(id: u64) -> String {
    format!("MATCH ()-[r]->() WHERE id(r) = {id} DELETE r")
}

/// Set/remove properties: `MATCH (n) WHERE id(n)=5 SET n.a='x', n.b=1 REMOVE n.c`.
pub fn set_props_gql(id: u64, set: &[(String, String, bool)], remove: &[String]) -> String {
    let mut s = format!("MATCH (n) WHERE id(n) = {id}");
    if !set.is_empty() {
        let items = set
            .iter()
            .map(|(k, v, raw)| {
                let val = if *raw { v.clone() } else { gql_str(v) };
                format!("n.{k} = {val}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        s.push_str(&format!(" SET {items}"));
    }
    if !remove.is_empty() {
        let items = remove.iter().map(|k| format!("n.{k}")).collect::<Vec<_>>().join(", ");
        s.push_str(&format!(" REMOVE {items}"));
    }
    s
}

/// Set/remove properties of an Edge (Round 14 — editing in the Edge popup):
/// `MATCH ()-[r]->() WHERE id(r)=7 SET r.a='x' REMOVE r.b`.
pub fn set_edge_props_gql(id: u64, set: &[(String, String, bool)], remove: &[String]) -> String {
    let mut s = format!("MATCH ()-[r]->() WHERE id(r) = {id}");
    if !set.is_empty() {
        let items = set
            .iter()
            .map(|(k, v, raw)| {
                let val = if *raw { v.clone() } else { gql_str(v) };
                format!("r.{k} = {val}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        s.push_str(&format!(" SET {items}"));
    }
    if !remove.is_empty() {
        let items = remove.iter().map(|k| format!("r.{k}")).collect::<Vec<_>>().join(", ");
        s.push_str(&format!(" REMOVE {items}"));
    }
    s
}

/// Property map for Edges — WITHOUT elementKey (only Nodes may have an elementKey).
pub fn edge_props_map(props: &[(String, String, bool)]) -> String {
    let parts: Vec<String> = props
        .iter()
        .map(|(k, v, raw)| {
            let val = if *raw { v.clone() } else { gql_str(v) };
            format!("{k}: {val}")
        })
        .collect();
    if parts.is_empty() {
        "{}".into()
    } else {
        format!("{{{}}}", parts.join(", "))
    }
}

/// Create an Edge (endpoints by internal ID). Edges have no elementKey — identity via id(r).
pub fn create_edge_gql(from_id: u64, to_id: u64, label: &str, props: &[(String, String, bool)], _key: &str) -> String {
    format!(
        "MATCH (a) WHERE id(a) = {from_id} MATCH (b) WHERE id(b) = {to_id} CREATE (a)-[r:{} {}]->(b) RETURN id(r)",
        sanitize_label(label),
        edge_props_map(props)
    )
}

/// Sanitize a label/type for GQL — mirrored from the engine lexer (is_ident_start = '_' or ASCII-alpha).
pub fn sanitize_label(l: &str) -> String {
    let mut out = String::with_capacity(l.len());
    for (i, c) in l.chars().enumerate() {
        let ok = if i == 0 {
            c == '_' || c.is_ascii_alphabetic()
        } else {
            c == '_' || c.is_ascii_alphanumeric()
        };
        out.push(if ok { c } else { '_' });
    }
    if out.is_empty() {
        "_".into()
    } else {
        out
    }
}

/// Validate a property key as a GQL ident (SET/REMOVE do not allow quoted keys).
pub fn is_valid_prop_key(k: &str) -> bool {
    let mut it = k.chars();
    match it.next() {
        Some(c) if c == '_' || c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    it.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

/// Snapshot of a node (for undo after DELETE).
#[derive(Clone, Debug, PartialEq)]
pub struct NodeSnap {
    pub id: u64,
    pub key: String,
    pub labels: Vec<String>,
    /// (key, value, raw) — value as raw GQL literal text when raw=true
    pub props: Vec<(String, String, bool)>,
    /// Incident Edges (for undo after DETACH DELETE — F4)
    pub edges: Vec<EdgeSnap>,
}

/// Snapshot of an Edge (for undo after DELETE/Rewire).
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeSnap {
    pub id: u64,
    pub from: u64,
    pub to: u64,
    pub label: String,
    pub key: String,
    pub props: Vec<(String, String, bool)>,
}

/// An edit operation: forward GQL + undo GQL (rollback).
#[derive(Clone, Debug, PartialEq)]
pub enum EditOp {
    CreateNode { labels: Vec<String>, props: Vec<(String, String, bool)>, key: String },
    DeleteNode { snap: NodeSnap },
    SetProps { id: u64, set: Vec<(String, String, bool)>, remove: Vec<String>, old: Vec<(String, String, bool)> },
    CreateEdge { from: u64, to: u64, label: String, props: Vec<(String, String, bool)>, key: String },
    DeleteEdge { snap: EdgeSnap },
    RewireEdge { snap: EdgeSnap, new_from: u64, new_to: u64 },
    SetEdgeProps { id: u64, set: Vec<(String, String, bool)>, remove: Vec<String>, old: Vec<(String, String, bool)> },
}

impl EditOp {
    /// Forward statements (mutation). Rewire is TWO statements — the engine
    /// does not allow read-after-write clauses in one statement.
    pub fn statements(&self) -> Vec<String> {
        match self {
            EditOp::CreateNode { labels, props, key } => vec![create_node_gql(labels, props, key)],
            EditOp::DeleteNode { snap } => vec![delete_node_gql(snap.id)],
            EditOp::SetProps { id, set, remove, .. } => vec![set_props_gql(*id, set, remove)],
            EditOp::CreateEdge { from, to, label, props, key } => vec![create_edge_gql(*from, *to, label, props, key)],
            EditOp::SetEdgeProps { id, set, remove, .. } => vec![set_edge_props_gql(*id, set, remove)],
            EditOp::DeleteEdge { snap } => vec![delete_edge_gql(snap.id)],
            EditOp::RewireEdge { snap, new_from, new_to, .. } => vec![
                delete_edge_gql(snap.id),
                create_edge_gql(*new_from, *new_to, &snap.label, &snap.props, &snap.key),
            ],
        }
    }

    /// Undo statements (rollback). CreateNode/CreateEdge return empty — there the
    /// caller knows the new ID from RETURN and pushes delete_node_gql/delete_edge_gql (F1).
    pub fn undo_statements(&self) -> Vec<String> {
        match self {
            EditOp::CreateNode { .. } | EditOp::CreateEdge { .. } => Vec::new(),
            EditOp::DeleteNode { snap } => {
                // Re-create of the node + its (by DETACH DELETE removed) Edges (F4/F10)
                let mut props: Vec<(String, String, bool)> =
                    snap.props.iter().filter(|(k, _, _)| k != "elementKey").cloned().collect();
                let key = if !snap.key.is_empty() {
                    snap.key.clone()
                } else {
                    snap.props
                        .iter()
                        .find(|(k, _, _)| k == "key")
                        .map(|(_, v, _)| v.clone())
                        .unwrap_or_else(|| format!("restored-{}", snap.id))
                };
                props.push(("elementKey".into(), key.clone(), false));
                let mut out = vec![create_node_gql(&snap.labels, &props, &key)];
                for e in &snap.edges {
                    out.push(create_edge_gql(e.from, e.to, &e.label, &e.props, &e.key));
                }
                out
            }
            EditOp::SetProps { id, old, set, .. } => {
                let remove: Vec<String> = set
                    .iter()
                    .filter(|(k, _, _)| !old.iter().any(|(ok, _, _)| ok == k))
                    .map(|(k, _, _)| k.clone())
                    .collect();
                vec![set_props_gql(*id, old, &remove)]
            }
            EditOp::DeleteEdge { snap } => vec![create_edge_gql(snap.from, snap.to, &snap.label, &snap.props, &snap.key)],
            EditOp::RewireEdge { snap, .. } => vec![create_edge_gql(snap.from, snap.to, &snap.label, &snap.props, &snap.key)],
            EditOp::SetEdgeProps { id, old, set, .. } => {
                let remove: Vec<String> = set
                    .iter()
                    .filter(|(k, _, _)| !old.iter().any(|(ok, _, _)| ok == k))
                    .map(|(k, _, _)| k.clone())
                    .collect();
                vec![set_edge_props_gql(*id, old, &remove)]
            }
        }
    }
}

/// Delete a Node by elementKey (more undo-safe than id, since the id is newly assigned after a re-create).
pub fn delete_node_by_key_gql(key: &str) -> String {
    format!("MATCH (n) WHERE elementKey(n) = {} DETACH DELETE n", gql_str(key))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use overgraph::{DatabaseEngine, DbOptions, GqlExecutionOptions, GqlParams};

    fn open_tmp(tag: &str) -> (DatabaseEngine, std::path::PathBuf) {
        let _guard = crate::ENGINE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("ogui-edit-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let engine = DatabaseEngine::open(
            &dir,
            &DbOptions { create_if_missing: true, ..Default::default() },
        )
        .unwrap();
        (engine, dir)
    }

    fn exec(engine: &DatabaseEngine, sql: &str) -> overgraph::GqlExecutionResult {
        engine
            .execute_gql(sql, &GqlParams::new(), &GqlExecutionOptions { allow_full_scan: true, ..Default::default() })
            .unwrap_or_else(|e| panic!("gql failed: {sql} -> {e}"))
    }

    fn count(engine: &DatabaseEngine, sql: &str) -> i64 {
        let r = exec(engine, sql);
        match &r.rows[0].values[0] {
            overgraph::GqlValue::Int(i) => *i,
            overgraph::GqlValue::UInt(u) => *u as i64,
            other => panic!("expected int, got {other:?} in {sql}"),
        }
    }

    fn gql_id(engine: &DatabaseEngine, sql: &str) -> u64 {
        match &exec(engine, sql).rows[0].values[0] {
            overgraph::GqlValue::Int(i) => *i as u64,
            overgraph::GqlValue::UInt(u) => *u,
            other => panic!("expected id, got {other:?} in {sql}"),
        }
    }

    fn node_id(engine: &DatabaseEngine, key: &str) -> u64 {
        gql_id(engine, &format!("MATCH (n) WHERE elementKey(n) = '{}' RETURN id(n) AS i", key.replace('\'', "\\'")))
    }

    fn edge_id(engine: &DatabaseEngine, label: &str) -> u64 {
        gql_id(engine, &format!("MATCH ()-[r:{label}]->() RETURN id(r) AS i"))
    }

    fn exec_op(engine: &DatabaseEngine, op: &EditOp) {
        for st in op.statements() {
            exec(engine, &st);
        }
    }

    #[test]
    fn gql_builders_sanitize_and_escape() {
        assert_eq!(gql_str("a'b\\c"), "'a\\'b\\\\c'");
        assert_eq!(sanitize_label("My Label!"), "My_Label_");
        assert_eq!(sanitize_label("9lives"), "_lives"); // engine: an ident must start with _/ASCII-alpha
        assert_eq!(sanitize_label("Büro"), "B_ro");
        assert!(is_valid_prop_key("name_2"));
        assert!(!is_valid_prop_key("my key"));
        assert!(!is_valid_prop_key("2x"));
        let g = create_node_gql(&["Person".into()], &[("name".into(), "O'Neil".into(), false), ("age".into(), "42".into(), true)], "p1");
        assert_eq!(g, "CREATE (n:Person {elementKey: 'p1', name: 'O\\'Neil', age: 42}) RETURN id(n)");
        assert!(set_props_gql(7, &[("x".into(), "1".into(), true)], &["y".into()]).contains("SET n.x = 1 REMOVE n.y"));
    }

    #[test]
    fn edit_create_delete_undo_against_real_engine() {
        let (engine, dir) = open_tmp("basic");
        // Create
        let op = EditOp::CreateNode {
            labels: vec!["Person".into()],
            props: vec![("name".into(), "Ada".into(), false)],
            key: "ada".into(),
        };
        exec_op(&engine, &op);
        assert_eq!(engine.node_count().unwrap(), 1);
        assert_eq!(count(&engine, "MATCH (n:Person) RETURN count(n) AS c"), 1);
        // Snapshot + Delete + Undo
        let snap = NodeSnap {
            id: 1,
            key: "ada".into(),
            labels: vec!["Person".into()],
            props: vec![("name".into(), "Ada".into(), false)],
            edges: vec![],
        };
        let del = EditOp::DeleteNode { snap: snap.clone() };
        exec_op(&engine, &del);
        assert_eq!(engine.node_count().unwrap(), 0);
        for u in del.undo_statements() { exec(&engine, &u); }
        assert_eq!(engine.node_count().unwrap(), 1);
        assert_eq!(count(&engine, "MATCH (n:Person {elementKey: 'ada'}) RETURN count(n) AS c"), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_edge_props_gql_builds_set_and_remove() {
        let gql = set_edge_props_gql(7, &[("weight".into(), "2".into(), true), ("note".into(), "x".into(), false)], &["old".into()]);
        assert_eq!(gql, "MATCH ()-[r]->() WHERE id(r) = 7 SET r.weight = 2, r.note = 'x' REMOVE r.old");
        // Only REMOVE
        assert_eq!(set_edge_props_gql(3, &[], &["a".into(), "b".into()]), "MATCH ()-[r]->() WHERE id(r) = 3 REMOVE r.a, r.b");
    }

    #[test]
    fn edit_set_props_and_undo_restores_old_values() {
        let (engine, dir) = open_tmp("props");
        exec(&engine, &create_node_gql(&["Person".into()], &[("name".into(), "Ada".into(), false), ("age".into(), "36".into(), true)], "ada"));
        let id = node_id(&engine, "ada");
        let op = EditOp::SetProps {
            id,
            set: vec![("age".into(), "37".into(), true), ("city".into(), "Paris".into(), false)],
            remove: vec!["name".into()],
            old: vec![
                ("name".into(), "Ada".into(), false),
                ("age".into(), "36".into(), true),
            ],
        };
        exec_op(&engine, &op);
        let r = exec(&engine, "MATCH (n:Person {elementKey:'ada'}) RETURN n.age AS a, n.city AS c, n.name AS nm");
        assert!(matches!(r.rows[0].values[0], overgraph::GqlValue::Int(37) | overgraph::GqlValue::UInt(37)), "age=37: {:?}", r.rows[0].values[0]);
        assert!(matches!(&r.rows[0].values[1], overgraph::GqlValue::String(v) if v == "Paris"));
        assert!(matches!(r.rows[0].values[2], overgraph::GqlValue::Null), "name entfernt: {:?}", r.rows[0].values[2]);
        // Undo: name back, age=36, city removed
        for u in op.undo_statements() { exec(&engine, &u); }
        let r = exec(&engine, "MATCH (n:Person {elementKey:'ada'}) RETURN n.age AS a, n.city AS c, n.name AS nm");
        assert!(matches!(r.rows[0].values[0], overgraph::GqlValue::Int(36) | overgraph::GqlValue::UInt(36)));
        assert!(matches!(r.rows[0].values[1], overgraph::GqlValue::Null), "city weg: {:?}", r.rows[0].values[1]);
        assert!(matches!(&r.rows[0].values[2], overgraph::GqlValue::String(v) if v == "Ada"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edit_edge_create_delete_rewire_undo_against_real_engine() {
        let (engine, dir) = open_tmp("edges");
        exec(&engine, &create_node_gql(&["A".into()], &[], "a"));
        exec(&engine, &create_node_gql(&["B".into()], &[], "b"));
        let (a, b) = (node_id(&engine, "a"), node_id(&engine, "b"));
        let op = EditOp::CreateEdge { from: a, to: b, label: "KNOWS".into(), props: vec![], key: "e1".into() };
        exec_op(&engine, &op);
        assert_eq!(engine.edge_count().unwrap(), 1);
        let snap = EdgeSnap { id: edge_id(&engine, "KNOWS"), from: a, to: b, label: "KNOWS".into(), key: "e1".into(), props: vec![] };
        // Delete + Undo
        let del = EditOp::DeleteEdge { snap: snap.clone() };
        exec_op(&engine, &del);
        assert_eq!(engine.edge_count().unwrap(), 0);
        for u in del.undo_statements() { exec(&engine, &u); }
        assert_eq!(engine.edge_count().unwrap(), 1);
        // Rewire (old Edge -> from b to c) + Undo
        exec(&engine, &create_node_gql(&["C".into()], &[], "c"));
        let c = node_id(&engine, "c");
        // after the Undo the re-created Edge has a new ID
        let snap2 = EdgeSnap { id: edge_id(&engine, "KNOWS"), ..snap };
        let rewire = EditOp::RewireEdge { snap: snap2, new_from: b, new_to: c };
        exec_op(&engine, &rewire);
        assert_eq!(engine.edge_count().unwrap(), 1);
        assert_eq!(count(&engine, &format!("MATCH (x)-[r:KNOWS]->(y) WHERE id(x)={b} AND id(y)={c} RETURN count(r) AS c")), 1);
        for u in rewire.undo_statements() { exec(&engine, &u); }
        assert_eq!(count(&engine, &format!("MATCH (x)-[r:KNOWS]->(y) WHERE id(x)={a} AND id(y)={b} RETURN count(r) AS c")), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
