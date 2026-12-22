//! Graph style editor (Plan 5.2): stylesheet per label/edge type + physics parameters.
//! Pure logic (natively testable) — persistence via localStorage lives behind cfg(wasm32).

use crate::query::json::{self, Json};
use std::cell::RefCell;

/// Accent palette from the overgraph.io theme (guava, matcha, sky, yuzu, interactive, shadow-guava).
pub const PALETTE: [&str; 6] = ["#fa8072", "#c1e1c1", "#87ceeb", "#fdfd96", "#2f6f54", "#a54e44"];
pub const DEFAULT_EDGE_COLOR: &str = "#4c6f86"; // sky-shadow
pub const SELECTED_COLOR: &str = "#fa8072"; // guava

/// Canonical HTML escaper for texts that end up in markup **and attributes** (round 30, N5).
/// Escapes all five attribute breakers; `&` first, otherwise entities would be escaped twice.
/// Lives here instead of in `canvas.rs`, because `view::canvas` only compiles under wasm32 and
/// the escaper must be testable on the host.
pub fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeStyle {
    /// Empty = catch-all for all labels without their own rule.
    pub label: String,
    pub color: String,
    pub size: f64,
    pub show_label: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EdgeStyle {
    /// Empty = catch-all for all edge types without their own rule.
    pub edge_type: String,
    pub color: String,
    pub width: f64,
    pub arrows: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhysicsStyle {
    pub enabled: bool,
    pub repulsion: f64,
    pub spring_len: f64,
    pub spring_k: f64,
    pub damping: f64,
}

impl Default for PhysicsStyle {
    fn default() -> Self {
        Self { enabled: true, repulsion: 4000.0, spring_len: 60.0, spring_k: 0.08, damping: 0.92 }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct StyleSheet {
    pub nodes: Vec<NodeStyle>,
    pub edges: Vec<EdgeStyle>,
    pub physics: PhysicsStyle,
}

thread_local! {
    /// Active stylesheet (written by the style editor, read by the renderer).
    pub static STYLE: RefCell<StyleSheet> = const { RefCell::new(StyleSheet { nodes: Vec::new(), edges: Vec::new(), physics: PhysicsStyle { enabled: true, repulsion: 4000.0, spring_len: 60.0, spring_k: 0.08, damping: 0.92 } }) };
    /// Generation counter — incremented in set(); renderers detect style changes (F-03).
    static GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn current_gen() -> u64 {
    GEN.with(|g| g.get())
}

pub fn current() -> StyleSheet {
    STYLE.with(|s| s.borrow().clone())
}

pub fn set(sheet: StyleSheet) {
    STYLE.with(|s| *s.borrow_mut() = sheet);
    GEN.with(|g| g.set(g.get() + 1));
}

/// Active theme id as written on <html data-theme> ("" when unreadable). Single DOM read
/// shared by all canvas colour decisions.
fn theme_id() -> String {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
        .and_then(|h| h.get_attribute("data-theme"))
        .unwrap_or_default()
}

/// True when the page runs a dark theme ("dark" or "dark-space"). `appearance::apply` writes
/// `data-theme` on `<html>`, and that is the single source the canvas can read (it paints its
/// own colours instead of inheriting CSS).
pub fn dark() -> bool {
    matches!(theme_id().as_str(), "dark" | "dark-space")
}

/// UI zoom factor (root font size / 16). The canvas draws in CSS pixels and inherits no CSS,
/// so its pixel constants (label size, min/max node radius) have to be multiplied by this —
/// otherwise Zoom and Text size stopped at the drawing area.
pub fn ui_scale() -> f64 {
    let Some(win) = web_sys::window() else { return 1.0 };
    let Some(doc) = win.document() else { return 1.0 };
    let Some(html) = doc.document_element() else { return 1.0 };
    let Ok(Some(cs)) = win.get_computed_style(&html) else { return 1.0 };
    let Ok(fs) = cs.get_property_value("font-size") else { return 1.0 };
    fs.trim().trim_end_matches("px").parse::<f64>().ok().map(|v| (v / 16.0).clamp(0.5, 3.0)).unwrap_or(1.0)
}

/// Canvas background. Light theme: surface-base; dark themes: a ground that stays darker
/// than the panels — green-black for "dark", navy for "dark-space" (matches the theme page).
pub fn canvas_bg() -> &'static str {
    match theme_id().as_str() {
        "dark-space" => "#0d1b2a",
        "dark" => "#0b1f16",
        _ => "#faf8f4",
    }
}

/// Ink on the canvas (labels, halos, rings): dark in the light theme, soft white in the dark one.
pub fn canvas_ink() -> &'static str {
    if dark() { "#f2efe8" } else { "#0f281e" }
}

/// Same two colours as 0..1 floats — the WebGL renderer needs tuples, not hex strings.
pub fn canvas_bg_rgb() -> (f32, f32, f32) {
    match theme_id().as_str() {
        "dark-space" => (0.051, 0.106, 0.165),
        "dark" => (0.043, 0.122, 0.086),
        _ => (0.98, 0.97, 0.94),
    }
}

pub fn canvas_ink_rgb() -> (f32, f32, f32) {
    if dark() { (0.949, 0.937, 0.910) } else { (0.059, 0.157, 0.118) }
}

/// Deterministic default color per label (FNV-1a over the palette).
pub fn default_color(label: &str) -> &'static str {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in label.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    PALETTE[(h as usize) % PALETTE.len()]
}

/// "#rrggbb" -> (r, g, b) in 0..1. Invalid input -> fallback.
pub fn hex_to_rgb(hex: &str) -> (f64, f64, f64) {
    let h0 = hex.strip_prefix('#').unwrap_or(hex);
    // expand 3-digit: #abc -> #aabbcc
    let expanded;
    let h = if h0.len() == 3 && h0.bytes().all(|b| b.is_ascii_hexdigit()) {
        expanded = format!("{}{}{}{}{}{}", &h0[0..1], &h0[0..1], &h0[1..2], &h0[1..2], &h0[2..3], &h0[2..3]);
        expanded.as_str()
    } else {
        h0
    };
    let ok = h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit());
    if !ok {
        return (0.06, 0.16, 0.12);
    }
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(0) as f64 / 255.0;
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(0) as f64 / 255.0;
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(0) as f64 / 255.0;
    (r, g, b)
}

impl StyleSheet {
    /// First rule with an exact label wins, then catch-all (empty label), then default.
    /// GNode.label can be "A,B" — then the first label counts.
    pub fn resolve_node(&self, label: &str) -> NodeStyle {
        let first = label.split(',').next().unwrap_or(label);
        for want in [label, first] {
            if let Some(r) = self.nodes.iter().find(|n| n.label == want) {
                return r.clone();
            }
        }
        if let Some(r) = self.nodes.iter().find(|n| n.label.is_empty()) {
            return r.clone();
        }
        NodeStyle {
            label: first.to_string(),
            color: default_color(first).to_string(),
            size: 6.0,
            show_label: true,
        }
    }

    pub fn resolve_edge(&self, edge_type: &str) -> EdgeStyle {
        if let Some(r) = self.edges.iter().find(|e| e.edge_type == edge_type) {
            return r.clone();
        }
        if let Some(r) = self.edges.iter().find(|e| e.edge_type.is_empty()) {
            return r.clone();
        }
        EdgeStyle {
            edge_type: edge_type.to_string(),
            color: DEFAULT_EDGE_COLOR.to_string(),
            width: 1.0,
            arrows: true,
        }
    }

    pub fn to_json_string(&self) -> String {
        let nodes: Vec<Json> = self
            .nodes
            .iter()
            .map(|n| {
                Json::Obj(vec![
                    ("label".into(), Json::Str(n.label.clone())),
                    ("color".into(), Json::Str(n.color.clone())),
                    ("size".into(), Json::Num(n.size)),
                    ("show_label".into(), Json::Bool(n.show_label)),
                ])
            })
            .collect();
        let edges: Vec<Json> = self
            .edges
            .iter()
            .map(|e| {
                Json::Obj(vec![
                    ("edge_type".into(), Json::Str(e.edge_type.clone())),
                    ("color".into(), Json::Str(e.color.clone())),
                    ("width".into(), Json::Num(e.width)),
                    ("arrows".into(), Json::Bool(e.arrows)),
                ])
            })
            .collect();
        let p = &self.physics;
        let root = Json::Obj(vec![
            ("v".into(), Json::Num(1.0)),
            ("nodes".into(), Json::Arr(nodes)),
            ("edges".into(), Json::Arr(edges)),
            (
                "physics".into(),
                Json::Obj(vec![
                    ("enabled".into(), Json::Bool(p.enabled)),
                    ("repulsion".into(), Json::Num(p.repulsion)),
                    ("spring_len".into(), Json::Num(p.spring_len)),
                    ("spring_k".into(), Json::Num(p.spring_k)),
                    ("damping".into(), Json::Num(p.damping)),
                ]),
            ),
        ]);
        write_json(&root)
    }

    pub fn from_json_str(s: &str) -> StyleSheet {
        let Ok(j) = json::parse(s) else { return StyleSheet::default() };
        let mut sheet = StyleSheet::default();
        if let Some(arr) = j.get("nodes").and_then(|v| v.as_arr()) {
            for n in arr {
                sheet.nodes.push(NodeStyle {
                    label: n.get("label").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                    color: n.get("color").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                    size: num_of(n, "size").unwrap_or(6.0),
                    show_label: n.get("show_label").map(|v| matches!(v, Json::Bool(true))).unwrap_or(true),
                });
            }
        }
        if let Some(arr) = j.get("edges").and_then(|v| v.as_arr()) {
            for e in arr {
                sheet.edges.push(EdgeStyle {
                    edge_type: e.get("edge_type").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                    color: e.get("color").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                    width: num_of(e, "width").unwrap_or(1.0),
                    arrows: e.get("arrows").map(|v| matches!(v, Json::Bool(true))).unwrap_or(true),
                });
            }
        }
        if let Some(p) = j.get("physics") {
            sheet.physics = PhysicsStyle {
                enabled: p.get("enabled").map(|v| matches!(v, Json::Bool(true))).unwrap_or(true),
                repulsion: num_of(p, "repulsion").unwrap_or(4000.0),
                spring_len: num_of(p, "spring_len").unwrap_or(60.0),
                spring_k: num_of(p, "spring_k").unwrap_or(0.08),
                damping: num_of(p, "damping").unwrap_or(0.92),
            };
        }
        sheet
    }
}

fn num_of(j: &Json, key: &str) -> Option<f64> {
    match j.get(key) {
        Some(Json::Num(f)) => Some(*f),
        _ => None,
    }
}

fn write_json(j: &Json) -> String {
    match j {
        Json::Null => "null".into(),
        Json::Bool(b) => b.to_string(),
        Json::Num(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                format!("{f}")
            }
        }
        Json::Str(s) => format!("\"{}\"", json::escape(s)),
        Json::Arr(a) => format!("[{}]", a.iter().map(write_json).collect::<Vec<_>>().join(",")),
        Json::Obj(m) => format!(
            "{{{}}}",
            m.iter().map(|(k, v)| format!("\"{}\":{}", json::escape(k), write_json(v))).collect::<Vec<_>>().join(",")
        ),
    }
}

pub const STORAGE_KEY: &str = "ogui.style.v1";

#[cfg(target_arch = "wasm32")]
pub fn persist() {
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = storage.set_item(STORAGE_KEY, &current().to_json_string());
    }
}

#[cfg(target_arch = "wasm32")]
pub fn load_persisted() -> StyleSheet {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(STORAGE_KEY).ok().flatten())
        .map(|s| StyleSheet::from_json_str(&s))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet() -> StyleSheet {
        StyleSheet {
            nodes: vec![
                NodeStyle { label: "concept".into(), color: "#fa8072".into(), size: 9.0, show_label: true },
                NodeStyle { label: "".into(), color: "#87ceeb".into(), size: 4.0, show_label: false },
            ],
            edges: vec![EdgeStyle { edge_type: "PREREQUISITE".into(), color: "#2f6f54".into(), width: 2.5, arrows: true }],
            physics: PhysicsStyle::default(),
        }
    }

    #[test]
    fn resolve_node_precedence() {
        let s = sheet();
        assert_eq!(s.resolve_node("concept").color, "#fa8072");
        assert_eq!(s.resolve_node("concept").size, 9.0);
        // catch-all for unknown labels
        assert_eq!(s.resolve_node("other").color, "#87ceeb");
        assert!(!s.resolve_node("other").show_label);
        // multi-label "concept,tag" -> first label wins
        assert_eq!(s.resolve_node("concept,tag").color, "#fa8072");
    }

    #[test]
    fn resolve_node_default_palette() {
        let s = StyleSheet::default();
        let a = s.resolve_node("aaa");
        let b = s.resolve_node("aaa");
        assert_eq!(a.color, b.color); // deterministic
        assert!(PALETTE.contains(&a.color.as_str()));
        // at least two different labels land on different palette colors
        let mut seen = std::collections::HashSet::new();
        for l in ["aaa", "bbb", "ccc", "ddd", "eee", "fff", "ggg", "hhh"] {
            seen.insert(s.resolve_node(l).color);
        }
        assert!(seen.len() >= 2);
    }

    #[test]
    fn resolve_edge_precedence() {
        let s = sheet();
        assert_eq!(s.resolve_edge("PREREQUISITE").width, 2.5);
        assert_eq!(s.resolve_edge("OTHER").color, DEFAULT_EDGE_COLOR);
        assert!(s.resolve_edge("OTHER").arrows);
    }

    #[test]
    fn json_roundtrip() {
        let s = sheet();
        let text = s.to_json_string();
        let back = StyleSheet::from_json_str(&text);
        assert_eq!(s, back);
    }

    #[test]
    fn from_json_invalid_falls_back() {
        let s = StyleSheet::from_json_str("{kaputt");
        assert_eq!(s, StyleSheet::default());
        let s2 = StyleSheet::from_json_str(r#"{"nodes":[{"label":"x"}]}"#);
        assert_eq!(s2.nodes[0].label, "x");
        assert_eq!(s2.nodes[0].size, 6.0); // default within the rule
    }

    #[test]
    fn hex_3digit_expanded() {
        assert_eq!(hex_to_rgb("#fa8"), hex_to_rgb("#ffaa88"));
    }

    #[test]
    fn hex_parsing() {
        assert_eq!(hex_to_rgb("#fa8072"), (250.0 / 255.0, 128.0 / 255.0, 114.0 / 255.0));
        assert_eq!(hex_to_rgb("#000000"), (0.0, 0.0, 0.0));
        let bad = hex_to_rgb("rot");
        assert_eq!(bad, (0.06, 0.16, 0.12)); // Fallback dark
    }

    #[test]
    fn default_color_stable_and_in_palette() {
        for l in ["concept", "Person", "PREREQUISITE", ""] {
            let c = default_color(l);
            assert!(PALETTE.contains(&c));
            assert_eq!(c, default_color(l));
        }
    }

    /// Round 30 (N5): all `esc` copies in src/ui delegate here.
    #[test]
    fn esc_html_masks_all_attribute_breakers() {
        assert_eq!(esc_html("a&b"), "a&amp;b");
        assert_eq!(esc_html("<b>"), "&lt;b&gt;");
        assert_eq!(esc_html("x\"y"), "x&quot;y");
        assert_eq!(esc_html("x'y"), "x&#39;y");
        assert_eq!(esc_html("&lt;"), "&amp;lt;");
        assert_eq!(esc_html(""), "");
    }

}

