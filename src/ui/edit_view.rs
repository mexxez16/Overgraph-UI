//! Edit dialog in the graph (Plan 6-b): create/edit/delete Node, create Edge,
//! Undo stack per DB connection. Mutations run as EditOp (db::edit) via the RW handle.

use crate::db::edit::{self, EditOp, EdgeSnap, NodeSnap};
use crate::db::facade::DbHandle;
use crate::query::json::{self, Json};
use crate::view::canvas;
use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

thread_local! {
    /// Undo stack: (base_url, db_key, do_gqls, reverse_gqls) — F8: undo runs against the DB
    /// on which the edit happened. do_gqls runs when the entry is popped from THIS stack,
    /// reverse_gqls is what the opposite stack re-applies (roles swap on every transfer).
    static UNDO: RefCell<Vec<StackEntry>> = const { RefCell::new(Vec::new()) };
    /// Redo stack (toolbar review): same entry shape; every new edit clears it.
    static REDO: RefCell<Vec<StackEntry>> = const { RefCell::new(Vec::new()) };
    /// Edge mode: None | Some(None) (armed, source missing) | Some(Some(from_id))
    static EDGE_ARM: RefCell<Option<Option<u64>>> = const { RefCell::new(None) };
    static CURRENT_SNAP: RefCell<Option<Vec<(String, String, bool)>>> = const { RefCell::new(None) };
    static CURRENT_SNAP_KEY: RefCell<Option<String>> = const { RefCell::new(None) };
    /// currently edited Edge (Round 14 — for undo after DELETE)
    static CURRENT_EDGE: RefCell<Option<edit::EdgeSnap>> = const { RefCell::new(None) };
    /// Full node snapshot of the open dialog (review fix: the dialog delete keeps the
    /// incident edges so undo restores them — previously they were dropped).
    static CURRENT_FULL_SNAP: RefCell<Option<edit::NodeSnap>> = const { RefCell::new(None) };
    /// Two-stage toolbar delete (review fix #4): first click arms the current target,
    /// a second click within 5 s on the SAME target executes. Guards against deleting a
    /// stale selection left behind by a fruitless search.
    static DEL_ARM: RefCell<Option<(String, f64)>> = const { RefCell::new(None) };
}

type PropList = Vec<(String, String, bool)>;
type DialogState = (u64, Vec<String>, PropList, PropList);
/// Undo/redo stack entry (toolbar review): (base_url, db_key, do_gqls, reverse_gqls).
type StackEntry = (String, String, Vec<String>, Vec<String>);

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn el(id: &str) -> Option<web_sys::HtmlElement> {
    document().get_element_by_id(id).map(|e| e.unchecked_into::<web_sys::HtmlElement>())
}

fn status(t: &str) {
    if let Some(s) = el("edit-status") {
        s.set_text_content(Some(t));
    }
}

fn active_handle() -> Option<DbHandle> {
    crate::ui::SESSION.with(|s| s.borrow().active().cloned())
}

fn input_value(id: &str) -> String {
    document()
        .get_element_by_id(id)
        .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
        .map(|e| e.value())
        .unwrap_or_default()
}

pub fn wire() {
    if let Some(btn) = document().get_element_by_id("edit-mode-btn") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            if let Some((id, label, key)) = canvas::selected_node() {
                open_node_dialog(id, &label, &key);
            } else {
                status(&crate::i18n::t("first click a Node in the graph"));
            }
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(btn) = document().get_element_by_id("add-node-btn") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let label = input_value("edit-node-label");
            let key_in = input_value("edit-node-key");
            let key = if key_in.is_empty() {
                format!("ui-{}", js_sys::Date::now() as u64)
            } else {
                key_in
            };
            let op = EditOp::CreateNode {
                labels: if label.is_empty() { vec![] } else { vec![label] },
                props: vec![],
                key,
            };
            apply_op(op);
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(btn) = document().get_element_by_id("add-edge-btn") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            EDGE_ARM.with(|a| *a.borrow_mut() = Some(None));
            status(&format!("{}, {}", crate::i18n::t("click the source in the graph"), crate::i18n::t("then \"Choose source\"")));
            if let Some(b) = el("edge-src-btn") { b.set_hidden(false); }
            if let Some(b) = el("edge-dst-btn") { b.set_hidden(true); }
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(btn) = document().get_element_by_id("edge-src-btn") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            if let Some((id, _, _)) = canvas::selected_node() {
                EDGE_ARM.with(|a| *a.borrow_mut() = Some(Some(id)));
                status(&format!("{} {id} — {}", crate::i18n::t("source = node"), crate::i18n::t("click the target, then \"Choose target\"")));
                if let Some(b) = el("edge-src-btn") { b.set_hidden(true); }
                if let Some(b) = el("edge-dst-btn") { b.set_hidden(false); }
            } else {
                status(&crate::i18n::t("first click the source node"));
            }
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(btn) = document().get_element_by_id("edge-dst-btn") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let arm = EDGE_ARM.with(|a| *a.borrow());
            let Some(Some(from)) = arm else { status(&crate::i18n::t("choose a source first")); return };
            let Some((to, _, _)) = canvas::selected_node() else { status(&crate::i18n::t("first click the target node")); return };
            if from == to {
                status(&crate::i18n::t("source and target identical"));
                return;
            }
            let label = input_value("edit-edge-label");
            let label = if label.is_empty() { "RELATED".into() } else { label };
            let key = format!("ui-e-{}", js_sys::Date::now() as u64);
            EDGE_ARM.with(|a| *a.borrow_mut() = None);
            if let Some(b) = el("edge-src-btn") { b.set_hidden(true); }
            if let Some(b) = el("edge-dst-btn") { b.set_hidden(true); }
            let op = EditOp::CreateEdge { from, to, label, props: vec![], key };
            apply_op(op);
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(btn) = document().get_element_by_id("undo-btn") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            // Gate (Round 18) applies to edits too: peek, check, only then pop.
            let top = UNDO.with(|u| u.borrow().last().cloned());
            match top {
                Some((base_url, db_key, do_gqls, reverse_gqls)) => {
                    for g in &do_gqls {
                        if let Err(msg) = crate::db::gql_gate::check_readonly(g) {
                            status(&msg);
                            return;
                        }
                    }
                    UNDO.with(|u| u.borrow_mut().pop());
                    let handle = DbHandle::rw("undo", base_url.clone(), db_key.clone());
                    spawn_local(async move {
                        for g in &do_gqls {
                            if let Err(e) = handle.query(g).await {
                                status(&format!("{}: {e}", crate::i18n::t("Undo error")));
                                return;
                            }
                        }
                        // Toolbar review: a successful undo feeds the redo stack (roles swapped).
                        REDO.with(|r| r.borrow_mut().push((base_url, db_key, reverse_gqls, do_gqls)));
                        status(&crate::i18n::t("undo executed"));
                        crate::ui::query_view::rerun();
                        crate::ui::topbar::refresh_stats();
                    });
                }
                None => status(&crate::i18n::t("nothing to undo")),
            }
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Toolbar review: redo — mirror of undo, feeds the undo stack back (roles swapped).
    if let Some(btn) = document().get_element_by_id("redo-btn") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let top = REDO.with(|r| r.borrow().last().cloned());
            match top {
                Some((base_url, db_key, do_gqls, reverse_gqls)) => {
                    for g in &do_gqls {
                        if let Err(msg) = crate::db::gql_gate::check_readonly(g) {
                            status(&msg);
                            return;
                        }
                    }
                    REDO.with(|r| r.borrow_mut().pop());
                    let handle = DbHandle::rw("redo", base_url.clone(), db_key.clone());
                    spawn_local(async move {
                        for g in &do_gqls {
                            if let Err(e) = handle.query(g).await {
                                status(&format!("{}: {e}", crate::i18n::t("Redo error")));
                                return;
                            }
                        }
                        UNDO.with(|u| u.borrow_mut().push((base_url, db_key, reverse_gqls, do_gqls)));
                        status(&crate::i18n::t("redo executed"));
                        crate::ui::query_view::rerun();
                        crate::ui::topbar::refresh_stats();
                    });
                }
                None => status(&crate::i18n::t("nothing to redo")),
            }
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Toolbar review: delete the current selection (node or edge) directly from the toolbar.
    if let Some(btn) = document().get_element_by_id("del-btn") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| delete_selection()) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
}

/// Toolbar review: delete the current selection (node or edge) directly from the
/// toolbar, with a two-stage confirmation: the first click arms the target and shows
/// what would be deleted, a second click within 5 s on the same target executes.
pub fn delete_selection() {
    let tr = |s: &str| crate::i18n::t(s);
    let now = js_sys::Date::now();
    let target = if let Some((id, label, key)) = canvas::selected_node() {
        let desc = if key.is_empty() { format!("Node {id} ({label})") } else { format!("Node {id} ({key})") };
        Some((format!("n{id}"), desc))
    } else if let Some((eid, lbl, from, to, _)) = canvas::selected_edge_info() {
        Some((format!("e{eid}"), format!("Edge {eid} ({lbl}: {from} -> {to})")))
    } else {
        None
    };
    let Some((sig, desc)) = target else {
        DEL_ARM.with(|a| *a.borrow_mut() = None);
        status(&tr("first click a Node or an Edge in the graph"));
        return;
    };
    let confirmed = DEL_ARM.with(|a| {
        let mut arm = a.borrow_mut();
        match &*arm {
            Some((s, ts)) if *s == sig && now - *ts <= 5000.0 => {
                *arm = None;
                true
            }
            _ => {
                *arm = Some((sig, now));
                false
            }
        }
    });
    if !confirmed {
        status(&format!("{} {} — {}", tr("Delete"), desc, tr("click again to confirm")));
        return;
    }
    delete_selection_exec();
}

/// Execute the armed delete. Snaps are built from the loaded graph so undo restores
/// props and incident edges (the dialog delete passes no edges — this does better).
fn delete_selection_exec() {
    let tr = |s: &str| crate::i18n::t(s);
    if let Some((id, label, key)) = canvas::selected_node() {
        let Some(h) = active_handle() else {
            status(&tr("not connected"));
            return;
        };
        spawn_local(async move {
            // Fetch the true elementKey first: the sidecar node JSON does not carry it
            // and the graph loader only sees a mirrored "key" property — without this the
            // undo snap would lose the node's identity (review fixes #1/#3).
            let ek = match h.query(&format!("MATCH (n) WHERE id(n) = {id} RETURN elementKey(n) AS ek")).await {
                Ok(body) => parse_single_string(&body).unwrap_or_default(),
                Err(_) => String::new(),
            };
            let Some((label_g, key_g, props, edges)) = canvas::node_delete_data(id) else {
                status(&tr("not connected"));
                return;
            };
            let key = if !ek.is_empty() { ek } else if !key_g.is_empty() { key_g } else { key };
            let labels: Vec<String> = label_g
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let props: PropList = props.iter().map(|(k, v)| (k.clone(), v.clone(), value_is_raw(v))).collect();
            let edge_snaps: Vec<edit::EdgeSnap> = edges
                .iter()
                .map(|(eid, from, to, lbl, eprops)| edit::EdgeSnap {
                    id: *eid,
                    from: *from,
                    to: *to,
                    label: lbl.clone(),
                    key: String::new(),
                    props: eprops.iter().map(|(k, v)| (k.clone(), v.clone(), value_is_raw(v))).collect(),
                })
                .collect();
            let snap = edit::NodeSnap {
                id,
                key,
                labels: if labels.is_empty() { vec![label] } else { labels },
                props,
                edges: edge_snaps,
            };
            apply_op(EditOp::DeleteNode { snap });
        });
        return;
    }
    if let Some((eid, lbl, from, to, props)) = canvas::selected_edge_info() {
        let plist: PropList = props.iter().map(|(k, v)| (k.clone(), v.clone(), value_is_raw(v))).collect();
        let snap = edit::EdgeSnap {
            id: eid,
            from,
            to,
            label: lbl,
            key: String::new(),
            props: plist,
        };
        apply_op(EditOp::DeleteEdge { snap });
        return;
    }
    status(&tr("first click a Node or an Edge in the graph"));
}

/// Run EditOp: statements sequentially; on partial failure push undo (F2);
/// on Create with RETURN id push the delete as undo (F1); then reload the graph.
fn apply_op(op: EditOp) {
    let Some(h) = active_handle() else {
        status(&crate::i18n::t("not connected"));
        return;
    };
    let base_url = h.base_url.clone();
    let statements = op.statements();
    // Gate (Round 18) applies to edits too — same check as the Run path (query_view).
    for st in &statements {
        if let Err(msg) = crate::db::gql_gate::check_readonly(st) {
            status(&msg);
            return;
        }
    }
    let undo = op.undo_statements();
    let redo = op.redo_statements();
    let is_create = matches!(op, EditOp::CreateNode { .. } | EditOp::CreateEdge { .. });
    let is_create_node = matches!(op, EditOp::CreateNode { .. });
    // Stable identity of a created entity (review fix #2): the F1 undo deletes by
    // label+elementKey / _ogui_key instead of the returned id, because a redo re-creates
    // the entity with a new internal id and an id-based undo would silently match nothing.
    let create_id = match &op {
        EditOp::CreateNode { labels, key, .. } => Some((true, labels.first().cloned().unwrap_or_default(), key.clone())),
        EditOp::CreateEdge { key, .. } => Some((false, String::new(), key.clone())),
        _ => None,
    };
    spawn_local(async move {
        let mut applied = 0usize;
        let mut last_body = String::new();
        for st in &statements {
            match h.query(st).await {
                Ok(body) => {
                    applied += 1;
                    last_body = body;
                }
                Err(e) => {
                    // F2: partial failure — compensate already-applied statements via undo
                    if applied > 0 && !undo.is_empty() {
                        // Toolbar review: 4-tuple entry — reverse is only what actually ran.
                        UNDO.with(|u| {
                            u.borrow_mut().push((
                                base_url.clone(),
                                h.db_key.clone(),
                                undo.clone(),
                                statements[..applied].to_vec(),
                            ))
                        });
                        REDO.with(|r| r.borrow_mut().clear());
                        status(&format!("{} {applied} {} {e}", crate::i18n::t("error after"), crate::i18n::t("statement(s) — undo queued:")));
                        crate::ui::query_view::rerun();
                        crate::ui::topbar::refresh_stats();
                    } else {
                        status(&format!("{}: {e}", crate::i18n::t("Error")));
                    }
                    return;
                }
            }
        }
        // F1: Create undo — by stable identity where available, else from RETURN id.
        let mut undos = undo;
        if is_create && undos.is_empty() {
            if let Some((is_node, label, key)) = &create_id {
                if !key.is_empty() && (!*is_node || !label.is_empty()) {
                    undos.push(if *is_node {
                        edit::delete_node_by_key_gql(label, key)
                    } else {
                        edit::delete_edge_by_ogui_key_gql(key)
                    });
                }
            }
            if undos.is_empty() {
                if let Some(id) = parse_returned_id(&last_body) {
                    undos.push(if is_create_node { edit::delete_node_gql(id) } else { edit::delete_edge_gql(id) });
                }
            }
        }
        if !undos.is_empty() {
            // Toolbar review: 4-tuple entry — do_gqls = undos, reverse = redo statements
            // (stable identity, NOT a plain copy of the forward statements).
            UNDO.with(|u| u.borrow_mut().push((base_url, h.db_key.clone(), undos, redo)));
        }
        // Toolbar review: every successful new edit clears the redo stack.
        REDO.with(|r| r.borrow_mut().clear());
        status(&format!("{} ({applied} {})", crate::i18n::t("OK"), crate::i18n::t("statement(s)")));
        if let Some(d) = el("edit-dialog") {
            d.set_hidden(true);
        }
        crate::ui::query_view::rerun();
        crate::ui::topbar::refresh_stats();
    });
}

/// `RETURN id(n)` response -> id from rows[0][0] (F1).
fn parse_returned_id(body: &str) -> Option<u64> {
    let j = json::parse(body).ok()?;
    let cell = j.get("rows")?.as_arr()?.first()?.as_arr()?.first()?;
    match cell {
        Json::Num(f) if *f >= 0.0 => Some(*f as u64),
        _ => None,
    }
}

/// First string cell of the first row (single-column scalar responses like elementKey).
fn parse_single_string(body: &str) -> Option<String> {
    let j = json::parse(body).ok()?;
    match j.get("rows")?.as_arr()?.first()?.as_arr()?.first()? {
        Json::Str(s) => Some(s.clone()),
        _ => None,
    }
}

/// Open dialog for a Node ID (deep link ?editnode=<id>).
pub fn open_dialog_for_id(id: u64) {
    open_node_dialog(id, "", "");
}

fn open_node_dialog(id: u64, label: &str, key: &str) {
    let label = label.to_string();
    let key = key.to_string();
    let Some(h) = active_handle() else {
        status(&crate::i18n::t("not connected"));
        return;
    };
    // F3: read elementKey(n) separately (not part of props); F4: snap up incident edges as well
    let gql_node = format!("MATCH (n) WHERE id(n) = {id} RETURN id(n) AS i, elementKey(n) AS ek, labels(n) AS ls, n");
    let gql_edges = format!(
        "MATCH (n)-[r]-(m) WHERE id(n) = {id} RETURN id(r) AS rid, id(startNode(r)) AS f, id(endNode(r)) AS t, type(r) AS tl, r"
    );
    spawn_local(async move {
        let node_body = match h.query(&gql_node).await {
            Ok(b) => b,
            Err(e) => {
                status(&format!("{}: {e}", crate::i18n::t("load error")));
                return;
            }
        };
        let edge_body = h.query(&gql_edges).await.unwrap_or_default();
        let mut snap = parse_node_snap(&node_body, &key);
        if snap.id == 0 {
            snap.id = id;
        }
        snap.edges = parse_incident_edges(&edge_body);
        let label = if label.is_empty() { snap.labels.join(",") } else { label };
        render_node_dialog(id, &label, &snap);
    });
}

/// Sidecar JSON -> NodeSnap. ek/ls columns (F3) are preferred; non-scalar props are
/// skipped (F9).
fn parse_node_snap(body: &str, fallback_key: &str) -> NodeSnap {
    let mut snap = NodeSnap {
        id: 0,
        key: fallback_key.to_string(),
        labels: Vec::new(),
        props: Vec::new(),
        edges: Vec::new(),
    };
    let Ok(j) = json::parse(body) else { return snap };
    let Some(row) = j.get("rows").and_then(|r| r.as_arr()).and_then(|r| r.first()) else { return snap };
    let Some(cells) = row.as_arr() else { return snap };
    // Column names -> index
    let cols: Vec<String> = j
        .get("columns")
        .and_then(|c| c.as_arr())
        .map(|a| a.iter().filter_map(|c| c.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let cell = |name: &str| -> Option<&Json> {
        cols.iter().position(|c| c == name).and_then(|i| cells.get(i))
    };
    if let Some(Json::Num(i)) = cell("i") {
        snap.id = *i as u64;
    }
    if let Some(Json::Str(ek)) = cell("ek") {
        if !ek.is_empty() {
            snap.key = ek.clone();
        }
    }
    if let Some(Json::Arr(ls)) = cell("ls") {
        snap.labels = ls.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect();
    }
    if let Some(node) = cell("n") {
        if snap.labels.is_empty() {
            if let Some(labels) = node.get("labels").and_then(|l| l.as_arr()) {
                snap.labels = labels.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect();
            }
        }
        if let Some(Json::Obj(m)) = node.get("props") {
            for (k, v) in m {
                let (val, raw) = match v {
                    Json::Num(f) => (format!("{f}"), true),
                    Json::Bool(b) => (b.to_string(), true),
                    Json::Str(s) => (s.clone(), false),
                    _ => continue, // F9: lists/maps/null not in the dialog
                };
                if k == "elementKey" && snap.key == fallback_key {
                    snap.key = val.clone();
                }
                snap.props.push((k.clone(), val, raw));
            }
        }
    }
    snap
}

/// Incident edges from the second query (rid/f/t/tl + r object) -> EdgeSnap list (F4).
fn parse_incident_edges(body: &str) -> Vec<EdgeSnap> {
    let mut out = Vec::new();
    let Ok(j) = json::parse(body) else { return out };
    let Some(rows) = j.get("rows").and_then(|r| r.as_arr()) else { return out };
    let cols: Vec<String> = j
        .get("columns")
        .and_then(|c| c.as_arr())
        .map(|a| a.iter().filter_map(|c| c.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    for row in rows {
        let Some(cells) = row.as_arr() else { continue };
        let cell = |name: &str| -> Option<&Json> { cols.iter().position(|c| c == name).and_then(|i| cells.get(i)) };
        let num = |name: &str| -> Option<u64> {
            match cell(name) {
                Some(Json::Num(f)) if *f >= 0.0 => Some(*f as u64),
                _ => None,
            }
        };
        let (Some(rid), Some(f), Some(t)) = (num("rid"), num("f"), num("t")) else { continue };
        let tl = cell("tl").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let mut props: PropList = Vec::new();
        if let Some(r) = cell("r") {
            if let Some(Json::Obj(m)) = r.get("props") {
                for (k, v) in m {
                    match v {
                        Json::Num(f) => props.push((k.clone(), format!("{f}"), true)),
                        Json::Bool(b) => props.push((k.clone(), b.to_string(), true)),
                        Json::Str(s) => props.push((k.clone(), s.clone(), false)),
                        _ => {}
                    }
                }
            }
        }
        // Stable identity: carry the original `_ogui_key` (if any) instead of inventing
        // one — an invented key would write a new property into user data on every restore.
        let key = props.iter().find(|(k, _, _)| k == "_ogui_key").map(|(_, v, _)| v.clone()).unwrap_or_default();
        out.push(EdgeSnap { id: rid, from: f, to: t, label: tl, key, props });
    }
    out
}

fn esc(s: &str) -> String {
    // Round 30 (N5): ONE canonical escaper (escapes & < > " ') — before there were
    // ten copies, two of them without quote escaping (analysis_view, settings_view).
    crate::view::style::esc_html(s)
}

fn prop_row_html(k: &str, v: &str) -> String {
    format!(
        r#"<div class="param-row edit-prop"><input class="db-url ep-k" value="{}"><input class="db-url ep-v" value="{}"><button class="btn ep-del">×</button></div>"#,
        esc(k),
        esc(v)
    )
}

fn add_prop_row() {
    if let Some(rows) = document().get_element_by_id("edit-props") {
        let row = document().create_element("div").unwrap();
        row.set_inner_html(&prop_row_html("", ""));
        rows.append_child(&row).ok();
    }
}

fn render_node_dialog(id: u64, label: &str, snap: &NodeSnap) {
    let Some(d) = el("edit-dialog") else { return };
    d.set_attribute("data-node-id", &id.to_string()).ok();
    let mut props_html = String::new();
    for (k, v, _) in &snap.props {
        if k == "elementKey" {
            continue;
        }
        props_html.push_str(&prop_row_html(k, v));
    }
    d.set_inner_html(&format!(
        r#"<div class="edit-card">
             <h3>{edit_node}</h3>
             <p class="conn-status">id {id} · elementKey {key}</p>
             <label>{labels_comma} <input id="edit-labels" class="db-url" value="{labels}"></label>
             <h4>{props_hdr}</h4>
             <div id="edit-props">{props}</div>
             <button id="edit-prop-add" class="btn">{add_property}</button>
             <div class="editor-actions">
               <button id="edit-save-btn" class="btn btn-primary">{save}</button>
               <button id="edit-del-btn" class="btn">{delete}</button>
               <button id="edit-cancel-btn" class="btn">{cancel}</button>
             </div>
           </div>"#,
        edit_node = crate::i18n::t("Edit Node"),
        labels_comma = crate::i18n::t("Labels (comma-separated)"),
        add_property = crate::i18n::t("+ Property"),
        props_hdr = crate::i18n::t("Properties"),
        save = crate::i18n::t("Save"),
        delete = crate::i18n::t("Delete"),
        cancel = crate::i18n::t("Cancel"),
        id = id,
        key = esc(&snap.key),
        labels = esc(label),
        props = props_html
    ));
    set_current_snap(snap);
    d.set_hidden(false);
    // Delegation: delete prop rows
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let Some(t) = e.target() else { return };
        let Ok(b) = t.dyn_into::<web_sys::HtmlElement>() else { return };
        if b.get_attribute("class").map(|c| c.contains("ep-del")).unwrap_or(false) {
            if let Some(row) = b.closest(".edit-prop").ok().flatten() {
                row.remove();
            }
        }
    }) as Box<dyn FnMut(_)>);
    d.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
    // bind dynamically rendered buttons
    if let Some(btn) = document().get_element_by_id("edit-prop-add") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| add_prop_row()) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    for (bid, action) in [("edit-save-btn", 0u8), ("edit-del-btn", 1), ("edit-cancel-btn", 2)] {
        if let Some(btn) = document().get_element_by_id(bid) {
            let cb = Closure::wrap(Box::new(move |_: web_sys::Event| match action {
                0 => save_node_dialog(),
                1 => delete_node_dialog(),
                _ => {
                    if let Some(d) = el("edit-dialog") {
                        d.set_hidden(true);
                    }
                }
            }) as Box<dyn FnMut(_)>);
            btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
            cb.forget();
        }
    }
}

/// Read the dialog; F6: prop keys must be GQL idents; F7: keep raw flag for unchanged values.
fn read_dialog() -> Option<DialogState> {
    let d = el("edit-dialog")?;
    let id: u64 = d.get_attribute("data-node-id")?.parse().ok()?;
    let labels: Vec<String> = input_value("edit-labels")
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let old = CURRENT_SNAP.with(|c| c.borrow().clone())?;
    let props = read_props_from_dom(&old);
    Some((id, labels, props, old))
}

/// Read property rows from the dialog (shared by Node and Edge dialog, Round 14).
fn read_props_from_dom(old: &PropList) -> PropList {
    let old_map: std::collections::HashMap<&str, &(String, String, bool)> =
        old.iter().map(|p| (p.0.as_str(), p)).collect();
    let mut props: PropList = Vec::new();
    let Ok(list) = document().query_selector_all("#edit-props .edit-prop") else {
        return props;
    };
    for i in 0..list.length() {
        let Some(row) = list.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) else { continue };
        let get = |cls: &str| -> String {
            row.query_selector(cls)
                .ok()
                .flatten()
                .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
                .map(|e| e.value())
                .unwrap_or_default()
        };
        let k = get(".ep-k");
        let v = get(".ep-v");
        if k.is_empty() {
            continue;
        }
        if !edit::is_valid_prop_key(&k) {
            status(&format!("{} \"{k}\" {}", crate::i18n::t("invalid property key"), crate::i18n::t("(only [A-Za-z_][A-Za-z0-9_]*)")));
            continue;
        }
        // F7: unchanged value keeps its old raw flag; new values: number/bool heuristic (finite only)
        let raw = match old_map.get(k.as_str()) {
            Some(o) if o.1 == v => o.2,
            _ => match v.parse::<f64>() {
                Ok(f) if f.is_finite() => true,
                _ => v == "true" || v == "false",
            },
        };
        props.push((k, v, raw));
    }
    props
}

fn save_node_dialog() {
    let Some((id, _labels, new_props, old_props)) = read_dialog() else {
        status(&crate::i18n::t("dialog not open"));
        return;
    };
    let old_map: std::collections::HashMap<&str, &(String, String, bool)> =
        old_props.iter().map(|p| (p.0.as_str(), p)).collect();
    let new_keys: std::collections::HashSet<&str> = new_props.iter().map(|p| p.0.as_str()).collect();
    let mut set: PropList = Vec::new();
    for p in &new_props {
        if p.0 == "elementKey" {
            continue;
        }
        let changed = old_map.get(p.0.as_str()).map(|o| o.1 != p.1 || o.2 != p.2).unwrap_or(true);
        if changed {
            set.push(p.clone());
        }
    }
    let remove: Vec<String> = old_props
        .iter()
        .filter(|o| o.0 != "elementKey" && !new_keys.contains(o.0.as_str()))
        .map(|o| o.0.clone())
        .collect();
    if set.is_empty() && remove.is_empty() {
        status(&crate::i18n::t("no changes"));
        return;
    }
    let old_no_key: PropList = old_props.into_iter().filter(|o| o.0 != "elementKey").collect();
    apply_op(EditOp::SetProps { id, set, remove, old: old_no_key });
}

fn delete_node_dialog() {
    let Some((id, labels, _, old_props)) = read_dialog() else {
        status(&crate::i18n::t("dialog not open"));
        return;
    };
    let key = CURRENT_SNAP_KEY.with(|k| k.borrow().clone()).unwrap_or_default();
    // Review fix: keep the incident edges from the dialog snapshot so undo restores
    // them (previously the dialog delete dropped them — same data-loss class as the
    // toolbar delete had before the key-based restore fix).
    let edges = CURRENT_FULL_SNAP.with(|c| c.borrow().as_ref().map(|s| s.edges.clone()).unwrap_or_default());
    let snap = NodeSnap { id, key, labels, props: old_props, edges };
    apply_op(EditOp::DeleteNode { snap });
}

// ---------- Edge dialog (Round 14) ----------

/// Number/bool values are written as GQL literals, everything else as a string.
fn value_is_raw(v: &str) -> bool {
    v.parse::<f64>().map(|f| f.is_finite()).unwrap_or(false) || v == "true" || v == "false"
}

/// Open the Edge dialog — from the graph popup (2D/3D) or the results area.
pub fn open_edge_dialog(id: u64, label: &str, from: u64, to: u64, props: &[(String, String)]) {
    let plist: PropList = props.iter().map(|(k, v)| (k.clone(), v.clone(), value_is_raw(v))).collect();
    let snap = edit::EdgeSnap {
        id,
        from,
        to,
        label: label.to_string(),
        key: String::new(),
        props: plist.clone(),
    };
    CURRENT_EDGE.with(|c| *c.borrow_mut() = Some(snap));
    render_edge_dialog(id, label, from, to, &plist);
}

fn render_edge_dialog(id: u64, label: &str, from: u64, to: u64, props: &PropList) {
    let Some(d) = el("edit-dialog") else { return };
    d.set_attribute("data-edge-id", &id.to_string()).ok();
    d.remove_attribute("data-node-id").ok();
    let mut props_html = String::new();
    for (k, v, _) in props {
        props_html.push_str(&prop_row_html(k, v));
    }
    let empty_hint = if props.is_empty() {
        format!("<p class=\"hint\">{}</p>", crate::i18n::t("no properties"))
    } else {
        String::new()
    };
    d.set_inner_html(&format!(
        r#"<div class="edit-card">
             <h3>{edit_edge}</h3>
             <p class="conn-status">id {id} · {type_label} {label} · {from} → {to}</p>
             <h4>{props_hdr}</h4>
             {empty_hint}
             <div id="edit-props">{props_html}</div>
             <button id="edit-prop-add" class="btn">{add_property}</button>
             <div class="editor-actions">
               <button id="edit-edge-save" class="btn btn-primary">{save}</button>
               <button id="edit-edge-del" class="btn">{delete_edge}</button>
               <button id="edit-edge-cancel" class="btn">{cancel}</button>
             </div>
           </div>"#,
        edit_edge = crate::i18n::t("Edit Edge"),
        type_label = crate::i18n::t("Type"),
        add_property = crate::i18n::t("+ Property"),
        props_hdr = crate::i18n::t("Properties"),
        save = crate::i18n::t("Save"),
        delete_edge = crate::i18n::t("Delete Edge"),
        cancel = crate::i18n::t("Cancel"),
        id = id,
        label = esc(label),
        from = from,
        to = to,
        empty_hint = empty_hint,
        props_html = props_html
    ));
    d.set_hidden(false);
    // Delete prop row (delegation like in the Node dialog)
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let Some(t) = e.target() else { return };
        let Ok(b) = t.dyn_into::<web_sys::HtmlElement>() else { return };
        if b.get_attribute("class").map(|c| c.contains("ep-del")).unwrap_or(false) {
            if let Some(row) = b.closest(".edit-prop").ok().flatten() {
                row.remove();
            }
        }
    }) as Box<dyn FnMut(_)>);
    d.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
    if let Some(btn) = document().get_element_by_id("edit-prop-add") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| add_prop_row()) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    for (bid, action) in [("edit-edge-save", 0u8), ("edit-edge-del", 1), ("edit-edge-cancel", 2)] {
        if let Some(btn) = document().get_element_by_id(bid) {
            let cb = Closure::wrap(Box::new(move |_: web_sys::Event| match action {
                0 => save_edge_dialog(),
                1 => delete_edge_dialog(),
                _ => {
                    if let Some(d) = el("edit-dialog") {
                        d.set_hidden(true);
                    }
                }
            }) as Box<dyn FnMut(_)>);
            btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
            cb.forget();
        }
    }
}

fn save_edge_dialog() {
    let Some(snap) = CURRENT_EDGE.with(|c| c.borrow().clone()) else {
        status(&crate::i18n::t("dialog not open"));
        return;
    };
    let new_props = read_props_from_dom(&snap.props);
    let old_map: std::collections::HashMap<&str, &(String, String, bool)> =
        snap.props.iter().map(|p| (p.0.as_str(), p)).collect();
    let new_keys: std::collections::HashSet<&str> = new_props.iter().map(|p| p.0.as_str()).collect();
    let set: PropList = new_props
        .iter()
        .filter(|p| old_map.get(p.0.as_str()).map(|o| o.1 != p.1 || o.2 != p.2).unwrap_or(true))
        .cloned()
        .collect();
    let remove: Vec<String> = snap
        .props
        .iter()
        .filter(|o| !new_keys.contains(o.0.as_str()))
        .map(|o| o.0.clone())
        .collect();
    if set.is_empty() && remove.is_empty() {
        status(&crate::i18n::t("no changes"));
        return;
    }
    apply_op(EditOp::SetEdgeProps { id: snap.id, set, remove, old: snap.props });
}

fn delete_edge_dialog() {
    let Some(snap) = CURRENT_EDGE.with(|c| c.borrow().clone()) else {
        status(&crate::i18n::t("dialog not open"));
        return;
    };
    apply_op(EditOp::DeleteEdge { snap });
}

/// Set by render_node_dialog (for delete undo).
pub fn set_current_snap(snap: &NodeSnap) {
    CURRENT_SNAP.with(|c| *c.borrow_mut() = Some(snap.props.clone()));
    CURRENT_SNAP_KEY.with(|k| *k.borrow_mut() = Some(snap.key.clone()));
    CURRENT_FULL_SNAP.with(|c| *c.borrow_mut() = Some(snap.clone()));
}
