//! 3D graph (Plan 5.1): WebGL point cloud. Minimal shader, drag rotation, one rAF loop.

use super::graph2d;
use super::graph3d as m;
use super::style;
use std::cell::{Cell, RefCell};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

// Named constants instead of magic numbers (logic check F-14)
// The background and the ink follow the theme — the 3D canvas paints its own colours, so a
// hardcoded light background glared in the dark theme (see view::style::canvas_*).
fn color_bg() -> (f32, f32, f32) {
    style::canvas_bg_rgb()
}
const FOV: f64 = 1.0;
const NEAR: f64 = 0.001; // Round 6: allow deep zoom-in
const FAR: f64 = 1000.0;
const CAM_Z: f64 = -3.0;
const AUTO_ROTATE: f64 = 0.005;
const DRAG_GAIN: f64 = 0.01;
/// Axis length: the normalized layout cube is [0,1]³ — the axes run from the
/// origin corner to just beyond it (Round 15), so the graph lies in the positive
/// range of the axes and the axes stay visible in the image.
const AXIS_LEN: f32 = 1.12;
/// Axis width in CSS pixels (GL lines are only 1 px and hardly visible)
const AXIS_WIDTH: f32 = 3.0;
const COLOR_AXIS_X: (f32, f32, f32) = (0.816, 0.353, 0.306); // #d05a4e
const COLOR_AXIS_Y: (f32, f32, f32) = (0.306, 0.604, 0.3176); // #4e9a51
const COLOR_AXIS_Z: (f32, f32, f32) = (0.306, 0.435, 0.816); // #4e6fd0
/// Selection highlight (Round 16): ring in dark red as in 2D, core in guava,
/// edge halo in the same dark red — clearly distinguishable from the Node styles.
fn color_sel_ring() -> (f32, f32, f32) {
    style::canvas_ink_rgb()
}
const COLOR_SEL_NODE: (f32, f32, f32) = (0.98, 0.50, 0.45); // #fa8072
fn color_sel_edge() -> (f32, f32, f32) {
    style::canvas_ink_rgb()
}
/// Minimum width of an edge in CSS pixels — GL lines are always 1 px and thus invisible (Round 11).
const EDGE_MIN_WIDTH: f32 = 2.5;
/// Floats per edge vertex in the interleaved buffer: pos(3) + other(3) + corner(3).
const EDGE_FLOATS: usize = 9;
/// Bytes per edge vertex (stride for the attribute pointers).
const EDGE_STRIDE: i32 = (EDGE_FLOATS * 4) as i32;

thread_local! {
    static CURRENT3D: RefCell<Option<Renderer3d>> = const { RefCell::new(None) };
    static WIRED: Cell<bool> = const { Cell::new(false) };
    /// (held, x, y, pan) — `pan` is true while the drag moves the view instead of rotating it
    static DRAG: RefCell<(bool, f64, f64, bool)> = const { RefCell::new((false, 0.0, 0.0, false)) };
    /// Mouse position on mousedown — Round 7: distinguish drag vs. click
    static DOWN_POS: RefCell<(f64, f64)> = const { RefCell::new((0.0, 0.0)) };
    /// Edges in the 3D view — own flag per mode (Round 8: independent Toolbar buttons), Default on
    static EDGES3D: Cell<bool> = const { Cell::new(true) };
    /// Axes in the 3D view — own flag per mode (Round 8), Default off
    static AXES3D: Cell<bool> = const { Cell::new(false) };
}

/// Edge flag of the 3D view (independent of 2D — Round 8).
pub fn edges3d_visible() -> bool {
    EDGES3D.with(|e| e.get())
}

pub fn toggle_edges3d() -> bool {
    EDGES3D.with(|e| {
        let v = !e.get();
        e.set(v);
        v
    })
}

/// Axis flag of the 3D view (independent of 2D — Round 8).
pub fn axes3d_visible() -> bool {
    AXES3D.with(|a| a.get())
}

pub fn toggle_axes3d() -> bool {
    AXES3D.with(|a| {
        let v = !a.get();
        a.set(v);
        v
    })
}

/// Everything that changes the color/size of Nodes and edges **besides** the stylesheet:
/// focus, isolate, chain mode and the chain step. Cheap to compare, so the color buffers are
/// only re-uploaded when one of these really changed — the 2D Canvas gets the same effect from
/// its per-frame signature.
#[derive(Clone, PartialEq)]
struct Deco {
    isolate: bool,
    focus: Option<(u64, u32)>,
    group_len: usize,
    /// Checksum over the focus set — two different neighborhoods of equal size must also
    /// trigger a rebuild, otherwise the 3D colors would lag behind the 2D picture.
    focus_sum: u64,
    chain: bool,
    chain_step: usize,
    chain_len: usize,
}

struct Renderer3d {
    canvas: web_sys::HtmlCanvasElement,
    gl: web_sys::WebGlRenderingContext,
    program: web_sys::WebGlProgram,
    buf: web_sys::WebGlBuffer,
    cbuf: web_sys::WebGlBuffer,   // node colors
    sbuf: web_sys::WebGlBuffer,   // node sizes from the stylesheet (Round 12)
    labels: Vec<String>,
    gen: u64,
    count: i32,
    rot_x: f64,
    rot_y: f64,
    auto: bool,
    zoom: f64,
    ebuf: web_sys::WebGlBuffer,   // edges as screen quads (Round 11)
    ecbuf: web_sys::WebGlBuffer,  // edge colors (per vertex, from the stylesheet)
    edge_verts: i32,              // vertex count of the edges (6 per edge, triangles)
    abuf: web_sys::WebGlBuffer,   // axes as thick quads (Round 15)
    acbuf: web_sys::WebGlBuffer,  // axis colors
    ax_verts: i32,                // vertex count of the axes (6 per axis)
    // Round 16: selection highlight
    hnbuf: web_sys::WebGlBuffer,  // positions of the selected nodes (POINTS)
    hncount: i32,
    hbuf: web_sys::WebGlBuffer,   // halo quads of the selected edge (TRIANGLES)
    hcbuf: web_sys::WebGlBuffer,
    hverts: i32,
    h_ver: (u64, u64),            // (pos_version, selection_version) of the last rebuild
    center: [f64; 3],             // rotation center = center of the layout (Round 6)
    // Round 7: 3D is technically based on the 2D view — meta for hit test + live sync of the 2D positions
    node_ids: Vec<u64>,
    nodes_meta: Vec<(u64, String, String)>, // (id, label, key) — parallel to node_ids
    edges_meta: Vec<(u64, u64, String)>,    // (from, to, label) — same order as 2D graph.edges
    pos_map: std::collections::HashMap<u64, [f32; 3]>,
    bmin: [f64; 2],               // fixed normalization bounds from the mount (x, y)
    bspan: [f64; 2],
    pos_version: u64,             // last seen canvas::positions_version()
    graph_version: u64,           // last seen canvas::graph_version() (Round 9)
    mvp: m::Mat4,                 // last MVP matrix (for click projection)
    /// Screen offset in NDC units (Ctrl+drag, F3) — the 3D counterpart of the 2D pan_x/pan_y
    pan: [f64; 2],
    /// Decoration the color buffers were built with; `None` = not built yet
    deco: Option<Deco>,
}

/// Axes as thick quads: three lines from the origin (0,0,0) along +x/+y/+z,
/// length `AXIS_LEN` — the layout cube [0,1]³ thus lies in the positive octant.
fn axis_geometry(dpr: f32) -> (Vec<f32>, Vec<f32>) {
    let mut pos: std::collections::HashMap<u64, [f32; 3]> = std::collections::HashMap::new();
    pos.insert(1, [0.0, 0.0, 0.0]);
    pos.insert(2, [AXIS_LEN, 0.0, 0.0]);
    pos.insert(3, [0.0, AXIS_LEN, 0.0]);
    pos.insert(4, [0.0, 0.0, AXIS_LEN]);
    let w = AXIS_WIDTH * dpr.max(1.0);
    let defs: Vec<(u64, u64, f32)> = vec![(1, 2, w), (1, 3, w), (1, 4, w)];
    let data = m::edge_quad_vertices(&defs, &pos);
    let mut col: Vec<f32> = Vec::with_capacity(3 * 6 * 3);
    for c in [COLOR_AXIS_X, COLOR_AXIS_Y, COLOR_AXIS_Z] {
        for _ in 0..6 {
            col.extend_from_slice(&[c.0, c.1, c.2]);
        }
    }
    (data, col)
}

/// Edge width in drawing-buffer pixels from the stylesheet — never narrower than `EDGE_MIN_WIDTH`,
/// so that edges remain visible at every zoom level (Round 11).
fn edge_width(sheet: &style::StyleSheet, label: &str, dpr: f32) -> f32 {
    (sheet.resolve_edge(label).width as f32).max(EDGE_MIN_WIDTH) * dpr.max(1.0)
}

/// Node size relative to the Default (6 px) — the shader scales `gl_PointSize` with it (Round 12).
fn node_scale(size: f64) -> f32 {
    (size / 6.0).clamp(0.3, 4.0) as f32
}

/// How strongly a dimmed element still shows its own color (2D uses alpha 0.12 for the same job).
const DIM_MIX: f32 = 0.12;

/// Dimmed color: mix the style color towards the background — WebGL has no per-vertex alpha
/// here, so the 2D "globalAlpha 0.12" becomes a color mix.
fn dimmed(c: (f32, f32, f32)) -> (f32, f32, f32) {
    (
        color_bg().0 * (1.0 - DIM_MIX) + c.0 * DIM_MIX,
        color_bg().1 * (1.0 - DIM_MIX) + c.1 * DIM_MIX,
        color_bg().2 * (1.0 - DIM_MIX) + c.2 * DIM_MIX,
    )
}

/// Reads the decoration state of the shared canvas state (focus, isolate, chain).
fn current_deco() -> Deco {
    use crate::view::canvas as c2;
    let focus = c2::focus_nodes();
    Deco {
        isolate: c2::isolate_on(),
        focus: c2::focus_info().map(|(id, hops, _)| (id, hops)),
        group_len: c2::group_focus_size(),
        focus_sum: focus.iter().sum(),
        chain: c2::chain_on(),
        chain_step: c2::chain_step(),
        chain_len: c2::chain_len(),
    }
}

/// The highlighted node set and whether everything else is hidden (`isolate`) — the same rules
/// as in the 2D draw: chain mode takes over the highlight, isolate only acts on a non-empty set.
fn deco_sets(deco: &Deco) -> (std::collections::HashSet<u64>, bool) {
    let mut chain_set: std::collections::HashSet<u64> = std::collections::HashSet::new();
    if deco.chain && deco.chain_len > 0 {
        let take = if deco.chain_step == 0 { deco.chain_len } else { deco.chain_step.min(deco.chain_len) };
        chain_set = crate::view::canvas::chain_rows()
            .iter()
            .take(take)
            .map(|(_, id, _, _)| *id)
            .collect();
    }
    let set = if chain_set.is_empty() { crate::view::canvas::focus_nodes() } else { chain_set };
    let isolate = deco.isolate && !set.is_empty();
    (set, isolate)
}

/// Ratio of drawing buffer to CSS pixels of the Canvas (HiDPI correction for pixel widths).
fn canvas_dpr(canvas: &web_sys::HtmlCanvasElement) -> f32 {
    let css = canvas.client_width().max(1) as f32;
    (canvas.width() as f32 / css).max(1.0)
}

pub fn mount(canvas_id: &str, body: &str) -> Result<(), String> {
    let tr = |s: &str| crate::i18n::t(s);
    // Round 9: 3D builds on 2D — take the graph 1:1 from the 2D view (Fallback: parse JSON)
    let graph = crate::view::canvas::graph_snapshot().unwrap_or_else(|| graph2d::build_from_json(body));
    let doc = web_sys::window().ok_or(tr("no window"))?.document().ok_or(tr("no document"))?;
    let canvas: web_sys::HtmlCanvasElement = doc
        .get_element_by_id(canvas_id)
        .ok_or(tr("no canvas"))?
        .dyn_into()
        .map_err(|_| tr("not a canvas"))?;

    // Couple drawing buffer to display size (F-09: otherwise distorted projection)
    let dpr = web_sys::window().map(|w| w.device_pixel_ratio()).unwrap_or(1.0).max(1.0);
    let cw = (canvas.client_width() as f64 * dpr).max(1.0) as u32;
    let ch = (canvas.client_height() as f64 * dpr).max(1.0) as u32;
    canvas.set_width(cw);
    canvas.set_height(ch);

    // Round 21: explicit context attributes. `preserveDrawingBuffer` keeps the drawn
    // frame in the buffer until the next draw — otherwise the compositor may pick up an
    // already-cleared buffer and the Canvas stays visibly empty.
    // MSAA on: without it every triangle edge lands on whole pixels (staircase). If the
    // driver cannot provide a multisample buffer, the same context is taken without MSAA — then
    // the soft edge from the fragment shader still remains.
    let context = |antialias: bool| -> Option<web_sys::WebGlRenderingContext> {
        let a = web_sys::WebGlContextAttributes::new();
        a.set_preserve_drawing_buffer(true);
        a.set_antialias(antialias);
        a.set_alpha(false);
        canvas
            .get_context_with_context_options("webgl", &a)
            .ok()
            .flatten()
            .and_then(|c| c.dyn_into::<web_sys::WebGlRenderingContext>().ok())
    };
    let gl: web_sys::WebGlRenderingContext = context(true).or_else(|| context(false)).ok_or(tr("no webgl"))?;

    let compile = |ty: u32, src: &str| -> Result<web_sys::WebGlShader, String> {
        let sh = gl.create_shader(ty).ok_or_else(|| tr("shader creation failed"))?;
        gl.shader_source(&sh, src);
        gl.compile_shader(&sh);
        if gl.get_shader_parameter(&sh, web_sys::WebGlRenderingContext::COMPILE_STATUS).as_bool().unwrap_or(false) {
            Ok(sh)
        } else {
            Err(gl.get_shader_info_log(&sh).unwrap_or_default())
        }
    };
    let program = gl.create_program().ok_or_else(|| tr("program creation failed"))?;
    gl.attach_shader(&program, &compile(web_sys::WebGlRenderingContext::VERTEX_SHADER, &m::vert_src())?);
    gl.attach_shader(&program, &compile(web_sys::WebGlRenderingContext::FRAGMENT_SHADER, m::FRAG_SRC)?);
    gl.link_program(&program);
    if !gl.get_program_parameter(&program, web_sys::WebGlRenderingContext::LINK_STATUS).as_bool().unwrap_or(false) {
        return Err(gl.get_program_info_log(&program).unwrap_or_default());
    }
    gl.use_program(Some(&program));
    // Blend the alpha from the fragment shader (soft edges) with the background.
    gl.enable(web_sys::WebGlRenderingContext::BLEND);
    gl.blend_func(
        web_sys::WebGlRenderingContext::SRC_ALPHA,
        web_sys::WebGlRenderingContext::ONE_MINUS_SRC_ALPHA,
    );

    // Round 6: the 3D layout is generated from the 2D rendering — x/y come from the
    // current 2D positions (Fallback: start layout from build_from_json). layout_from_2d
    // places all points in the positive space (x>0, y>0, z>0), z with even spacing.
    let pos2d = crate::view::canvas::node_positions();
    let pts: Vec<(f64, f64)> = graph
        .nodes
        .iter()
        .map(|n| pos2d.get(&n.id).copied().unwrap_or((n.x, n.y)))
        .collect();
    // Fixed bounds once from the current 2D positions — live sync never rescales (Round 7)
    let (bmin_x, bspan_x, bmin_y, bspan_y) = m::bounds2d(&pts);
    let layout = m::layout_from_2d_bounds(&pts, bmin_x, bspan_x, bmin_y, bspan_y);
    let mut data = Vec::with_capacity(graph.nodes.len() * 3);
    let mut pos: std::collections::HashMap<u64, [f32; 3]> = std::collections::HashMap::new();
    let (mut lmin, mut lmax) = ([f64::MAX; 3], [f64::MIN; 3]);
    for (n, p) in graph.nodes.iter().zip(layout.iter()) {
        let q = [p[0] as f32, p[1] as f32, p[2] as f32];
        pos.insert(n.id, q);
        data.push(q[0]);
        data.push(q[1]);
        data.push(q[2]);
        for i in 0..3 {
            lmin[i] = lmin[i].min(p[i]);
            lmax[i] = lmax[i].max(p[i]);
        }
    }
    let center = [
        (lmin[0] + lmax[0]) / 2.0,
        (lmin[1] + lmax[1]) / 2.0,
        (lmin[2] + lmax[2]) / 2.0,
    ];
    // Edges as screen quads (Round 11) with width/color from the stylesheet
    let sheet_edges = style::current();
    let dpr = canvas_dpr(&canvas);
    let edge_defs: Vec<(u64, u64, f32)> = graph
        .edges
        .iter()
        .map(|e| (e.from, e.to, edge_width(&sheet_edges, &e.label, dpr)))
        .collect();
    let edata = m::edge_quad_vertices(&edge_defs, &pos);
    let mut ecol: Vec<f32> = Vec::with_capacity(graph.edges.len() * 6 * 3);
    for e in &graph.edges {
        if let (Some(&a), Some(&b)) = (pos.get(&e.from), pos.get(&e.to)) {
            if a == b {
                continue;
            }
            let (cr, cg, cb) = style::hex_to_rgb(&sheet_edges.resolve_edge(&e.label).color);
            for _ in 0..6 {
                ecol.extend_from_slice(&[cr as f32, cg as f32, cb as f32]);
            }
        }
    }
    let ecount = (edata.len() / EDGE_FLOATS) as i32;
    // Axes (Round 6): x/y/z from the origin (0,0,0) — corner of the positive octant
    let (adata, acol) = axis_geometry(dpr as f32);
    let buf = gl.create_buffer().ok_or_else(|| tr("buffer creation failed"))?;
    gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&buf));
    unsafe {
        let view = js_sys::Float32Array::view(&data);
        gl.buffer_data_with_array_buffer_view(
            web_sys::WebGlRenderingContext::ARRAY_BUFFER,
            &view,
            web_sys::WebGlRenderingContext::STATIC_DRAW,
        );
    }
    // Per-vertex colors and sizes from the stylesheet (label -> color/size)
    let sheet = style::current();
    let mut colors: Vec<f32> = Vec::with_capacity(graph.nodes.len() * 3);
    let mut sizes: Vec<f32> = Vec::with_capacity(graph.nodes.len());
    for n in &graph.nodes {
        let st = sheet.resolve_node(&n.label);
        let (r, g, b) = style::hex_to_rgb(&st.color);
        colors.push(r as f32);
        colors.push(g as f32);
        colors.push(b as f32);
        sizes.push(node_scale(st.size));
    }
    let cbuf = gl.create_buffer().ok_or_else(|| tr("buffer creation failed"))?;
    gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&cbuf));
    unsafe {
        let view = js_sys::Float32Array::view(&colors);
        gl.buffer_data_with_array_buffer_view(
            web_sys::WebGlRenderingContext::ARRAY_BUFFER,
            &view,
            web_sys::WebGlRenderingContext::STATIC_DRAW,
        );
    }
    let ebuf = gl.create_buffer().ok_or_else(|| tr("buffer creation failed"))?;
    gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&ebuf));
    unsafe {
        let view = js_sys::Float32Array::view(&edata);
        gl.buffer_data_with_array_buffer_view(
            web_sys::WebGlRenderingContext::ARRAY_BUFFER,
            &view,
            web_sys::WebGlRenderingContext::STATIC_DRAW,
        );
    }
    let sbuf = gl.create_buffer().ok_or_else(|| tr("buffer creation failed"))?;
    gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&sbuf));
    unsafe {
        let view = js_sys::Float32Array::view(&sizes);
        gl.buffer_data_with_array_buffer_view(
            web_sys::WebGlRenderingContext::ARRAY_BUFFER,
            &view,
            web_sys::WebGlRenderingContext::STATIC_DRAW,
        );
    }
    let ecbuf = gl.create_buffer().ok_or_else(|| tr("buffer creation failed"))?;
    gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&ecbuf));
    unsafe {
        let view = js_sys::Float32Array::view(&ecol);
        gl.buffer_data_with_array_buffer_view(
            web_sys::WebGlRenderingContext::ARRAY_BUFFER,
            &view,
            web_sys::WebGlRenderingContext::STATIC_DRAW,
        );
    }
    let abuf = gl.create_buffer().ok_or_else(|| tr("buffer creation failed"))?;
    gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&abuf));
    unsafe {
        let view = js_sys::Float32Array::view(&adata);
        gl.buffer_data_with_array_buffer_view(
            web_sys::WebGlRenderingContext::ARRAY_BUFFER,
            &view,
            web_sys::WebGlRenderingContext::STATIC_DRAW,
        );
    }
    let ax_verts = (adata.len() / EDGE_FLOATS) as i32;
    let acbuf = gl.create_buffer().ok_or_else(|| tr("buffer creation failed"))?;
    gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&acbuf));
    unsafe {
        let view = js_sys::Float32Array::view(&acol);
        gl.buffer_data_with_array_buffer_view(
            web_sys::WebGlRenderingContext::ARRAY_BUFFER,
            &view,
            web_sys::WebGlRenderingContext::STATIC_DRAW,
        );
    }
    // Round 16: buffers for the selection highlight (refilled on every change)
    let hnbuf = gl.create_buffer().ok_or_else(|| tr("buffer creation failed"))?;
    let hbuf = gl.create_buffer().ok_or_else(|| tr("buffer creation failed"))?;
    let hcbuf = gl.create_buffer().ok_or_else(|| tr("buffer creation failed"))?;
    let loc = gl.get_attrib_location(&program, "aPos");
    gl.enable_vertex_attrib_array(loc as u32);
    gl.vertex_attrib_pointer_with_i32(loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, 0, 0);
    let cloc_a = gl.get_attrib_location(&program, "aColor");
    gl.enable_vertex_attrib_array(cloc_a as u32);
    gl.vertex_attrib_pointer_with_i32(cloc_a as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, 0, 0);
    // Points don't use aOther/aCorner: switch off the arrays and set as marker (-1)
    let other_loc = gl.get_attrib_location(&program, "aOther");
    let corner_loc = gl.get_attrib_location(&program, "aCorner");
    gl.disable_vertex_attrib_array(other_loc as u32);
    gl.disable_vertex_attrib_array(corner_loc as u32);
    gl.vertex_attrib3f(corner_loc as u32, -1.0, 0.0, 0.0);
    // aScale also stays off until the point draw (generic value 1.0)
    let scale_loc = gl.get_attrib_location(&program, "aScale");
    gl.disable_vertex_attrib_array(scale_loc as u32);
    gl.vertex_attrib1f(scale_loc as u32, 1.0);
    gl.enable(web_sys::WebGlRenderingContext::DEPTH_TEST);
    gl.clear_color(color_bg().0, color_bg().1, color_bg().2, 1.0);

    let r = Renderer3d {
        canvas,
        gl,
        program,
        buf,
        cbuf,
        sbuf,
        labels: graph.nodes.iter().map(|n| n.label.clone()).collect(),
        gen: style::current_gen(),
        count: graph.nodes.len() as i32,
        rot_x: 0.0, // Round 8: frontal like the 2D view (Keep it Simple) — drag still rotates
        rot_y: 0.0,
        auto: false, // Round 6: auto-rotation disabled by default
        zoom: 1.6, // Round 7: Default zoom fills the Canvas as in 2D
        ebuf,
        ecbuf,
        edge_verts: ecount,
        abuf,
        acbuf,
        ax_verts,
        hnbuf,
        hncount: 0,
        hbuf,
        hcbuf,
        hverts: 0,
        h_ver: (u64::MAX, u64::MAX),
        center,
        node_ids: graph.nodes.iter().map(|n| n.id).collect(),
        nodes_meta: graph.nodes.iter().map(|n| (n.id, n.label.clone(), n.key.clone())).collect(),
        edges_meta: graph.edges.iter().map(|e| (e.from, e.to, e.label.clone())).collect(),
        pos_map: pos.clone(),
        bmin: [bmin_x, bmin_y],
        bspan: [bspan_x, bspan_y],
        pos_version: crate::view::canvas::positions_version(),
        graph_version: crate::view::canvas::graph_version(),
        mvp: m::identity(),
        pan: [0.0, 0.0],
        deco: None,
    };
    // Release the old renderer including its GL resources, then replace it (F-02: no leak)
    CURRENT3D.with(|c| {
        if let Some(old) = c.borrow_mut().replace(r) {
            old.gl.delete_program(Some(&old.program));
            old.gl.delete_buffer(Some(&old.buf));
            old.gl.delete_buffer(Some(&old.cbuf));
            old.gl.delete_buffer(Some(&old.sbuf));
            old.gl.delete_buffer(Some(&old.ebuf));
            old.gl.delete_buffer(Some(&old.ecbuf));
            old.gl.delete_buffer(Some(&old.abuf));
            old.gl.delete_buffer(Some(&old.acbuf));
        }
    });
    // Round 12: fit on mount so the layout fills the Canvas
    fit3d();
    // Round 20: draw the first frame immediately — the rAF loop may never fire
    // (throttled tab, headless, hidden page); then the 3D Canvas stayed empty.
    CURRENT3D.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            draw3d(r);
        }
    });
    CURRENT3D.with(|c| {
        if let Some(r) = c.borrow().as_ref() {
            draw_labels3d(r);
        }
    });
    // Listeners + loop only once per page (F-02: idempotent mount)
    if !WIRED.with(|w| w.get()) {
        WIRED.with(|w| w.set(true));
        wire_drag();
        start_loop();
    }
    Ok(())
}

/// Zoom of the 3D view (Toolbar buttons + mouse wheel) — Round 4/6: zoom in up to 500x
/// to get close to individual Nodes/edges.
pub fn zoom3d_by(f: f64) {
    CURRENT3D.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            r.zoom = (r.zoom * f).clamp(0.02, 500.0);
        }
    });
}

pub fn reset3d() {
    CURRENT3D.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            r.zoom = 1.6; // same Default as on mount (Round 7)
            r.rot_x = 0.0; // Round 8: frontal like 2D
            r.rot_y = 0.0;
            r.auto = false; // Round 6: auto-rotation off by default
            r.pan = [0.0, 0.0]; // F3: "reset view" also clears the pan
        }
    });
}

/// Adjusts the zoom so that the whole layout fits into the image with a margin (Round 12).
pub fn fit3d() {
    CURRENT3D.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            let w = r.canvas.width() as f64;
            let h = r.canvas.height() as f64;
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let (rot_x, rot_y) = (r.rot_x, r.rot_y);
            // Fit means the whole layout in the image — a remaining pan would shift it back out
            r.pan = [0.0, 0.0];
            // Corners of the layout box (or of the axes, if they are longer), relative to the rotation center
            let ext = ((AXIS_LEN as f64) - 0.5).max(0.5);
            let mut corners: Vec<[f64; 3]> = Vec::with_capacity(8);
            for &cx in &[-ext, ext] {
                for &cy in &[-ext, ext] {
                    for &cz in &[-ext, ext] {
                        corners.push([cx, cy, cz]);
                    }
                }
            }
            let mvp_for_zoom = |zoom: f64| {
                let proj = m::perspective(FOV, w / h, NEAR, FAR);
                let mut view = m::identity();
                view[14] = CAM_Z / zoom;
                let model = m::multiply(&m::rotate_x(rot_x), &m::rotate_y(rot_y));
                m::multiply(&proj, &m::multiply(&view, &model))
            };
            r.zoom = m::fit_zoom_extent(&corners, &mvp_for_zoom, 0.88).clamp(0.02, 500.0);
        }
    });
}

pub fn zoom3d_level() -> f64 {
    CURRENT3D.with(|c| c.borrow().as_ref().map(|r| r.zoom).unwrap_or(1.0))
}

/// Toggle auto-rotation, returns the new state.
pub fn toggle_auto3d() -> bool {
    CURRENT3D.with(|c| {
        let mut cell = c.borrow_mut();
        match cell.as_mut() {
            Some(r) => {
                r.auto = !r.auto;
                r.auto
            }
            None => false, // Round 6: Default off
        }
    })
}

pub fn auto3d() -> bool {
    CURRENT3D.with(|c| c.borrow().as_ref().map(|r| r.auto).unwrap_or(false))
}

fn wire_drag() {
    let doc = web_sys::window().unwrap().document().unwrap();
    let Some(canvas) = doc.get_element_by_id("graph3d-canvas") else { return };
    let canvas: web_sys::HtmlCanvasElement = canvas.unchecked_into();
    // Mouse wheel zooms the 3D Canvas (Round 4: the wheel previously did nothing there)
    {
        let cb = Closure::wrap(Box::new(move |e: web_sys::WheelEvent| {
            e.prevent_default();
            let f = if e.delta_y() < 0.0 { 1.1 } else { 1.0 / 1.1 };
            zoom3d_by(f);
            if let Some(l) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("zoom-label")) {
                l.set_text_content(Some(&format!("{:.0}%", zoom3d_level() * 100.0)));
            }
        }) as Box<dyn FnMut(_)>);
        canvas.add_event_listener_with_callback("wheel", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
        // F3: with Ctrl the drag pans the view (exactly like 2D), without it the drag rotates
        DRAG.with(|d| {
            let mut b = d.borrow_mut();
            b.0 = true;
            b.1 = e.client_x() as f64;
            b.2 = e.client_y() as f64;
            b.3 = e.ctrl_key() || e.meta_key();
        });
        DOWN_POS.with(|d| *d.borrow_mut() = (e.client_x() as f64, e.client_y() as f64));
    }) as Box<dyn FnMut(_)>);
    canvas.add_event_listener_with_callback("mousedown", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
    let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
        // per-event deltas instead of accumulated distance (F-03)
        let (held, dx, dy, pan) = DRAG.with(|d| {
            let mut b = d.borrow_mut();
            let held = b.0;
            let pan = b.3;
            let dx = e.client_x() as f64 - b.1;
            let dy = e.client_y() as f64 - b.2;
            b.1 = e.client_x() as f64;
            b.2 = e.client_y() as f64;
            (held, dx, dy, pan)
        });
        if held {
            CURRENT3D.with(|c| {
                if let Some(r) = c.borrow_mut().as_mut() {
                    if pan {
                        // F3: one CSS pixel is 2/css px in NDC; screen y points down, NDC y up
                        let (cw, ch) = (r.canvas.client_width().max(1) as f64, r.canvas.client_height().max(1) as f64);
                        r.pan[0] += 2.0 * dx / cw;
                        r.pan[1] -= 2.0 * dy / ch;
                    } else {
                        r.auto = false;
                        r.rot_y += dx * DRAG_GAIN;
                        r.rot_x += dy * DRAG_GAIN;
                    }
                }
            });
        }
    }) as Box<dyn FnMut(_)>);
    canvas.add_event_listener_with_callback("mousemove", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
    // mouseup on the window: drag also ends outside the Canvas (F-12)
    let win = web_sys::window().unwrap();
    let cb = Closure::wrap(Box::new(move |_e: web_sys::MouseEvent| {
        DRAG.with(|d| d.borrow_mut().0 = false);
    }) as Box<dyn FnMut(_)>);
    win.add_event_listener_with_callback("mouseup", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
    // Round 7: click hit test in 3D — Nodes and edges are clickable as in 2D
    // (projection of the 3D points onto the screen with the last MVP matrix).
    let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
        let (dx0, dy0) = DOWN_POS.with(|d| *d.borrow());
        if ((e.client_x() as f64 - dx0).powi(2) + (e.client_y() as f64 - dy0).powi(2)).sqrt() > 6.0 {
            return; // was a drag (rotation), not a click
        }
        let ox = e.offset_x() as f64;
        let oy = e.offset_y() as f64;
        CURRENT3D.with(|c| {
            let mut cell = c.borrow_mut();
            let Some(r) = cell.as_mut() else { return };
            let dpr = r.canvas.width() as f64 / (r.canvas.client_width().max(1) as f64);
            let sx = ox * dpr;
            let sy = oy * dpr;
            let w = r.canvas.width() as f64;
            let h = r.canvas.height() as f64;
            let scale = r.zoom.clamp(1.0, 24.0);
            // Hit radius in device pixels: half the node size plus 6 CSS pixels tolerance.
            let rad = (m::POINT_SIZE as f64 * scale / 2.0 + 6.0) * dpr;
            let edge_only = crate::view::canvas::edge_mode();
            // 1) nearest Node
            let mut best_node: Option<(u64, f64)> = None;
            if !edge_only {
                for id in &r.node_ids {
                    let Some(p) = r.pos_map.get(id) else { continue };
                    if let Some((px, py, _)) = m::project([p[0] as f64, p[1] as f64, p[2] as f64], &r.mvp, w, h) {
                        let d = ((px - sx).powi(2) + (py - sy).powi(2)).sqrt();
                        if d <= rad && best_node.map(|(_, bd)| d < bd).unwrap_or(true) {
                            best_node = Some((*id, d));
                        }
                    }
                }
            }
            if let Some((id, _)) = best_node {
                crate::view::canvas::set_selected(Some(id));
                if let Some((_, _label, key)) = r.nodes_meta.iter().find(|(i, _, _)| *i == id) {
                    let key = key.clone();
                    // Round 14: same popup as in 2D (all properties + actions)
                    crate::view::canvas::show_node_popup(ox, oy, id);
                    web_sys::window().unwrap().document().unwrap().set_title(&format!("{} {id} key={key}", crate::i18n::t("Overgraph UI · node")));
                }
            } else {
                // 2) nearest edge (point–segment distance in screen space)
                let thr = (if edge_only { 20.0 } else { 14.0 }) * dpr;
                let mut best_edge: Option<(usize, f64)> = None;
                for (i, (f, t, _)) in r.edges_meta.iter().enumerate() {
                    if let (Some(a), Some(b)) = (r.pos_map.get(f), r.pos_map.get(t)) {
                        let p1 = m::project([a[0] as f64, a[1] as f64, a[2] as f64], &r.mvp, w, h);
                        let p2 = m::project([b[0] as f64, b[1] as f64, b[2] as f64], &r.mvp, w, h);
                        if let (Some((x1, y1, _)), Some((x2, y2, _))) = (p1, p2) {
                            let d = crate::view::canvas::seg_dist(sx, sy, x1, y1, x2, y2);
                            if best_edge.map(|(_, bd)| d < bd).unwrap_or(true) {
                                best_edge = Some((i, d));
                            }
                        }
                    }
                }
                if let Some((i, _d)) = best_edge.filter(|(_, d)| *d < thr) {
                    crate::view::canvas::set_selected_edge(Some(i));
                    let (f, t, label) = {
                        let (f, t, l) = &r.edges_meta[i];
                        (*f, *t, l.clone())
                    };
                    web_sys::window().unwrap().document().unwrap().set_title(&format!("{} {label} {f}->{t}", crate::i18n::t("Overgraph UI · edge")));
                    // Round 14: edge popup with details, toggleable to the triple
                    crate::view::canvas::show_edge_popup(ox, oy, i);
                } else {
                    // 3) empty spot: clear selection, close popup
                    crate::view::canvas::set_selected(None);
                    crate::view::canvas::set_selected_edge(None);
                    crate::view::canvas::hide_popup();
                }
            }
        });
        crate::ui::query_view::render_selection_pub();
    }) as Box<dyn FnMut(_)>);
    canvas.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
    // F4: double-click expands the neighborhood from the DB — the same gesture as in 2D
    let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
        if let Some(id) = node_at_3d(e.offset_x() as f64, e.offset_y() as f64) {
            crate::ui::query_view::expand_node_pub(id);
        }
    }) as Box<dyn FnMut(_)>);
    canvas.add_event_listener_with_callback("dblclick", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
    // F4: right-click opens the same node menu as in 2D (start/target, neighborhood, pin, edit)
    let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
        e.prevent_default();
        let (ox, oy) = (e.offset_x() as f64, e.offset_y() as f64);
        match node_at_3d(ox, oy) {
            Some(id) => {
                crate::view::canvas::open_node_menu_at(id, ox, oy);
            }
            None => crate::view::canvas::close_node_menu(),
        }
    }) as Box<dyn FnMut(_)>);
    canvas.add_event_listener_with_callback("contextmenu", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
}

/// The node under a CSS offset inside the 3D Canvas — the click handler needs the same
/// projection for its hit test, the double-click and the context menu use it too.
fn node_at_3d(ox: f64, oy: f64) -> Option<u64> {
    CURRENT3D.with(|c| {
        let cell = c.borrow();
        let r = cell.as_ref()?;
        let dpr = r.canvas.width() as f64 / (r.canvas.client_width().max(1) as f64);
        let (sx, sy) = (ox * dpr, oy * dpr);
        let (w, h) = (r.canvas.width() as f64, r.canvas.height() as f64);
        let scale = r.zoom.clamp(1.0, 24.0);
        let rad = (m::POINT_SIZE as f64 * scale / 2.0 + 6.0) * dpr;
        let mut best: Option<(u64, f64)> = None;
        for id in &r.node_ids {
            let Some(p) = r.pos_map.get(id) else { continue };
            if let Some((px, py, _)) = m::project([p[0] as f64, p[1] as f64, p[2] as f64], &r.mvp, w, h) {
                let d = ((px - sx).powi(2) + (py - sy).powi(2)).sqrt();
                if d <= rad && best.map(|(_, bd)| d < bd).unwrap_or(true) {
                    best = Some((*id, d));
                }
            }
        }
        best.map(|(id, _)| id)
    })
}

/// Clears the "wire once" flag of this module — a rebuilt DOM (`crate::app::rerender`)
/// creates a fresh Canvas, which otherwise would get no listeners at all.
pub fn reset_wiring() {
    WIRED.with(|w| w.set(false));
}

thread_local! {
    /// rAF loop only once — otherwise a permanent loop per mount (repeat-analysis class D).
    static LOOP3D_RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn start_loop() {
    if LOOP3D_RUNNING.with(|l| l.replace(true)) {
        return;
    }
    let window = web_sys::window().unwrap();
    let f = Closure::wrap(Box::new(tick3d) as Box<dyn FnMut()>);
    window.request_animation_frame(f.as_ref().unchecked_ref()).ok();
    f.forget();
}

/// Couple the buffer to the CSS size (dpr-aware) — otherwise the 3D projection is distorted on resize (class G).
fn sync_size3d(canvas: &web_sys::HtmlCanvasElement) {
    // Round 15: hidden page -> client size 0, do not shrink the buffer to 1x1
    if canvas.client_width() <= 0 || canvas.client_height() <= 0 {
        return;
    }
    let dpr = web_sys::window().map(|w| w.device_pixel_ratio()).unwrap_or(1.0).max(1.0);
    let w = (canvas.client_width() as f64 * dpr).max(1.0) as u32;
    let h = (canvas.client_height() as f64 * dpr).max(1.0) as u32;
    if canvas.width() != w || canvas.height() != h {
        canvas.set_width(w);
        canvas.set_height(h);
    }
}

/// Fill the buffer with f32 data (DYNAMIC_DRAW — contents change with the selection).
fn upload_f32(gl: &web_sys::WebGlRenderingContext, buf: &web_sys::WebGlBuffer, data: &[f32]) {
    gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(buf));
    unsafe {
        let view = js_sys::Float32Array::view(data);
        gl.buffer_data_with_array_buffer_view(
            web_sys::WebGlRenderingContext::ARRAY_BUFFER,
            &view,
            web_sys::WebGlRenderingContext::DYNAMIC_DRAW,
        );
    }
}

impl Renderer3d {
    /// Rebuild the highlight (Round 16): positions of the selected nodes
    /// (for an edge selection both endpoints = triple) and the edge as a thick quad.
    fn rebuild_highlight(&mut self) {
        let (ids, edge) = crate::view::canvas::selection_for_render();
        let mut pts: Vec<f32> = Vec::with_capacity(ids.len() * 3);
        for id in &ids {
            if let Some(p) = self.pos_map.get(id) {
                pts.extend_from_slice(p);
            }
        }
        self.hncount = (pts.len() / 3) as i32;
        upload_f32(&self.gl, &self.hnbuf, &pts);
        // Edge: the same quad geometry as the edges, only thicker and in halo color
        let mut ed: Vec<f32> = Vec::new();
        if let Some(ei) = edge {
            if let Some(e) = self.edges_meta.get(ei) {
                let defs: Vec<(u64, u64, f32)> = vec![(e.0, e.1, 6.0)];
                ed = m::edge_quad_vertices(&defs, &self.pos_map);
            }
        }
        self.hverts = (ed.len() / EDGE_FLOATS) as i32;
        upload_f32(&self.gl, &self.hbuf, &ed);
        let mut ec: Vec<f32> = Vec::with_capacity(self.hverts as usize * 3);
        for _ in 0..self.hverts {
            ec.extend_from_slice(&[color_sel_edge().0, color_sel_edge().1, color_sel_edge().2]);
        }
        upload_f32(&self.gl, &self.hcbuf, &ec);
    }
    /// Node colors and sizes (stylesheet plus focus/isolate/chain decoration) and, because the
    /// edge colors depend on the same decoration, the edge buffers as well.
    fn rebuild_colors(&mut self, deco: &Deco) {
        let sheet = style::current();
        let (set, isolate) = deco_sets(deco);
        let dim = !set.is_empty() && !isolate;
        let mut colors: Vec<f32> = Vec::with_capacity(self.labels.len() * 3);
        let mut sizes: Vec<f32> = Vec::with_capacity(self.labels.len());
        for (i, label) in self.labels.iter().enumerate() {
            let st = sheet.resolve_node(label);
            let (cr, cg, cb) = style::hex_to_rgb(&st.color);
            let id = self.node_ids.get(i).copied().unwrap_or(0);
            let inside = set.contains(&id);
            let size = if isolate && !inside {
                0.0 // isolate: only the neighborhood stays visible
            } else {
                node_scale(st.size)
            };
            let c = (cr as f32, cg as f32, cb as f32);
            let c = if dim && !inside { dimmed(c) } else { c };
            colors.extend_from_slice(&[c.0, c.1, c.2]);
            sizes.push(size);
        }
        upload_f32(&self.gl, &self.cbuf, &colors);
        upload_f32(&self.gl, &self.sbuf, &sizes);
        self.rebuild_edges(deco);
    }

    /// Rewrite the edge geometry and colors into the GL buffers (Round 11): edges outside the
    /// focus/chain set are dimmed, with isolate they disappear (width 0).
    fn rebuild_edges(&mut self, deco: &Deco) {
        let sheet = style::current();
        let dpr = canvas_dpr(&self.canvas);
        let (set, isolate) = deco_sets(deco);
        let dim = !set.is_empty() && !isolate;
        let inside = |f: &u64, t: &u64| set.contains(f) && set.contains(t);
        let defs: Vec<(u64, u64, f32)> = self
            .edges_meta
            .iter()
            .map(|(f, t, label)| {
                let w = edge_width(&sheet, label, dpr);
                let w = if isolate && !inside(f, t) { 0.0 } else { w };
                (*f, *t, w)
            })
            .collect();
        let data = m::edge_quad_vertices(&defs, &self.pos_map);
        let mut colors: Vec<f32> = Vec::with_capacity(self.edges_meta.len() * 6 * 3);
        for (f, t, label) in &self.edges_meta {
            let (Some(&a), Some(&b)) = (self.pos_map.get(f), self.pos_map.get(t)) else { continue };
            if a == b {
                continue;
            }
            let (cr, cg, cb) = style::hex_to_rgb(&sheet.resolve_edge(label).color);
            let c = (cr as f32, cg as f32, cb as f32);
            let c = if dim && !inside(f, t) { dimmed(c) } else { c };
            for _ in 0..6 {
                colors.extend_from_slice(&[c.0, c.1, c.2]);
            }
        }
        upload_f32(&self.gl, &self.ecbuf, &colors);
        upload_f32(&self.gl, &self.ebuf, &data);
        self.edge_verts = (data.len() / EDGE_FLOATS) as i32;
    }
}

fn tick3d() {
    // Round 24: request the next frame first (see canvas::tick) — an error in the frame
    // must not end the rAF chain.
    if let Some(win) = web_sys::window() {
        let f = Closure::wrap(Box::new(tick3d) as Box<dyn FnMut()>);
        win.request_animation_frame(f.as_ref().unchecked_ref()).ok();
        f.forget();
    }
    CURRENT3D.with(|c| {
        if let Some(r) = c.borrow_mut().as_mut() {
            draw3d(r);
        }
    });
    CURRENT3D.with(|c| {
        if let Some(r) = c.borrow().as_ref() {
            draw_labels3d(r);
        }
    });
}

/// Node labels and chain hop numbers as a 2D overlay above the GL Canvas.
///
/// WebGL cannot draw text without a texture atlas, and a per-frame atlas would be a project of
/// its own — the overlay gives the 3D view the same labels as the 2D view (F4) at the price of
/// one extra canvas. Same rules as in 2D: labels only when the toggle is on, the semantic tier
/// decides between type name and identity, chain mode numbers the hops.
fn draw_labels3d(r: &Renderer3d) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(el) = doc.get_element_by_id("graph3d-labels") else { return };
    let Ok(c) = el.dyn_into::<web_sys::HtmlCanvasElement>() else { return };
    if c.width() != r.canvas.width() || c.height() != r.canvas.height() {
        c.set_width(r.canvas.width());
        c.set_height(r.canvas.height());
    }
    let Some(ctx) = c
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|x| x.dyn_into::<web_sys::CanvasRenderingContext2d>().ok())
    else {
        return;
    };
    ctx.clear_rect(0.0, 0.0, c.width() as f64, c.height() as f64);
    if !crate::view::canvas::node_labels_visible() {
        return;
    }
    let dpr = canvas_dpr(&r.canvas) as f64;
    let (w, h) = (r.canvas.width() as f64, r.canvas.height() as f64);
    let tier_type = crate::view::semantic::tier(r.zoom) == crate::view::semantic::Tier::Type;
    let chain = crate::view::canvas::chain_on();
    let hops = if chain { crate::view::canvas::chain_rows() } else { Vec::new() };
    let fs = 11.0 * dpr;
    ctx.set_font(&format!("{fs}px 'Space Mono', monospace"));
    ctx.set_text_baseline("middle");
    let mut named: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut drawn = 0usize;
    // Label budget and box list like in 2D: overlapping labels are skipped, otherwise the picture
    // turns into an unreadable carpet at high zoom.
    const LABEL_BUDGET: usize = 160;
    let mut boxes: Vec<(f64, f64, f64, f64)> = Vec::with_capacity(LABEL_BUDGET);
    let (dec_set, isolate) = deco_sets(&current_deco());
    let dim = !dec_set.is_empty() && !isolate;
    for (id, label, key) in r.nodes_meta.iter() {
        if drawn >= LABEL_BUDGET {
            break;
        }
        let Some(p) = r.pos_map.get(id) else { continue };
        if isolate && !dec_set.contains(id) {
            continue; // hidden by isolate — no label without a node
        }
        if dim && !dec_set.contains(id) {
            continue; // dimmed by focus/chain — 2D hides their labels too
        }
        let Some((px, py, _)) = m::project([p[0] as f64, p[1] as f64, p[2] as f64], &r.mvp, w, h) else { continue };
        if px < 0.0 || py < 0.0 || px > w || py > h {
            continue;
        }
        // Chain hop number next to the node (same idea as the 2D digits)
        if let Some((hop, _, _, _)) = hops.iter().find(|(_, hid, _, _)| hid == id) {
            let text = format!("{hop}");
            let (bx, by) = (px - fs * 0.9, py - fs * 1.1);
            ctx.set_fill_style_str(style::canvas_bg());
            ctx.begin_path();
            ctx.arc(bx, by, fs * 0.62, 0.0, std::f64::consts::TAU).ok();
            ctx.fill();
            ctx.set_fill_style_str(style::canvas_ink());
            ctx.fill_text(&text, bx - fs * 0.18, by).ok();
        }
        if tier_type && !named.insert(label.as_str()) {
            // Semantic zoom: at low zoom one label per type is enough (as in 2D)
            continue;
        }
        let Some(text) = crate::view::semantic::label_for(r.zoom, label, key) else { continue };
        let (tx, ty) = (px + fs * 0.6, py);
        let bw = text.chars().count() as f64 * fs * 0.62;
        let bh = fs * 1.15;
        let (x0, y0, x1, y1) = (tx - 1.0, ty - bh / 2.0, tx + bw, ty + bh / 2.0);
        if boxes.iter().any(|(a, b, c, d)| !(x1 < *a || x0 > *c || y1 < *b || y0 > *d)) {
            continue; // would overlap an already drawn label
        }
        boxes.push((x0, y0, x1, y1));
        // Halo first, then the text — readable on light and dark surfaces
        ctx.set_fill_style_str(if style::dark() { "rgba(11, 31, 22, 0.82)" } else { "rgba(250, 248, 244, 0.82)" });
        ctx.fill_text(text, tx + 1.0, ty + 1.0).ok();
        ctx.set_fill_style_str(style::canvas_ink());
        ctx.fill_text(text, tx, ty).ok();
        drawn += 1;
    }
}

/// One 3D frame: set buffers/uniforms and draw Nodes, edges, selection, axes.
/// Round 20: separate frame call so the mount can draw immediately (not only on the
/// next rAF — with a throttled/paused loop the 3D Canvas stayed empty).
fn draw3d(r: &mut Renderer3d) {
    sync_size3d(&r.canvas);
    // Focus / isolate / chain color the picture beyond the stylesheet — same semantics as 2D:
    // chain mode dims everything but the chain, isolate hides it, a plain focus dims it.
    let deco = current_deco();
    // Style change (F-03) or a changed decoration: reload colors per vertex
    let gen = style::current_gen();
    if gen != r.gen || r.deco.as_ref() != Some(&deco) {
        r.rebuild_colors(&deco);
        r.gen = gen;
        r.deco = Some(deco.clone());
    }
    if r.auto {
        r.rot_y += AUTO_ROTATE;
    }
    let w = r.canvas.width() as f64;
    let h = r.canvas.height() as f64;
    r.gl.viewport(0, 0, r.canvas.width() as i32, r.canvas.height() as i32);
    r.gl.clear(web_sys::WebGlRenderingContext::COLOR_BUFFER_BIT | web_sys::WebGlRenderingContext::DEPTH_BUFFER_BIT);
    let proj = m::perspective(FOV, w / h, NEAR, FAR);
    let view = {
        let mut v = m::identity();
        v[14] = CAM_Z / r.zoom; // zoom: closer in / further out
        v
    };
    // Round 6: rotate around the layout center (the positive octant lies at (0..1)^3)
    let model = m::multiply(
        &m::multiply(&m::rotate_x(r.rot_x), &m::rotate_y(r.rot_y)),
        &m::translate(-r.center[0], -r.center[1], -r.center[2]),
    );
    // F3: Ctrl+drag pans the view. A translation in clip space is that same shift in NDC after
    // the perspective divide — the 3D counterpart of the 2D pan_x/pan_y.
    let pan = m::translate(r.pan[0], r.pan[1], 0.0);
    let mvp = m::multiply(&pan, &m::multiply(&proj, &m::multiply(&view, &model)));
    let loc = r.gl.get_uniform_location(&r.program, "uMVP").unwrap();
    let mvp32: Vec<f32> = mvp.iter().map(|&v| v as f32).collect();
    r.gl.uniform_matrix4fv_with_f32_array(Some(&loc), false, &mvp32);
    // Points grow while zooming in (Round 6: zoom close to Nodes)
    if let Some(ps) = r.gl.get_uniform_location(&r.program, "uPointScale") {
        // Zoom * dpr: gl_PointSize counts device pixels, the stylesheet CSS pixels.
        r.gl.uniform1f(Some(&ps), m::point_scale(r.zoom, canvas_dpr(&r.canvas)));
    }
    // Screen size for the edge width (pixel space of the drawing buffer)
    if let Some(res) = r.gl.get_uniform_location(&r.program, "uRes") {
        r.gl.uniform2f(Some(&res), r.canvas.width() as f32, r.canvas.height() as f32);
    }
    r.mvp = mvp;
    // Round 7/9: live sync — the 3D view is technically based on the 2D view:
    // physics tick in the (hidden) 2D Canvas -> new positions; new Query -> new graph.
    let pv = crate::view::canvas::positions_version();
    let gv = crate::view::canvas::graph_version();
    if pv != r.pos_version || gv != r.graph_version {
        if let Some(g) = crate::view::canvas::graph_snapshot() {
            if !g.nodes.is_empty() {
                let pos2d = crate::view::canvas::node_positions();
                let full = gv != r.graph_version;
                if full {
                    // Graph has changed: rebuild meta, bounds, center (colors follow below,
                    // once pos_map knows the new positions)
                    r.node_ids = g.nodes.iter().map(|n| n.id).collect();
                    r.nodes_meta = g.nodes.iter().map(|n| (n.id, n.label.clone(), n.key.clone())).collect();
                    r.edges_meta = g.edges.iter().map(|e| (e.from, e.to, e.label.clone())).collect();
                    r.labels = g.nodes.iter().map(|n| n.label.clone()).collect();
                    r.count = g.nodes.len() as i32;
                    let pts0: Vec<(f64, f64)> = g.nodes.iter().map(|n| pos2d.get(&n.id).copied().unwrap_or((n.x, n.y))).collect();
                    let (bx, sx, by, sy) = m::bounds2d(&pts0);
                    r.bmin = [bx, by];
                    r.bspan = [sx, sy];
                }
                let pts: Vec<(f64, f64)> = r
                    .node_ids
                    .iter()
                    .map(|id| pos2d.get(id).copied().unwrap_or((0.0, 0.0)))
                    .collect();
                let layout = m::layout_from_2d_bounds(&pts, r.bmin[0], r.bspan[0], r.bmin[1], r.bspan[1]);
                let mut data: Vec<f32> = Vec::with_capacity(layout.len() * 3);
                let (mut lmin, mut lmax) = ([f64::MAX; 3], [f64::MIN; 3]);
                for (id, p) in r.node_ids.iter().zip(layout.iter()) {
                    let q = [p[0] as f32, p[1] as f32, p[2] as f32];
                    r.pos_map.insert(*id, q);
                    data.extend_from_slice(&q);
                    for i in 0..3 {
                        lmin[i] = lmin[i].min(p[i]);
                        lmax[i] = lmax[i].max(p[i]);
                    }
                }
                r.center = [(lmin[0] + lmax[0]) / 2.0, (lmin[1] + lmax[1]) / 2.0, (lmin[2] + lmax[2]) / 2.0];
                r.gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&r.buf));
                unsafe {
                    let view = js_sys::Float32Array::view(&data);
                    r.gl.buffer_data_with_array_buffer_view(
                        web_sys::WebGlRenderingContext::ARRAY_BUFFER,
                        &view,
                        web_sys::WebGlRenderingContext::STATIC_DRAW,
                    );
                }
                // Round 11: rebuild edge geometry AND colors — otherwise the
                // color buffer points at the old edge count and WebGL discards the draw entirely.
                // F4: node colors/sizes are rebuilt here too — pos_map now knows the new layout.
                r.rebuild_colors(&deco);
                r.pos_version = pv;
                r.graph_version = gv;
            }
        }
    }
    // Round 16: rebuild the selection highlight when positions or the selection changed
    let sel_ver = crate::view::canvas::selection_version();
    if (r.pos_version, sel_ver) != r.h_ver {
        r.rebuild_highlight();
        r.h_ver = (r.pos_version, sel_ver);
    }
    r.gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&r.buf));
    let pos_loc = r.gl.get_attrib_location(&r.program, "aPos");
    let col_loc = r.gl.get_attrib_location(&r.program, "aColor");
    let other_loc = r.gl.get_attrib_location(&r.program, "aOther");
    let corner_loc = r.gl.get_attrib_location(&r.program, "aCorner");
    let scale_loc = r.gl.get_attrib_location(&r.program, "aScale");
    // Edges first and without depth test: the points then cover them,
    // so that Nodes always lie in the foreground (Round 11: previously edges
    // were drawn after the points and disappeared under the point clouds).
    if r.edge_verts > 0 && edges3d_visible() {
        r.gl.disable(web_sys::WebGlRenderingContext::DEPTH_TEST);
        r.gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&r.ebuf));
        r.gl.enable_vertex_attrib_array(pos_loc as u32);
        r.gl.enable_vertex_attrib_array(other_loc as u32);
        r.gl.enable_vertex_attrib_array(corner_loc as u32);
        r.gl.vertex_attrib_pointer_with_i32(pos_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, EDGE_STRIDE, 0);
        r.gl.vertex_attrib_pointer_with_i32(other_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, EDGE_STRIDE, 12);
        r.gl.vertex_attrib_pointer_with_i32(corner_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, EDGE_STRIDE, 24);
        r.gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&r.ecbuf));
        r.gl.enable_vertex_attrib_array(col_loc as u32);
        r.gl.vertex_attrib_pointer_with_i32(col_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, 0, 0);
        r.gl.draw_arrays(web_sys::WebGlRenderingContext::TRIANGLES, 0, r.edge_verts);
        r.gl.enable(web_sys::WebGlRenderingContext::DEPTH_TEST);
    }
    // Points — switch off the edge attributes first and set them as point markers,
    // otherwise the points are drawn with the edge buffers (Round 11)
    r.gl.disable_vertex_attrib_array(other_loc as u32);
    r.gl.disable_vertex_attrib_array(corner_loc as u32);
    r.gl.vertex_attrib3f(corner_loc as u32, -1.0, 0.0, 0.0);
    r.gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&r.buf));
    r.gl.enable_vertex_attrib_array(pos_loc as u32);
    r.gl.vertex_attrib_pointer_with_i32(pos_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, 0, 0);
    r.gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&r.cbuf));
    r.gl.enable_vertex_attrib_array(col_loc as u32);
    r.gl.vertex_attrib_pointer_with_i32(col_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, 0, 0);
    // Node size from the stylesheet (Round 12)
    r.gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&r.sbuf));
    r.gl.enable_vertex_attrib_array(scale_loc as u32);
    r.gl.vertex_attrib_pointer_with_i32(scale_loc as u32, 1, web_sys::WebGlRenderingContext::FLOAT, false, 0, 0);
    r.gl.draw_arrays(web_sys::WebGlRenderingContext::POINTS, 0, r.count);
    // Hand aScale back for the edge draw of the next frame (the buffer would be too short)
    r.gl.disable_vertex_attrib_array(scale_loc as u32);
    r.gl.vertex_attrib1f(scale_loc as u32, 1.0);
    // Round 16: selection last and without depth test — edge as halo, then the
    // selected nodes as clearly larger points in guava.
    if r.hverts > 0 || r.hncount > 0 {
        r.gl.disable(web_sys::WebGlRenderingContext::DEPTH_TEST);
        if r.hverts > 0 {
            r.gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&r.hbuf));
            r.gl.enable_vertex_attrib_array(pos_loc as u32);
            r.gl.enable_vertex_attrib_array(other_loc as u32);
            r.gl.enable_vertex_attrib_array(corner_loc as u32);
            r.gl.vertex_attrib_pointer_with_i32(pos_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, EDGE_STRIDE, 0);
            r.gl.vertex_attrib_pointer_with_i32(other_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, EDGE_STRIDE, 12);
            r.gl.vertex_attrib_pointer_with_i32(corner_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, EDGE_STRIDE, 24);
            r.gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&r.hcbuf));
            r.gl.enable_vertex_attrib_array(col_loc as u32);
            r.gl.vertex_attrib_pointer_with_i32(col_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, 0, 0);
            r.gl.draw_arrays(web_sys::WebGlRenderingContext::TRIANGLES, 0, r.hverts);
            r.gl.disable_vertex_attrib_array(other_loc as u32);
            r.gl.disable_vertex_attrib_array(corner_loc as u32);
            r.gl.vertex_attrib3f(corner_loc as u32, -1.0, 0.0, 0.0);
        }
        if r.hncount > 0 {
            r.gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&r.hnbuf));
            r.gl.enable_vertex_attrib_array(pos_loc as u32);
            r.gl.vertex_attrib_pointer_with_i32(pos_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, 0, 0);
            // Ring with 14 CSS pixels diameter, independent of zoom and dpr.
            let hl = m::highlight_scale(r.zoom);
            // 1) outer ring (dark red, constant color — no color buffer needed)
            r.gl.disable_vertex_attrib_array(col_loc as u32);
            r.gl.vertex_attrib3f(col_loc as u32, color_sel_ring().0, color_sel_ring().1, color_sel_ring().2);
            r.gl.vertex_attrib1f(scale_loc as u32, hl);
            r.gl.draw_arrays(web_sys::WebGlRenderingContext::POINTS, 0, r.hncount);
            // 2) core in guava, slightly smaller → target-marker look as in 2D
            r.gl.vertex_attrib3f(col_loc as u32, COLOR_SEL_NODE.0, COLOR_SEL_NODE.1, COLOR_SEL_NODE.2);
            r.gl.vertex_attrib1f(scale_loc as u32, hl * 0.55);
            r.gl.draw_arrays(web_sys::WebGlRenderingContext::POINTS, 0, r.hncount);
            r.gl.disable_vertex_attrib_array(scale_loc as u32);
            r.gl.vertex_attrib1f(scale_loc as u32, 1.0);
        }
        r.gl.enable(web_sys::WebGlRenderingContext::DEPTH_TEST);
    }
    // Axes x/y/z (Round 6/8) — own 3D flag, last and without depth test (always visible)
    if axes3d_visible() && r.ax_verts > 0 {
        r.gl.disable(web_sys::WebGlRenderingContext::DEPTH_TEST);
        r.gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&r.abuf));
        r.gl.enable_vertex_attrib_array(pos_loc as u32);
        r.gl.enable_vertex_attrib_array(other_loc as u32);
        r.gl.enable_vertex_attrib_array(corner_loc as u32);
        r.gl.vertex_attrib_pointer_with_i32(pos_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, EDGE_STRIDE, 0);
        r.gl.vertex_attrib_pointer_with_i32(other_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, EDGE_STRIDE, 12);
        r.gl.vertex_attrib_pointer_with_i32(corner_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, EDGE_STRIDE, 24);
        r.gl.bind_buffer(web_sys::WebGlRenderingContext::ARRAY_BUFFER, Some(&r.acbuf));
        r.gl.enable_vertex_attrib_array(col_loc as u32);
        r.gl.vertex_attrib_pointer_with_i32(col_loc as u32, 3, web_sys::WebGlRenderingContext::FLOAT, false, 0, 0);
        r.gl.draw_arrays(web_sys::WebGlRenderingContext::TRIANGLES, 0, r.ax_verts);
        r.gl.enable(web_sys::WebGlRenderingContext::DEPTH_TEST);
        r.gl.disable_vertex_attrib_array(other_loc as u32);
        r.gl.disable_vertex_attrib_array(corner_loc as u32);
        r.gl.vertex_attrib3f(corner_loc as u32, -1.0, 0.0, 0.0);
    }
}
