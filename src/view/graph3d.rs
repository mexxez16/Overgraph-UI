//! 3D graph (Plan 5.1): Mat4 math (pure, testable) + WebGL point cloud renderer (wasm32).

pub type Mat4 = [f64; 16];

pub fn identity() -> Mat4 {
    let mut m = [0.0; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m
}

/// Column-major: m = a * b
pub fn multiply(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
        }
    }
    out
}

pub fn perspective(fov_y: f64, aspect: f64, near: f64, far: f64) -> Mat4 {
    let f = 1.0 / (fov_y / 2.0).tan();
    let mut m = [0.0; 16];
    m[0] = f / aspect;
    m[5] = f;
    m[10] = (far + near) / (near - far);
    m[11] = -1.0;
    m[14] = (2.0 * far * near) / (near - far);
    m
}

pub fn rotate_x(angle: f64) -> Mat4 {
    let (s, c) = angle.sin_cos();
    let mut m = identity();
    m[5] = c;
    m[6] = s;
    m[9] = -s;
    m[10] = c;
    m
}

pub fn rotate_y(angle: f64) -> Mat4 {
    let (s, c) = angle.sin_cos();
    let mut m = identity();
    m[0] = c;
    m[2] = -s;
    m[8] = s;
    m[10] = c;
    m
}

pub fn translate(tx: f64, ty: f64, tz: f64) -> Mat4 {
    let mut m = identity();
    m[12] = tx;
    m[13] = ty;
    m[14] = tz;
    m
}

/// 2D bounds (min_x, span_x, min_y, span_y) of a set of points — basis of the normalization.
/// Round 20: the outermost 2% per axis are trimmed (robust quantile bounds). A single
/// outlier (a node flung far away) must not dominate the normalization — otherwise all
/// remaining nodes shrink into a narrow band.
pub fn bounds2d(pts: &[(f64, f64)]) -> (f64, f64, f64, f64) {
    if pts.is_empty() {
        return (0.0, 1.0, 0.0, 1.0);
    }
    let mut xs: Vec<f64> = pts.iter().map(|p| p.0).collect();
    let mut ys: Vec<f64> = pts.iter().map(|p| p.1).collect();
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    // small point sets: any trimming would be too coarse -> true extremes
    let k = if pts.len() < 20 { 0 } else { ((pts.len() as f64 * 0.02).floor() as usize).max(1) };
    let hi = pts.len() - 1 - k;
    let (min_x, max_x) = (xs[k], xs[hi]);
    let (min_y, max_y) = (ys[k], ys[hi]);
    (
        min_x,
        (max_x - min_x).max(1e-9),
        min_y,
        (max_y - min_y).max(1e-9),
    )
}

/// 3D layout from 2D positions (round 6): the 3D representation is generated from the
/// 2D representation — x/y are normalized per axis into the open interval (0, 1) so that
/// all points lie in the positive half-space (x > 0, y > 0). The third axis z gets uniform
/// spacing: z_i = (i+1)/(n+1), i.e. z > 0 and constant distance 1/(n+1).
pub fn layout_from_2d(pts: &[(f64, f64)]) -> Vec<[f64; 3]> {
    let (min_x, span_x, min_y, span_y) = bounds2d(pts);
    layout_from_2d_bounds(pts, min_x, span_x, min_y, span_y)
}

/// Like `layout_from_2d`, but with fixed bounds (round 7: live sync — the 2D positions
/// change continuously through the physics simulation, but the normalization must stay
/// stable, otherwise the 3D view jumps on every tick).
pub fn layout_from_2d_bounds(pts: &[(f64, f64)], min_x: f64, span_x: f64, min_y: f64, span_y: f64) -> Vec<[f64; 3]> {
    let n = pts.len();
    if n == 0 {
        return Vec::new();
    }
    let m_x = span_x * 0.05;
    let m_y = span_y * 0.05;
    pts.iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            // Round 20: clamp into the open cube (0,1)³ — otherwise points outside the
            // (robust) bounds would fly out of the picture or squeeze everything else together.
            let px = ((x - min_x + m_x) / (span_x + 2.0 * m_x)).clamp(1e-6, 1.0 - 1e-6);
            let py = ((y - min_y + m_y) / (span_y + 2.0 * m_y)).clamp(1e-6, 1.0 - 1e-6);
            let pz = (i as f64 + 1.0) / (n as f64 + 1.0);
            [px, py, pz]
        })
        .collect()
}

/// Vertex data for edges as screen-space quads (round 11): 6 vertices à 9 f32 per edge
/// — `pos xyz`, `other xyz` (opposite end), `corner` = (t, side, width_px). The vertex shader
/// expands the edge into screen pixels this way, because GL lines on the desktop are always
/// 1 px wide and are therefore practically invisible.
pub fn edge_quad_vertices(
    edges: &[(u64, u64, f32)],
    pos: &std::collections::HashMap<u64, [f32; 3]>,
) -> Vec<f32> {
    // corners of both triangles: (t, side)
    const CORNERS: [(f32, f32); 6] = [(0.0, -1.0), (0.0, 1.0), (1.0, -1.0), (1.0, -1.0), (0.0, 1.0), (1.0, 1.0)];
    let mut out = Vec::with_capacity(edges.len() * 6 * 9);
    for &(from, to, width) in edges {
        let (Some(&a), Some(&b)) = (pos.get(&from), pos.get(&to)) else { continue };
        if a == b {
            continue; // self-loop without extent: the quad would be degenerate
        }
        for &(t, side) in CORNERS.iter() {
            out.extend_from_slice(&[a[0], a[1], a[2]]);
            out.extend_from_slice(&[b[0], b[1], b[2]]);
            out.extend_from_slice(&[t, side, width]);
        }
    }
    out
}

/// Largest zoom at which all `corners` still lie within `fill` (fraction of the half screen
/// edge) in NDC space — basis of the "fit" button (round 12). `mvp_for_zoom` builds
/// the MVP matrix for a given zoom, because the zoom enters here as the camera distance.
pub fn fit_zoom_extent(corners: &[[f64; 3]], mvp_for_zoom: &dyn Fn(f64) -> Mat4, fill: f64) -> f64 {
    let extent = |zoom: f64| -> f64 {
        let m = mvp_for_zoom(zoom);
        let mut max = 0.0f64;
        for c in corners {
            let x = m[0] * c[0] + m[4] * c[1] + m[8] * c[2] + m[12];
            let y = m[1] * c[0] + m[5] * c[1] + m[9] * c[2] + m[13];
            let w = m[3] * c[0] + m[7] * c[1] + m[11] * c[2] + m[15];
            if w <= 1e-6 {
                return f64::MAX; // behind the camera: never fits
            }
            max = max.max((x / w).abs()).max((y / w).abs());
        }
        max
    };
    let (mut lo, mut hi) = (0.02f64, 500.0f64);
    if extent(lo) > fill {
        return lo;
    }
    // geometric search: extent grows monotonically with the zoom
    for _ in 0..48 {
        let mid = (lo * hi).sqrt();
        if extent(mid) <= fill {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// Projects a 3D point with MVP onto screen coordinates (x, y, depth); None if behind the camera.
pub fn project(p: [f64; 3], m: &Mat4, w: f64, h: f64) -> Option<(f64, f64, f64)> {
    let x = p[0];
    let y = p[1];
    let z = p[2];
    let cx = m[0] * x + m[4] * y + m[8] * z + m[12];
    let cy = m[1] * x + m[5] * y + m[9] * z + m[13];
    let cz = m[2] * x + m[6] * y + m[10] * z + m[14];
    let cw = m[3] * x + m[7] * y + m[11] * z + m[15];
    if cw <= 0.0 {
        return None;
    }
    Some(((cx / cw * 0.5 + 0.5) * w, (1.0 - (cy / cw * 0.5 + 0.5)) * h, cz / cw))
}

// ---------------------------------------------------------------- GPU side
//
// Shader sources and pixel sizes live here, not in the renderer: `canvas3d` is limited to
// wasm32, this file is also compiled on the host — this way the rules that image quality
// depends on can be checked without a browser.

/// Point size in device pixels for `gl_PointSize`.
///
/// `gl_PointSize` counts **device** pixels, but the stylesheet uses CSS pixels. Without `dpr`,
/// a node on a 2× screen would be half as large as specified and thus smaller than a
/// logical pixel — exactly what showed up as grain. Zoom still scales along as before, capped
/// at 24x, so that individual nodes do not fill the picture when zooming in.
pub fn point_scale(zoom: f64, dpr: f32) -> f32 {
    zoom.clamp(1.0, 24.0) as f32 * dpr.max(1.0)
}

/// Size factor of the selection highlight (marquee around a selected node).
///
/// The goal is a ring with a diameter of 14 CSS pixels, independent of zoom and dpr:
/// `POINT_SIZE(3) * point_scale(zoom, dpr) * scale = 14 * dpr` ⟹ `scale = 14 / (3 * zoom)`.
pub fn highlight_scale(zoom: f64) -> f32 {
    (14.0 / (3.0 * zoom.clamp(1.0, 24.0))) as f32
}

/// Vertex shader: nodes as points, edges and axes as quads spread out in screen space
/// (GL lines on the desktop are always 1 px wide). For the soft edge the fragment shader
/// receives the distance from the edge center (`vSpread`) and the point size (`vSize`)
/// — without these values only a hard `discard` circle would remain.
pub fn vert_src() -> String {
    r#"
attribute vec3 aPos;
attribute vec3 aColor;
attribute vec3 aOther;   // edges: opposite end (unused for points)
attribute vec3 aCorner;  // edges: (t, side, width_px); points: x < 0 as marker
attribute float aScale;  // node size from the stylesheet (relative to the default 6 px)
uniform mat4 uMVP;
uniform vec2 uRes;       // drawing buffer in pixels (screen space for the edge width)
uniform float uPointScale; // zoom × devicePixelRatio (gl_PointSize counts device pixels)
varying vec3 vColor;
varying float vKind;
varying vec2 vSpread;    // edges: (distance from the center in px, half width in px)
varying float vSize;     // points: edge width in device pixels (for the soft rim)
void main() {
    vColor = aColor;
    vSpread = vec2(0.0);
    vSize = 0.0;
    if (aCorner.x < 0.0) {
        vKind = 0.0;
        gl_Position = uMVP * vec4(aPos, 1.0);
        gl_PointSize = __POINT_SIZE__ * uPointScale * aScale;
        vSize = gl_PointSize;
    } else {
        // Spread the edge as a quad in screen space.
        vKind = 1.0;
        vec4 c1 = uMVP * vec4(aPos, 1.0);
        vec4 c2 = uMVP * vec4(aOther, 1.0);
        vec2 halfRes = uRes * 0.5;
        vec2 s1 = c1.xy / max(c1.w, 0.0001) * halfRes;
        vec2 s2 = c2.xy / max(c2.w, 0.0001) * halfRes;
        vec2 d = s2 - s1;
        float len = length(d);
        vec2 dir = len > 0.0001 ? d / len : vec2(1.0, 0.0);
        vec2 nrm = vec2(-dir.y, dir.x);
        vec4 base = mix(c1, c2, aCorner.x);
        float halfPx = aCorner.z * 0.5;
        base.xy += (nrm * aCorner.y * aCorner.z * 0.5) / halfRes * base.w;
        gl_Position = base;
        vSpread = vec2(aCorner.y * halfPx, halfPx);
        vSize = aCorner.z;
    }
}
"#
    .replace("__POINT_SIZE__", &format!("{POINT_SIZE:?}")) // float literal: "3.0" (int "3" does not compile in GLSL ES)
}

/// Edge width of a node in CSS pixels (basis for [`point_scale`]).
pub const POINT_SIZE: f32 = 3.0;

/// Fragment shader: both shapes get a soft edge of one device pixel.
///
/// Previously a `discard` cut out the circle in binary fashion and the edge quads ended hard
/// at the pixel boundary — with MSAA disabled that produced stair-stepping. Now the shader
/// provides partial coverage as alpha, which is blended with `SRC_ALPHA/ONE_MINUS_SRC_ALPHA`.
pub const FRAG_SRC: &str = r#"
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
varying vec3 vColor;
varying float vKind;
varying vec2 vSpread;
varying float vSize;
void main() {
    float alpha = 1.0;
    if (vKind < 0.5) {
        // Point: r = 1.0 exactly at the border of the point quad.
        float r = length(gl_PointCoord - vec2(0.5)) * 2.0;
        float rim = clamp(2.0 / max(vSize, 2.0), 0.02, 0.9);
        alpha = 1.0 - smoothstep(1.0 - rim, 1.0, r);
    } else {
        // Edge/axis: distance to the center line against the half width, 1 px hem.
        float d = abs(vSpread.x);
        float w = max(vSpread.y, 0.5);
        alpha = clamp((w - d) / min(1.0, w), 0.0, 1.0);
        alpha = alpha * alpha * (3.0 - 2.0 * alpha);
    }
    if (alpha < 0.004) {
        discard;
    }
    gl_FragColor = vec4(vColor, alpha);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn punktgroesse_zaehlt_device_pixel() {
        // gl_PointSize counts device pixels: on a 2x screen the same node needs
        // twice as many, otherwise it is only half as large as the stylesheet says.
        assert_eq!(point_scale(1.0, 1.0), 1.0);
        assert_eq!(point_scale(1.0, 2.0), 2.0, "dpr must be included");
        assert!(point_scale(1.0, 2.0) > point_scale(1.0, 1.0));
        // zoom scales along, capped at 24x
        assert_eq!(point_scale(4.0, 2.0), 8.0);
        assert_eq!(point_scale(1000.0, 1.0), 24.0);
        // dpr below 1 does not shrink further
        assert_eq!(point_scale(1.0, 0.5), 1.0);
    }

    #[test]
    fn hervorhebung_bleibt_gleich_gross() {
        // 3 px * point_scale * highlight_scale == 14 * dpr — the ring around the selection is
        // thus 14 CSS pixels wide, independent of zoom and screen density.
        for zoom in [1.0, 2.5, 24.0, 100.0] {
            for dpr in [1.0f32, 2.0, 3.0] {
                let d = POINT_SIZE * point_scale(zoom, dpr) * highlight_scale(zoom);
                assert!((d - 14.0 * dpr).abs() < 0.05, "zoom {zoom} dpr {dpr}: {d}");
            }
        }
    }

    #[test]
    fn shader_erzeugen_weiche_raender() {
        let v = vert_src();
        assert!(
            v.contains("gl_PointSize = 3.0 * uPointScale * aScale"),
            "point size must use the scaling factor (zoom × dpr)"
        );
        assert!(v.contains("varying vec2 vSpread") && v.contains("varying float vSize"), "Randdaten fehlen");
        assert!(v.contains("vSpread = vec2(aCorner.y * halfPx, halfPx)"), "edge distance data missing");
        assert!(FRAG_SRC.contains("smoothstep"), "soft edge missing");
        assert!(FRAG_SRC.contains("gl_FragColor = vec4(vColor, alpha)"), "alpha missing");
        assert!(FRAG_SRC.contains("GL_FRAGMENT_PRECISION_HIGH"), "highp path missing");
        assert!(!FRAG_SRC.contains("> 0.25) discard"), "binary circle cutout is replaced");
    }

    #[test]
    fn identity_is_neutral() {
        let m = identity();
        let p = perspective(1.0, 1.5, 0.1, 100.0);
        let r = multiply(&m, &p);
        for i in 0..16 {
            assert!((r[i] - p[i]).abs() < 1e-12);
        }
    }

    #[test]
    fn center_projects_to_center() {
        let m = perspective(1.2, 16.0 / 9.0, 0.1, 100.0);
        let (x, y, _z) = project([0.0, 0.0, -5.0], &m, 1440.0, 900.0).unwrap();
        assert!((x - 720.0).abs() < 1e-6 && (y - 450.0).abs() < 1e-6);
    }

    #[test]
    fn translate_moves_point() {
        let m = translate(1.0, 2.0, 3.0);
        let (x, y, _z) = project([0.0, 0.0, -5.0], &multiply(&perspective(1.0, 1.0, 0.1, 100.0), &m), 100.0, 100.0).unwrap();
        let (x0, y0, _z0) = project([0.0, 0.0, -5.0], &perspective(1.0, 1.0, 0.1, 100.0), 100.0, 100.0).unwrap();
        assert!(x > x0 && y < y0); // +x moves right, +y up (image y inverted)
    }

    #[test]
    fn layout_from_2d_positive_octant_and_even_z() {
        let pts = vec![(0.0, 10.0), (100.0, 10.0), (50.0, 90.0), (25.0, 40.0)];
        let l = layout_from_2d(&pts);
        assert_eq!(l.len(), 4);
        for p in &l {
            for c in p {
                assert!(*c > 0.0 && *c < 1.0, "coordinate {c} must lie in (0,1): {p:?}");
            }
        }
        // z distances constant (uniform)
        let dz: Vec<f64> = l.windows(2).map(|w| w[1][2] - w[0][2]).collect();
        for d in &dz {
            assert!((d - dz[0]).abs() < 1e-12);
        }
        // x monotonic with input x
        assert!(l[0][0] < l[2][0] && l[2][0] < l[1][0]);
        // y monotonic with input y
        assert!(l[0][1] == l[1][1] && l[3][1] > l[0][1] && l[2][1] > l[3][1]);
    }

    #[test]
    fn layout_from_2d_bounds_stable_under_movement() {
        // Same bounds -> shifted 2D points shift only by the delta (no rescaling)
        let b = bounds2d(&[(0.0, 0.0), (100.0, 50.0)]);
        let l1 = layout_from_2d_bounds(&[(0.0, 0.0), (100.0, 50.0)], b.0, b.1, b.2, b.3);
        let l2 = layout_from_2d_bounds(&[(3.0, 0.0), (103.0, 50.0)], b.0, b.1, b.2, b.3);
        for i in 0..2 {
            assert!((l2[i][0] - l1[i][0] - 3.0 / (b.1 * 1.1)).abs() < 1e-9);
            assert!((l1[i][1] - l2[i][1]).abs() < 1e-12);
            assert!((l1[i][2] - l2[i][2]).abs() < 1e-12);
        }
        // points outside the bounds are clamped into the cube (round 20) — no
        // jumping of the zoom when the simulation pushes individual nodes far away.
        let l3 = layout_from_2d_bounds(&[(110.0, 0.0), (103.0, 50.0)], b.0, b.1, b.2, b.3);
        assert!(l3[0][0] <= 1.0 && l3[0][0] > 0.99, "clamped at the boundary: {:?}", l3[0]);
    }

    #[test]
    fn layout_from_2d_degenerate_single_point() {
        let l = layout_from_2d(&[(7.0, 7.0)]);
        assert_eq!(l.len(), 1);
        for c in l[0] {
            assert!(c > 0.0 && c < 1.0);
        }
        assert!(layout_from_2d(&[]).is_empty());
    }

    #[test]
    fn bounds2d_ignores_single_outlier() {
        // 100 nodes in a 100x100 square, one node 5000 units away:
        // the bounds must not be determined by the outlier (round 20).
        let mut pts: Vec<(f64, f64)> = (0..100)
            .map(|i| ((i % 10) as f64 * 10.0, (i / 10) as f64 * 10.0))
            .collect();
        pts.push((5000.0, 5000.0));
        let (min_x, span_x, min_y, span_y) = bounds2d(&pts);
        assert!(span_x < 200.0, "span_x must not be dominated by the outlier: {span_x}");
        assert!(span_y < 200.0, "span_y must not be dominated by the outlier: {span_y}");
        // the outlier is clamped into the cube during layout
        let l = layout_from_2d_bounds(&pts, min_x, span_x, min_y, span_y);
        for p in &l {
            for c in p {
                assert!(*c >= 0.0 && *c <= 1.0, "coordinate outside the cube: {p:?}");
            }
        }
        // the normal nodes still fill the cube (no narrow band)
        let span_3d = |idx: usize| {
            let (mut lo, mut hi) = (f64::MAX, f64::MIN);
            for p in &l[..100] {
                lo = lo.min(p[idx]);
                hi = hi.max(p[idx]);
            }
            hi - lo
        };
        assert!(span_3d(0) > 0.5 && span_3d(1) > 0.5, "normal nodes must fill the cube");
    }

    #[test]
    fn edge_quads_have_two_triangles_per_edge() {
        let mut pos = std::collections::HashMap::new();
        pos.insert(1u64, [0.0f32, 0.0, 0.0]);
        pos.insert(2u64, [1.0f32, 0.0, 0.0]);
        pos.insert(3u64, [0.5f32, 0.5, 0.5]);
        let data = edge_quad_vertices(&[(1, 2, 3.0)], &pos);
        assert_eq!(data.len(), 6 * 9);
        // first vertex: start point, opposite end, (t=0, side=-1, width=3)
        assert_eq!(&data[0..9], &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, -1.0, 3.0]);
        // edges with a missing endpoint are dropped
        assert!(edge_quad_vertices(&[(1, 99, 3.0)], &pos).is_empty());
    }

    #[test]
    fn fit_zoom_uses_the_largest_zoom_that_still_fits() {
        let corners: Vec<[f64; 3]> = [-0.5f64, 0.5]
            .iter()
            .flat_map(|&x| [-0.5f64, 0.5].iter().flat_map(move |&y| [-0.5f64, 0.5].iter().map(move |&z| [x, y, z])))
            .collect();
        let aspect = 2.5;
        let mvp = |zoom: f64| {
            let proj = perspective(1.0, aspect, 0.001, 1000.0);
            let mut view = identity();
            view[14] = -3.0 / zoom;
            multiply(&proj, &view)
        };
        let fill = 0.88;
        let zoom = fit_zoom_extent(&corners, &mvp, fill);
        assert!(zoom > 0.02 && zoom < 500.0, "zoom within bounds: {zoom}");
        // the result fits, and a significantly larger zoom no longer fits
        let ndc = |z: f64| {
            let m = mvp(z);
            corners
                .iter()
                .map(|c| {
                    let x = m[0] * c[0] + m[4] * c[1] + m[8] * c[2] + m[12];
                    let y = m[1] * c[0] + m[5] * c[1] + m[9] * c[2] + m[13];
                    let w = m[3] * c[0] + m[7] * c[1] + m[11] * c[2] + m[15];
                    (x / w).abs().max((y / w).abs())
                })
                .fold(0.0f64, f64::max)
        };
        assert!(ndc(zoom) <= fill + 1e-6, "fit must fit: {}", ndc(zoom));
        assert!(ndc(zoom * 1.2) > fill, "fit must be maximal: {}", ndc(zoom * 1.2));
    }

    #[test]
    fn rotation_preserves_length() {
        let m = multiply(&rotate_x(0.7), &rotate_y(1.3));
        let v = [1.0, 2.0, 3.0, 1.0];
        let out: Vec<f64> = (0..4)
            .map(|r| (0..4).map(|k| m[k * 4 + r] * v[k]).sum())
            .collect();
        let len_in = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let len_out = (out[0] * out[0] + out[1] * out[1] + out[2] * out[2]).sqrt();
        assert!((len_in - len_out).abs() < 1e-9);
    }
}
