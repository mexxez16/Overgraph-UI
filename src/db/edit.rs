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
/// The elementKey is mirrored as a `key` property (project convention, same as the JSON
/// import): the sidecar node JSON does not carry elementKey itself, and the graph loader
/// reads node keys from props.key — without the mirror UI-created nodes would be
/// key-less in the graph (search, popups, delete/undo identity).
pub fn props_map(props: &[(String, String, bool)], key: &str) -> String {
    let mut parts: Vec<String> = vec![format!("elementKey: {}", gql_str(key))];
    if !key.is_empty() && !props.iter().any(|(k, _, _)| k == "key") {
        parts.push(format!("key: {}", gql_str(key)));
    }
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

/// Endpoint reference for edge creation: internal id (valid while the node exists) or
/// label+elementKey (stable across re-creates — required for undo/redo chains, because a
/// re-created node gets a new internal id). The engine enforces elementKey uniqueness per
/// (label, key) only, so a labeled key match is unambiguous while a label-less one is not.
#[derive(Clone, Debug, PartialEq)]
pub enum EndRef {
    Id(u64),
    Key { label: String, key: String },
}

fn endpoint_match(var: &str, end: &EndRef) -> String {
    match end {
        EndRef::Id(id) => format!("MATCH ({var}) WHERE id({var}) = {id}"),
        EndRef::Key { label, key } => format!(
            "MATCH ({var}:{}) WHERE elementKey({var}) = {}",
            sanitize_label(label),
            gql_str(key)
        ),
    }
}

/// Create an Edge with flexible endpoint refs. A non-empty `key` is written as the
/// `_ogui_key` property (unless already present in props) — edges have no elementKey in
/// this engine, so this property is their stable identity for undo/redo chains.
pub fn create_edge_gql_ref(from: &EndRef, to: &EndRef, label: &str, props: &[(String, String, bool)], key: &str) -> String {
    let mut props = props.to_vec();
    if !key.is_empty() && !props.iter().any(|(k, _, _)| k == "_ogui_key") {
        props.push(("_ogui_key".into(), key.to_string(), false));
    }
    format!(
        "{} {} CREATE (a)-[r:{} {}]->(b) RETURN id(r)",
        endpoint_match("a", from),
        endpoint_match("b", to),
        sanitize_label(label),
        edge_props_map(&props)
    )
}

/// Create an Edge (endpoints by internal ID).
pub fn create_edge_gql(from_id: u64, to_id: u64, label: &str, props: &[(String, String, bool)], key: &str) -> String {
    create_edge_gql_ref(&EndRef::Id(from_id), &EndRef::Id(to_id), label, props, key)
}

/// Delete an Edge by its `_ogui_key` property (stable across re-creates).
pub fn delete_edge_by_ogui_key_gql(key: &str) -> String {
    format!("MATCH ()-[r]->() WHERE r._ogui_key = {} DELETE r", gql_str(key))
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
                // Re-create of the node + its (by DETACH DELETE removed) Edges (F4/F10).
                // The re-created node gets a NEW internal id — incident edges must reference
                // it by label+elementKey (stable), the untouched neighbour by its id.
                // (Review fix: previously id-based for both endpoints — the restored edges
                // matched the stale id, found nothing and were silently lost.)
                let props: Vec<(String, String, bool)> =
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
                let self_ref = match snap.labels.first() {
                    Some(l) if !key.is_empty() => EndRef::Key { label: l.clone(), key: key.clone() },
                    _ => EndRef::Id(snap.id),
                };
                let mut out = vec![create_node_gql(&snap.labels, &props, &key)];
                for e in &snap.edges {
                    let from = if e.from == snap.id { self_ref.clone() } else { EndRef::Id(e.from) };
                    let to = if e.to == snap.id { self_ref.clone() } else { EndRef::Id(e.to) };
                    out.push(create_edge_gql_ref(&from, &to, &e.label, &e.props, &e.key));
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

    /// Statements that re-apply this op LATER (stored as the redo side of an undo entry).
    /// Unlike `statements()` they must still be valid after an undo re-created the
    /// affected entities with new internal ids — hence label+key based where a stable
    /// identity exists, id-based otherwise. (Review fix: previously the redo side was a
    /// plain copy of `statements()` — after an undo/redo cycle the ids were stale and the
    /// redo silently matched nothing.)
    pub fn redo_statements(&self) -> Vec<String> {
        match self {
            EditOp::DeleteNode { snap } => match snap.labels.first() {
                Some(l) if !snap.key.is_empty() => vec![delete_node_by_key_gql(l, &snap.key)],
                _ => self.statements(),
            },
            EditOp::DeleteEdge { snap } => match snap.props.iter().find(|(k, _, _)| k == "_ogui_key") {
                Some((_, v, _)) => vec![delete_edge_by_ogui_key_gql(v)],
                None => self.statements(),
            },
            _ => self.statements(),
        }
    }
}

/// Delete a Node by label+elementKey (more undo-safe than id, since the id is newly
/// assigned after a re-create). The label is required: the engine enforces elementKey
/// uniqueness per (label, key) only, so a label-less key match can hit several nodes.
pub fn delete_node_by_key_gql(label: &str, key: &str) -> String {
    format!(
        "MATCH (n:{}) WHERE elementKey(n) = {} DETACH DELETE n",
        sanitize_label(label),
        gql_str(key)
    )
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
        assert_eq!(sanitize_label("Büro"), "B_ro"); // noqa:german -- umlaut sanitization test data
        assert!(is_valid_prop_key("name_2"));
        assert!(!is_valid_prop_key("my key"));
        assert!(!is_valid_prop_key("2x"));
        let g = create_node_gql(&["Person".into()], &[("name".into(), "O'Neil".into(), false), ("age".into(), "42".into(), true)], "p1");
        assert_eq!(g, "CREATE (n:Person {elementKey: 'p1', key: 'p1', name: 'O\\'Neil', age: 42}) RETURN id(n)");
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
        assert!(matches!(r.rows[0].values[2], overgraph::GqlValue::Null), "name removed: {:?}", r.rows[0].values[2]);
        // Undo: name back, age=36, city removed
        for u in op.undo_statements() { exec(&engine, &u); }
        let r = exec(&engine, "MATCH (n:Person {elementKey:'ada'}) RETURN n.age AS a, n.city AS c, n.name AS nm");
        assert!(matches!(r.rows[0].values[0], overgraph::GqlValue::Int(36) | overgraph::GqlValue::UInt(36)));
        assert!(matches!(r.rows[0].values[1], overgraph::GqlValue::Null), "city removed: {:?}", r.rows[0].values[1]);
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

    #[test]
    fn delete_node_undo_restores_incident_edges_by_key() {
        // Review fix #1: the re-created node gets a NEW internal id — the incident edge
        // restore must reference it by label+elementKey, not by the stale id.
        let (engine, dir) = open_tmp("delkey");
        exec(&engine, &create_node_gql(&["A".into()], &[], "a"));
        exec(&engine, &create_node_gql(&["B".into()], &[], "b"));
        let (a, b) = (node_id(&engine, "a"), node_id(&engine, "b"));
        exec(&engine, &create_edge_gql(a, b, "KNOWS", &[], "e-1"));
        let eid = edge_id(&engine, "KNOWS");
        let snap = NodeSnap {
            id: a,
            key: "a".into(),
            labels: vec!["A".into()],
            props: vec![],
            edges: vec![EdgeSnap { id: eid, from: a, to: b, label: "KNOWS".into(), key: "e-1".into(), props: vec![] }],
        };
        let del = EditOp::DeleteNode { snap };
        exec_op(&engine, &del);
        assert_eq!(engine.node_count().unwrap(), 1);
        assert_eq!(engine.edge_count().unwrap(), 0);
        for u in del.undo_statements() { exec(&engine, &u); }
        assert_eq!(engine.node_count().unwrap(), 2);
        assert_eq!(engine.edge_count().unwrap(), 1);
        // The restored edge must point at the RE-CREATED node (matched by key) — and the
        // re-created node must actually have a different internal id than the original.
        let a2 = node_id(&engine, "a");
        assert_ne!(a2, a, "re-created node should have a new internal id");
        assert_eq!(count(&engine, "MATCH (x:A)-[r:KNOWS]->(y:B) RETURN count(r) AS c"), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn create_undo_redo_cycle_is_stable() {
        // Review fix #2: undo/redo chains must not depend on internal ids that change
        // on every re-create.
        let (engine, dir) = open_tmp("cycle");
        let create = create_node_gql(&["Person".into()], &[], "ada");
        exec(&engine, &create);
        assert_eq!(engine.node_count().unwrap(), 1);
        exec(&engine, &delete_node_by_key_gql("Person", "ada"));
        assert_eq!(engine.node_count().unwrap(), 0);
        exec(&engine, &create); // redo — new internal id, same key
        assert_eq!(engine.node_count().unwrap(), 1);
        exec(&engine, &delete_node_by_key_gql("Person", "ada")); // second undo still works
        assert_eq!(engine.node_count().unwrap(), 0);
        // redo_statements of a delete must be label+key based (not the stale id)
        let snap = NodeSnap { id: 1, key: "ada".into(), labels: vec!["Person".into()], props: vec![], edges: vec![] };
        let redo = EditOp::DeleteNode { snap }.redo_statements();
        assert_eq!(redo.len(), 1);
        assert!(redo[0].contains("MATCH (n:Person) WHERE elementKey(n) = 'ada' DETACH DELETE n"), "{}", redo[0]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edge_ogui_key_cycle_is_stable() {
        // Review fix #2 for edges: the UI key is written as _ogui_key property and serves
        // as stable identity across re-creates.
        let (engine, dir) = open_tmp("ekey");
        exec(&engine, &create_node_gql(&["A".into()], &[], "a"));
        exec(&engine, &create_node_gql(&["B".into()], &[], "b"));
        let (a, b) = (node_id(&engine, "a"), node_id(&engine, "b"));
        let create = create_edge_gql(a, b, "KNOWS", &[], "e-1");
        assert!(create.contains("_ogui_key: 'e-1'"), "{}", create);
        exec(&engine, &create);
        assert_eq!(engine.edge_count().unwrap(), 1);
        exec(&engine, &delete_edge_by_ogui_key_gql("e-1"));
        assert_eq!(engine.edge_count().unwrap(), 0);
        exec(&engine, &create); // redo — new id, same _ogui_key
        assert_eq!(engine.edge_count().unwrap(), 1);
        exec(&engine, &delete_edge_by_ogui_key_gql("e-1")); // second undo still works
        assert_eq!(engine.edge_count().unwrap(), 0);
        // redo_statements of an edge delete uses the _ogui_key when present
        let snap = EdgeSnap {
            id: 7,
            from: a,
            to: b,
            label: "KNOWS".into(),
            key: String::new(),
            props: vec![("_ogui_key".into(), "e-1".into(), false)],
        };
        let redo = EditOp::DeleteEdge { snap }.redo_statements();
        assert!(redo[0].contains("r._ogui_key = 'e-1'"), "{}", redo[0]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
