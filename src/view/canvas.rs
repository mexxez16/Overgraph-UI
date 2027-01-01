//! Canvas renderer for the 2D graph (wasm32): rAF loop, Force-Layout with frame budget,
//! zoom/pan/selection, LOD, FPS counter in document.title (for headless measurement).

use super::graph2d::{self, Graph};
use super::style;
use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use crate::view::style::esc_html;

/// Smallest node radius on screen in CSS pixels — below that the Canvas looks empty,
/// because nodes become sub-pixel dots at low zoom (Round 20).
const MIN_NODE_PX: f64 = 1.5;
/// Upper limit for node radius and label size in screen pixels (Round 29): with strong
/// magnification (e.g. an aggregated view with few nodes) nodes and labels
/// otherwise became huge, because size is drawn in world coordinates × zoom.
const MAX_NODE_PX: f64 = 42.0;
const LABEL_PX: f64 = 10.0;

thread_local! {
    static CURRENT: RefCell<Option<Renderer>> = const { RefCell::new(None) };
    /// Analysis scores (node_id -> 0..1), color/scale nodes (Plan 7-a)
    static SCORES: RefCell<Option<std::collections::HashMap<u64, f64>>> = const { RefCell::new(None) };
    /// Draw edges (Toolbar "edges: on/off") — Round 4
    static SHOW_EDGES: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// Node labels (Round 33) — in addition to the per-type filter in the legend
    static SHOW_NODE_LABELS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// Edge labels (Round 33) — appear from zoom 1.8
    static SHOW_EDGE_LABELS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// Edge-only selection mode: clicks hit only edges, never nodes — Round 4
    static EDGE_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Show axes (2D: x/y at the world origin; 3D: x/y/z as GL lines) — Round 6
    static SHOW_AXES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Version of the 2D positions — Round 7: 3D syncs to it live (incremented on every sim tick/mount)
    static POS_VERSION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Version of the 2D graph — Round 9: incremented on mount, 3D takes over the graph 1:1
    static GRAPH_VERSION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Last opened popup (for toggling Edge <-> Triplet) — Round 14
    static POPUP_TARGET: RefCell<Option<PopupTarget>> = const { RefCell::new(None) };
    static POPUP_POS: std::cell::Cell<(f64, f64)> = const { std::cell::Cell::new((0.0, 0.0)) };
    /// Edge popup view: false = Edge (details), true = Triplet
    static EDGE_POPUP_TRIPLET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Hidden Node labels / Edge types (legend = filter, Round 17)
    static HIDDEN_LABELS: RefCell<std::collections::HashSet<String>> = RefCell::new(std::collections::HashSet::new());
    static HIDDEN_EDGES: RefCell<std::collections::HashSet<String>> = RefCell::new(std::collections::HashSet::new());
    /// Nodes globally visible (toolbar review: Nodes on/off in the SHOW group)
    static SHOW_NODES: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// Max nodes drawn (0 = unlimited) — toolbar review: Max-Nodes input in SHOW
    static MAX_NODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Layout mode: 0 = spiral (start), 1 = force, 2 = hierarchical
    static LAYOUT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    /// Focus mode (Round 24): (node ID, hops) — only this neighborhood stays fully visible
    static FOCUS: std::cell::Cell<(u64, u32)> = const { std::cell::Cell::new((0, 0)) };
    static FOCUS_SET: RefCell<std::collections::HashSet<u64>> = RefCell::new(std::collections::HashSet::new());
    /// Path highlight (Round 24): (node sequence, edge indices)
    static PATH: RefCell<Option<(Vec<u64>, Vec<usize>)>> = const { RefCell::new(None) };
    /// Start node for the next path (two-click flow), 0 = none
    static PATH_FROM: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Chain mode (Round 34): highlights the active path (rest dimmed, hop digits, list).
    static CHAIN_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Step size in chain mode: 0 = whole chain, n = only the first n nodes (Step-Through)
    static CHAIN_STEP: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Target node for the chain (Round 35) — start and target are independent so that
    /// the order of choosing doesn't matter. 0 = none.
    static PATH_TO: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Pinned nodes (Round 29): stay in place in the force layout. Named PIN_SET because
    /// query_view::PINNED already is the pinned result table.
    static PIN_SET: RefCell<std::collections::HashSet<u64>> = RefCell::new(std::collections::HashSet::new());
    /// Label aggregation on/off (Round 29): shows a meta-graph per label.
    static AGGREGATE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// (Labels, edges) of the meta-graph — held as a cell so the badge is also correct
    /// when the caller already holds the CURRENT borrow (refresh_badges in the tick).
    static AGG_INFO: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) };
    /// Counter for the frame signature (focus/path change the display)
    static VIEW_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Forces a redraw in the next tick (Round 24) — regardless of the signature
    static FORCE_REDRAW: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// Isolate (Round 31, A16): when a focus is set, everything outside the neighborhood
    /// is no longer dimmed but not drawn at all.
    static ISOLATE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Merge instead of replace (Round 31, A12): new results are unified via the IDs.
    static MERGE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Multi-selection (Round 31, A18): node IDs in addition to the single selection.
    static MULTI: RefCell<std::collections::HashSet<u64>> = RefCell::new(std::collections::HashSet::new());
    /// Rectangular selection (A18): rectangle in world coordinates while dragging.
    static DRAG_RECT: std::cell::Cell<Option<(f64, f64, f64, f64)>> = const { std::cell::Cell::new(None) };
}

/// What does the open popup show? (Round 14)
#[derive(Clone, Copy, PartialEq)]
pub enum PopupTarget {
    Node(u64),
    Edge(usize),
}

/// Current version of the 2D positions (changes on every physics tick/mount).
pub fn positions_version() -> u64 {
    POS_VERSION.with(|v| v.get())
}

fn bump_positions_version() {
    POS_VERSION.with(|v| v.set(v.get().wrapping_add(1)));
}

/// Version of the 2D graph (changes when a new Query result is mounted).
pub fn graph_version() -> u64 {
    GRAPH_VERSION.with(|v| v.get())
}

/// Read-only access to the renderer that also works when the caller already
/// holds the borrow (render path, click handler, FPS block). Previously these
/// accesses panicked with "RefCell already mutably borrowed" — the panic killed the rAF loop and the
/// Canvas stayed empty (Round 21).
fn with_renderer<R>(default: R, f: impl FnOnce(&Renderer) -> R) -> R {
    CURRENT.with(|c| match c.try_borrow() {
        Ok(cell) => cell.as_ref().map(f).unwrap_or(default),
        Err(_) => default,
    })
}

/// Snapshot of the currently rendered 2D graph — Round 9: the 3D view takes over nodes+edges 1:1.
pub fn graph_snapshot() -> Option<Graph> {
    with_renderer(None, |r| Some(r.graph.clone()))
}

/// Number of nodes/edges that ACTUALLY sit in the drawn graph (Round 11)
/// — in contrast to the DB totals from `/stats`.
pub fn graph_counts() -> (usize, usize) {
    with_renderer((0, 0), |r| (r.graph.nodes.len(), r.graph.edges.len()))
}

/// Set focus to a node's neighborhood (hops = 0..=3). Returns the size of
/// the neighborhood (0 = no focus set, e.g. unknown ID).
pub fn set_focus(id: u64, hops: u32) -> usize {
    let size = with_renderer(0usize, |r| graph2d::neighborhood(&r.graph, id, hops as usize).len());
    if size == 0 {
        clear_focus();
        return 0;
    }
    let set = with_renderer(std::collections::HashSet::new(), |r| {
        graph2d::neighborhood(&r.graph, id, hops as usize)
    });
    FOCUS.with(|f| f.set((id, hops.min(3))));
    FOCUS_SET.with(|f| *f.borrow_mut() = set);
    VIEW_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    request_redraw();
    size
}

/// Exit focus mode.
pub fn clear_focus() {
    FOCUS.with(|f| f.set((0, 0)));
    FOCUS_SET.with(|f| f.borrow_mut().clear());
    VIEW_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    request_redraw();
}

/// (Node ID, hops, neighborhood size) — None when no focus is active.
/// Set focus to a selection set (A19): only these nodes stay highlighted or —
/// together with "isolate" — visible. The edges between them stay fully opaque.
pub fn set_focus_group(ids: &[u64]) -> usize {
    let set: std::collections::HashSet<u64> = ids.iter().copied().collect();
    if set.is_empty() {
        clear_focus();
        return 0;
    }
    let n = set.len();
    FOCUS.with(|f| f.set((0, 0)));
    FOCUS_SET.with(|f| *f.borrow_mut() = set);
    VIEW_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    bump_selection();
    n
}

/// Size of a group focus (0 = none) — for the badge (A19).
pub fn group_focus_size() -> usize {
    let (id, _) = FOCUS.with(|f| f.get());
    if id != 0 {
        return 0;
    }
    FOCUS_SET.with(|f| f.borrow().len())
}

pub fn focus_info() -> Option<(u64, u32, usize)> {
    let (id, hops) = FOCUS.with(|f| f.get());
    if id == 0 {
        return None;
    }
    Some((id, hops, FOCUS_SET.with(|f| f.borrow().len())))
}

/// True when any focus neighborhood is active (single OR group — set_focus_group
/// leaves FOCUS at (0,0), so focus_info() alone cannot detect it). Toolbar review:
/// the isolate derivation must not overwrite an existing group focus.
pub fn focus_active() -> bool {
    FOCUS_SET.with(|f| !f.borrow().is_empty())
}

/// The nodes of the active focus/isolate neighborhood — the 3D view needs the set itself
/// (it dims or hides everything outside it), the 2D view keeps its own copy.
pub fn focus_nodes() -> std::collections::HashSet<u64> {
    FOCUS_SET.with(|f| f.borrow().clone())
}

/// Highlight a path between two nodes. Returns (nodes, edges), None if there is no path.
pub fn set_path(from: u64, to: u64) -> Option<(usize, usize)> {
    let found = with_renderer(None, |r| graph2d::shortest_path(&r.graph, from, to));
    let Some((nodes, edges)) = found else {
        clear_path();
        return None;
    };
    let res = (nodes.len(), edges.len());
    PATH.with(|p| *p.borrow_mut() = Some((nodes, edges)));
    // Round 35: the start/target markers persist — they are only changed via set_path_start/
    // set_path_to/clear_path, otherwise the chosen direction would be lost.
    CHAIN_STEP.with(|c| c.set(0));
    VIEW_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    request_redraw();
    Some(res)
}

pub fn clear_path() {
    PATH.with(|p| *p.borrow_mut() = None);
    PATH_FROM.with(|f| f.set(0));
    PATH_TO.with(|f| f.set(0));
    VIEW_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    request_redraw();
}

/// (Nodes, edges) of the active path.
pub fn path_info() -> Option<(usize, usize)> {
    PATH.with(|p| p.borrow().as_ref().map(|(n, e)| (n.len(), e.len())))
}

/// Set/query the path start node (two-click flow in the selection).
pub fn set_path_from(id: Option<u64>) {
    PATH_FROM.with(|f| f.set(id.unwrap_or(0)));
    VIEW_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    request_redraw();
}

pub fn path_from() -> Option<u64> {
    let id = PATH_FROM.with(|f| f.get());
    if id == 0 { None } else { Some(id) }
}

/// Set/clear the target (Round 35): start and target are independent; once both are set,
/// the chain is computed — regardless of the order in which they were chosen.
pub fn set_path_to(id: Option<u64>) -> Option<(usize, usize)> {
    PATH_TO.with(|f| f.set(id.unwrap_or(0)));
    compute_chain()
}

pub fn path_to() -> Option<u64> {
    let id = PATH_TO.with(|f| f.get());
    if id == 0 { None } else { Some(id) }
}

/// Sets the start (Round 35) and computes the chain as soon as a target exists too.
pub fn set_path_start(id: Option<u64>) -> Option<(usize, usize)> {
    PATH_FROM.with(|f| f.set(id.unwrap_or(0)));
    compute_chain()
}

fn compute_chain() -> Option<(usize, usize)> {
    match (path_from(), path_to()) {
        (Some(a), Some(b)) if a != b => set_path(a, b),
        _ => None,
    }
}

// ---------- Chain mode (Round 34) ----------
//
// A path already exists (set_path/shortest_path); this adds the highlighting: dim the rest,
// hop digits on the nodes, edge course and a list of the hops. Only active when the "chain"
// toggle is on — otherwise everything behaves as before.

pub fn set_chain(on: bool) {
    CHAIN_ON.with(|c| c.set(on));
    VIEW_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    request_redraw();
}

pub fn chain_on() -> bool {
    CHAIN_ON.with(|c| c.get())
}

pub fn toggle_chain() -> bool {
    let v = !chain_on();
    set_chain(v);
    v
}

/// Chain is highlighted: toggle on and a path present.
pub fn chain_active() -> bool {
    chain_on() && PATH.with(|p| p.borrow().is_some())
}

/// Step-Through (Round 34): highlight only the first `n` nodes of the chain (0 = all).
pub fn set_chain_step(n: usize) {
    CHAIN_STEP.with(|c| c.set(n));
    VIEW_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    request_redraw();
}

pub fn chain_step() -> usize {
    CHAIN_STEP.with(|c| c.get())
}

/// Number of nodes in the active chain.
pub fn chain_len() -> usize {
    PATH.with(|p| p.borrow().as_ref().map(|(n, _)| n.len()).unwrap_or(0))
}

/// (Nodes, edges) of the active chain.
pub fn chain_hops() -> Option<(usize, usize)> {
    PATH.with(|p| p.borrow().as_ref().map(|(n, e)| (n.len(), e.len())))
}

/// Set a found chain directly as the active highlight (pattern search, Round 34).
pub fn set_chain_path(nodes: Vec<u64>, edges: Vec<usize>) {
    PATH.with(|p| *p.borrow_mut() = Some((nodes, edges)));
    PATH_FROM.with(|f| f.set(0));
    CHAIN_ON.with(|c| c.set(true));
    CHAIN_STEP.with(|c| c.set(0));
    VIEW_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    request_redraw();
}

/// Pattern search over edge types in the loaded graph (Round 34).
pub fn search_chains(types: &[String], limit: usize, direction: &str) -> Vec<(Vec<u64>, Vec<usize>)> {
    with_renderer(Vec::new(), |r| graph2d::match_chains(&r.graph, types, limit, direction))
}

/// Node data for a toolbar delete (toolbar review, EDIT group): label, key, props and
/// incident edges — built from the loaded graph so undo restores props and edges
/// (the dialog delete passes no edges; this does better).
pub type NodeDeleteData = (
    String,
    String,
    Vec<(String, String)>,
    Vec<(u64, u64, u64, String, Vec<(String, String)>)>,
);

pub fn node_delete_data(id: u64) -> Option<NodeDeleteData> {
    with_renderer(None, |r| {
        let n = r.graph.nodes.iter().find(|n| n.id == id)?;
        let edges = r
            .graph
            .edges
            .iter()
            .filter(|e| e.from == id || e.to == id)
            .map(|e| (e.id, e.from, e.to, e.label.clone(), e.props.clone()))
            .collect();
        Some((n.label.clone(), n.key.clone(), n.props.clone(), edges))
    })
}

/// Selected edge as (db id, label, from, to, props) — toolbar review: toolbar delete.
/// The db id (not the array index) is what delete_edge_gql needs.
pub type EdgeDeleteData = (u64, String, u64, u64, Vec<(String, String)>);

pub fn selected_edge_info() -> Option<EdgeDeleteData> {
    with_renderer(None, |r| {
        let i = r.selected_edge?;
        let e = r.graph.edges.get(i)?;
        Some((e.id, e.label.clone(), e.from, e.to, e.props.clone()))
    })
}

/// Rows of the chain bar: (hop number, node ID, node name, edge type to the next node).
pub fn chain_rows() -> Vec<(usize, u64, String, String)> {
    let Some((nodes, edges)) = PATH.with(|p| p.borrow().clone()) else { return Vec::new() };
    with_renderer(Vec::new(), |r| {
        nodes
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let name = r
                    .graph
                    .nodes
                    .iter()
                    .find(|n| n.id == *id)
                    .map(|n| if n.key.is_empty() { n.label.clone() } else { n.key.clone() })
                    .unwrap_or_else(|| id.to_string());
                let edge_label = edges
                    .get(i)
                    .and_then(|ei| r.graph.edges.get(*ei))
                    .map(|e| e.label.clone())
                    .unwrap_or_default();
                (i + 1, *id, name, edge_label)
            })
            .collect()
    })
}

/// Redraw on the next frame, even when the frame signature looks unchanged.
pub fn request_redraw() {
    FORCE_REDRAW.with(|f| f.set(true));
}

// ---------- Labels on/off (Round 33) ----------
//
// The legend filters per label type; these two toggles switch the labels off as a whole
// — independently of each other, so that one can e.g. keep node names and hide edge labels.
// They only affect the 2D Canvas (3D draws no text).

pub fn set_node_labels_visible(on: bool) {
    SHOW_NODE_LABELS.with(|s| s.set(on));
    request_redraw();
}

pub fn node_labels_visible() -> bool {
    SHOW_NODE_LABELS.with(|s| s.get())
}

pub fn toggle_node_labels() -> bool {
    let v = !node_labels_visible();
    set_node_labels_visible(v);
    v
}

pub fn set_edge_labels_visible(on: bool) {
    SHOW_EDGE_LABELS.with(|s| s.set(on));
    request_redraw();
}

pub fn edge_labels_visible() -> bool {
    SHOW_EDGE_LABELS.with(|s| s.get())
}

pub fn toggle_edge_labels() -> bool {
    let v = !edge_labels_visible();
    set_edge_labels_visible(v);
    v
}

// ---------- Pin (Round 29) ----------

/// Pin a node: stays at its position in the force layout (anchor for the neighbors).
pub fn pin_node(id: u64) {
    PIN_SET.with(|p| {
        p.borrow_mut().insert(id);
    });
    request_redraw();
}

pub fn unpin_node(id: u64) {
    PIN_SET.with(|p| {
        p.borrow_mut().remove(&id);
    });
    request_redraw();
}

pub fn unpin_all() {
    PIN_SET.with(|p| p.borrow_mut().clear());
    request_redraw();
}

pub fn pinned_count() -> usize {
    PIN_SET.with(|p| p.borrow().len())
}

pub fn is_pinned(id: u64) -> bool {
    PIN_SET.with(|p| p.borrow().contains(&id))
}

// ---------- Label aggregation (Round 29) ----------

pub fn aggregate_on() -> bool {
    AGGREGATE.with(|a| a.get())
}

/// (Labels, edges) of the displayed meta-graph — None when aggregation is off.
pub fn aggregate_info() -> Option<(usize, usize)> {
    if !aggregate_on() {
        return None;
    }
    Some(AGG_INFO.with(|i| {
        let (l, e) = i.get();
        (l as usize, e as usize)
    }))
}

/// Turn label aggregation on/off. The original graph is kept aside and swapped back
/// 1:1 when switching off (Round 29).
pub fn set_aggregate(on: bool) {
    AGGREGATE.with(|a| a.set(on));
    CURRENT.with(|c| {
        let mut cell = c.borrow_mut();
        let Some(r) = cell.as_mut() else { return };
        if on {
            if r.full_graph.is_none() {
                r.full_graph = Some(r.graph.clone());
                r.graph = graph2d::aggregate_by_label(&r.graph);
            }
        } else if let Some(g) = r.full_graph.take() {
            r.graph = g;
        }
        AGG_INFO.with(|i| i.set((r.graph.nodes.len() as u32, r.graph.edges.len() as u32)));
        GRAPH_VERSION.with(|v| v.set(v.get().wrapping_add(1)));
        bump_positions_version();
        r.selected = None;
        r.selected_edge = None;
        r.pos_cache.clear();
        r.pos_cache_ver = u64::MAX;
        r.bucket_ver = (u64::MAX, u64::MAX);
    });
    clear_focus();
    clear_path();
    fit_view();
    request_redraw();
}

/// Toggle aggregation, returns the new state.
pub fn toggle_aggregate() -> bool {
    let on = !aggregate_on();
    set_aggregate(on);
    on
}

// ---------- Export of the current view (Round 29) ----------

fn download(name: &str, href: &str) -> Result<(), String> {
    let tr = |s: &str| crate::i18n::t(s);
    let doc = web_sys::window().ok_or_else(|| tr("no window"))?.document().ok_or_else(|| tr("no document"))?;
    let a = doc.create_element("a").map_err(|_| tr("no <a> element"))?;
    a.set_attribute("href", href).ok();
    a.set_attribute("download", name).ok();
    a.unchecked_into::<web_sys::HtmlElement>().click();
    Ok(())
}

fn stamp() -> String {
    format!("{:.0}", js_sys::Date::now())
}

/// Download the current Canvas as PNG. In 3D mode the WebGL canvas is exported —
/// otherwise one would get the hidden 2D drawing (Round 29, own error during build).
pub fn export_png() -> Result<String, String> {
    let tr = |s: &str| crate::i18n::t(s);
    let doc = web_sys::window().ok_or_else(|| tr("no window"))?.document().ok_or_else(|| tr("no document"))?;
    let use_3d = doc
        .get_element_by_id("graph3d-canvas")
        .map(|c| !c.has_attribute("hidden"))
        .unwrap_or(false);
    let url = if use_3d {
        doc.get_element_by_id("graph3d-canvas")
            .and_then(|c| c.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            .ok_or_else(|| tr("no 3D canvas"))?
            .to_data_url()
            .map_err(|_| tr("toDataURL (3D) failed"))?
    } else {
        with_renderer(Err(tr("no renderer")), |r| {
            r.canvas.to_data_url().map_err(|_| tr("toDataURL failed").to_string())
        })?
    };
    let name = format!("overgraph-{}-{}.png", tr("view"), stamp());
    download(&name, &url)?;
    Ok(name)
}

/// Download the current view as JSON: nodes (id, label, key, position, pin), edges,
/// zoom/pan and whether aggregation was applied.
pub fn export_json() -> Result<String, String> {
    let (nodes, edges, zoom, pan, agg) = with_renderer(
        (Vec::new(), Vec::new(), 1.0, (0.0, 0.0), false),
        |r| {
            let nodes = r
                .graph
                .nodes
                .iter()
                .map(|n| {
                    format!(
                        "{{\"id\":{},\"label\":\"{}\",\"key\":\"{}\",\"x\":{:.2},\"y\":{:.2},\"pinned\":{}}}",
                        n.id,
                        crate::query::json::escape(&n.label),
                        crate::query::json::escape(&n.key),
                        n.x,
                        n.y,
                        is_pinned(n.id)
                    )
                })
                .collect::<Vec<_>>();
            let edges = r
                .graph
                .edges
                .iter()
                .map(|e| {
                    format!(
                        "{{\"id\":{},\"from\":{},\"to\":{},\"label\":\"{}\"}}",
                        e.id,
                        e.from,
                        e.to,
                        crate::query::json::escape(&e.label)
                    )
                })
                .collect::<Vec<_>>();
            (nodes, edges, r.zoom, (r.pan_x, r.pan_y), r.full_graph.is_some())
        },
    );
    let body = format!(
        "{{\"aggregiert\":{agg},\"zoom\":{:.3},\"pan\":[\"{:.1}\",\"{:.1}\"],\"nodes\":[{}],\"edges\":[{}]}}",
        zoom,
        pan.0,
        pan.1,
        nodes.join(","),
        edges.join(",")
    );
    // Inline data URL: no blob/storage needed, works offline too
    let encoded = format!("data:application/json;charset=utf-8,{}", urlencode(&body));
    let name = format!("overgraph-{}-{}.json", crate::i18n::t("view"), stamp());
    download(&name, &encoded)?;
    Ok(name)
}

/// Minimal encoding for the data URL (only the characters that break it).
fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn set_edges_visible(on: bool) {
    SHOW_EDGES.with(|s| s.set(on));
}

pub fn edges_visible() -> bool {
    SHOW_EDGES.with(|s| s.get())
}

/// Toggles edge drawing, returns the new state.
pub fn toggle_edges() -> bool {
    SHOW_EDGES.with(|s| {
        let v = !s.get();
        s.set(v);
        v
    })
}

/// Nodes on/off (toolbar review, SHOW group) — hidden nodes take their edges with them.
pub fn set_nodes_visible(on: bool) {
    SHOW_NODES.with(|s| s.set(on));
    request_redraw();
}

pub fn nodes_visible() -> bool {
    SHOW_NODES.with(|s| s.get())
}

pub fn toggle_nodes() -> bool {
    let v = !nodes_visible();
    set_nodes_visible(v);
    v
}

/// Max nodes drawn (0 = unlimited) — toolbar review, SHOW group.
pub fn set_max_nodes(n: usize) {
    MAX_NODES.with(|c| c.set(n));
    request_redraw();
}

pub fn max_nodes() -> usize {
    MAX_NODES.with(|c| c.get())
}

/// Is a node label currently hidden (legend / label-filter share this state)?
pub fn label_hidden(label: &str) -> bool {
    HIDDEN_LABELS.with(|h| h.borrow().contains(label))
}

pub fn set_edge_mode(on: bool) {
    EDGE_ONLY.with(|m| m.set(on));
}

pub fn edge_mode() -> bool {
    EDGE_ONLY.with(|m| m.get())
}

pub fn set_axes_visible(on: bool) {
    SHOW_AXES.with(|s| s.set(on));
}

pub fn axes_visible() -> bool {
    SHOW_AXES.with(|s| s.get())
}

/// Toggles the axes, returns the new state (2D and 3D share the flag).
pub fn toggle_axes() -> bool {
    SHOW_AXES.with(|s| {
        let v = !s.get();
        s.set(v);
        v
    })
}

/// Current 2D positions (id -> x, y) of the rendered graph — Round 6:
/// the 3D layout is generated from the 2D representation.
pub fn node_positions() -> std::collections::HashMap<u64, (f64, f64)> {
    with_renderer(std::collections::HashMap::new(), |r| {
        r.graph.nodes.iter().map(|n| (n.id, (n.x, n.y))).collect()
    })
}

/// Set analysis scores (min-max normalized) — colors nodes in the 2D graph.
pub fn set_scores(scores: &[(u64, f64)]) {
    SCORES.with(|s| *s.borrow_mut() = Some(crate::analysis::normalize_scores(scores)));
}

pub fn clear_scores() {
    SCORES.with(|s| *s.borrow_mut() = None);
}

pub struct Renderer {
    graph: Graph,
    canvas: web_sys::HtmlCanvasElement,
    ctx: web_sys::CanvasRenderingContext2d,
    zoom: f64,
    pan_x: f64,
    pan_y: f64,
    running: bool,
    selected: Option<u64>,
    selected_edge: Option<usize>,
    frames: u32,
    fps_window_start: f64,
    /// Device pixel ratio: buffer = CSS size × dpr, drawing happens in CSS pixels (Round 17)
    dpr: f64,
    /// Position cache (only rebuilt when positions change) — Round 17
    pos_cache: std::collections::HashMap<u64, (f64, f64)>,
    pos_cache_ver: u64,
    /// Edges bucketed by (color, width, arrows) — rebuilt only on graph/style change
    buckets: Vec<(String, f64, bool, Vec<usize>)>,
    bucket_ver: (u64, u64),
    /// Signature of the last frame: without a change nothing is redrawn (Round 17)
    last_sig: Vec<u64>,
    /// Last seen CSS size — for keeping the view centered on resize (Round 27).
    /// `(0, 0)` means "still unknown" (first frame after the mount).
    last_size: (f64, f64),
    /// Original graph during label aggregation (Round 29) — swapped back when switching off.
    full_graph: Option<Graph>,
    /// Node styles per node index, rebuilt only on graph/style change (Round 31, A3).
    /// Replaces `resolve_node` (one lookup per node and frame) with an index access.
    node_styles: Vec<(String, f64, bool)>,
    node_styles_ver: (u64, u64),
    /// Node grid for click hit tests (Round 31, A2) with the position version as stamp.
    hit_grid: Option<(u64, super::grid::Grid)>,
    /// Parallel edges (Round 31, A27): per edge (position in the pair, count in the pair) —
    /// only this way can multi-edges be drawn as separate arcs.
    para: Vec<(u16, u16)>,
    para_ver: u64,
}

/// Metrics of a drawn frame (Round 31) — evidence for culling, cache hits and
/// Semantic Zoom instead of claims. For the index constants see [`STAT_*`].
pub const STAT_NODES: usize = 0;
pub const STAT_NODES_CULLED: usize = 1;
pub const STAT_EDGES: usize = 2;
pub const STAT_EDGES_CULLED: usize = 3;
pub const STAT_LABELS: usize = 4;
pub const STAT_EDGE_LABELS: usize = 5;
pub const STAT_ARROWS: usize = 6;
pub const STAT_LABEL_SKIPPED: usize = 7;
pub const STAT_LEN: usize = 8;

thread_local! {
    /// Counters of the last drawn frame.
    static FRAME_STATS: std::cell::Cell<[u64; STAT_LEN]> = const { std::cell::Cell::new([0; STAT_LEN]) };
    /// State the visibility badge last displayed (Round 31). The badge hung on the
    /// 2-s FPS block and showed stale numbers for up to 2 s after aggregation/filtering.
    static BADGE_STAMP: std::cell::Cell<(u64, (u32, u32))> = const { std::cell::Cell::new((u64::MAX, (0, 0))) };
}

/// Metrics of the last drawn frame (Round 31): nodes drawn/culled,
/// edges drawn/culled, node labels, edge labels, arrows, discarded labels.
pub fn render_stats() -> [u64; STAT_LEN] {
    FRAME_STATS.with(|s| s.get())
}

/// CSS size of the Canvas (the drawing buffer is dpr times as large).
fn css_size(r: &Renderer) -> (f64, f64) {
    let d = r.dpr.max(1.0);
    (r.canvas.width() as f64 / d, r.canvas.height() as f64 / d)
}

/// Zoom by factor f — anchored at the Canvas center (does not distort, point 5).
pub fn zoom_by(f: f64) {
    CURRENT.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            let old = r.zoom;
            r.zoom = (r.zoom * f).clamp(0.05, 20.0);
            request_redraw();
            if old > 0.0 {
                let k = r.zoom / old;
                let (w, h) = css_size(r);
                let cx = w / 2.0;
                let cy = h / 2.0;
                r.pan_x = cx - (cx - r.pan_x) * k;
                r.pan_y = cy - (cy - r.pan_y) * k;
            }
        }
    });
}

pub fn zoom_in() {
    zoom_by(1.2);
}

pub fn zoom_out() {
    zoom_by(1.0 / 1.2);
}

pub fn reset_view() {
    CURRENT.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            r.zoom = 1.0;
            r.pan_x = 0.0;
            r.pan_y = 0.0;
            request_redraw();
        }
    });
}

/// Bounding box of all nodes in world coordinates (x0, y0, x1, y1) — basis for axes and fit.
fn graph_bbox(g: &Graph) -> Option<(f64, f64, f64, f64)> {
    if g.nodes.is_empty() {
        return None;
    }
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for n in &g.nodes {
        x0 = x0.min(n.x);
        x1 = x1.max(n.x);
        y0 = y0.min(n.y);
        y1 = y1.max(n.y);
    }
    Some((x0, y0, x1, y1))
}

/// Set zoom and pan so that all nodes fit into view with a margin (Round 12, "fit into view").
pub fn fit_view() {
    CURRENT.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            let (w, h) = css_size(r);
            if r.graph.nodes.is_empty() || w <= 1.0 || h <= 1.0 {
                return;
            }
            let Some((mut min_x, mut min_y, mut max_x, mut max_y)) = graph2d::robust_bbox(&r.graph) else { return };
            // Margin for node radius/arrows and the axes frame; don't blow up degenerate layouts
            let pad = ((max_x - min_x).max(max_y - min_y) * 0.12).max(24.0);
            min_x -= pad;
            min_y -= pad;
            max_x += pad;
            max_y += pad;
            let bw = (max_x - min_x).max(20.0);
            let bh = (max_y - min_y).max(20.0);
            let fill = 0.9;
            r.zoom = ((w / bw) * fill).min((h / bh) * fill).clamp(0.05, 20.0);
            let cx = (min_x + max_x) / 2.0;
            let cy = (min_y + max_y) / 2.0;
            r.pan_x = w / 2.0 - cx * r.zoom;
            r.pan_y = h / 2.0 - cy * r.zoom;
        }
    });
}

/// Current selection (UX round 2, point 5.4b): Node and/or Edge; Triplet = Edge + both end nodes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Selection {
    pub node: Option<(u64, String, String)>,       // (id, label, key)
    pub edge: Option<(usize, String, u64, u64)>,    // (index in the graph, label, from, to)
}

pub fn selection() -> Selection {
    with_renderer(Selection::default(), |r| {
        let node = r.selected.and_then(|id| r.graph.nodes.iter().find(|n| n.id == id).map(|n| (n.id, n.label.clone(), n.key.clone())));
        let edge = r.selected_edge.and_then(|i| r.graph.edges.get(i).map(|e| (i, e.label.clone(), e.from, e.to)));
        Selection { node, edge }
    })
}

/// Info table of a node including all properties (Round 14) — basis for the popup
/// and the "selection" tab, so both show the same data.
pub fn node_info_table(id: u64) -> Option<String> {
    with_renderer(None, |r| {
        r.graph.nodes.iter().find(|n| n.id == id).map(node_info_table_for)
    })
}

/// Borrow-free variant: builds the table directly from the supplied node
/// (the 2D click already holds the CURRENT borrow — a nested borrow() panics).
pub fn node_info_table_for(n: &super::graph2d::GNode) -> String {
    let mut rows = String::new();
    rows.push_str(&format!("<tr><th>id</th><td>{}</td></tr>", n.id));
    rows.push_str(&format!("<tr><th>labels</th><td>{}</td></tr>", esc_html(&n.label)));
    rows.push_str(&format!("<tr><th>elementKey</th><td>{}</td></tr>", esc_html(&n.key)));
    for (k, v) in &n.props {
        rows.push_str(&format!("<tr><th>{}</th><td>{}</td></tr>", esc_html(k), esc_html(v)));
    }
    rows
}

/// Info table of an edge — `triplet` toggles between edge details and Triplet.
pub fn edge_info_table(idx: usize, triplet: bool) -> Option<String> {
    with_renderer(None, |r| {
        r.graph.edges.get(idx).map(|e| edge_info_table_for(e, &r.graph.nodes, triplet))
    })
}

/// Borrow-free variant for the edge click (see `node_info_table_for`).
pub fn edge_info_table_for(
    e: &super::graph2d::GEdge,
    nodes: &[super::graph2d::GNode],
    triplet: bool,
) -> String {
    let tr = |s: &str| crate::i18n::t(s);
    let name = |id: u64| {
        nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| if n.key.is_empty() { format!("{} ({})", n.id, n.label) } else { format!("{} ({})", n.key, n.label) })
            .unwrap_or_else(|| id.to_string())
    };
    let mut rows = String::new();
    if triplet {
        rows.push_str(&format!("<tr><th>{}</th><td>{}</td></tr>", tr("from"), esc_html(&name(e.from))));
        rows.push_str(&format!("<tr><th>edge</th><td>{}</td></tr>", esc_html(&e.label)));
        rows.push_str(&format!("<tr><th>{}</th><td>{}</td></tr>", tr("to"), esc_html(&name(e.to))));
    } else {
        rows.push_str(&format!("<tr><th>id</th><td>{}</td></tr>", e.id));
        rows.push_str(&format!("<tr><th>{}</th><td>{}</td></tr>", tr("Type"), esc_html(&e.label)));
        rows.push_str(&format!("<tr><th>{}</th><td>{}</td></tr>", tr("from"), esc_html(&name(e.from))));
        rows.push_str(&format!("<tr><th>{}</th><td>{}</td></tr>", tr("to"), esc_html(&name(e.to))));
        for (k, v) in &e.props {
            rows.push_str(&format!("<tr><th>{}</th><td>{}</td></tr>", esc_html(k), esc_html(v)));
        }
    }
    rows
}

/// Popup HTML from already built rows (borrow-free, Round 14).
fn node_popup_html_rows(rows: &str, id: u64) -> String {
    let edit = crate::i18n::t("Edit");
    let node = crate::i18n::t("Node");
    format!(
        "<h4>{node}</h4><table class=\"result-table\"><tbody>{rows}</tbody></table>\
         <div class=\"popup-actions\"><button class=\"btn\" data-popup-action=\"edit-node\" data-id=\"{id}\">{edit}</button></div>"
    )
}

/// Edge popup HTML from finished rows.
fn edge_popup_html_rows(rows: &str, idx: usize, triplet: bool) -> String {
    let tr = |s: &str| crate::i18n::t(s);
    let title = if triplet { tr("Triplet (Node – Edge – Node)") } else { tr("Edge") };
    let toggle_label = if triplet { tr("Edge details") } else { tr("Show Triplet") };
    let toggle_view = if triplet { "edge" } else { "triplett" };
    let edit = tr("Edit");
    format!(
        "<h4>{title}</h4><table class=\"result-table\"><tbody>{rows}</tbody></table>\
         <div class=\"popup-actions\">\
           <button class=\"btn\" data-popup-action=\"popup-view\" data-view=\"{toggle_view}\">{toggle_label}</button>\
           <button class=\"btn\" data-popup-action=\"edit-edge\" data-idx=\"{idx}\">{edit}</button>\
         </div>"
    )
}

fn node_popup_html(id: u64) -> Option<String> {
    let rows = node_info_table(id)?;
    Some(node_popup_html_rows(&rows, id))
}

fn edge_popup_html(idx: usize) -> Option<String> {
    let triplet = EDGE_POPUP_TRIPLET.with(|t| t.get());
    let rows = edge_info_table(idx, triplet)?;
    Some(edge_popup_html_rows(&rows, idx, triplet))
}

/// Open the node popup at a screen position (Round 14: full properties + actions).
pub fn show_node_popup(x: f64, y: f64, id: u64) {
    set_popup_target(x, y, PopupTarget::Node(id));
    if let Some(html) = node_popup_html(id) {
        show_popup(x, y, html);
    }
}

/// Remember the popup target without borrowing `CURRENT` — needed when the caller
/// already holds the renderer borrow (2D click).
pub fn set_popup_target(x: f64, y: f64, target: PopupTarget) {
    POPUP_TARGET.with(|t| *t.borrow_mut() = Some(target));
    POPUP_POS.with(|p| p.set((x, y)));
}

/// Open the edge popup — Edge or Triplet, toggleable.
pub fn show_edge_popup(x: f64, y: f64, idx: usize) {
    set_popup_target(x, y, PopupTarget::Edge(idx));
    if let Some(html) = edge_popup_html(idx) {
        show_popup(x, y, html);
    }
}

/// Re-render the popup after toggling the view.
fn rerender_popup() {
    let target = POPUP_TARGET.with(|t| *t.borrow());
    let (x, y) = POPUP_POS.with(|p| p.get());
    match target {
        Some(PopupTarget::Node(id)) => {
            if let Some(h) = node_popup_html(id) {
                show_popup(x, y, h);
            }
        }
        Some(PopupTarget::Edge(i)) => {
            if let Some(h) = edge_popup_html(i) {
                show_popup(x, y, h);
            }
        }
        None => {}
    }
}

/// Actions of the info popup (installed once, Round 17 — previously one handler per open).
fn popup_action(action: &str, btn: &web_sys::HtmlElement) {
    match action {
        "popup-view" => {
            let triplet = btn.get_attribute("data-view").map(|v| v == "triplett").unwrap_or(false);
            EDGE_POPUP_TRIPLET.with(|m| m.set(triplet));
            rerender_popup();
        }
        "edit-node" => {
            if let Some(id) = btn.get_attribute("data-id").and_then(|v| v.parse::<u64>().ok()) {
                hide_popup();
                crate::ui::edit_view::open_dialog_for_id(id);
            }
        }
        "edit-edge" => {
            if let Some(i) = btn.get_attribute("data-idx").and_then(|v| v.parse::<usize>().ok()) {
                hide_popup();
                open_edge_editor(i);
            }
        }
        _ => {}
    }
}

/// One-time delegation for #node-popup (close + data-popup-action) — Round 17.
fn install_popup_listeners() {
    let already = POPUP_WIRED.with(|w| w.replace(true));
    if already {
        return;
    }
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(p) = doc.get_element_by_id("node-popup") else { return };
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let Some(t) = e.target() else { return };
        let Ok(el) = t.dyn_into::<web_sys::HtmlElement>() else { return };
        if el.id() == "node-popup-close" {
            hide_popup();
            return;
        }
        let action = el
            .closest("[data-popup-action]")
            .ok()
            .flatten()
            .and_then(|n| n.get_attribute("data-popup-action"))
            .or_else(|| el.get_attribute("data-popup-action"));
        if let Some(action) = action {
            let btn = el
                .closest("[data-popup-action]")
                .ok()
                .flatten()
                .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
                .unwrap_or(el);
            popup_action(&action, &btn);
        }
    }) as Box<dyn FnMut(_)>);
    p.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
    // Fixed positioning: the popup no longer scrolls with the canvas, so close it as soon as
    // its anchor moves. Scroll events do not bubble — the listener goes onto the scrolling
    // container itself (#main-col) and onto the window. Scrolls *inside* the popup (its own
    // overflow) are ignored.
    let win = web_sys::window().unwrap();
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let inside = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .map(|el| {
                el.closest("#node-popup, #node-menu")
                    .ok()
                    .flatten()
                    .is_some()
            })
            .unwrap_or(false);
        if !inside {
            hide_popup();
            close_node_menu();
        }
    }) as Box<dyn FnMut(_)>);
    win.add_event_listener_with_callback("scroll", cb.as_ref().unchecked_ref()).ok();
    if let Some(main) = doc.get_element_by_id("main-col") {
        main.add_event_listener_with_callback("scroll", cb.as_ref().unchecked_ref()).ok();
    }
    cb.forget();
}

thread_local! {
    /// Install the popup delegation only once (Round 17)
    static POPUP_WIRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The popups are `position: fixed` (see .node-popup in styles/modules/), so their coordinates are
/// viewport coordinates. They used to be absolute children of the canvas wrapper — and the
/// wrapper clips (`overflow: hidden`), so menus and tall popups were cut off at the canvas
/// edge. `x`/`y` arrive in canvas coordinates; this converts them and returns the window size
/// the clamping is done against.
fn viewport_of_canvas(x: f64, y: f64) -> (f64, f64, f64, f64) {
    let win = web_sys::window().unwrap();
    let w = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(800.0);
    let h = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(600.0);
    let (ox, oy) = win
        .document()
        .and_then(|d| d.query_selector(".graph-canvas-wrap").ok().flatten())
        .map(|e| {
            let r = e.get_bounding_client_rect();
            (r.left(), r.top())
        })
        .unwrap_or((0.0, 0.0));
    (ox + x, oy + y, w, h)
}

/// Info popup on click on Node/Edge (UX round 2, point 5.1): small window at the click position.
pub(crate) fn show_popup(x: f64, y: f64, html: String) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(p) = doc.get_element_by_id("node-popup") else { return };
    let p = p.unchecked_into::<web_sys::HtmlElement>();
    let close = crate::i18n::t("Close");
    p.set_inner_html(&format!(
        "<button id=\"node-popup-close\" class=\"btn\" title=\"{close}\">×</button>{html}"
    ));
    p.set_hidden(false);
    let style = p.style();
    // Viewport coordinates: the popup may leave the canvas (that is the point), it is only
    // clamped against the window so it never runs off screen.
    let (x, y, wrap_w, wrap_h) = viewport_of_canvas(x, y);
    let max_h = (wrap_h - 24.0).max(96.0);
    let _ = style.set_property("max-height", &format!("{max_h}px"));
    let _ = style.set_property("overflow-y", "auto");
    let pw = p.offset_width() as f64;
    let ph = (p.offset_height() as f64).min(max_h);
    // Round 34: The popup sat with its top-left corner on the click point and thereby covered
    // exactly the selected node or edge. Now it is placed offset by `GAP` onto the
    // side with room (right/bottom first, then mirrored).
    const GAP: f64 = 16.0;
    const RAND: f64 = 4.0;
    let right = x + GAP + pw <= wrap_w - RAND;
    let left = x - GAP - pw >= RAND;
    let below = y + GAP + ph <= wrap_h - RAND;
    let above = y - GAP - ph >= RAND;
    let px = if right {
        x + GAP
    } else if left {
        x - GAP - pw
    } else {
        // No room at the sides: centered above/below the point, but clamped within the wrapper.
        (x - pw / 2.0).clamp(RAND, (wrap_w - pw - RAND).max(RAND))
    };
    let py = if below {
        y + GAP
    } else if above {
        y - GAP - ph
    } else {
        (y - ph / 2.0).clamp(RAND, (wrap_h - ph - RAND).max(RAND))
    };
    let _ = style.set_property("left", &format!("{px}px"));
    let _ = style.set_property("top", &format!("{py}px"));
    // Round 17: NO listeners per open anymore — the delegation sits once in
    // install_popup_listeners() (otherwise handlers piled up and actions ran multiple times).
}

/// Open the edge dialog for an index in the 2D graph (Round 14).
pub fn open_edge_editor(idx: usize) {
    let edge = CURRENT.with(|c| {
        let cell = c.borrow();
        let r = cell.as_ref()?;
        let e = r.graph.edges.get(idx)?;
        Some((e.id, e.label.clone(), e.from, e.to, e.props.clone()))
    });
    if let Some((id, label, from, to, props)) = edge {
        crate::ui::edit_view::open_edge_dialog(id, &label, from, to, &props);
    }
}

pub fn hide_popup() {
    if let Some(p) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("node-popup")) {
        p.unchecked_into::<web_sys::HtmlElement>().set_hidden(true);
    }
}

/// Nearest node under graph coordinates `(mx, my)`, radius-aware (point 5).
/// Extracted from the click handler (Round 32) so that the test gate `__ogNodeAt` also
/// measures what the click hits, instead of maintaining a second hit-test logic.
fn hit_node(r: &Renderer, mx: f64, my: f64) -> Option<(u64, f64)> {
    // Round 31 (A2): candidates from the hit grid instead of linearly over all
    // nodes with one style lookup each (with 9045 nodes per click).
    let reach = (MAX_NODE_PX * super::style::ui_scale() + 8.0) / r.zoom.max(1e-4);
    let cand: Vec<usize> = match &r.hit_grid {
        Some((stamp, g)) if *stamp == positions_version() => g.query(mx - reach, my - reach, mx + reach, my + reach),
        _ => (0..r.graph.nodes.len()).collect(),
    };
    let sheet = style::current();
    let mut best: Option<(u64, f64)> = None;
    for i in cand {
        let Some(n) = r.graph.nodes.get(i) else { continue };
        let size = match r.node_styles.get(i) {
            Some((_, sz, _)) => *sz,
            None => sheet.resolve_node(&n.label).size,
        };
        let rad = (size.max(6.0) + 4.0) / r.zoom;
        let d = ((n.x - mx).powi(2) + (n.y - my).powi(2)).sqrt();
        if d <= rad && best.map(|(_, bd)| d < bd).unwrap_or(true) {
            best = Some((n.id, d));
        }
    }
    best
}

// ---------- Context menu on a node (Round 35) ----------
//
// Right-click on a node opens a small menu: start/target of the chain (order doesn't matter),
// neighborhood, pin, edit. The actions run here so the menu is usable without a detour
// through the selection tab.

thread_local! {
    static NODE_MENU_WIRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Open the menu at the mouse position; `false` if no node lies there.
pub fn open_node_menu(ox: f64, oy: f64) -> bool {
    let Some(id) = node_at_screen(ox, oy) else {
        close_node_menu();
        return false;
    };
    open_node_menu_at(id, ox, oy)
}

/// The same menu for a known node — the 3D Canvas resolves the node with its own hit test
/// (projection of the 3D points) and cannot use the 2D hit test.
pub fn open_node_menu_at(id: u64, ox: f64, oy: f64) -> bool {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return false };
    let Some(menu) = doc.get_element_by_id("node-menu") else { return false };
    let start = path_from().map(|v| v.to_string()).unwrap_or_else(|| "–".into());
    let target = path_to().map(|v| v.to_string()).unwrap_or_else(|| "–".into());
    let tr = |s: &str| crate::i18n::t(s);
    let set_start = tr("Set as start");
    let set_target = tr("Set as target");
    let highlight_chain = tr("Highlight chain");
    let nb1 = tr("Neighborhood 1 hop");
    let nb2 = tr("Neighborhood 2 hops");
    let pin = tr("Pin");
    let edit = tr("Edit");
    let clear = tr("Clear start/target");
    menu.set_inner_html(&format!(
        "<div class=\"menu-head\">Node {id}<br><span class=\"menu-hint\">{} {start} · {} {target}</span></div>\
         <button class=\"btn menu-item\" data-menu=\"start\" data-id=\"{id}\">{set_start}</button>\
         <button class=\"btn menu-item\" data-menu=\"target\" data-id=\"{id}\">{set_target}</button>\
         <button class=\"btn menu-item\" data-menu=\"chain\" data-id=\"{id}\">{highlight_chain}</button>\
         <button class=\"btn menu-item\" data-menu=\"nb1\" data-id=\"{id}\">{nb1}</button>\
         <button class=\"btn menu-item\" data-menu=\"nb2\" data-id=\"{id}\">{nb2}</button>\
         <button class=\"btn menu-item\" data-menu=\"pin\" data-id=\"{id}\">{pin}</button>\
         <button class=\"btn menu-item\" data-menu=\"edit\" data-id=\"{id}\">{edit}</button>\
         <button class=\"btn menu-item\" data-menu=\"clear\">{clear}</button>",
        tr("Start"), tr("Target")
    ));
    let m = menu.unchecked_into::<web_sys::HtmlElement>();
    m.set_hidden(false);
    // Like the info popup: viewport coordinates, offset onto the side with room — the node
    // stays visible and the menu may hang over the canvas edge.
    let (ox, oy, wrap_w, wrap_h) = viewport_of_canvas(ox, oy);
    let mw = m.offset_width() as f64;
    let mh = m.offset_height() as f64;
    const GAP: f64 = 12.0;
    let px = if ox + GAP + mw <= wrap_w - 4.0 { ox + GAP } else { (ox - GAP - mw).max(4.0) };
    let py = if oy + GAP + mh <= wrap_h - 4.0 { oy + GAP } else { (oy - GAP - mh).max(4.0) };
    let _ = m.style().set_property("left", &format!("{px}px"));
    let _ = m.style().set_property("top", &format!("{py}px"));
    install_node_menu_listeners();
    true
}

pub fn close_node_menu() {
    if let Some(m) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("node-menu")) {
        m.unchecked_into::<web_sys::HtmlElement>().set_hidden(true);
    }
}

/// Right-click on the Canvas + clicks in the menu (installed once).
pub fn install_node_menu() {
    if NODE_MENU_WIRED.with(|w| w.replace(true)) {
        return;
    }
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(canvas) = doc.get_element_by_id("graph-canvas") else { return };
    let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
        e.prevent_default();
        let (ox, oy) = (e.offset_x() as f64, e.offset_y() as f64);
        open_node_menu(ox, oy);
    }) as Box<dyn FnMut(_)>);
    canvas.add_event_listener_with_callback("contextmenu", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
    install_node_menu_listeners();
}

fn install_node_menu_listeners() {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(menu) = doc.get_element_by_id("node-menu") else { return };
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
        let Some(act) = t.get_attribute("data-menu") else {
            close_node_menu();
            return;
        };
        let id = t.get_attribute("data-id").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        close_node_menu();
        let tr = |s: &str| crate::i18n::t(s);
        match act.as_str() {
            "start" | "target" => {
                let res = if act == "start" { set_path_start(Some(id)) } else { set_path_to(Some(id)) };
                let (a, b) = (path_from(), path_to());
                let text = match (res, a, b) {
                    (Some((n, k)), _, _) => format!("{}: {n} {} · {k} {} (Node {} → {})", tr("Chain"), tr("nodes"), tr("edges"), a.unwrap_or(0), b.unwrap_or(0)),
                    (None, Some(s), Some(z)) => format!("{}: {} Node {s} {} {z}", tr("Chain"), tr("no connection between"), tr("and")),
                    (None, Some(s), None) => format!("{} Node {s} {} — {} {}", tr("Start"), tr("set"), tr("now right-click the"), tr("target node")),
                    (None, None, Some(z)) => format!("{} Node {z} {} — {} {}", tr("Target"), tr("set"), tr("now right-click the"), tr("start node")),
                    _ => format!("{}: {}", tr("Chain"), tr("start/target cleared")),
                };
                crate::ui::query_view::set_status_pub(&text);
                if res.is_some() && !chain_on() {
                    set_chain(true);
                }
            }
            "chain" => {
                let on = toggle_chain();
                crate::ui::query_view::set_status_pub(&format!("{}: {}", tr("Chain"), if on { tr("highlighted") } else { tr("off") }));
            }
            "nb1" | "nb2" => {
                let hops = if act == "nb1" { 1 } else { 2 };
                let size = set_focus(id, hops);
                crate::ui::query_view::set_status_pub(&format!("{}: {size} {} in {hops} Hop(s) {} Node {id}", tr("Focus"), tr("nodes"), tr("around")));
            }
            "pin" => {
                pin_node(id);
                crate::ui::query_view::set_status_pub(&format!("{}: Node {id} ({} {})", tr("Pin set"), pinned_count(), tr("pinned")));
            }
            "edit" => crate::ui::edit_view::open_dialog_for_id(id),
            "clear" => {
                clear_focus();
                clear_path();
                set_chain(false);
                crate::ui::query_view::set_status_pub(&tr("start/target cleared"));
            }
            _ => {}
        }
        crate::ui::query_view::sync_mode_toggles();
        crate::ui::query_view::render_chain_list();
        crate::ui::query_view::refresh_badges();
    }) as Box<dyn FnMut(_)>);
    menu.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
}

/// Node under Canvas coordinates in CSS pixels (Round 32) — test gate `window.__ogNodeAt`.
pub fn node_at_screen(ox: f64, oy: f64) -> Option<u64> {
    CURRENT.with(|c| {
        let cell = c.borrow();
        let r = cell.as_ref()?;
        let mx = (ox - r.pan_x) / r.zoom;
        let my = (oy - r.pan_y) / r.zoom;
        hit_node(r, mx, my).map(|(id, _)| id)
    })
}

/// Canvas coordinates of a node in CSS pixels (Round 32) — test gate `window.__ogNodeScreen`.
pub fn node_screen_pos(id: u64) -> Option<(f64, f64)> {
    CURRENT.with(|c| {
        let cell = c.borrow();
        let r = cell.as_ref()?;
        let n = r.graph.nodes.iter().find(|n| n.id == id)?;
        Some((n.x * r.zoom + r.pan_x, n.y * r.zoom + r.pan_y))
    })
}

/// Point–segment distance (for edge hit test).
pub(crate) fn seg_dist(px: f64, py: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-9 {
        return ((px - x1).powi(2) + (py - y1).powi(2)).sqrt();
    }
    let t = (((px - x1) * dx + (py - y1) * dy) / len2).clamp(0.0, 1.0);
    ((px - (x1 + t * dx)).powi(2) + (py - (y1 + t * dy)).powi(2)).sqrt()
}

pub fn mount(canvas_id: &str, body: &str) -> Result<(), String> {
    mount_graph(canvas_id, graph2d::build_from_json(body))
}

/// Display a finished graph (Round 31, N12): same path as `mount`, just without JSON —
/// used by the GEXF import.
pub fn mount_graph(canvas_id: &str, graph: Graph) -> Result<(), String> {
    let doc = web_sys::window().ok_or("no window")?.document().ok_or("no document")?;
    let canvas: web_sys::HtmlCanvasElement = doc
        .get_element_by_id(canvas_id)
        .ok_or("no canvas")?
        .dyn_into()
        .map_err(|_| "not a canvas")?;
    let ctx = canvas
        .get_context("2d")
        .map_err(|e| format!("{e:?}"))?
        .ok_or("no 2d ctx")?
        .dyn_into::<web_sys::CanvasRenderingContext2d>()
        .map_err(|_| "not a 2d ctx")?;
    let mut graph = graph;
    match LAYOUT.with(|l| l.get()) {
        2 => graph2d::layout_layered(&mut graph),
        1 => graph2d::layout_force_seed(&mut graph),
        _ => {}
    }
    // Round 17: the selection survives a re-mount if the node still exists
    let prev_sel = CURRENT.with(|c| c.borrow().as_ref().and_then(|r| r.selected));
    let r = Renderer {
        graph,
        canvas,
        ctx,
        zoom: 1.0,
        pan_x: 0.0,
        pan_y: 0.0,
        running: true,
        selected: prev_sel,
        selected_edge: None,
        frames: 0,
        fps_window_start: js_sys::Date::now(),
        dpr: web_sys::window().map(|w| w.device_pixel_ratio()).unwrap_or(1.0).max(1.0),
        pos_cache: std::collections::HashMap::new(),
        pos_cache_ver: u64::MAX,
        buckets: Vec::new(),
        bucket_ver: (u64::MAX, u64::MAX),
        last_sig: Vec::new(),
        last_size: (0.0, 0.0),
        full_graph: None,
        node_styles: Vec::new(),
        node_styles_ver: (u64::MAX, u64::MAX),
        hit_grid: None,
        para: Vec::new(),
        para_ver: u64::MAX,
    };
    // Round 29: if aggregation stays on, it also applies to the new graph
    let mut r = r;
    if AGGREGATE.with(|a| a.get()) {
        r.full_graph = Some(r.graph.clone());
        r.graph = graph2d::aggregate_by_label(&r.graph);
        AGG_INFO.with(|i| i.set((r.graph.nodes.len() as u32, r.graph.edges.len() as u32)));
    }
    CURRENT.with(|c| *c.borrow_mut() = Some(r));
    sync_canvas_size_pub();
    bump_positions_version();
    GRAPH_VERSION.with(|v| v.set(v.get().wrapping_add(1)));
    // Round 12: new graphs start fitted instead of at 100 % somewhere in space
    fit_view();
    // Round 20: draw the first frame immediately — otherwise the Canvas stays empty while
    // the rAF loop isn't running (throttled tab, headless, hidden page)
    CURRENT.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            render(r);
        }
    });
    start_loop();
    wire_events();
    Ok(())
}

pub fn toggle_physics() {
    CURRENT.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            r.running = !r.running;
        }
    });
}

pub fn set_running(on: bool) {
    CURRENT.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            r.running = on;
        }
    });
}

pub fn is_running() -> bool {
    with_renderer(false, |r| r.running)
}

/// Merge on/off (A12): on = new Query results are unified with the existing graph.
pub fn set_merge(on: bool) -> bool {
    MERGE.with(|m| m.set(on));
    on
}

pub fn merge_on() -> bool {
    MERGE.with(|m| m.get())
}

/// Merge a result into the existing graph (A12) — positions are preserved.
/// If label aggregation is active, merging happens into the original graph and aggregation reruns.
pub fn merge_graph(add: &Graph) -> graph2d::MergeStats {
    let stats = CURRENT.with(|c| {
        let mut cell = c.borrow_mut();
        let Some(r) = cell.as_mut() else { return graph2d::MergeStats::default() };
        if let Some(full) = r.full_graph.as_mut() {
            let st = graph2d::merge(full, add);
            r.graph = graph2d::aggregate_by_label(full);
            st
        } else {
            graph2d::merge(&mut r.graph, add)
        }
    });
    GRAPH_VERSION.with(|v| v.set(v.get().wrapping_add(1)));
    bump_positions_version();
    stats
}

/// Merge a result body (Engine JSON) into the existing graph (A12).
pub fn merge_body(body: &str) -> graph2d::MergeStats {
    let add = graph2d::build_from_json(body);
    merge_graph(&add)
}

/// Toggle multi-selection (Shift+click) — returns the new count (A18).
pub fn toggle_multi(id: u64) -> usize {
    let n = MULTI.with(|m| {
        let mut set = m.borrow_mut();
        if !set.remove(&id) {
            set.insert(id);
        }
        set.len()
    });
    bump_view_gen();
    bump_selection();
    n
}

/// Clear the multi-selection (A18).
pub fn clear_multi() -> usize {
    MULTI.with(|m| m.borrow_mut().clear());
    bump_view_gen();
    bump_selection();
    0
}

pub fn multi_count() -> usize {
    MULTI.with(|m| m.borrow().len())
}

/// Nodes of the multi-selection, ascending (A18/A19).
pub fn multi_nodes() -> Vec<u64> {
    let mut v: Vec<u64> = MULTI.with(|m| m.borrow().iter().copied().collect());
    v.sort_unstable();
    v
}

/// Rectangular selection: all nodes in the rectangle (world coordinates) — replaces the multi-selection (A18).
pub fn select_in_rect(x0: f64, y0: f64, x1: f64, y1: f64) -> usize {
    let hits: Vec<u64> = with_renderer(Vec::new(), |r| graph2d::nodes_in_rect(&r.graph, x0, y0, x1, y1));
    let n = hits.len();
    MULTI.with(|m| {
        let mut set = m.borrow_mut();
        set.clear();
        set.extend(hits);
    });
    bump_view_gen();
    bump_selection();
    n
}

/// Set/clear the rectangle while dragging (A18) — `None` hides it.
pub fn set_drag_rect(rect: Option<(f64, f64, f64, f64)>) {
    DRAG_RECT.with(|d| d.set(rect));
    bump_view_gen();
}

/// Pin all nodes of the multi-selection (A19).
pub fn pin_multi() -> usize {
    let ids = multi_nodes();
    for id in &ids {
        pin_node(*id);
    }
    ids.len()
}

/// Hide all nodes of the multi-selection (A19): their label is filtered via the legend.
pub fn hide_multi() -> usize {
    let labels: std::collections::HashSet<String> = with_renderer(std::collections::HashSet::new(), |r| {
        let ids: std::collections::HashSet<u64> = MULTI.with(|m| m.borrow().clone());
        r.graph.nodes.iter().filter(|n| ids.contains(&n.id)).map(|n| n.label.clone()).collect()
    });
    let n = labels.len();
    HIDDEN_LABELS.with(|h| {
        let mut set = h.borrow_mut();
        for l in labels {
            set.insert(l);
        }
    });
    bump_view_gen();
    bump_positions_version();
    n
}

fn bump_view_gen() {
    VIEW_GEN.with(|g| g.set(g.get().wrapping_add(1)));
}

/// Isolate on/off (A16). Only takes effect together with a set focus.
pub fn set_isolate(on: bool) -> bool {
    ISOLATE.with(|i| i.set(on));
    VIEW_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    on
}

pub fn isolate_on() -> bool {
    ISOLATE.with(|i| i.get())
}

/// Edges of the current graph (for the counters in the Toolbar toggles, A14).
pub fn edge_total() -> usize {
    with_renderer(0, |r| r.graph.edges.len())
}

/// Nodes of the current graph (A14).
pub fn node_total() -> usize {
    with_renderer(0, |r| r.graph.nodes.len())
}

/// Number of search hits — the same search as in the jump, just the count (A13).
pub fn search_hit_count(q: &str) -> usize {
    search_nodes(q, usize::MAX).len()
}

/// True while the render loop (tick) holds the CURRENT borrow. Readers that would
/// silently fall back to defaults via with_renderer must skip then — tick calls
/// refresh_badges every 2s from inside the borrow (toolbar review: label filter).
pub fn current_borrowed() -> bool {
    CURRENT.with(|c| c.try_borrow().is_err())
}

/// Edge search (toolbar review, SHOW group): matches the edge type/label,
/// returns (edge index, label, from, to). Indices are stable while the graph is unchanged.
pub fn search_edges(q: &str, limit: usize) -> Vec<(usize, String, u64, u64)> {
    let needle = q.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    with_renderer(Vec::new(), |r| {
        r.graph
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| e.label.to_lowercase().contains(&needle))
            .take(limit)
            .map(|(i, e)| (i, e.label.clone(), e.from, e.to))
            .collect()
    })
}

pub fn search_edge_count(q: &str) -> usize {
    search_edges(q, usize::MAX).len()
}

/// Jump to an edge: center the view on its midpoint and select it (toolbar review).
pub fn focus_edge(i: usize) -> bool {
    let geom = CURRENT.with(|c| {
        let cell = c.borrow();
        let r = cell.as_ref()?;
        let e = r.graph.edges.get(i)?;
        let pos = |id: u64| r.graph.nodes.iter().find(|n| n.id == id).map(|n| (n.x, n.y));
        let (x1, y1) = pos(e.from)?;
        let (x2, y2) = pos(e.to)?;
        let (w, h) = css_size(r);
        Some((w, h, r.zoom, (x1 + x2) / 2.0, (y1 + y2) / 2.0))
    });
    let Some((w, h, zoom, mx, my)) = geom else { return false };
    CURRENT.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            r.pan_x = w / 2.0 - mx * zoom;
            r.pan_y = h / 2.0 - my * zoom;
        }
    });
    set_selected_edge(Some(i));
    request_redraw();
    true
}

pub fn zoom_level() -> f64 {
    with_renderer(1.0, |r| r.zoom)
}

thread_local! {
    /// rAF loop only once — otherwise one permanent loop per mount (repeat analysis class D).
    static LOOP_RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn start_loop() {
    if LOOP_RUNNING.with(|l| l.replace(true)) {
        return;
    }
    let window = web_sys::window().unwrap();
    let f = Closure::wrap(Box::new(tick) as Box<dyn FnMut()>);
    window.request_animation_frame(f.as_ref().unchecked_ref()).ok();
    f.forget();
}

fn tick() {
    // Round 24: request the next frame FIRST — otherwise any error in the frame
    // (panic, exception) ends the whole rAF chain and the Canvas stops forever.
    if let Some(win) = web_sys::window() {
        let f = Closure::wrap(Box::new(tick) as Box<dyn FnMut()>);
        win.request_animation_frame(f.as_ref().unchecked_ref()).ok();
        f.forget();
    }
    // Round 25: update the Canvas height cap (the layout shifts when results
    // arrive or the Toolbar wraps)
    crate::ui::query_view::sync_graph_height_limit();
    let mut badges_stale = false;
    // Toolbar review: the 2s cadence must NOT call refresh_badges from inside the
    // CURRENT borrow — with_renderer readers (selection() for badge-sel etc.) would
    // silently fall back to defaults and overwrite correct badges with "none".
    let mut fps_due = false;
    CURRENT.with(|c| {
        let mut cell = c.borrow_mut();
        let Some(r) = cell.as_mut() else { return };
        // Round 20: track dpr — when the monitor changes (HiDPI), the drawing transform
        // must match the buffer, otherwise drawing is distorted or clipped
        r.dpr = web_sys::window().map(|w| w.device_pixel_ratio()).unwrap_or(1.0).max(1.0);
        // Match the buffer to the CSS size on every frame — otherwise the Canvas distorts on resize (point 5)
        sync_canvas_size(&r.canvas);
        // Round 27: size changed (drag handle, fullscreen, window) → keep the view centered.
        // The world center stays where it was: screen = pan + zoom·world, so the content
        // moves along by half the size difference. Zoom stays unchanged.
        let (gw, gh) = css_size(r);
        let (lw, lh) = r.last_size;
        if lw > 0.0 && lh > 0.0 && ((gw - lw).abs() > 0.5 || (gh - lh).abs() > 0.5) {
            r.pan_x += (gw - lw) / 2.0;
            r.pan_y += (gh - lh) / 2.0;
            r.last_size = (gw, gh);
        } else if lw <= 0.0 || lh <= 0.0 {
            r.last_size = (gw, gh);
        }
        let phys = style::current().physics;
        let (cw, ch) = css_size(r);
        if r.running && phys.enabled {
            // Frame budget: layout step with dt, then render; parameters from the Style editor
            let dt = 0.016;
            let params = graph2d::LayoutParams {
                dt,
                repulsion: phys.repulsion,
                spring_len: phys.spring_len,
                spring_k: phys.spring_k,
                damping: phys.damping,
                width: cw,
                height: ch,
            };
            // Round 29: pinned nodes are not integrated
            PIN_SET.with(|pins| graph2d::force_tick_with_pins(&mut r.graph, &params, &pins.borrow()));
            bump_positions_version();
        }
        // Round 17: draw only when something changed (idle = no drawing work)
        let sig = frame_signature(r);
        let forced = FORCE_REDRAW.with(|f| f.replace(false));
        let dirty = forced || sig != r.last_sig;
        TICK_COUNT.with(|t| t.set(t.get() + 1));
        if dirty {
            DRAW_COUNT.with(|d| d.set(d.get() + 1));
            r.last_sig = sig;
            // Round 20: performance.now() instead of Date.now() — Date has only 1 ms resolution,
            // so the badge always showed "0.0 ms/frame".
            let t0 = now_ms();
            render(r);
            let t1 = now_ms();
            let ms = (t1 - t0).max(0.0);
            FRAME_MS.with(|f| {
                let prev = f.get();
                // moving average (initial value = first frame)
                let next = if prev <= 0.0 { ms } else { prev * 0.8 + ms * 0.2 };
                f.set(next);
            });
            // Round 31: write visibility/aggregation into the badge right after drawing,
            // when they changed — not only in the 2-s cadence.
            let stamp = (VISIBLE_COUNT.with(|c| c.get()), AGG_INFO.with(|i| i.get()));
            if BADGE_STAMP.with(|s| s.get()) != stamp {
                BADGE_STAMP.with(|s| s.set(stamp));
                badges_stale = true;
            }
        }
        // Count FPS
        r.frames += 1;
        let now = js_sys::Date::now();
        if now - r.fps_window_start >= 2000.0 {
            let fps = r.frames as f64 * 1000.0 / (now - r.fps_window_start);
            if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
                // Round 28 (Watchlist class I): fps now lives only in the badge. Previously
                // this 2-s cadence wrote the page title and thereby overwrote click info/hooks.
                if let Some(badge) = doc.get_element_by_id("fps-badge") {
                    badge.set_text_content(Some(&format!("fps {:.0} · {} {} · LOD {}", fps, r.graph.nodes.len(), crate::i18n::t("nodes"), graph2d::lod_level(r.graph.nodes.len()))));
                }
            }
            // Always refresh badges (also in 3D, without fps badge) — deferred to after
            // the borrow (see fps_due above), never from inside it.
            fps_due = true;
            r.frames = 0;
            r.fps_window_start = now;
        }
    });
    // after the borrow: refresh_badges reads several renderer fields and would otherwise
    // fall back to the default values with "already mutably borrowed".
    if badges_stale || fps_due {
        crate::ui::query_view::refresh_badges();
    }
}

/// Signature of all display-relevant states — if unchanged, nothing is drawn.
fn frame_signature(r: &Renderer) -> Vec<u64> {
    v_sig(r)
}

fn v_sig(r: &Renderer) -> Vec<u64> {
    let hidden_sum = |set: &std::collections::HashSet<String>| -> u64 {
        (set.len() as u64) << 32 | set.iter().map(|x| x.len() as u64).sum::<u64>()
    };
    let hl = HIDDEN_LABELS.with(|h| hidden_sum(&h.borrow()));
    let hb = HIDDEN_EDGES.with(|h| hidden_sum(&h.borrow()));
    vec![
        r.zoom.to_bits(),
        r.pan_x.to_bits(),
        r.pan_y.to_bits(),
        positions_version(),
        graph_version(),
        style::current_gen(),
        edges_visible() as u64,
        axes_visible() as u64,
        r.selected.unwrap_or(u64::MAX),
        r.selected_edge.map(|i| i as u64).unwrap_or(u64::MAX),
        r.running as u64,
        LAYOUT.with(|l| l.get()) as u64,
        hl,
        hb,
        SCORES.with(|s| s.borrow().as_ref().map(|m| m.len() as u64).unwrap_or(0)),
        r.canvas.width() as u64,
        r.canvas.height() as u64,
        r.dpr.to_bits(),
        VIEW_GEN.with(|g| g.get()),
        ISOLATE.with(|i| i.get()) as u64,
    ]
}

/// Hide/show a label (the legend acts as a filter) — Round 17.
pub fn set_label_hidden(label: &str, hidden: bool) {
    HIDDEN_LABELS.with(|h| {
        let mut set = h.borrow_mut();
        if hidden {
            set.insert(label.to_string());
        } else {
            set.remove(label);
        }
    });
    bump_positions_version();
}

/// Hide/show an Edge type (the legend acts as a filter) — Round 17.
pub fn set_edge_type_hidden(label: &str, hidden: bool) {
    HIDDEN_EDGES.with(|h| {
        let mut set = h.borrow_mut();
        if hidden {
            set.insert(label.to_string());
        } else {
            set.remove(label);
        }
    });
    bump_positions_version();
}

/// Hide/show all node labels at once (legend, N9 — Round 31).
pub fn set_all_labels_hidden(hidden: bool) {
    if hidden {
        let all: std::collections::HashSet<String> = with_renderer(std::collections::HashSet::new(), |r| {
            r.graph.nodes.iter().map(|n| n.label.clone()).collect()
        });
        HIDDEN_LABELS.with(|h| *h.borrow_mut() = all);
    } else {
        HIDDEN_LABELS.with(|h| h.borrow_mut().clear());
    }
    VIEW_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    bump_positions_version();
}

/// Hide/show all edge types at once (legend, N9 — Round 31).
pub fn set_all_edge_types_hidden(hidden: bool) {
    if hidden {
        let all: std::collections::HashSet<String> = with_renderer(std::collections::HashSet::new(), |r| {
            r.graph.edges.iter().map(|e| e.label.clone()).collect()
        });
        HIDDEN_EDGES.with(|h| *h.borrow_mut() = all);
    } else {
        HIDDEN_EDGES.with(|h| h.borrow_mut().clear());
    }
    VIEW_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    bump_positions_version();
}

fn counted_labels(items: impl Iterator<Item = String>, hidden: std::collections::HashSet<String>) -> Vec<(String, usize, bool)> {
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for l in items {
        *counts.entry(l).or_insert(0) += 1;
    }
    let mut out: Vec<(String, usize, bool)> = counts
        .into_iter()
        .map(|(l, n)| {
            let h = hidden.contains(&l);
            (l, n, h)
        })
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out
}

/// (Label, count, hidden) for the legend — Round 17.
pub fn label_stats() -> Vec<(String, usize, bool)> {
    CURRENT.with(|c| {
        let cell = c.borrow();
        let Some(r) = cell.as_ref() else { return Vec::new() };
        let hidden = HIDDEN_LABELS.with(|h| h.borrow().clone());
        counted_labels(r.graph.nodes.iter().map(|n| n.label.clone()), hidden)
    })
}

/// (Edge type, count, hidden) for the legend — Round 17.
pub fn edge_type_stats() -> Vec<(String, usize, bool)> {
    CURRENT.with(|c| {
        let cell = c.borrow();
        let Some(r) = cell.as_ref() else { return Vec::new() };
        let hidden = HIDDEN_EDGES.with(|h| h.borrow().clone());
        counted_labels(r.graph.edges.iter().map(|e| e.label.clone()), hidden)
    })
}

/// Search nodes (key or label, case-insensitive) — Round 17.
pub fn search_nodes(q: &str, limit: usize) -> Vec<(u64, String, String)> {
    let needle = q.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    CURRENT.with(|c| {
        let cell = c.borrow();
        let Some(r) = cell.as_ref() else { return Vec::new() };
        let mut out: Vec<(u64, String, String)> = Vec::new();
        for n in &r.graph.nodes {
            if n.key.to_lowercase().contains(&needle) || n.label.to_lowercase().contains(&needle) {
                out.push((n.id, n.label.clone(), n.key.clone()));
                if out.len() >= limit {
                    break;
                }
            }
        }
        out
    })
}

/// Select a node and bring it to the center of the screen (search hit) — Round 17.
pub fn focus_node(id: u64) -> bool {
    CURRENT.with(|c| {
        let mut cell = c.borrow_mut();
        let Some(r) = cell.as_mut() else { return false };
        let Some(n) = r.graph.nodes.iter().find(|n| n.id == id) else { return false };
        let (x, y) = (n.x, n.y);
        let _ = id;
        let (w, h) = css_size(r);
        r.pan_x = w / 2.0 - x * r.zoom;
        r.pan_y = h / 2.0 - y * r.zoom;
        true
    });
    set_selected(Some(id));
    true
}

/// Center on a coordinate (world coordinate) — Round 17 (path/analysis jumps).
pub fn center_on(x: f64, y: f64) {
    CURRENT.with(|c| {
        let mut cell = c.borrow_mut();
        let Some(r) = cell.as_mut() else { return };
        let (w, h) = css_size(r);
        r.pan_x = w / 2.0 - x * r.zoom;
        r.pan_y = h / 2.0 - y * r.zoom;
    });
}

/// Set the layout mode (0 spiral, 1 force, 2 hierarchical) and apply it — Round 17.
pub fn set_layout(kind: u8) -> u8 {
    LAYOUT.with(|l| l.set(kind));
    CURRENT.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            match kind {
                2 => graph2d::layout_layered(&mut r.graph),
                1 => graph2d::layout_force_seed(&mut r.graph),
                _ => graph2d::layout_spiral(&mut r.graph),
            }
            r.running = kind == 1;
        }
    });
    bump_positions_version();
    fit_view();
    kind
}

pub fn layout_kind() -> u8 {
    LAYOUT.with(|l| l.get())
}

/// Minimap click: set the visible portion to (fx, fy) in the graph area — Round 17.
pub fn minimap_goto(fx: f64, fy: f64) {
    CURRENT.with(|c| {
        let mut cell = c.borrow_mut();
        let Some(r) = cell.as_mut() else { return };
        let Some((x0, y0, x1, y1)) = graph_bbox(&r.graph) else { return };
        let span = ((x1 - x0).max(y1 - y0)).max(1.0);
        let (cx, cy) = (x0 + fx * span, y0 + fy * span);
        let (w, h) = css_size(r);
        r.pan_x = w / 2.0 - cx * r.zoom;
        r.pan_y = h / 2.0 - cy * r.zoom;
    });
}

fn render(r: &mut Renderer) {
    let (w, h) = css_size(r);
    let dpr = r.dpr.max(1.0);
    let ctx = &r.ctx;
    // Round 17: draw in CSS pixels, the buffer is dpr times larger (sharp on HiDPI)
    ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0).ok();
    ctx.set_fill_style_str(super::style::canvas_bg());
    ctx.fill_rect(0.0, 0.0, w, h);
    let lod = graph2d::lod_level(r.graph.nodes.len());
    // UI zoom (root font size) — once per frame, never per node (getComputedStyle is expensive)
    let ui = super::style::ui_scale();
    // ---------- Caches: positions (rebuilt only on change) ----------
    let pv = positions_version();
    if r.pos_cache_ver != pv || r.pos_cache.len() != r.graph.nodes.len() {
        r.pos_cache.clear();
        r.pos_cache.reserve(r.graph.nodes.len());
        for n in &r.graph.nodes {
            r.pos_cache.insert(n.id, (n.x, n.y));
        }
        r.pos_cache_ver = pv;
    }
    // ---------- Caches: edge buckets by style ----------
    let bver = (graph_version(), style::current_gen());
    if r.bucket_ver != bver {
        let sheet = style::current();
        let mut index: std::collections::HashMap<(String, u64, bool), usize> = std::collections::HashMap::new();
        r.buckets.clear();
        for (i, e) in r.graph.edges.iter().enumerate() {
            let st = sheet.resolve_edge(&e.label);
            let key = (st.color.clone(), st.width.to_bits(), st.arrows);
            let slot = match index.get(&key) {
                Some(&k) => k,
                None => {
                    r.buckets.push((st.color, st.width, st.arrows, Vec::new()));
                    let k = r.buckets.len() - 1;
                    index.insert(key, k);
                    k
                }
            };
            r.buckets[slot].3.push(i);
        }
        r.bucket_ver = bver;
    }
    let sheet = style::current();
    // ---------- Caches: node styles per index (A3) and hit grid (A2) ----------
    let sver = (graph_version(), style::current_gen());
    if r.node_styles_ver != sver || r.node_styles.len() != r.graph.nodes.len() {
        r.node_styles.clear();
        r.node_styles.reserve(r.graph.nodes.len());
        for n in &r.graph.nodes {
            let st = sheet.resolve_node(&n.label);
            r.node_styles.push((st.color.clone(), st.size, st.show_label));
        }
        r.node_styles_ver = sver;
    }
    // Round 31 (A27): detect parallel edges — (position in the pair, count in the pair)
    let gv = graph_version();
    if r.para_ver != gv || r.para.len() != r.graph.edges.len() {
        r.para = graph2d::parallel_edges(&r.graph);
        r.para_ver = gv;
    }
    let pv_now = positions_version();
    if r.hit_grid.as_ref().map(|(v, _)| *v != pv_now).unwrap_or(true) {
        let mut g = super::grid::Grid::new(48.0);
        for (i, n) in r.graph.nodes.iter().enumerate() {
            g.insert(i, n.x, n.y, n.x, n.y);
        }
        r.hit_grid = Some((pv_now, g));
    }
    let mut stats = [0u64; STAT_LEN];
    let view = viewport_world(r);
    // Round 24: focus (neighborhood) and path highlight
    let focus_set = FOCUS_SET.with(|f| f.borrow().clone());
    let multi_set = MULTI.with(|m| m.borrow().clone());
    let path = PATH.with(|p| p.borrow().clone());
    // Chain mode (Round 34): the path becomes the focus so the rest is dimmed.
    let chain = chain_on() && path.is_some();
    let step = CHAIN_STEP.with(|c| c.get());
    let chain_set: std::collections::HashSet<u64> = if chain {
        path.as_ref()
            .map(|(n, _)| {
                let take = if step == 0 { n.len() } else { step.min(n.len()) };
                n.iter().take(take).copied().collect()
            })
            .unwrap_or_default()
    } else {
        std::collections::HashSet::new()
    };
    let focus_set = if chain_set.is_empty() { focus_set } else { chain_set.clone() };
    let isolate = ISOLATE.with(|i| i.get()) && !focus_set.is_empty();
    // Isolate: draw only the neighborhood; otherwise the rest is dimmed instead of hidden
    let dim_active = !focus_set.is_empty() && !isolate;
    // ---------- Hidden labels (legend = filter) ----------
    let mut hidden_node_ids: std::collections::HashSet<u64> = HIDDEN_LABELS.with(|h| {
        let set = h.borrow();
        if set.is_empty() {
            return std::collections::HashSet::new();
        }
        r.graph
            .nodes
            .iter()
            .filter(|n| set.contains(&n.label))
            .map(|n| n.id)
            .collect()
    });
    // Toolbar review: global Nodes on/off and the Max-Nodes cap feed the same draw
    // filter as the legend — edges skip automatically when an endpoint is hidden.
    if !SHOW_NODES.with(|s| s.get()) {
        hidden_node_ids.extend(r.graph.nodes.iter().map(|n| n.id));
    } else {
        let cap = MAX_NODES.with(|c| c.get());
        if cap > 0 && r.graph.nodes.len() > cap {
            hidden_node_ids.extend(r.graph.nodes.iter().skip(cap).map(|n| n.id));
        }
    }
    let hidden_edges: std::collections::HashSet<String> = HIDDEN_EDGES.with(|h| h.borrow().clone());
    ctx.save();
    ctx.translate(r.pan_x, r.pan_y).ok();
    ctx.scale(r.zoom, r.zoom).ok();
    // ---------- Edges (with culling + filter) ----------
    let show_edges = edges_visible();
    // Round 31: collect visible segments once — edge labels and arrows previously re-read
    // the graph and culled a second time (A3).
    let mut segs: Vec<(f64, f64, f64, f64, &str)> = Vec::new();
    if show_edges {
        for (color, width, arrows, idxs) in &r.buckets {
            ctx.set_stroke_style_str(color);
            ctx.set_line_width(width / r.zoom);
            // Focus mode: draw edges outside the neighborhood dimmed (two passes,
            // so globalAlpha only hits the dimmed edges)
            let mut draw_pass = |want_focus: bool, alpha: f64, drawn: &mut Vec<(f64, f64, f64, f64)>| {
                ctx.set_global_alpha(alpha);
                ctx.begin_path();
                for &i in idxs {
                    let Some(e) = r.graph.edges.get(i) else { continue };
                    if hidden_edges.contains(&e.label) {
                        continue;
                    }
                    if hidden_node_ids.contains(&e.from) || hidden_node_ids.contains(&e.to) {
                        continue;
                    }
                    let inside = focus_set.contains(&e.from) && focus_set.contains(&e.to);
                    if dim_active && inside != want_focus {
                        continue;
                    }
                    if isolate && !inside {
                        continue;
                    }
                    let (Some(&(x1, y1)), Some(&(x2, y2))) = (r.pos_cache.get(&e.from), r.pos_cache.get(&e.to)) else {
                        continue;
                    };
                    if !segment_in_view(x1, y1, x2, y2, view) {
                        if want_focus {
                            stats[STAT_EDGES_CULLED] += 1;
                        }
                        continue;
                    }
                    // Round 31 (A27/A28): loop for self-edges, arc for parallel edges —
                    // the decision lives in `graph2d::edge_path` and is host-tested.
                    let (pi, pn) = r.para.get(i).copied().unwrap_or((0, 0));
                    let path = graph2d::edge_path(e.from == e.to, (x1, y1), (x2, y2), pi, pn, 26.0 / r.zoom);
                    let seg = match path {
                        graph2d::EdgePath::SelfLoop { r: rr } => {
                            ctx.move_to(x1 + rr, y1);
                            ctx.arc(x1, y1 - rr, rr, 0.0, std::f64::consts::TAU).ok();
                            Some((x1, y1 - rr * 3.0, x1, y1 - rr))
                        }
                        graph2d::EdgePath::Curve { cx, cy } => {
                            ctx.move_to(x1, y1);
                            ctx.quadratic_curve_to(cx, cy, x2, y2);
                            // last tangent instead of the full edge: arrow direction and label fit
                            Some((cx, cy, x2, y2))
                        }
                        graph2d::EdgePath::Line => {
                            ctx.move_to(x1, y1);
                            ctx.line_to(x2, y2);
                            Some((x1, y1, x2, y2))
                        }
                    };
                    stats[STAT_EDGES] += 1;
                    if let Some((sx, sy, ex, ey)) = seg {
                        if e.from != e.to {
                            drawn.push((sx, sy, ex, ey));
                        }
                        if want_focus {
                            segs.push((sx, sy, ex, ey, e.label.as_str()));
                        }
                    }
                    if want_focus {
                        segs.push((x1, y1, x2, y2, e.label.as_str()));
                    }
                }
                ctx.stroke();
                ctx.set_global_alpha(1.0);
            };
            let mut drawn: Vec<(f64, f64, f64, f64)> = Vec::new();
            if dim_active {
                // first the dimmed rest, then the neighborhood at full opacity
                draw_pass(false, 0.10, &mut drawn);
            }
            draw_pass(true, 1.0, &mut drawn);
            // Arrowheads only from a zoom level where they can be told apart — Round 17
            if *arrows && lod < 2 && r.zoom >= 0.55 {
                ctx.set_fill_style_str(color);
                for (x1, y1, x2, y2) in &drawn {
                    // Round 31 (A29): couple the head to the edge length — a constant
                    // 8-px head was larger than the edge itself on short edges.
                    let len = ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt();
                    let ah = (8.0 / r.zoom).min(len * 0.35);
                    if ah < 1.2 / r.zoom {
                        continue;
                    }
                    arrow_head(ctx, *x1, *y1, *x2, *y2, ah);
                    stats[STAT_ARROWS] += 1;
                }
            }
        }
    }
    // ---------- Nodes (with culling) ----------
    let mut label_boxes: Vec<(f64, f64, f64, f64)> = Vec::with_capacity(256);
    // Round 31 (A2): label overlap via a grid instead of "each label against all" (was O(n²)).
    let mut label_grid = super::grid::Grid::new((64.0 / r.zoom.max(1e-4)).max(8.0));
    let label_budget = if lod == 0 { 700usize } else { 250 };
    // Round 31 (N16): at the type tier each type is named only once — otherwise
    // the same type name would sit on every node and the image would be unreadable.
    let mut types_named: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut node_count_visible = 0usize;
    for (ni, n) in r.graph.nodes.iter().enumerate() {
        if hidden_node_ids.contains(&n.id) {
            continue;
        }
        if isolate && !focus_set.contains(&n.id) {
            stats[STAT_NODES_CULLED] += 1;
            continue;
        }
        // Round 31 (A3): style per index from the cache — no style lookup per node and frame.
        let owned;
        let (st_color, st_size, st_show) = match r.node_styles.get(ni) {
            Some((c, sz, sh)) => (c.as_str(), *sz, *sh),
            None => {
                owned = sheet.resolve_node(&n.label);
                (owned.color.as_str(), owned.size, owned.show_label)
            }
        };
        let base = if lod == 0 { st_size } else { 2.5 };
        let score = SCORES.with(|s| s.borrow().as_ref().and_then(|m| m.get(&n.id).copied()));
        let rad = match score {
            Some(t) => base * (1.0 + 2.5 * t),
            None => base,
        };
        // Round 20: minimum size in screen pixels — at low zoom (overview) a node
        // would be 6 * 0.07 = 0.4 px and thus invisible (the Canvas then looks empty).
        let rad = rad.max(MIN_NODE_PX * ui / r.zoom.max(1e-4)).min(MAX_NODE_PX * ui / r.zoom.max(1e-4));
        let pad = rad + 4.0 / r.zoom;
        if n.x + pad < view.0 || n.x - pad > view.2 || n.y + pad < view.1 || n.y - pad > view.3 {
            stats[STAT_NODES_CULLED] += 1;
            continue;
        }
        node_count_visible += 1;
        let selected = r.selected == Some(n.id) || multi_set.contains(&n.id);
        let color = if selected {
            style::SELECTED_COLOR
        } else if let Some(t) = score {
            &crate::analysis::score_color(t)
        } else {
            st_color
        };
        let dimmed = dim_active && !focus_set.contains(&n.id);
        ctx.set_global_alpha(if dimmed { 0.12 } else { 1.0 });
        ctx.set_fill_style_str(color);
        ctx.begin_path();
        ctx.arc(n.x, n.y, rad.max(0.5), 0.0, std::f64::consts::TAU).ok();
        ctx.fill();
        ctx.set_global_alpha(1.0);
        if selected {
            ctx.set_stroke_style_str("#a54e44");
            ctx.set_line_width(2.0 / r.zoom);
            ctx.stroke();
        }
        if !dimmed && is_pinned(n.id) {
            // Round 29: pinned nodes get an ink ring — one sees what stays put
            ctx.set_stroke_style_str(super::style::canvas_ink());
            ctx.set_line_width(1.8 / r.zoom);
            ctx.begin_path();
            ctx.arc(n.x, n.y, rad + 2.5 / r.zoom, 0.0, std::f64::consts::TAU).ok();
            ctx.stroke();
        }
        // Round 34: hop digits in chain mode (small circle top-left of the node)
        if chain && !dimmed {
            if let Some(pos) = path.as_ref().and_then(|(ns, _)| ns.iter().position(|id| *id == n.id)) {
                let fs = (11.0 / r.zoom).max(6.0);
                let cr = fs * 0.95;
                let (bx, by) = (n.x - rad - cr * 1.2, n.y - rad - cr * 0.7);
                ctx.begin_path();
                ctx.arc(bx, by, cr, 0.0, std::f64::consts::TAU).ok();
                ctx.set_fill_style_str(super::style::canvas_bg());
                ctx.fill();
                ctx.set_stroke_style_str(super::style::canvas_ink());
                ctx.set_line_width(1.2 / r.zoom);
                ctx.stroke();
                draw_text_halo(ctx, &format!("{}", pos + 1), bx - fs * 0.32, by + fs * 0.36, fs, super::style::canvas_ink());
            }
        }
        // Round 31 (N16): Semantic Zoom — low zoom shows the type name, high zoom the identity
        if !dimmed && st_show && node_labels_visible() && label_boxes.len() < label_budget {
            let type_tier = crate::view::semantic::tier(r.zoom) == crate::view::semantic::Tier::Type;
            if type_tier && !types_named.insert(n.label.as_str()) {
                continue;
            }
            if let Some(text) = crate::view::semantic::label_for(r.zoom, &n.label, &n.key) {
                let fs = LABEL_PX * ui / r.zoom.max(1e-4);
                let bw = text.len() as f64 * fs * 0.6;
                let bh = fs * 1.25;
                let (tx, ty) = (n.x + rad + 2.0, n.y + 3.0);
                let box_ = (tx, ty - bh, bw, bh);
                if !label_taken(&label_grid, &label_boxes, box_) {
                    label_grid.insert(label_boxes.len(), box_.0, box_.1, box_.0 + box_.2, box_.1 + box_.3);
                    label_boxes.push(box_);
                    draw_text_halo(ctx, text, tx, ty, fs, super::style::canvas_ink());
                    stats[STAT_LABELS] += 1;
                } else {
                    stats[STAT_LABEL_SKIPPED] += 1;
                }
            }
        }
    }
    // Direction arrows on the chain links (Round 35): show the data direction of the edge,
    // so a chain is not mistaken for an undirected line.
    if let Some((_, edges)) = &path {
        let z = r.zoom.max(1e-4);
        ctx.set_stroke_style_str("#a54e44");
        ctx.set_fill_style_str("#a54e44");
        ctx.set_line_width(2.4 / z);
        for ei in edges {
            let Some(e) = r.graph.edges.get(*ei) else { continue };
            let (Some(&(ax, ay)), Some(&(bx, by))) = (r.pos_cache.get(&e.from), r.pos_cache.get(&e.to)) else { continue };
            let (dx, dy) = (bx - ax, by - ay);
            let len = (dx * dx + dy * dy).sqrt().max(1e-6);
            let (ux, uy) = (dx / len, dy / len);
            let (px, py) = (ax + dx * 0.62, ay + dy * 0.62);
            let sp = 8.0 / z;
            ctx.begin_path();
            ctx.move_to(px, py);
            ctx.line_to(px - ux * sp + uy * sp * 0.55, py - uy * sp - ux * sp * 0.55);
            ctx.line_to(px - ux * sp - uy * sp * 0.55, py - uy * sp + ux * sp * 0.55);
            ctx.close_path();
            ctx.fill();
        }
    }

    // ---------- Edge labels (only when zoomed in) ----------
    // Round 31 (A3): from the already drawn segments instead of a second pass over all
    // edges with culling and style lookup again.
    if show_edges && edge_labels_visible() && r.zoom >= 1.8 && lod < 2 {
        let fs = (9.0 / r.zoom).max(5.0);
        for (x1, y1, x2, y2, label) in &segs {
            if label.is_empty() || hidden_edges.contains(*label) || label_boxes.len() >= label_budget {
                continue;
            }
            let (mx, my) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0);
            let bw = label.len() as f64 * fs * 0.6;
            let bh = fs * 1.25;
            let box_ = (mx - bw / 2.0, my - bh, bw, bh);
            if label_taken(&label_grid, &label_boxes, box_) {
                stats[STAT_LABEL_SKIPPED] += 1;
                continue;
            }
            label_grid.insert(label_boxes.len(), box_.0, box_.1, box_.0 + box_.2, box_.1 + box_.3);
            label_boxes.push(box_);
            draw_text_halo(ctx, label, mx - bw / 2.0, my - 2.0, fs, "#3d4f5c");
            stats[STAT_EDGE_LABELS] += 1;
        }
    }
    // ---------- Axes (Round 15/16: origin bottom left, y up) ----------
    if axes_visible() {
        if let Some((x0, y0, x1, y1)) = graph_bbox(&r.graph) {
            let pad = ((x1 - x0).max(y1 - y0) * 0.12).max(24.0);
            let (ox, oy) = (x0 - pad, y1 + pad);
            ctx.set_line_width(2.0 / r.zoom);
            ctx.set_line_cap("round");
            ctx.set_stroke_style_str("#d05a4e");
            ctx.begin_path();
            ctx.move_to(ox, oy);
            ctx.line_to(x1 + pad, oy);
            ctx.stroke();
            ctx.set_stroke_style_str("#4e9a51");
            ctx.begin_path();
            ctx.move_to(ox, oy);
            ctx.line_to(ox, y0 - pad);
            ctx.stroke();
            let ah = 9.0 / r.zoom;
            ctx.set_fill_style_str("#d05a4e");
            ctx.begin_path();
            ctx.move_to(x1 + pad, oy);
            ctx.line_to(x1 + pad - ah, oy - ah * 0.5);
            ctx.line_to(x1 + pad - ah, oy + ah * 0.5);
            ctx.close_path();
            ctx.fill();
            ctx.set_fill_style_str("#4e9a51");
            ctx.begin_path();
            ctx.move_to(ox, y0 - pad);
            ctx.line_to(ox - ah * 0.5, y0 - pad + ah);
            ctx.line_to(ox + ah * 0.5, y0 - pad + ah);
            ctx.close_path();
            ctx.fill();
            ctx.set_font(&format!("{}px 'Space Mono', monospace", (13.0 / r.zoom).max(7.0)));
            ctx.set_fill_style_str("#d05a4e");
            let _ = ctx.fill_text("x", x1 + pad + 5.0 / r.zoom, oy + 4.0 / r.zoom);
            ctx.set_fill_style_str("#4e9a51");
            let _ = ctx.fill_text("y", ox - 14.0 / r.zoom, y0 - pad - 6.0 / r.zoom);
        }
    }
    // ---------- Path (Round 24): before the selection so selection rings lie on top ----------
    if let Some((nodes, edges)) = &path {
        if nodes.len() > 1 {
            let z = r.zoom.max(1e-4);
            let mut seg: Vec<(f64, f64, f64, f64)> = Vec::new();
            for ei in edges {
                if let Some(e) = r.graph.edges.get(*ei) {
                    if let (Some(&(x1, y1)), Some(&(x2, y2))) = (r.pos_cache.get(&e.from), r.pos_cache.get(&e.to)) {
                        seg.push((x1, y1, x2, y2));
                    }
                }
            }
            ctx.set_line_cap("round");
            // Halo (guava) + core (ink) — same visual language as the selection
            ctx.set_stroke_style_str("rgba(250,128,114,0.55)");
            ctx.set_line_width(11.0 / z);
            ctx.begin_path();
            for (x1, y1, x2, y2) in &seg {
                ctx.move_to(*x1, *y1);
                ctx.line_to(*x2, *y2);
            }
            ctx.stroke();
            ctx.set_stroke_style_str("#a54e44");
            ctx.set_line_width(3.5 / z);
            ctx.begin_path();
            for (x1, y1, x2, y2) in &seg {
                ctx.move_to(*x1, *y1);
                ctx.line_to(*x2, *y2);
            }
            ctx.stroke();
            // Mark the path nodes
            for id in nodes {
                let Some(&(x, y)) = r.pos_cache.get(id) else { continue };
                ctx.set_stroke_style_str("#a54e44");
                ctx.set_line_width(2.5 / z);
                ctx.begin_path();
                ctx.arc(x, y, (9.0 / z).max(5.0), 0.0, std::f64::consts::TAU).ok();
                ctx.stroke();
            }
        }
    }
    // ---------- Selection last ----------
    // Round 31 (A3): without cloning the position cache — the copy cost one
    // full HashMap pass per frame (9045 entries in the test graph).
    render_selection(r, &r.pos_cache, &sheet, lod);
    ctx.restore();
    // ---------- Rectangular selection (A18): rectangle in screen space ----------
    if let Some((x0, y0, x1, y1)) = DRAG_RECT.with(|d| d.get()) {
        let sx = |x: f64| x * r.zoom + r.pan_x;
        let sy = |y: f64| y * r.zoom + r.pan_y;
        let (px, py) = (sx(x0).min(sx(x1)), sy(y0).min(sy(y1)));
        let (pw, ph) = ((sx(x0) - sx(x1)).abs(), (sy(y0) - sy(y1)).abs());
        ctx.set_fill_style_str("rgba(47,111,84,0.10)");
        ctx.fill_rect(px, py, pw, ph);
        ctx.set_stroke_style_str("#2f6f54");
        ctx.set_line_width(1.5);
        ctx.stroke_rect(px, py, pw, ph);
    }
    // ---------- Minimap (own Canvas, screen space) ----------
    draw_minimap(r, w, h);
    // Frame metrics for badge, Smoke-Test and perf diagnostics (Round 31)
    stats[STAT_NODES] = node_count_visible as u64;
    FRAME_STATS.with(|c| c.set(stats));
    // Visibility info for the badge (Round 17)
    VISIBLE_COUNT.with(|c| c.set((node_count_visible as u64) << 32 | (r.graph.nodes.len() as u64 & 0xffff_ffff)));
}

thread_local! {
    /// (visible nodes << 32) | total — for the badge in the Toolbar (Round 17)
    static VISIBLE_COUNT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Smoothed render time in ms (Round 18) — for the FPS/ms badge
    static FRAME_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    /// Frames actually drawn (Round 30) — proves that idle does not draw (N7).
    static DRAW_COUNT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// rAF ticks executed (Round 30) — reference for the draw share.
    static TICK_COUNT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Smoothed render time in milliseconds (Round 18).
pub fn frame_ms() -> f64 {
    FRAME_MS.with(|f| f.get())
}

/// (drawn frames, executed ticks) — monotone counters for the idle check.
pub fn draw_stats() -> (u64, u64) {
    DRAW_COUNT.with(|d| TICK_COUNT.with(|t| (d.get(), t.get())))
}

/// Timestamp in milliseconds with sub-millisecond resolution (Round 20).
fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map(|p| p.now())
        .unwrap_or_else(js_sys::Date::now)
}

/// Visible vs. total nodes (Round 17) — for "1.234 / 9.045 visible".
pub fn visible_counts() -> (usize, usize) {
    VISIBLE_COUNT.with(|c| {
        let v = c.get();
        ((v >> 32) as usize, (v & 0xffff_ffff) as usize)
    })
}

/// Visible world rectangle (with margin), from zoom/pan and CSS size — culling basis.
fn viewport_world(r: &Renderer) -> (f64, f64, f64, f64) {
    let (w, h) = css_size(r);
    let margin = 80.0;
    (
        (-r.pan_x - margin) / r.zoom,
        (-r.pan_y - margin) / r.zoom,
        (w - r.pan_x + margin) / r.zoom,
        (h - r.pan_y + margin) / r.zoom,
    )
}

/// Does the segment intersect the visible rectangle? (rough, conservative check)
fn segment_in_view(x1: f64, y1: f64, x2: f64, y2: f64, view: (f64, f64, f64, f64)) -> bool {
    let (vx0, vy0, vx1, vy1) = view;
    !((x1 < vx0 && x2 < vx0) || (x1 > vx1 && x2 > vx1) || (y1 < vy0 && y2 < vy0) || (y1 > vy1 && y2 > vy1))
}

/// Does the box overlap an already placed one? (label collision, Round 17)
/// Is the box already occupied? Via the grid only candidates are checked instead of all labels
/// (Round 31, A2 — previously quadratic in the number of placed labels).
fn label_taken(
    grid: &super::grid::Grid,
    placed: &[(f64, f64, f64, f64)],
    b: (f64, f64, f64, f64),
) -> bool {
    grid.query(b.0, b.1, b.0 + b.2, b.1 + b.3)
        .into_iter()
        .any(|i| placed.get(i).map(|o| super::grid::boxes_overlap(*o, b)).unwrap_or(false))
}

/// Text with an outline in the canvas background colour (readable over edges and nodes) — Round 17.
fn draw_text_halo(ctx: &web_sys::CanvasRenderingContext2d, text: &str, x: f64, y: f64, fs: f64, color: &str) {
    ctx.set_font(&format!("{fs}px 'Space Mono', monospace"));
    ctx.set_line_width(fs * 0.32);
    ctx.set_stroke_style_str(super::style::canvas_bg());
    let _ = ctx.stroke_text(text, x, y);
    ctx.set_fill_style_str(color);
    let _ = ctx.fill_text(text, x, y);
}

/// Arrowhead at the target point of an edge.
fn arrow_head(ctx: &web_sys::CanvasRenderingContext2d, x1: f64, y1: f64, x2: f64, y2: f64, ah: f64) {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 || ah <= 0.0 {
        return;
    }
    let (ux, uy) = (dx / len, dy / len);
    let (bx, by) = (x2 - ux * ah * 1.5, y2 - uy * ah * 1.5);
    ctx.begin_path();
    ctx.move_to(x2, y2);
    ctx.line_to(bx - uy * ah * 0.6, by + ux * ah * 0.6);
    ctx.line_to(bx + uy * ah * 0.6, by - ux * ah * 0.6);
    ctx.close_path();
    ctx.fill();
}

/// Minimap: all nodes as points + rectangle of the visible portion — Round 17.
fn draw_minimap(r: &Renderer, w: f64, h: f64) {
    let Some(doc) = web_sys::window().and_then(|x| x.document()) else { return };
    let Some(el) = doc.get_element_by_id("graph-minimap") else { return };
    let Ok(canvas) = el.dyn_into::<web_sys::HtmlCanvasElement>() else { return };
    if canvas.client_width() <= 0 {
        return;
    }
    let mw = canvas.client_width() as f64;
    let mh = canvas.client_height().max(1) as f64;
    let Ok(Some(ctx)) = canvas.get_context("2d") else { return };
    let Ok(ctx) = ctx.dyn_into::<web_sys::CanvasRenderingContext2d>() else { return };
    if canvas.width() as f64 != mw || canvas.height() as f64 != mh {
        canvas.set_width(mw as u32);
        canvas.set_height(mh as u32);
    }
    ctx.set_fill_style_str(super::style::canvas_bg());
    ctx.fill_rect(0.0, 0.0, mw, mh);
    let Some((x0, y0, x1, y1)) = graph_bbox(&r.graph) else { return };
    let span = ((x1 - x0).max(y1 - y0)).max(1.0);
    let sx = mw / span;
    let sy = mh / span;
    // Nodes (thinned to ~2000 points so the minimap stays cheap)
    let step = (r.pos_cache.len() / 2000).max(1);
    ctx.set_fill_style_str("#4c6f86");
    for (i, (_id, &(x, y))) in r.pos_cache.iter().enumerate() {
        if i % step != 0 {
            continue;
        }
        let px = (x - x0) * sx;
        let py = (y - y0) * sy;
        ctx.fill_rect(px, py, 1.0, 1.0);
    }
    // Visible rectangle
    let (vx0, vy0, _, _) = viewport_world(r);
    let vw = w / r.zoom;
    let vh = h / r.zoom;
    ctx.set_stroke_style_str("#fa8072");
    ctx.set_line_width(1.5);
    ctx.stroke_rect((vx0 - x0) * sx, (vy0 - y0) * sy, vw * sx, vh * sy);
}

/// Make the selection visible (Round 16): the selected node gets halo, ring and a
/// label in the foreground; a selected edge is highlighted as a Triplet
/// (edge thick + arrow, both end nodes with ring/label).
fn render_selection(
    r: &Renderer,
    pos: &std::collections::HashMap<u64, (f64, f64)>,
    sheet: &style::StyleSheet,
    lod: u8,
) {
    if r.selected.is_none() && r.selected_edge.is_none() {
        return;
    }
    let z = r.zoom.max(1e-4);
    let ctx = &r.ctx;
    let mut sel_nodes: Vec<u64> = Vec::new();
    let mut sel_edge: Option<(f64, f64, f64, f64)> = None;
    if let Some(id) = r.selected {
        sel_nodes.push(id);
    }
    if let Some(ei) = r.selected_edge {
        if let Some(e) = r.graph.edges.get(ei) {
            if let (Some(&(x1, y1)), Some(&(x2, y2))) = (pos.get(&e.from), pos.get(&e.to)) {
                sel_edge = Some((x1, y1, x2, y2));
                sel_nodes.push(e.from);
                sel_nodes.push(e.to);
            }
        }
    }
    // Edge first so the rings of the end nodes lie on top
    if let Some((x1, y1, x2, y2)) = sel_edge {
        ctx.set_line_cap("round");
        // Halo
        ctx.set_stroke_style_str("rgba(250,128,114,0.38)");
        ctx.set_line_width(14.0 / z);
        ctx.begin_path();
        ctx.move_to(x1, y1);
        ctx.line_to(x2, y2);
        ctx.stroke();
        // Core (canvas ink: maximum contrast to all Node/Edge styles)
        ctx.set_stroke_style_str(super::style::canvas_ink());
        ctx.set_line_width(3.5 / z);
        ctx.begin_path();
        ctx.move_to(x1, y1);
        ctx.line_to(x2, y2);
        ctx.stroke();
        // Arrowhead at the target node (direction matters when editing)
        let (dx, dy) = (x2 - x1, y2 - y1);
        let len = (dx * dx + dy * dy).sqrt();
        if len > 1.0 {
            let (ux, uy) = (dx / len, dy / len);
            let ah = 13.0 / z;
            let (bx, by) = (x2 - ux * ah * 1.7, y2 - uy * ah * 1.7);
            ctx.set_fill_style_str(super::style::canvas_ink());
            ctx.begin_path();
            ctx.move_to(x2, y2);
            ctx.line_to(bx - uy * ah * 0.75, by + ux * ah * 0.75);
            ctx.line_to(bx + uy * ah * 0.75, by - ux * ah * 0.75);
            ctx.close_path();
            ctx.fill();
        }
    }
    // Nodes: halo, ring, label in front
    for id in sel_nodes {
        let Some(n) = r.graph.nodes.iter().find(|n| n.id == id) else { continue };
        let st = sheet.resolve_node(&n.label);
        let base = if lod == 0 { st.size } else { 2.5 };
        let score = SCORES.with(|s| s.borrow().as_ref().and_then(|m| m.get(&id).copied()));
        let rad = match score {
            Some(t) => base * (1.0 + 2.5 * t),
            None => base,
        }
        .max(0.5);
        // Minimum size in screen pixels: at low zoom (overview) the marker would
        // otherwise be only a few pixels and unrecognizable.
        let halo_r = (rad * 1.9).max(15.0 / z);
        let ring_r = (rad + 3.0 / z).max(8.0 / z);
        // soft halo
        ctx.set_fill_style_str("rgba(250,128,114,0.30)");
        ctx.begin_path();
        ctx.arc(n.x, n.y, halo_r, 0.0, std::f64::consts::TAU).ok();
        ctx.fill();
        // Ring
        ctx.set_stroke_style_str(super::style::canvas_ink());
        ctx.set_line_width(2.5 / z);
        ctx.begin_path();
        ctx.arc(n.x, n.y, ring_r, 0.0, std::f64::consts::TAU).ok();
        ctx.stroke();
        // Place the label exactly over the normal label (light outline + ink) —
        // same position/size as in the node pass, otherwise double text appears.
        if !n.key.is_empty() {
            let fs = (10.0 / z).max(6.0);
            ctx.set_font(&format!("{fs}px 'Space Mono', monospace"));
            let (lx, ly) = (n.x + rad + 2.0, n.y + 3.0);
            ctx.set_line_width(3.0 / z);
            ctx.set_stroke_style_str(super::style::canvas_bg());
            let _ = ctx.stroke_text(&n.key, lx, ly);
            ctx.set_fill_style_str(super::style::canvas_ink());
            let _ = ctx.fill_text(&n.key, lx, ly);
        }
    }
}

thread_local! {
    /// Counter for selection changes — the 3D renderer rebuilds its highlight from it.
    static SELECTION_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn bump_selection() {
    SELECTION_GEN.with(|g| g.set(g.get() + 1));
}

pub fn selection_version() -> u64 {
    SELECTION_GEN.with(|g| g.get())
}

/// Selection for the 3D renderer: (node IDs to highlight, edge index).
/// With a selected edge these are both end nodes (node–edge–node Triplet).
pub fn selection_for_render() -> (Vec<u64>, Option<usize>) {
    CURRENT.with(|c| {
        let Ok(borrow) = c.try_borrow() else { return (Vec::new(), None) };
        let Some(r) = borrow.as_ref() else { return (Vec::new(), None) };
        let mut ids: Vec<u64> = Vec::new();
        if let Some(id) = r.selected {
            ids.push(id);
        }
        // Round 31 (A18): the multi-selection also applies in 3D
        MULTI.with(|m| ids.extend(m.borrow().iter().copied()));
        if let Some(ei) = r.selected_edge {
            if let Some(e) = r.graph.edges.get(ei) {
                ids.push(e.from);
                ids.push(e.to);
            }
        }
        (ids, r.selected_edge)
    })
}

/// Distinct Node labels and Edge types of the current graph (for the Style editor).
pub fn current_labels() -> (Vec<String>, Vec<String>) {
    with_renderer((Vec::new(), Vec::new()), |r| {
        let mut nodes: Vec<String> = Vec::new();
        let mut edges: Vec<String> = Vec::new();
        {
            for n in &r.graph.nodes {
                for l in n.label.split(',') {
                    let l = l.trim();
                    if !l.is_empty() && !nodes.iter().any(|x| x == l) {
                        nodes.push(l.to_string());
                    }
                }
            }
            for e in &r.graph.edges {
                if !e.label.is_empty() && !edges.iter().any(|x| x == &e.label) {
                    edges.push(e.label.clone());
                }
            }
        }
        nodes.sort();
        edges.sort();
        (nodes, edges)
    })
}

/// Set the selected node (for the edit dialog in Step 6); clears the edge selection.
pub fn set_selected(id: Option<u64>) {
    CURRENT.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            r.selected = id;
            if id.is_some() {
                r.selected_edge = None;
            }
        }
    });
    bump_selection();
}

/// Set the selected edge (index in graph.edges) — Round 7: also from the 3D view; clears the node selection.
pub fn set_selected_edge(i: Option<usize>) {
    CURRENT.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            r.selected_edge = i;
            if i.is_some() {
                r.selected = None;
            }
        }
    });
    bump_selection();
}

/// Details of the selected node (id, label, key) — for Step 6.
pub fn selected_node() -> Option<(u64, String, String)> {
    CURRENT.with(|c| {
        let cell = c.borrow();
        let r = cell.as_ref()?;
        let id = r.selected?;
        r.graph.nodes.iter().find(|n| n.id == id).map(|n| (n.id, n.label.clone(), n.key.clone()))
    })
}

/// Fit the Canvas buffer to the CSS size (so offset_x/y match the buffer).
fn sync_canvas_size(canvas: &web_sys::HtmlCanvasElement) {
    // Round 15: a hidden page (display:none) has client size 0 — then do NOT reset to 50,
    // otherwise the first frame after switching back renders distorted.
    if canvas.client_width() <= 0 || canvas.client_height() <= 0 {
        return;
    }
    // Round 17: buffer in device pixels (HiDPI) — drawing happens in CSS pixels
    let dpr = web_sys::window().map(|w| w.device_pixel_ratio()).unwrap_or(1.0).max(1.0);
    let w = ((canvas.client_width().max(50) as f64) * dpr).round() as u32;
    let h = ((canvas.client_height().max(50) as f64) * dpr).round() as u32;
    if canvas.width() != w || canvas.height() != h {
        canvas.set_width(w);
        canvas.set_height(h);
    }
}

/// Made pub for the resize handler in query_view (so the buffer syncs even without an rAF frame).
pub fn sync_canvas_size_pub() {
    CURRENT.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            r.dpr = web_sys::window().map(|w| w.device_pixel_ratio()).unwrap_or(1.0).max(1.0);
            sync_canvas_size(&r.canvas);
        }
    });
}

thread_local! {
    /// wire_events may run only once — otherwise duplicate listeners per mount (zoom adds up).
    static EVENTS_WIRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Clears the "wire once" flags of this module.
///
/// `crate::app::rerender` rebuilds the whole DOM (language switch), so every element the
/// listeners sit on is replaced. Without the reset the fresh Canvas and the fresh popups
/// stay dead — no zoom, no pan, no click, no double-click expand, no context menu.
pub fn reset_wiring() {
    EVENTS_WIRED.with(|w| w.set(false));
    POPUP_WIRED.with(|w| w.set(false));
    NODE_MENU_WIRED.with(|w| w.set(false));
}

fn wire_events() {
    if EVENTS_WIRED.with(|w| w.replace(true)) {
        return;
    }
    install_popup_listeners();
    let doc = web_sys::window().unwrap().document().unwrap();
    let Some(canvas) = doc.get_element_by_id("graph-canvas") else { return };
    let canvas: web_sys::HtmlCanvasElement = canvas.unchecked_into();
    sync_canvas_size(&canvas);
    {
        let canvas2 = canvas.clone();
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| sync_canvas_size(&canvas2)) as Box<dyn FnMut(_)>);
        web_sys::window().unwrap().add_event_listener_with_callback("resize", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Zoom via wheel — anchored at the mouse pointer (point 5: zoom bug), sync the label
    {
        let cb = Closure::wrap(Box::new(move |e: web_sys::WheelEvent| {
            e.prevent_default();
            CURRENT.with(|c| {
                if let Some(r) = c.borrow_mut().as_mut() {
                    let old = r.zoom;
                    let f = if e.delta_y() < 0.0 { 1.1 } else { 1.0 / 1.1 };
                    r.zoom = (r.zoom * f).clamp(0.05, 20.0);
                    if old > 0.0 {
                        let k = r.zoom / old;
                        let mx = e.offset_x() as f64;
                        let my = e.offset_y() as f64;
                        r.pan_x = mx - (mx - r.pan_x) * k;
                        r.pan_y = my - (my - r.pan_y) * k;
                    }
                }
            });
            if let Some(l) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("zoom-label")) {
                l.set_text_content(Some(&format!("{:.0}%", zoom_level() * 100.0)));
            }
        }) as Box<dyn FnMut(_)>);
        canvas.add_event_listener_with_callback("wheel", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Double-click on a node = expand (Round 31, A8/A9): load the neighborhood from the DB.
    // The listener sits on the document because after the first click the node popup lies
    // under the pointer — on the Canvas alone the double-click would never arrive (a real UX bug, not only in tests).
    {
        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            let Some(canvas) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id("graph-canvas"))
            else {
                return;
            };
            let rect = canvas.get_bounding_client_rect();
            let cx = e.client_x() as f64 - rect.left();
            let cy = e.client_y() as f64 - rect.top();
            if cx < 0.0 || cy < 0.0 || cx > rect.width() || cy > rect.height() {
                return;
            }
            // Buttons in the popup should keep clicking normally, not expand
            let on_popup_button = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                .and_then(|el| el.closest("[data-popup-action]").ok().flatten())
                .is_some();
            if on_popup_button {
                return;
            }
            let ox = cx;
            let oy = cy;
            let hit = with_renderer(None, |r| {
                let mx = (ox - r.pan_x) / r.zoom;
                let my = (oy - r.pan_y) / r.zoom;
                let reach = (MAX_NODE_PX * super::style::ui_scale() + 8.0) / r.zoom.max(1e-4);
                let cand: Vec<usize> = match &r.hit_grid {
                    Some((stamp, g)) if *stamp == positions_version() => {
                        g.query(mx - reach, my - reach, mx + reach, my + reach)
                    }
                    _ => (0..r.graph.nodes.len()).collect(),
                };
                let mut best: Option<(u64, f64)> = None;
                for i in cand {
                    let Some(n) = r.graph.nodes.get(i) else { continue };
                    let size = r.node_styles.get(i).map(|(_, sz, _)| *sz).unwrap_or(8.0);
                    let rad = (size.max(6.0) + 4.0) / r.zoom;
                    let d = ((n.x - mx).powi(2) + (n.y - my).powi(2)).sqrt();
                    if d <= rad && best.map(|(_, bd)| d < bd).unwrap_or(true) {
                        best = Some((n.id, d));
                    }
                }
                best.map(|(id, _)| id)
            });
            if let Some(id) = hit {
                crate::ui::query_view::expand_node_pub(id);
            }
        }) as Box<dyn FnMut(_)>);
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            doc.add_event_listener_with_callback("dblclick", cb.as_ref().unchecked_ref()).ok();
        }
        cb.forget();
    }

    // Rectangular selection (Round 31, A18): Shift+drag draws a rectangle, Shift+click extends
    // (world-x, world-y, screen-x, screen-y) — on release the screen point decides
    // whether it was a drag (rectangle) or a click (Shift+click).
    type BoxStart = std::rc::Rc<RefCell<Option<(f64, f64, f64, f64)>>>;
    let box_start: BoxStart = std::rc::Rc::new(RefCell::new(None));
    let suppress_click: std::rc::Rc<std::cell::Cell<bool>> = std::rc::Rc::new(std::cell::Cell::new(false));
    {
        let bs = box_start.clone();
        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            if e.ctrl_key() || !e.shift_key() {
                return;
            }
            let (ox, oy) = (e.offset_x() as f64, e.offset_y() as f64);
            let world = CURRENT.with(|c| {
                let b = c.borrow();
                b.as_ref().map(|r| ((ox - r.pan_x) / r.zoom, (oy - r.pan_y) / r.zoom))
            });
            if let Some((wx, wy)) = world {
                *bs.borrow_mut() = Some((wx, wy, ox, oy));
                set_drag_rect(Some((wx, wy, wx, wy)));
            }
        }) as Box<dyn FnMut(_)>);
        canvas.add_event_listener_with_callback("mousedown", cb.as_ref().unchecked_ref()).ok();
        cb.forget();

        let bs = box_start.clone();
        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            let Some((sx, sy, _, _)) = *bs.borrow() else { return };
            let (ox, oy) = (e.offset_x() as f64, e.offset_y() as f64);
            let world = CURRENT.with(|c| {
                let b = c.borrow();
                b.as_ref().map(|r| ((ox - r.pan_x) / r.zoom, (oy - r.pan_y) / r.zoom))
            });
            if let Some((wx, wy)) = world {
                set_drag_rect(Some((sx, sy, wx, wy)));
            }
        }) as Box<dyn FnMut(_)>);
        canvas.add_event_listener_with_callback("mousemove", cb.as_ref().unchecked_ref()).ok();
        cb.forget();

        let bs = box_start.clone();
        let sup = suppress_click.clone();
        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            let Some((sx, sy, px, py)) = bs.borrow_mut().take() else { return };
            let (ox, oy) = (e.offset_x() as f64, e.offset_y() as f64);
            let world = CURRENT.with(|c| {
                let b = c.borrow();
                b.as_ref().map(|r| ((ox - r.pan_x) / r.zoom, (oy - r.pan_y) / r.zoom))
            });
            let Some((wx, wy)) = world else { return };
            set_drag_rect(None);
            // Less than 4 screen points of movement = click, no rectangle: then the following
            // click (with Shift) belongs to the multi-selection, not the rectangular selection.
            if ((ox - px).powi(2) + (oy - py).powi(2)).sqrt() < 4.0 {
                return;
            }
            sup.set(true); // the following click belongs to the rectangular selection
            let tr = |s: &str| crate::i18n::t(s);
            let n = select_in_rect(sx, sy, wx, wy);
            crate::ui::query_view::set_status_pub(&format!(
                "{}: {n} {} ({}, {})",
                tr("Rectangular selection"), tr("nodes"), tr("Shift+click extends"), tr("Shift+drag replaces")
            ));
            crate::ui::query_view::render_selection_pub();
        }) as Box<dyn FnMut(_)>);
        canvas.add_event_listener_with_callback("mouseup", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Pan via drag — ONLY with Ctrl held (UX round 2, point 5.1); selection via click without Ctrl
    {
        let dragging = std::rc::Rc::new(RefCell::new((false, 0.0, 0.0)));
        let d2 = dragging.clone();
        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            if !e.ctrl_key() {
                return; // without Ctrl: no pan (click selects)
            }
            let mut d = d2.borrow_mut();
            d.0 = true;
            d.1 = e.client_x() as f64;
            d.2 = e.client_y() as f64;
        }) as Box<dyn FnMut(_)>);
        canvas.add_event_listener_with_callback("mousedown", cb.as_ref().unchecked_ref()).ok();
        cb.forget();

        let d2 = dragging.clone();
        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            let mut d = d2.borrow_mut();
            if d.0 {
                CURRENT.with(|c| {
                    if let Some(r) = c.borrow_mut().as_mut() {
                        r.pan_x += e.client_x() as f64 - d.1;
                        r.pan_y += e.client_y() as f64 - d.2;
                    }
                });
                d.1 = e.client_x() as f64;
                d.2 = e.client_y() as f64;
            }
        }) as Box<dyn FnMut(_)>);
        canvas.add_event_listener_with_callback("mousemove", cb.as_ref().unchecked_ref()).ok();
        cb.forget();

        let cb = Closure::wrap(Box::new(move |_e: web_sys::MouseEvent| {
            dragging.borrow_mut().0 = false;
        }) as Box<dyn FnMut(_)>);
        canvas.add_event_listener_with_callback("mouseup", cb.as_ref().unchecked_ref()).ok();
        cb.forget();

        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            if e.ctrl_key() {
                return; // Ctrl+drag was a pan, not a click
            }
            if suppress_click.replace(false) {
                return; // the click belongs to a just-finished rectangular selection
            }
            let ox = e.offset_x() as f64;
            let oy = e.offset_y() as f64;
            let shift = e.shift_key();
            CURRENT.with(|c| {
                let mut cell = c.borrow_mut();
                let Some(r) = cell.as_mut() else { return };
                let mx = (ox - r.pan_x) / r.zoom;
                let my = (oy - r.pan_y) / r.zoom;
                let edge_only = edge_mode();
                // 1) nearest node — radius-aware (point 5); skipped in edge-only mode
                let node_hit = if edge_only { None } else { hit_node(r, mx, my) };
                if let Some((id, _)) = node_hit {
                    if shift {
                        // Round 31 (A18): Shift+click collects nodes instead of replacing the selection
                        let tr = |s: &str| crate::i18n::t(s);
                        let n = toggle_multi(id);
                        crate::ui::query_view::set_status_pub(&format!(
                            "{}: {n} {} · {}",
                            tr("Multi-selection"), tr("nodes"), tr("Shift+drag draws a rectangle")
                        ));
                        crate::ui::query_view::render_selection_pub();
                        return;
                    }
                    r.selected = Some(id);
                    r.selected_edge = None;
                    bump_selection();
                    if let Some(n) = r.graph.nodes.iter().find(|n| n.id == id) {
                        // Round 14: build the table directly from the borrowed node — the
                        // renderer borrow is still active here, a second borrow() would panic.
                        let rows = node_info_table_for(n);
                        let (nid, key) = (n.id, n.key.clone());
                        set_popup_target(ox, oy, PopupTarget::Node(nid));
                        show_popup(ox, oy, node_popup_html_rows(&rows, nid));
                        web_sys::window().unwrap().document().unwrap().set_title(&format!("Overgraph UI · node {nid} key={key}"));
                    }
                } else {
                    // 2) nearest edge (point–segment distance)
                    // Round 31 (A3): use the position cache instead of building a new HashMap
                    // over all nodes per click; before the first frame, rebuild it as a fallback.
                    let fallback;
                    let pos = if r.pos_cache.is_empty() {
                        fallback = r.graph.nodes.iter().map(|n| (n.id, (n.x, n.y))).collect();
                        &fallback
                    } else {
                        &r.pos_cache
                    };
                    let mut best_edge: Option<(usize, f64)> = None;
                    for (i, e) in r.graph.edges.iter().enumerate() {
                        if let (Some(&(x1, y1)), Some(&(x2, y2))) = (pos.get(&e.from), pos.get(&e.to)) {
                            let d = seg_dist(mx, my, x1, y1, x2, y2);
                            if best_edge.map(|(_, bd)| d < bd).unwrap_or(true) {
                                best_edge = Some((i, d));
                            }
                        }
                    }
                    // Edge threshold: more generous in edge-only mode (20px), otherwise 14 screen px
                    let thr = if edge_only { 20.0 } else { 14.0 } / r.zoom;
                    if let Some((i, _d)) = best_edge.filter(|(_, d)| *d < thr) {
                        r.selected_edge = Some(i);
                        r.selected = None;
                        bump_selection();
                        let triplet = EDGE_POPUP_TRIPLET.with(|t| t.get());
                        let (label, from, to, rows) = {
                            let e = &r.graph.edges[i];
                            (e.label.clone(), e.from, e.to, edge_info_table_for(e, &r.graph.nodes, triplet))
                        };
                        web_sys::window().unwrap().document().unwrap().set_title(&format!("Overgraph UI · edge {label} {from}->{to}"));
                        // Round 14: edge popup with details, toggleable to Triplet
                        set_popup_target(ox, oy, PopupTarget::Edge(i));
                        show_popup(ox, oy, edge_popup_html_rows(&rows, i, triplet));
                    } else {
                        // 3) Empty spot: clear the selection, close the popup
                        r.selected = None;
                        r.selected_edge = None;
                        bump_selection();
                        hide_popup();
                    }
                }
            });
            // Update the selection tab, if visible
            crate::ui::query_view::render_selection_pub();
        }) as Box<dyn FnMut(_)>);
        canvas.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }


}
