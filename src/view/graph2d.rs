//! 2D graph: Force-Layout (pure, natively testable) + Canvas renderer (wasm32).
//!
//! Layout strategy (Crux CCT5): above >5000 nodes only points (LOD 2), above >1500
//! points+edges (LOD 1), below that full rendering. At most
//! MAX_SIM_NODES nodes are simulated per tick — at 9k nodes repulsion stays O(sim²)
//! instead of O(n²) and frame time stays within budget.

use crate::query::json::{self, Json};

#[derive(Clone, Debug, PartialEq)]
pub struct GNode {
    pub id: u64,
    pub label: String,
    pub key: String,
    /// All properties as (name, display value) — Round 14: for the info popups
    pub props: Vec<(String, String)>,
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub simulated: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GEdge {
    /// Edge ID from the Query — for editing/deleting in the popup (Round 14)
    pub id: u64,
    pub from: u64,
    pub to: u64,
    pub label: String,
    pub props: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub nodes: Vec<GNode>,
    pub edges: Vec<GEdge>,
}

pub const MAX_SIM_NODES: usize = 1500;

/// LOD level: 0 = full, 1 = points+edges, 2 = points only.
pub fn lod_level(n: usize) -> u8 {
    if n > 5000 {
        2
    } else if n > 1500 {
        1
    } else {
        0
    }
}

/// Builds the graph from a Sidecar Query response (cells with __type node/edge).
pub fn build_from_json(body: &str) -> Graph {
    let mut g = Graph::default();
    let Ok(j) = json::parse(body) else { return g };
    let Some(rows) = j.get("rows").and_then(|r| r.as_arr()) else {
        return g;
    };
    let mut index: std::collections::HashMap<u64, usize> = std::collections::HashMap::new();
    let n = rows.len();
    for row in rows {
        let Some(cells) = row.as_arr() else { continue };
        for cell in cells {
            if let Some(obj) = cell.as_arr_or_obj_node() {
                let id = obj.get("id").and_then(|v| match v {
                    Json::Num(f) => Some(*f as u64),
                    _ => None,
                });
                if let Some(id) = id {
                    if !index.contains_key(&id) {
                        let labels = obj
                            .get("labels")
                            .and_then(|l| l.as_arr())
                            .map(|a| {
                                a.iter()
                                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                    .collect::<Vec<_>>()
                                    .join(",")
                            })
                            .unwrap_or_default();
                        let key = obj
                            .get("props")
                            .and_then(|p| p.get("key"))
                            .and_then(|k| k.as_str())
                            .unwrap_or("")
                            .to_string();
                        let props = props_pairs(obj.get("props"));
                        // Circle layout as starting point (deterministic)
                        let idx = index.len() as f64;
                        let total = n.max(1) as f64;
                        let angle = idx / total * std::f64::consts::TAU * 8.0;
                        let radius = 100.0 + 400.0 * (idx / total).sqrt();
                        let simulated = index.len() < MAX_SIM_NODES;
                        g.nodes.push(GNode {
                            id,
                            label: labels,
                            key,
                            props,
                            x: 400.0 + radius * angle.cos(),
                            y: 300.0 + radius * angle.sin(),
                            vx: 0.0,
                            vy: 0.0,
                            simulated,
                        });
                        index.insert(id, g.nodes.len() - 1);
                    }
                }
            }
            if cell_is_edge(cell) {
                // Edge object: from/to fields (+ id and props for the popups, Round 14)
                let from = cell.get("from").and_then(json_num_u64);
                let to = cell.get("to").and_then(json_num_u64);
                let id = cell.get("id").and_then(json_num_u64).unwrap_or(0);
                let label = cell
                    .get("label")
                    .and_then(|l| l.as_str())
                    .unwrap_or("")
                    .to_string();
                if let (Some(f), Some(t)) = (from, to) {
                    g.edges.push(GEdge { id, from: f, to: t, label, props: props_pairs(cell.get("props")) });
                }
            }
        }
    }
    // Map edge endpoints onto existing nodes (id -> index not needed, ids directly)
    g
}

/// Property object -> (name, display value) pairs in stable order.
/// Scalars are formatted directly, nested values compactly as JSON-ish.
fn props_pairs(props: Option<&Json>) -> Vec<(String, String)> {
    let Some(Json::Obj(m)) = props else { return Vec::new() };
    let mut out: Vec<(String, String)> = m
        .iter()
        .map(|(k, v)| (k.clone(), json_scalar(v)))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn json_scalar(v: &Json) -> String {
    let tr = |s: &str| crate::i18n::t(s);
    match v {
        Json::Null => "".into(),
        Json::Bool(b) => b.to_string(),
        Json::Num(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                format!("{f}")
            }
        }
        Json::Str(s) => s.clone(),
        Json::Arr(a) => format!("[{} {}]", a.len(), tr("elements")),
        Json::Obj(m) => format!("{{{} {}}}", m.len(), tr("fields")),
    }
}

fn cell_is_edge(cell: &Json) -> bool {
    matches!(cell, Json::Obj(m) if m.iter().any(|(k, _)| k == "__type") && cell.get("__type").and_then(|v| v.as_str()) == Some("edge"))
}

fn json_num_u64(v: &Json) -> Option<u64> {
    match v {
        Json::Num(f) => Some(*f as u64),
        _ => None,
    }
}

// Helper trait so build_from_json above stays compact
trait NodeObj<'a> {
    fn as_arr_or_obj_node(&'a self) -> Option<&'a Json>;
}
impl<'a> NodeObj<'a> for Json {
    fn as_arr_or_obj_node(&'a self) -> Option<&'a Json> {
        if matches!(self, Json::Obj(m) if self.get("__type").and_then(|v| v.as_str()) == Some("node")) {
            Some(self)
        } else {
            None
        }
    }
}

/// Neighborhood of a node via at most `hops` edges (breadth-first search, undirected) —
/// basis for focus mode on large graphs (Round 24). Contains `start` itself.
pub fn neighborhood(g: &Graph, start: u64, hops: usize) -> std::collections::HashSet<u64> {
    let adj = adjacency(g);
    let mut seen: std::collections::HashSet<u64> = std::collections::HashSet::new();
    if !adj.contains_key(&start) {
        return seen;
    }
    let mut frontier: Vec<u64> = vec![start];
    seen.insert(start);
    for _ in 0..hops {
        let mut next: Vec<u64> = Vec::new();
        for id in frontier {
            if let Some(nb) = adj.get(&id) {
                for (to, _) in nb {
                    if seen.insert(*to) {
                        next.push(*to);
                    }
                }
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    seen
}

/// Shortest path (node sequence + edge indices) between two nodes, undirected, BFS.
/// `None` if no path exists (disconnected components) or a node is missing (Round 24).
pub fn shortest_path(g: &Graph, from: u64, to: u64) -> Option<(Vec<u64>, Vec<usize>)> {
    let adj = adjacency(g);
    if !adj.contains_key(&from) || !adj.contains_key(&to) {
        return None;
    }
    if from == to {
        return Some((vec![from], Vec::new()));
    }
    let mut prev: std::collections::HashMap<u64, (u64, usize)> = std::collections::HashMap::new();
    let mut seen: std::collections::HashSet<u64> = std::collections::HashSet::new();
    seen.insert(from);
    let mut queue: std::collections::VecDeque<u64> = std::collections::VecDeque::new();
    queue.push_back(from);
    while let Some(id) = queue.pop_front() {
        let Some(nb) = adj.get(&id) else { continue };
        for (next, ei) in nb {
            if seen.contains(next) {
                continue;
            }
            seen.insert(*next);
            prev.insert(*next, (id, *ei));
            if *next == to {
                // Assemble the path backwards
                let mut nodes = vec![to];
                let mut edges: Vec<usize> = Vec::new();
                let mut cur = to;
                while let Some((p, e)) = prev.get(&cur) {
                    edges.push(*e);
                    nodes.push(*p);
                    cur = *p;
                }
                nodes.reverse();
                edges.reverse();
                return Some((nodes, edges));
            }
            queue.push_back(*next);
        }
    }
    None
}

/// Undirected adjacency list with edge index: id -> [(neighbor, edge index)].
fn adjacency(g: &Graph) -> std::collections::HashMap<u64, Vec<(u64, usize)>> {
    let mut adj: std::collections::HashMap<u64, Vec<(u64, usize)>> = std::collections::HashMap::new();
    for n in &g.nodes {
        adj.entry(n.id).or_default();
    }
    for (i, e) in g.edges.iter().enumerate() {
        if !adj.contains_key(&e.from) || !adj.contains_key(&e.to) {
            continue;
        }
        adj.entry(e.from).or_default().push((e.to, i));
        adj.entry(e.to).or_default().push((e.from, i));
    }
    adj
}

/// Robust bounding box for "fit" (Round 20): the outermost 2 % per axis are
/// trimmed. A single far-flung node must not push the zoom down to a few
/// percent — otherwise the whole graph shrinks into an unreadable speck.
/// Returns (min_x, min_y, max_x, max_y) in world coordinates.
pub fn robust_bbox(g: &Graph) -> Option<(f64, f64, f64, f64)> {
    let n = g.nodes.len();
    if n == 0 {
        return None;
    }
    let mut xs: Vec<f64> = g.nodes.iter().map(|n| n.x).collect();
    let mut ys: Vec<f64> = g.nodes.iter().map(|n| n.y).collect();
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    // for small graphs any trimming is too crude: use the true extremes instead
    let k = if n < 20 { 0 } else { ((n as f64 * 0.02).floor() as usize).max(1) };
    let hi = n - 1 - k;
    Some((xs[k], ys[k], xs[hi], ys[hi]))
}

/// Parameters of a Force-Layout tick.
#[derive(Clone, Copy, Debug)]
pub struct LayoutParams {
    pub dt: f64,
    pub repulsion: f64,
    pub spring_len: f64,
    pub spring_k: f64,
    pub damping: f64,
    pub width: f64,
    pub height: f64,
}

impl Default for LayoutParams {
    fn default() -> Self {
        Self { dt: 0.016, repulsion: 4000.0, spring_len: 60.0, spring_k: 0.08, damping: 0.92, width: 1200.0, height: 700.0 }
    }
}

/// Above this number of simulated nodes, repulsion is computed via Barnes-Hut instead of exactly.
pub const BH_MIN_NODES: usize = 256;

thread_local! {
    /// How often repulsion ran over the quadtree (Round 31) — evidence for A5 in the browser.
    static BH_TICKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Number of layout ticks computed via Barnes-Hut.
pub fn barnes_hut_ticks() -> u64 {
    BH_TICKS.with(|c| c.get())
}
/// Opening angle: a cell with `width / distance < theta` is treated as one mass.
pub const BH_THETA: f64 = 0.8;
/// Depth limit against degenerate point clouds (many nodes exactly on top of each other).
const BH_MAX_DEPTH: u32 = 24;

#[derive(Debug)]
struct BhCell {
    /// Center of mass of the cell
    cx: f64,
    cy: f64,
    /// Number of nodes in the cell
    mass: f64,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    /// Index of the single point in a leaf (`usize::MAX` for inner cells)
    body: usize,
    children: [i32; 4],
}

/// Barnes-Hut acceleration for all points (index = point index).
/// The force formula corresponds to the exact pairwise formula: `a = repulsion / max(d², 1) · û`.
pub fn barnes_hut_accel(pts: &[(f64, f64)], repulsion: f64, theta: f64) -> Vec<(f64, f64)> {
    if pts.is_empty() {
        return Vec::new();
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(x, y) in pts {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    // inflate degenerate box (all points equal) to 1 unit, otherwise no subdivision possible
    if (x1 - x0).abs() < 1e-9 {
        x0 -= 0.5;
        x1 += 0.5;
    }
    if (y1 - y0).abs() < 1e-9 {
        y0 -= 0.5;
        y1 += 0.5;
    }
    let mut cells: Vec<BhCell> = Vec::with_capacity(pts.len() * 2);
    let mut idx: Vec<usize> = (0..pts.len()).collect();
    build_cell(&mut cells, pts, &mut idx, (x0, y0, x1, y1), 0);
    pts.iter()
        .map(|&(x, y)| accel_at(&cells, 0, x, y, repulsion, theta))
        .collect()
}

type BhBox = (f64, f64, f64, f64);

fn build_cell(
    cells: &mut Vec<BhCell>,
    pts: &[(f64, f64)],
    idx: &mut [usize],
    area: BhBox,
    depth: u32,
) -> i32 {
    let (x0, y0, x1, y1) = area;
    if idx.is_empty() {
        return -1;
    }
    let mass = idx.len() as f64;
    let mut sx = 0.0;
    let mut sy = 0.0;
    for &i in idx.iter() {
        sx += pts[i].0;
        sy += pts[i].1;
    }
    let me = cells.len();
    cells.push(BhCell {
        cx: sx / mass,
        cy: sy / mass,
        mass,
        x0,
        y0,
        x1,
        y1,
        body: if idx.len() == 1 { idx[0] } else { usize::MAX },
        children: [-1; 4],
    });
    if idx.len() == 1 || depth >= BH_MAX_DEPTH {
        return me as i32;
    }
    let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let mut quads: [Vec<usize>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for &i in idx.iter() {
        let q = ((pts[i].0 >= mx) as usize) | (((pts[i].1 >= my) as usize) << 1);
        quads[q].push(i);
    }
    let bounds = [(x0, y0, mx, my), (mx, y0, x1, my), (x0, my, mx, y1), (mx, my, x1, y1)];
    for (q, mut sub) in quads.into_iter().enumerate() {
        let (bx0, by0, bx1, by1) = bounds[q];
        let child = build_cell(cells, pts, &mut sub, (bx0, by0, bx1, by1), depth + 1);
        cells[me].children[q] = child;
    }
    me as i32
}

fn accel_at(cells: &[BhCell], at: usize, x: f64, y: f64, repulsion: f64, theta: f64) -> (f64, f64) {
    let cell = &cells[at];
    // own point contributes nothing
    if cell.body != usize::MAX && (cell.cx - x).abs() < 1e-12 && (cell.cy - y).abs() < 1e-12 {
        return (0.0, 0.0);
    }
    let dx = cell.cx - x;
    let dy = cell.cy - y;
    let d2 = (dx * dx + dy * dy).max(1.0);
    let d = d2.sqrt();
    let width = (cell.x1 - cell.x0).max(cell.y1 - cell.y0);
    let leaf = cell.children.iter().all(|&c| c < 0);
    if leaf || width / d < theta {
        // treat cell as one mass: force scales with the number of nodes inside it
        let f = repulsion * cell.mass / d2;
        return (-f * dx / d, -f * dy / d);
    }
    let mut ax = 0.0;
    let mut ay = 0.0;
    for &c in cell.children.iter() {
        if c >= 0 {
            let (cx, cy) = accel_at(cells, c as usize, x, y, repulsion, theta);
            ax += cx;
            ay += cy;
        }
    }
    (ax, ay)
}

/// One Force-Layout tick. Simulates only `simulated` nodes; all parameters scale with dt.
pub fn force_tick(g: &mut Graph, p: &LayoutParams) {
    force_tick_with_pins(g, p, &std::collections::HashSet::new());
}

/// Like `force_tick`, but pinned nodes stay in place (Round 29): they still act as
/// anchors for their neighbors but are not integrated themselves.
pub fn force_tick_with_pins(g: &mut Graph, p: &LayoutParams, pinned: &std::collections::HashSet<u64>) {
    let (dt, repulsion, spring_len, spring_k, damping, width, height) =
        (p.dt, p.repulsion, p.spring_len, p.spring_k, p.damping, p.width, p.height);
    let sim: Vec<usize> = (0..g.nodes.len()).filter(|&i| g.nodes[i].simulated).collect();
    // Round 31 (A5): repulsion via a Barnes-Hut quadtree — O(sim · log sim) instead of O(sim²).
    // Up to BH_MIN_NODES the exact pairwise formula stays in place: on small graphs it is faster and
    // exact; the tree only pays off from a few hundred nodes.
    if sim.len() > BH_MIN_NODES {
        BH_TICKS.with(|c| c.set(c.get() + 1));
        let pts: Vec<(f64, f64)> = sim.iter().map(|&i| (g.nodes[i].x, g.nodes[i].y)).collect();
        let acc = barnes_hut_accel(&pts, repulsion, BH_THETA);
        for (k, &i) in sim.iter().enumerate() {
            g.nodes[i].vx -= acc[k].0 * dt;
            g.nodes[i].vy -= acc[k].1 * dt;
        }
    } else {
        for a in 0..sim.len() {
            for b in (a + 1)..sim.len() {
                let (i, j) = (sim[a], sim[b]);
                let dx = g.nodes[j].x - g.nodes[i].x;
                let dy = g.nodes[j].y - g.nodes[i].y;
                let d2 = (dx * dx + dy * dy).max(1.0);
                let f = repulsion / d2;
                let d = d2.sqrt();
                let fx = f * dx / d;
                let fy = f * dy / d;
                g.nodes[i].vx -= fx * dt;
                g.nodes[i].vy -= fy * dt;
                g.nodes[j].vx += fx * dt;
                g.nodes[j].vy += fy * dt;
            }
        }
    }
    // Springs on edges
    let id_to_pos: std::collections::HashMap<u64, usize> = g
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id, i))
        .collect();
    for e in &g.edges {
        if let (Some(&i), Some(&j)) = (id_to_pos.get(&e.from), id_to_pos.get(&e.to)) {
            let dx = g.nodes[j].x - g.nodes[i].x;
            let dy = g.nodes[j].y - g.nodes[i].y;
            let d = (dx * dx + dy * dy).sqrt().max(1.0);
            let f = spring_k * (d - spring_len);
            let fx = f * dx / d;
            let fy = f * dy / d;
            g.nodes[i].vx += fx * dt;
            g.nodes[i].vy += fy * dt;
            g.nodes[j].vx -= fx * dt;
            g.nodes[j].vy -= fy * dt;
        }
    }
    // Gravity toward the center + damping + integration
    let cx = width / 2.0;
    let cy = height / 2.0;
    for n in g.nodes.iter_mut() {
        if !n.simulated {
            continue;
        }
        if pinned.contains(&n.id) {
            // pinned: keep position, discard velocity
            n.vx = 0.0;
            n.vy = 0.0;
            continue;
        }
        n.vx += (cx - n.x) * 0.01 * dt;
        n.vy += (cy - n.y) * 0.01 * dt;
        n.vx *= damping;
        n.vy *= damping;
        n.x += n.vx * dt;
        n.y += n.vy * dt;
        if !n.x.is_finite() || !n.y.is_finite() {
            n.x = cx;
            n.y = cy;
            n.vx = 0.0;
            n.vy = 0.0;
        }
    }
}

/// Geometry of an edge as it is drawn (Round 31, A27/A28).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EdgePath {
    /// straight line
    Line,
    /// quadratic arc with this control point (fan out parallel edges)
    Curve { cx: f64, cy: f64 },
    /// self-loop: circular arc above the node with this radius
    SelfLoop { r: f64 },
}

/// How an edge is drawn: self-loop → loop, several edges between the same
/// pair → offset arc, otherwise straight line. `index`/`count` come from [`parallel_edges`],
/// `spacing` is the distance between neighboring arcs in world coordinates.
pub fn edge_path(
    same_node: bool,
    (x1, y1): (f64, f64),
    (x2, y2): (f64, f64),
    index: u16,
    count: u16,
    spacing: f64,
) -> EdgePath {
    if same_node {
        return EdgePath::SelfLoop { r: spacing.max(1.0) };
    }
    if count < 2 {
        return EdgePath::Line;
    }
    let (dx, dy) = (x2 - x1, y2 - y1);
    let len = (dx * dx + dy * dy).sqrt().max(1e-6);
    let off = (index as f64 - (count as f64 - 1.0) / 2.0) * spacing;
    let (nx, ny) = (-dy / len, dx / len);
    EdgePath::Curve {
        cx: (x1 + x2) / 2.0 + nx * off,
        cy: (y1 + y2) / 2.0 + ny * off,
    }
}

/// Nodes inside a rectangle (frame selection, A18) — ascending by ID.
pub fn nodes_in_rect(g: &Graph, x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<u64> {
    let (lx, hx) = (x0.min(x1), x0.max(x1));
    let (ly, hy) = (y0.min(y1), y0.max(y1));
    let mut out: Vec<u64> = g
        .nodes
        .iter()
        .filter(|n| n.x >= lx && n.x <= hx && n.y >= ly && n.y <= hy)
        .map(|n| n.id)
        .collect();
    out.sort_unstable();
    out
}

/// Pattern search for chains (Round 34): all paths whose edge types match the sequence `types`
/// (order and case-insensitive). Breadth-first search per starting edge so that the
/// search does not explode on dense graphs: `limit` caps the number of hits.
pub fn match_chains(g: &Graph, types: &[String], limit: usize, direction: &str) -> Vec<(Vec<u64>, Vec<usize>)> {
    let mut out: Vec<(Vec<u64>, Vec<usize>)> = Vec::new();
    if types.is_empty() || limit == 0 {
        return out;
    }
    let norm = |t: &str| t.trim().to_ascii_lowercase();
    let want: Vec<String> = types.iter().map(|t| norm(t)).filter(|t| !t.is_empty()).collect();
    if want.is_empty() {
        return out;
    }
    // Pre-filter edges by type (one pass instead of a comparison per candidate).
    let by_label: Vec<Vec<usize>> = want
        .iter()
        .map(|t| {
            g.edges
                .iter()
                .enumerate()
                .filter(|(_, e)| norm(&e.label) == *t)
                .map(|(i, _)| i)
                .collect()
        })
        .collect();
    for &start in &by_label[0] {
        let Some(first) = g.edges.get(start) else { continue };
        // Toolbar review: direction filter — "in" seeds the chain at the edge target
        // and walks backwards; "out" (default) and "both" seed at the source.
        let (n0, n1) = if direction == "in" {
            (first.to, first.from)
        } else {
            (first.from, first.to)
        };
        let nodes = vec![n0, n1];
        let edges = vec![start];
        let mut kandidaten = vec![(nodes, edges)];
        for label_idx in by_label.iter().skip(1) {
            let mut next: Vec<(Vec<u64>, Vec<usize>)> = Vec::new();
            for (ns, es) in kandidaten {
                let Some(&last) = ns.last() else { continue };
                for &ei in label_idx {
                    let Some(e) = g.edges.get(ei) else { continue };
                    // Toolbar review: direction filter — which orientation may be traversed.
                    let nid = match direction {
                        "in" => {
                            if e.to == last {
                                Some(e.from)
                            } else {
                                None
                            }
                        }
                        "both" => {
                            if e.from == last {
                                Some(e.to)
                            } else if e.to == last {
                                Some(e.from)
                            } else {
                                None
                            }
                        }
                        _ => {
                            if e.from == last {
                                Some(e.to)
                            } else {
                                None
                            }
                        }
                    };
                    let Some(nid) = nid else { continue };
                    if ns.contains(&nid) {
                        continue; // do not duplicate nodes
                    }
                    let mut ns2 = ns.clone();
                    ns2.push(nid);
                    let mut es2 = es.clone();
                    es2.push(ei);
                    next.push((ns2, es2));
                    if out.len() + next.len() >= limit {
                        break;
                    }
                }
                if out.len() + next.len() >= limit {
                    break;
                }
            }
            kandidaten = next;
            if kandidaten.is_empty() {
                break;
            }
        }
        out.extend(kandidaten);
        if out.len() >= limit {
            out.truncate(limit);
            break;
        }
    }
    out
}

/// Parallel edges (A27): per edge (position within the pair, count within the pair). The key is the
/// unordered node pair — direction does not matter for fanning out.
pub fn parallel_edges(g: &Graph) -> Vec<(u16, u16)> {
    let mut groups: std::collections::HashMap<(u64, u64), Vec<usize>> = std::collections::HashMap::new();
    for (i, e) in g.edges.iter().enumerate() {
        let k = if e.from <= e.to { (e.from, e.to) } else { (e.to, e.from) };
        groups.entry(k).or_default().push(i);
    }
    let mut out = vec![(0u16, 0u16); g.edges.len()];
    for (_, idxs) in groups {
        let n = idxs.len() as u16;
        for (k, i) in idxs.iter().enumerate() {
            out[*i] = (k as u16, n);
        }
    }
    out
}

/// Result of a merge: (new nodes, new edges, updated nodes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MergeStats {
    pub added_nodes: usize,
    pub added_edges: usize,
    pub updated_nodes: usize,
}

/// Merges `add` into `base` by IDs (audit A12, Round 31).
///
/// Nodes with a known ID keep their **position** — that is the point of the merge: a
/// subsequently loaded result must not re-shuffle the existing excerpt. New nodes are
/// placed near their neighbor so they don't appear in the void.
/// Edges are merged by their ID; identical (from, to, type) combinations without a matching ID
/// count as the same edge.
pub fn merge(base: &mut Graph, add: &Graph) -> MergeStats {
    use std::collections::HashMap;
    let mut stats = MergeStats::default();
    let mut index: HashMap<u64, usize> = base.nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();

    // Nearest known neighbor per new node (for a sensible starting position)
    let mut anchor: HashMap<u64, (f64, f64)> = HashMap::new();
    for e in &add.edges {
        for (me, other) in [(e.from, e.to), (e.to, e.from)] {
            if let Some(other_pos) = index.get(&other).map(|i| (base.nodes[*i].x, base.nodes[*i].y)) {
                anchor.entry(me).or_insert(other_pos);
            }
        }
    }

    for n in &add.nodes {
        if let Some(&i) = index.get(&n.id) {
            let target = &mut base.nodes[i];
            target.label = n.label.clone();
            target.key = n.key.clone();
            target.props = n.props.clone();
            stats.updated_nodes += 1;
        } else {
            let (ax, ay) = anchor.get(&n.id).copied().unwrap_or((n.x, n.y));
            let k = stats.added_nodes as f64;
            let angle = k * 2.399_963; // golden angle: fans out new nodes evenly
            let mut fresh = n.clone();
            fresh.x = ax + 40.0 * angle.cos();
            fresh.y = ay + 40.0 * angle.sin();
            fresh.vx = 0.0;
            fresh.vy = 0.0;
            fresh.simulated = true;
            index.insert(fresh.id, base.nodes.len());
            base.nodes.push(fresh);
            stats.added_nodes += 1;
        }
    }

    let known_ids: std::collections::HashSet<u64> = base.edges.iter().map(|e| e.id).collect();
    let mut seen_triples: std::collections::HashSet<(u64, u64, String)> = base
        .edges
        .iter()
        .map(|e| (e.from, e.to, e.label.clone()))
        .collect();
    for e in &add.edges {
        let triple = (e.from, e.to, e.label.clone());
        if known_ids.contains(&e.id) || seen_triples.contains(&triple) {
            continue;
        }
        base.edges.push(e.clone());
        seen_triples.insert(triple);
        stats.added_edges += 1;
    }
    stats
}

/// Meta-IDs of the label aggregation lie above the real node IDs.
pub const META_ID_BASE: u64 = 1 << 40;

/// Aggregates the graph by node label: one meta-node per label (position = center of mass
/// of its members, `props` holds the count) and per (label from → label to → edge type) one
/// summarized edge with a counter. Pure function, host-tested (Round 29).
pub fn aggregate_by_label(g: &Graph) -> Graph {
    use std::collections::HashMap;
    let tr = |s: &str| crate::i18n::t(s);
    let label_of = |n: &GNode| if n.label.is_empty() { tr("(no label)") } else { n.label.clone() };
    let mut order: Vec<String> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut acc: Vec<(f64, f64, usize)> = Vec::new();
    for n in &g.nodes {
        let lab = label_of(n);
        let i = match index.get(&lab) {
            Some(&i) => i,
            None => {
                order.push(lab.clone());
                acc.push((0.0, 0.0, 0));
                index.insert(lab, order.len() - 1);
                order.len() - 1
            }
        };
        acc[i].0 += n.x;
        acc[i].1 += n.y;
        acc[i].2 += 1;
    }
    let mut out = Graph::default();
    for (i, lab) in order.iter().enumerate() {
        let (sx, sy, count) = acc[i];
        let c = count.max(1) as f64;
        out.nodes.push(GNode {
            id: META_ID_BASE + i as u64,
            label: lab.clone(),
            key: format!("{lab} ({count})"),
            props: vec![
                (tr("Label"), lab.clone()),
                (tr("Nodes"), count.to_string()),
                (tr("aggregated"), tr("yes")),
            ],
            x: sx / c,
            y: sy / c,
            vx: 0.0,
            vy: 0.0,
            simulated: true,
        });
    }
    let node_label: HashMap<u64, String> = g.nodes.iter().map(|n| (n.id, label_of(n))).collect();
    let mut pairs: Vec<((usize, usize, String), usize)> = Vec::new();
    let mut seen: HashMap<(usize, usize, String), usize> = HashMap::new();
    for e in &g.edges {
        let (Some(fl), Some(tl)) = (node_label.get(&e.from), node_label.get(&e.to)) else { continue };
        let (Some(&fi), Some(&ti)) = (index.get(fl), index.get(tl)) else { continue };
        let key = (fi, ti, e.label.clone());
        match seen.get(&key) {
            Some(&pi) => pairs[pi].1 += 1,
            None => {
                seen.insert(key.clone(), pairs.len());
                pairs.push((key, 1));
            }
        }
    }
    for (i, ((fi, ti, elab), count)) in pairs.iter().enumerate() {
        out.edges.push(GEdge {
            id: META_ID_BASE + 1_000_000 + i as u64,
            from: META_ID_BASE + *fi as u64,
            to: META_ID_BASE + *ti as u64,
            label: elab.clone(),
            props: vec![
                (tr("Edges"), count.to_string()),
                (tr("from"), order[*fi].clone()),
                (tr("to"), order[*ti].clone()),
            ],
        });
    }
    out
}

/// Circular start (deterministic) — starting point for all layouts.
pub fn layout_spiral(g: &mut Graph) {
    let n = g.nodes.len();
    let total = n.max(1) as f64;
    for (idx, node) in g.nodes.iter_mut().enumerate() {
        let fi = idx as f64;
        let angle = fi / total * std::f64::consts::TAU * 8.0;
        let radius = 100.0 + 400.0 * (fi / total).sqrt();
        node.x = 400.0 + radius * angle.cos();
        node.y = 300.0 + radius * angle.sin();
        node.vx = 0.0;
        node.vy = 0.0;
        node.simulated = false;
    }
}

/// Prepare Force-Layout: circular start + simulation for up to MAX_SIM_NODES nodes.
pub fn layout_force_seed(g: &mut Graph) {
    layout_spiral(g);
    for (idx, node) in g.nodes.iter_mut().enumerate() {
        node.simulated = idx < MAX_SIM_NODES;
    }
}

/// Hierarchical layout for directed graphs (DAG-light, Round 17):
/// rank = longest path over directed edges (cycles are ignored), rank on x,
/// position within the rank on y. O(n+e), suitable even for 10k nodes.
pub fn layout_layered(g: &mut Graph) {
    let n = g.nodes.len();
    if n == 0 {
        return;
    }
    let mut index: std::collections::HashMap<u64, usize> = std::collections::HashMap::with_capacity(n);
    for (i, node) in g.nodes.iter().enumerate() {
        index.insert(node.id, i);
    }
    // Initialize ranks
    let mut rank: Vec<f64> = vec![0.0; n];
    // Bellman-Ford-like relaxation with a fixed iteration count (cycles run into the limit)
    let max_iter = (n / 2).clamp(8, 64);
    for _ in 0..max_iter {
        let mut changed = false;
        for e in &g.edges {
            let (Some(&a), Some(&b)) = (index.get(&e.from), index.get(&e.to)) else { continue };
            if a == b {
                continue;
            }
            if rank[b] < rank[a] + 1.0 {
                rank[b] = rank[a] + 1.0;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // Cap ranks to whole numbers and group nodes per rank
    let mut per_rank: std::collections::HashMap<i64, Vec<usize>> = std::collections::HashMap::new();
    for (i, r) in rank.iter().enumerate() {
        per_rank.entry(r.round() as i64).or_default().push(i);
    }
    let mut ranks: Vec<i64> = per_rank.keys().copied().collect();
    ranks.sort_unstable();
    let rank_count = ranks.len().max(1);
    let x_step = 220.0;
    let y_step = 90.0;
    let max_rows = per_rank.values().map(|v| v.len()).max().unwrap_or(1).max(1) as f64;
    for (r_pos, r) in ranks.iter().enumerate() {
        let Some(ids) = per_rank.get(r) else { continue };
        let x = 120.0 + r_pos as f64 * x_step;
        let total = ids.len() as f64;
        let offset = (max_rows - total) / 2.0;
        for (k, &i) in ids.iter().enumerate() {
            let node = &mut g.nodes[i];
            node.x = x;
            node.y = 120.0 + (offset + k as f64) * y_step;
            node.vx = 0.0;
            node.vy = 0.0;
            node.simulated = false;
        }
    }
    let _ = rank_count;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_node_graph() -> Graph {
        Graph {
            nodes: vec![
                GNode { id: 1, label: "A".into(), key: "a".into(), props: Vec::new(), x: 0.0, y: 0.0, vx: 0.0, vy: 0.0, simulated: true },
                GNode { id: 2, label: "B".into(), key: "b".into(), props: Vec::new(), x: 1.0, y: 0.0, vx: 0.0, vy: 0.0, simulated: true },
            ],
            edges: vec![GEdge { id: 7, from: 1, to: 2, label: "KNOWS".into(), props: Vec::new() }],
        }
    }

    #[test]
    fn force_tick_keeps_positions_finite_and_spreads() {
        let mut g = two_node_graph();
        for _ in 0..50 {
            force_tick(&mut g, &LayoutParams { dt: 0.016, repulsion: 5000.0, spring_len: 80.0, spring_k: 0.05, damping: 0.9, width: 800.0, height: 600.0 });
        }
        for n in &g.nodes {
            assert!(n.x.is_finite() && n.y.is_finite());
        }
        let d = ((g.nodes[1].x - g.nodes[0].x).powi(2) + (g.nodes[1].y - g.nodes[0].y).powi(2)).sqrt();
        assert!(d > 1.0, "nodes should be pushed apart, d={d}");
    }

    #[test]
    fn layout_spiral_is_deterministic_and_finite() {
        let mut a = two_node_graph();
        let mut b = two_node_graph();
        layout_spiral(&mut a);
        layout_spiral(&mut b);
        for (x, y) in a.nodes.iter().zip(b.nodes.iter()) {
            assert_eq!(x.x, y.x);
            assert_eq!(x.y, y.y);
            assert!(x.x.is_finite() && x.y.is_finite());
            assert!(!x.simulated);
        }
    }

    #[test]
    fn layout_layered_puts_targets_to_the_right() {
        // Chain 1 -> 2 -> 3: ranks must grow monotonically (x increases)
        let mut g = Graph {
            nodes: vec![
                GNode { id: 1, label: "A".into(), key: "a".into(), props: Vec::new(), x: 0.0, y: 0.0, vx: 0.0, vy: 0.0, simulated: false },
                GNode { id: 2, label: "A".into(), key: "b".into(), props: Vec::new(), x: 0.0, y: 0.0, vx: 0.0, vy: 0.0, simulated: false },
                GNode { id: 3, label: "A".into(), key: "c".into(), props: Vec::new(), x: 0.0, y: 0.0, vx: 0.0, vy: 0.0, simulated: false },
            ],
            edges: vec![
                GEdge { id: 1, from: 1, to: 2, label: "E".into(), props: Vec::new() },
                GEdge { id: 2, from: 2, to: 3, label: "E".into(), props: Vec::new() },
            ],
        };
        layout_layered(&mut g);
        assert!(g.nodes[0].x < g.nodes[1].x);
        assert!(g.nodes[1].x < g.nodes[2].x);
        for n in &g.nodes {
            assert!(n.x.is_finite() && n.y.is_finite());
        }
    }

    #[test]
    fn grid_repulsion_keeps_positions_finite_and_spreads() {
        // 120 simulated nodes: grid repulsion must not drive anything to infinity
        let mut g = Graph::default();
        for i in 0..120u64 {
            let f = i as f64;
            g.nodes.push(GNode {
                id: i,
                label: "A".into(),
                key: format!("n{i}"),
                props: Vec::new(),
                // Start close together so that repulsion really has an effect
                x: 400.0 + (f % 5.0) * 3.0,
                y: 300.0 + (f % 7.0) * 2.0,
                vx: 0.0,
                vy: 0.0,
                simulated: true,
            });
        }
        let p = LayoutParams {
            dt: 0.016,
            repulsion: 4000.0,
            spring_len: 60.0,
            spring_k: 0.08,
            damping: 0.92,
            width: 800.0,
            height: 600.0,
        };
        let before = g.nodes.iter().map(|n| (n.x, n.y)).collect::<Vec<_>>();
        for _ in 0..10 {
            force_tick(&mut g, &p);
        }
        for n in &g.nodes {
            assert!(n.x.is_finite() && n.y.is_finite());
        }
        let moved = g
            .nodes
            .iter()
            .zip(before.iter())
            .any(|(n, (x0, y0))| (n.x - x0).abs() > 0.01 || (n.y - y0).abs() > 0.01);
        assert!(moved, "repulsion did not change any position");
    }

    /// Chain 1-2-3-4 plus isolated node 5
    fn chain_graph() -> Graph {
        let mk = |id: u64, x: f64| GNode {
            id,
            label: "A".into(),
            key: format!("n{id}"),
            props: Vec::new(),
            x,
            y: 0.0,
            vx: 0.0,
            vy: 0.0,
            simulated: false,
        };
        Graph {
            nodes: vec![mk(1, 0.0), mk(2, 10.0), mk(3, 20.0), mk(4, 30.0), mk(5, 99.0)],
            edges: vec![
                GEdge { id: 10, from: 1, to: 2, label: "E".into(), props: Vec::new() },
                GEdge { id: 11, from: 2, to: 3, label: "E".into(), props: Vec::new() },
                GEdge { id: 12, from: 3, to: 4, label: "E".into(), props: Vec::new() },
            ],
        }
    }

    #[test]
    fn neighborhood_is_bounded_by_hops() {
        let g = chain_graph();
        let h0 = neighborhood(&g, 2, 0);
        assert_eq!(h0.len(), 1);
        assert!(h0.contains(&2));
        let h1 = neighborhood(&g, 2, 1);
        assert_eq!(h1.len(), 3, "1 Hop: 1,2,3 -> {h1:?}");
        let h2 = neighborhood(&g, 2, 2);
        assert_eq!(h2.len(), 4, "2 Hops: 1,2,3,4 -> {h2:?}");
        // isolated node reaches nobody
        assert_eq!(neighborhood(&g, 5, 3).len(), 1);
        // unknown ID -> empty
        assert!(neighborhood(&g, 99, 2).is_empty());
    }

    #[test]
    fn shortest_path_follows_edges_and_reports_them() {
        let g = chain_graph();
        let (nodes, edges) = shortest_path(&g, 1, 4).expect("path 1..4");
        assert_eq!(nodes, vec![1, 2, 3, 4]);
        assert_eq!(edges.len(), 3);
        // edge indices must fit the path (order irrelevant, but connectable)
        for (k, ei) in edges.iter().enumerate() {
            let e = &g.edges[*ei];
            assert!(e.from == nodes[k] || e.to == nodes[k], "edge {ei} does not fit node {}", nodes[k]);
            assert!(e.from == nodes[k + 1] || e.to == nodes[k + 1], "edge {ei} does not fit node {}", nodes[k + 1]);
        }
        // path is direction-independent
        assert_eq!(shortest_path(&g, 4, 1).map(|(n, _)| n), Some(vec![4, 3, 2, 1]));
        // same node -> trivial path
        assert_eq!(shortest_path(&g, 3, 3), Some((vec![3], Vec::new())));
        // disconnected component / unknown -> None
        assert!(shortest_path(&g, 1, 5).is_none());
        assert!(shortest_path(&g, 1, 99).is_none());
    }

    #[test]
    fn robust_bbox_cuts_single_outlier() {
        // 100 nodes in a 100x100 square + one node 5000 units away
        let mut g = Graph::default();
        for i in 0..100u64 {
            g.nodes.push(GNode {
                id: i,
                label: "A".into(),
                key: format!("n{i}"),
                props: Vec::new(),
                x: (i % 10) as f64 * 10.0,
                y: (i / 10) as f64 * 10.0,
                vx: 0.0,
                vy: 0.0,
                simulated: false,
            });
        }
        g.nodes.push(GNode {
            id: 999,
            label: "A".into(),
            key: "outlier".into(),
            props: Vec::new(),
            x: 5000.0,
            y: 5000.0,
            vx: 0.0,
            vy: 0.0,
            simulated: false,
        });
        let (min_x, min_y, max_x, max_y) = robust_bbox(&g).expect("bbox");
        assert!(max_x - min_x < 200.0, "outlier must not inflate the box: {}", max_x - min_x);
        assert!(max_y - min_y < 200.0, "outlier must not inflate the box: {}", max_y - min_y);
        assert!(min_x <= 10.0 && max_x >= 80.0 && min_y <= 10.0 && max_y >= 80.0);
        assert!(robust_bbox(&Graph::default()).is_none());
    }

    #[test]
    fn lod_levels() {
        assert_eq!(lod_level(100), 0);
        assert_eq!(lod_level(2000), 1);
        assert_eq!(lod_level(9045), 2);
    }

    #[test]
    fn bench_layout_9k_nodes() {
        // 9045 nodes / 5567 edges (Mathua test graph order of magnitude)
        let mut g = Graph::default();
        for i in 0..9045u64 {
            g.nodes.push(GNode {
                id: i,
                label: "concept".into(),
                key: format!("k{i}"),
                props: Vec::new(),
                x: (i as f64 * 0.7) % 1200.0,
                y: (i as f64 * 1.3) % 700.0,
                vx: 0.0,
                vy: 0.0,
                simulated: (i as usize) < MAX_SIM_NODES,
            });
        }
        for i in 0..5567u64 {
            g.edges.push(GEdge { id: i + 1, from: i % 9045, to: (i * 7 + 13) % 9045, label: "PREREQUISITE".into(), props: Vec::new() });
        }
        let p = LayoutParams::default();
        let t0 = std::time::Instant::now();
        let ticks = 100;
        for _ in 0..ticks {
            force_tick(&mut g, &p);
        }
        let elapsed = t0.elapsed();
        let per_tick_ms = elapsed.as_secs_f64() * 1000.0 / ticks as f64;
        println!("BENCH layout 9045 nodes/5567 edges: {per_tick_ms:.3} ms/tick over {ticks} ticks -> ~{:.0} fps layout budget", 1000.0 / per_tick_ms);
        // Budget applies to release; debug is ~10x slower
        if !cfg!(debug_assertions) {
            assert!(per_tick_ms < 16.0, "layout tick over 16 ms (release): {per_tick_ms} ms");
        }
        for n in &g.nodes {
            assert!(n.x.is_finite() && n.y.is_finite());
        }
    }

    #[test]
    fn builds_graph_from_sidecar_json() {
        let body = r#"{"columns":["a","e","b"],"rows":[[{"__type":"node","id":1,"labels":["concept"],"props":{"key":"k1","weight":3,"ok":true}},{"__type":"edge","id":9,"from":1,"to":2,"label":"KNOWS","props":{"since":2020}},{"__type":"node","id":2,"labels":["concept"],"props":{"key":"k2"}}]]}"#;
        let g = build_from_json(body);
        assert_eq!(g.nodes.len(), 2);
        assert_eq!(g.edges.len(), 1);
        assert_eq!(g.edges[0].label, "KNOWS");
        assert_eq!(g.edges[0].id, 9);
        assert_eq!(g.nodes[0].key, "k1");
        // Round 14: properties are stored sorted in the model (for the popups)
        assert_eq!(g.nodes[0].props.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), vec!["key", "ok", "weight"]);
        assert_eq!(g.nodes[0].props.iter().find(|(k, _)| k == "weight").map(|(_, v)| v.as_str()), Some("3"));
        assert_eq!(g.edges[0].props, vec![("since".to_string(), "2020".to_string())]);
    }

    fn node_at(id: u64, label: &str, x: f64, y: f64, sim: bool) -> GNode {
        GNode { id, label: label.into(), key: format!("{label}{id}"), props: Vec::new(), x, y, vx: 0.0, vy: 0.0, simulated: sim }
    }

    fn edge_at(id: u64, from: u64, to: u64, label: &str) -> GEdge {
        GEdge { id, from, to, label: label.into(), props: Vec::new() }
    }

    /// Round 29: aggregation collapses nodes per label and counts the edges.
    #[test]
    fn aggregate_by_label_collapses_nodes_and_counts_edges() {
        let g = Graph {
            nodes: vec![
                node_at(1, "A", 0.0, 0.0, false),
                node_at(2, "A", 10.0, 0.0, false),
                node_at(3, "B", 0.0, 20.0, false),
            ],
            edges: vec![
                edge_at(1, 1, 2, "IN"),   // A-A
                edge_at(2, 2, 1, "IN"),   // A-A
                edge_at(3, 1, 3, "OUT"),  // A-B
                edge_at(4, 3, 3, "SELF"), // B-B
            ],
        };
        let a = aggregate_by_label(&g);
        assert_eq!(a.nodes.len(), 2, "one meta-node per label");
        let a_node = a.nodes.iter().find(|n| n.label == "A").expect("Meta A");
        let b_node = a.nodes.iter().find(|n| n.label == "B").expect("Meta B");
        assert!(a_node.id >= META_ID_BASE && b_node.id >= META_ID_BASE);
        // center of mass of the members
        assert_eq!((a_node.x, a_node.y), (5.0, 0.0));
        assert_eq!((b_node.x, b_node.y), (0.0, 20.0));
        assert!(a_node.props.iter().any(|(k, v)| k == "Nodes" && v == "2"));
        assert!(b_node.props.iter().any(|(k, v)| k == "Nodes" && v == "1"));
        // edges: A->A/IN (2), A->B/OUT (1), B->B/SELF (1)
        assert_eq!(a.edges.len(), 3);
        let count = |from: u64, to: u64, lab: &str| -> Option<String> {
            a.edges.iter()
                .find(|e| e.from == from && e.to == to && e.label == lab)
                .and_then(|e| e.props.iter().find(|(k, _)| k == "Edges").map(|(_, v)| v.clone()))
        };
        assert_eq!(count(a_node.id, a_node.id, "IN").as_deref(), Some("2"));
        assert_eq!(count(a_node.id, b_node.id, "OUT").as_deref(), Some("1"));
        assert_eq!(count(b_node.id, b_node.id, "SELF").as_deref(), Some("1"));
        // edges onto unknown nodes are dropped (no panic)
        let leeres = Graph::default();
        assert_eq!(aggregate_by_label(&leeres).nodes.len(), 0);
    }

    /// Round 29: pinned nodes stay in place, their neighbors keep moving.
    #[test]
    fn pinned_nodes_keep_their_position() {
        let mut g = Graph {
            nodes: vec![node_at(1, "A", 400.0, 300.0, true), node_at(2, "A", 900.0, 300.0, true)],
            edges: vec![edge_at(1, 1, 2, "IN")],
        };
        let p = LayoutParams { dt: 0.016, repulsion: 2000.0, spring_len: 120.0, spring_k: 0.02, damping: 0.9, width: 800.0, height: 600.0 };
        let pinned: std::collections::HashSet<u64> = [1u64].into_iter().collect();
        for _ in 0..60 {
            force_tick_with_pins(&mut g, &p, &pinned);
        }
        let anchor = &g.nodes[0];
        assert_eq!((anchor.x, anchor.y), (400.0, 300.0), "anchored? no: pinned");
        assert!(anchor.vx == 0.0 && anchor.vy == 0.0);
        let free = &g.nodes[1];
        assert!((free.x - 900.0).abs() > 1.0 || (free.y - 300.0).abs() > 1.0, "the free node must move");
        // without a pin the anchor also moves
        let mut g2 = g.clone();
        g2.nodes[0].x = 400.0;
        g2.nodes[0].y = 300.0;
        for _ in 0..60 {
            force_tick(&mut g2, &p);
        }
        assert!((g2.nodes[0].x - 400.0).abs() > 0.5 || (g2.nodes[0].y - 300.0).abs() > 0.5);
    }
    fn exact_accel(pts: &[(f64, f64)], repulsion: f64) -> Vec<(f64, f64)> {
        let mut out = vec![(0.0, 0.0); pts.len()];
        for i in 0..pts.len() {
            for j in 0..pts.len() {
                if i == j {
                    continue;
                }
                let dx = pts[j].0 - pts[i].0;
                let dy = pts[j].1 - pts[i].1;
                let d2 = (dx * dx + dy * dy).max(1.0);
                let d = d2.sqrt();
                let f = repulsion / d2;
                out[i].0 -= f * dx / d;
                out[i].1 -= f * dy / d;
            }
        }
        out
    }

    #[test]
    fn barnes_hut_approximates_exact_repulsion() {
        // 60 points on an interleaved grid: Barnes-Hut (theta 0.5) must be close to exact
        let mut pts = Vec::new();
        for i in 0..60 {
            let f = i as f64;
            pts.push((f * 37.0 % 300.0, f * 91.0 % 240.0));
        }
        let exact = exact_accel(&pts, 5000.0);
        let approx = barnes_hut_accel(&pts, 5000.0, 0.5);
        assert_eq!(exact.len(), approx.len());
        let mut err_sum = 0.0;
        let mut mag_sum = 0.0;
        for (e, a) in exact.iter().zip(approx.iter()) {
            let em = (e.0 * e.0 + e.1 * e.1).sqrt();
            let dm = ((a.0 - e.0).powi(2) + (a.1 - e.1).powi(2)).sqrt();
            err_sum += dm;
            mag_sum += em;
        }
        let rel = err_sum / mag_sum.max(1e-9);
        assert!(rel < 0.25, "relative deviation too large: {rel}");
        for a in &approx {
            assert!(a.0.is_finite() && a.1.is_finite());
        }
    }

    #[test]
    fn barnes_hut_pushes_two_points_apart_symmetrically() {
        let pts = vec![(0.0, 0.0), (100.0, 0.0)];
        let a = barnes_hut_accel(&pts, 4000.0, 0.8);
        // left point is pushed left, right point right
        assert!(a[0].0 < 0.0, "left: {:?}", a[0]);
        assert!(a[1].0 > 0.0, "right: {:?}", a[1]);
        assert!((a[0].0 + a[1].0).abs() < 1e-6, "sum must be 0: {:?}", a);
    }

    #[test]
    fn barnes_hut_handles_identical_points_without_nan() {
        let pts = vec![(50.0, 50.0); 32];
        for a in barnes_hut_accel(&pts, 4000.0, 0.8) {
            assert!(a.0.is_finite() && a.1.is_finite());
        }
    }

    #[test]
    fn force_tick_over_bh_threshold_stays_bounded() {
        // 300 simulated nodes in a chain: Barnes-Hut path must stay finite and spread out
        let mut g = Graph::default();
        for i in 0..300u64 {
            g.nodes.push(GNode {
                id: i + 1,
                label: "A".into(),
                key: format!("k{i}"),
                props: Vec::new(),
                x: (i % 20) as f64 * 30.0,
                y: (i / 20) as f64 * 30.0,
                vx: 0.0,
                vy: 0.0,
                simulated: true,
            });
        }
        for i in 0..299u64 {
            g.edges.push(GEdge { id: i + 1, from: i + 1, to: i + 2, label: "E".into(), props: Vec::new() });
        }
        for _ in 0..20 {
            force_tick(&mut g, &LayoutParams::default());
        }
        let mut min_x = f64::MAX;
        let mut max_x = f64::MIN;
        for n in &g.nodes {
            assert!(n.x.is_finite() && n.y.is_finite(), "not finite: {} {}", n.x, n.y);
            assert!(n.x.abs() < 1e6 && n.y.abs() < 1e6, "exploding: {} {}", n.x, n.y);
            min_x = min_x.min(n.x);
            max_x = max_x.max(n.x);
        }
        assert!(max_x - min_x > 10.0, "nodes should spread out");
    }

    #[test]
    fn nodes_in_rect_selects_only_nodes_inside() {
        let mut g = Graph::default();
        for (i, (x, y)) in [(0.0, 0.0), (10.0, 10.0), (100.0, 100.0), (5.0, 90.0)].iter().enumerate() {
            g.nodes.push(GNode {
                id: i as u64 + 1,
                label: "A".into(),
                key: format!("k{i}"),
                props: Vec::new(),
                x: *x,
                y: *y,
                vx: 0.0,
                vy: 0.0,
                simulated: false,
            });
        }
        // rectangle around the first two, in arbitrary corner order
        assert_eq!(nodes_in_rect(&g, 12.0, 12.0, -1.0, -1.0), vec![1, 2]);
        assert_eq!(nodes_in_rect(&g, 0.0, 0.0, 0.0, 0.0), vec![1]);
        assert!(nodes_in_rect(&g, 200.0, 200.0, 300.0, 300.0).is_empty());
    }

    #[test]
    fn parallel_edges_counts_the_pair() {
        let mut g = Graph::default();
        for i in 0..3u64 {
            g.nodes.push(GNode {
                id: i + 1,
                label: "A".into(),
                key: format!("k{i}"),
                props: Vec::new(),
                x: i as f64 * 50.0,
                y: 0.0,
                vx: 0.0,
                vy: 0.0,
                simulated: false,
            });
        }
        // two edges 1->2, one edge 2->3 (opposite direction counts toward the same pair)
        g.edges.push(GEdge { id: 1, from: 1, to: 2, label: "E".into(), props: Vec::new() });
        g.edges.push(GEdge { id: 2, from: 2, to: 1, label: "E".into(), props: Vec::new() });
        g.edges.push(GEdge { id: 3, from: 2, to: 3, label: "E".into(), props: Vec::new() });
        let p = parallel_edges(&g);
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].1, 2, "pair 1-2 has two edges");
        assert_eq!(p[1].1, 2);
        assert_ne!(p[0].0, p[1].0, "positions within the pair must differ");
        assert_eq!(p[2], (0, 1), "single edge stays alone");
    }

    #[test]
    fn edge_path_picks_loop_curve_or_line() {
        // self-loop -> loop
        assert!(matches!(edge_path(true, (0.0, 0.0), (0.0, 0.0), 0, 1, 9.0), EdgePath::SelfLoop { .. }));
        // single edge -> line
        assert_eq!(edge_path(false, (0.0, 0.0), (100.0, 0.0), 0, 1, 20.0), EdgePath::Line);
        // two parallel edges -> arcs with opposite offsets, same spacing
        let a = edge_path(false, (0.0, 0.0), (100.0, 0.0), 0, 2, 20.0);
        let b = edge_path(false, (0.0, 0.0), (100.0, 0.0), 1, 2, 20.0);
        match (a, b) {
            (EdgePath::Curve { cx: cx1, cy: cy1 }, EdgePath::Curve { cx: cx2, cy: cy2 }) => {
                assert!((cx1 - 50.0).abs() < 1e-9 && (cx2 - 50.0).abs() < 1e-9, "center stays");
                assert!((cy1 + cy2).abs() < 1e-9, "offsets are symmetric: {cy1} / {cy2}");
                assert!((cy1.abs() - 10.0).abs() < 1e-9, "half spacing per side: {cy1}");
            }
            other => panic!("expected two arcs, was {other:?}"),
        }
        // three parallel edges: the middle one stays straight (offset 0)
        match edge_path(false, (0.0, 0.0), (100.0, 0.0), 1, 3, 20.0) {
            EdgePath::Curve { cy, .. } => assert!(cy.abs() < 1e-9),
            other => panic!("expected arc, was {other:?}"),
        }
    }

    #[test]
    fn merge_keeps_positions_and_adds_only_new() {
        let mut base = two_node_graph();
        base.nodes[0].x = 111.0;
        base.nodes[0].y = 222.0;
        // second result: known node 1 (with new key), new node 3, edge 1->3
        let add = Graph {
            nodes: vec![
                GNode { id: 1, label: "A".into(), key: "neu".into(), props: Vec::new(), x: 0.0, y: 0.0, vx: 0.0, vy: 0.0, simulated: true },
                GNode { id: 3, label: "C".into(), key: "c".into(), props: Vec::new(), x: 0.0, y: 0.0, vx: 0.0, vy: 0.0, simulated: true },
            ],
            edges: vec![GEdge { id: 9, from: 1, to: 3, label: "E".into(), props: Vec::new() }],
        };
        let st = merge(&mut base, &add);
        assert_eq!(st.added_nodes, 1);
        assert_eq!(st.added_edges, 1);
        assert_eq!(st.updated_nodes, 1);
        assert_eq!(base.nodes.len(), 3);
        // position of the known node stays, content is updated
        assert_eq!((base.nodes[0].x, base.nodes[0].y), (111.0, 222.0));
        assert_eq!(base.nodes[0].key, "neu");
        // new node sits near its neighbor and is simulated
        let fresh = base.nodes.iter().find(|n| n.id == 3).unwrap();
        assert!(fresh.simulated);
        let d = ((fresh.x - 111.0).powi(2) + (fresh.y - 222.0).powi(2)).sqrt();
        assert!(d > 1.0 && d < 100.0, "new node starts at its neighbor, d={d}");
    }

    #[test]
    fn merge_is_idempotent_for_edges_and_nodes() {
        let mut base = two_node_graph();
        let add = two_node_graph();
        let st = merge(&mut base, &add);
        assert_eq!(st.added_nodes, 0, "identical IDs must not create duplicates");
        assert_eq!(st.added_edges, 0);
        assert_eq!(st.updated_nodes, 2);
        assert_eq!(base.nodes.len(), 2);
        assert_eq!(base.edges.len(), 1);
        // second run stays stable
        let st2 = merge(&mut base, &two_node_graph());
        assert_eq!(st2.added_nodes, 0);
        assert_eq!(base.edges.len(), 1);
    }

    #[test]
    fn merge_dedupes_same_triple_with_other_id() {
        let mut base = two_node_graph();
        // same edge (1->2, KNOWS), but a different edge ID
        let add = Graph {
            nodes: Vec::new(),
            edges: vec![GEdge { id: 99, from: 1, to: 2, label: "KNOWS".into(), props: Vec::new() }],
        };
        let st = merge(&mut base, &add);
        assert_eq!(st.added_edges, 0, "triple already present");
        assert_eq!(base.edges.len(), 1);
    }


    #[test]
    fn match_chains_folgt_der_kantensequenz() {
        // a -[X]-> b -[Y]-> c  plus  a -[X]-> d (without a matching follow-up edge)
        let mut g = Graph::default();
        g.nodes.push(node_at(1, "a", 0.0, 0.0, false));
        g.nodes.push(node_at(2, "b", 10.0, 0.0, false));
        g.nodes.push(node_at(3, "c", 20.0, 0.0, false));
        g.nodes.push(node_at(4, "d", 10.0, 10.0, false));
        let e = |id, from, to, label: &str| GEdge { id, from, to, label: label.into(), props: vec![] };
        g.edges.push(e(100, 1, 2, "X"));
        g.edges.push(e(101, 2, 3, "Y"));
        g.edges.push(e(102, 1, 4, "X"));
        let treffer = match_chains(&g, &["x".to_string(), "y".to_string()], 10, "out");
        assert_eq!(treffer.len(), 1);
        assert_eq!(treffer[0].0, vec![1, 2, 3]);
        assert_eq!(treffer[0].1, vec![0, 1]);
        // limit applies
        assert_eq!(match_chains(&g, &["X".into()], 1, "out").len(), 1);
        // empty sequence yields nothing
        assert!(match_chains(&g, &[], 10, "out").is_empty());
        // Toolbar review: direction filter — "in" walks the same edges backwards
        let rueck = match_chains(&g, &["y".to_string(), "x".to_string()], 10, "in");
        assert_eq!(rueck.len(), 1);
        assert_eq!(rueck[0].0, vec![3, 2, 1]);
        // "both" finds the chain in either orientation
        assert_eq!(match_chains(&g, &["x".to_string(), "y".to_string()], 10, "both").len(), 1);
    }
}
