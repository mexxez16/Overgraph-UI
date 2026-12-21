//! Graph style editor (Plan 5.2): UI for color/size/label per Node label,
//! color/width/arrows per Edge type + physics parameters. Persisted in localStorage.

use crate::view::canvas;
use crate::view::style::{self, EdgeStyle, NodeStyle, PhysicsStyle, StyleSheet, PALETTE};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn el(id: &str) -> Option<web_sys::HtmlElement> {
    document().get_element_by_id(id).map(|e| e.unchecked_into::<web_sys::HtmlElement>())
}

fn input_value(id: &str) -> String {
    document()
        .get_element_by_id(id)
        .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
        .map(|e| e.value())
        .unwrap_or_default()
}

fn set_status(t: &str) {
    if let Some(s) = el("style-status") {
        s.set_text_content(Some(t));
    }
}

pub fn wire() {
    // Load the persisted stylesheet (once at startup)
    style::set(style::load_persisted());
    render_editor();
    wire_editor();
}

/// Rebuilds the editor DOM from scratch (after adding/deleting rules).
pub fn render_editor() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(root) = document().get_element_by_id("style-editor") else { return };
    let sheet = style::current();
    let (labels, edge_types) = canvas::current_labels();

    let mut html = String::from("<div class=\"style-editor\">");
    html.push_str(&format!("<h3>{}</h3><div id=\"style-nodes\">", tr("Node styles")));
    // Rows: all labels of the current graph + all explicit rules
    let mut rows: Vec<String> = Vec::new();
    for l in labels.iter().chain(sheet.nodes.iter().map(|n| &n.label)) {
        if !rows.iter().any(|r| r == l) {
            rows.push(l.clone());
        }
    }
    if rows.is_empty() {
        html.push_str(&format!("<p class=\"conn-status\">{}</p>", tr("no graph loaded yet — run a Query with graph view first")));
    }
    for label in &rows {
        let st = sheet.resolve_node(label);
        let is_rule = sheet.nodes.iter().any(|n| &n.label == label);
        html.push_str(&node_row(label, &st, is_rule));
    }
    html.push_str("</div>");
    html.push_str(&format!("<div class=\"style-add\"><input id=\"style-add-node\" class=\"db-url\" placeholder=\"{}\"><button class=\"btn\" data-action=\"add-node\">{}</button></div>", tr("Label (empty = all)"), tr("+ Node rule")));

    html.push_str(&format!("<h3>{}</h3><div id=\"style-edges\">", tr("Edge styles")));
    let mut erows: Vec<String> = Vec::new();
    for t in edge_types.iter().chain(sheet.edges.iter().map(|e| &e.edge_type)) {
        if !erows.iter().any(|r| r == t) {
            erows.push(t.clone());
        }
    }
    if erows.is_empty() {
        html.push_str(&format!("<p class=\"conn-status\">{}</p>", tr("no Edge types loaded yet")));
    }
    for t in &erows {
        let st = sheet.resolve_edge(t);
        let is_rule = sheet.edges.iter().any(|e| &e.edge_type == t);
        html.push_str(&edge_row(t, &st, is_rule));
    }
    html.push_str("</div>");
    html.push_str(&format!("<div class=\"style-add\"><input id=\"style-add-edge\" class=\"db-url\" placeholder=\"{}\"><button class=\"btn\" data-action=\"add-edge\">{}</button></div>", tr("Edge type (empty = all)"), tr("+ Edge rule")));

    html.push_str(&format!("<h3>{}</h3><div id=\"style-physics\">", tr("Physics")));
    html.push_str(&physics_rows(&sheet.physics));
    html.push_str("</div>");

    html.push_str(&format!("<div class=\"style-add\"><button class=\"btn\" data-action=\"reset\">{}</button> <span id=\"style-status\" class=\"conn-status\"></span></div>", tr("Reset")));
    html.push_str(&format!(
        "<p class=\"conn-status\">{} {}</p>",
        tr("Palette:"),
        PALETTE.iter().map(|c| format!("<span class=\"swatch\" style=\"background:{c}\"></span>{c}")).collect::<Vec<_>>().join(" ")
    ));
    html.push_str("</div>");
    root.set_inner_html(&html);
}

fn esc(s: &str) -> String {
    // Round 30 (N5): ONE canonical escaper (escapes & < > " ') — before there were
    // ten copies, two of them without quote escaping (analysis_view, settings_view).
    crate::view::style::esc_html(s)
}

fn node_row(label: &str, st: &NodeStyle, is_rule: bool) -> String {
    let name = if label.is_empty() { crate::i18n::t("(all)") } else { label.to_string() };
    format!(
        r#"<div class="style-row" data-kind="node" data-label="{label}">
             <span class="style-name" title="{label}">{name}</span>
             <input type="color" data-field="color" value="{color}">
             <input type="range" min="2" max="20" step="0.5" data-field="size" value="{size}"><span class="style-val" data-val="size">{size:.1}</span>
             <label class="style-check"><input type="checkbox" data-field="show_label" {checked}> Label</label>
             {del}
           </div>"#,
        label = esc(label),
        color = esc(&normalize_hex(&st.color)),
        size = st.size,
        checked = if st.show_label { "checked" } else { "" },
        del = if is_rule { r#"<button class="btn style-del" data-del="node">×</button>"# } else { "" },
    )
}

fn edge_row(t: &str, st: &EdgeStyle, is_rule: bool) -> String {
    let name = if t.is_empty() { crate::i18n::t("(all)") } else { t.to_string() };
    format!(
        r#"<div class="style-row" data-kind="edge" data-label="{t}">
             <span class="style-name" title="{t}">{name}</span>
             <input type="color" data-field="color" value="{color}">
             <input type="range" min="0.5" max="6" step="0.5" data-field="width" value="{width}"><span class="style-val" data-val="width">{width:.1}</span>
             <label class="style-check"><input type="checkbox" data-field="arrows" {checked}> {arrows}</label>
             {del}
           </div>"#,
        t = esc(t),
        color = esc(&normalize_hex(&st.color)),
        width = st.width,
        arrows = crate::i18n::t("Arrows"),
        checked = if st.arrows { "checked" } else { "" },
        del = if is_rule { r#"<button class="btn style-del" data-del="edge">×</button>"# } else { "" },
    )
}

/// Slider ranges of the physics parameters (min, max, step) — previously four literals inside
/// the row builder, now one place that the editor reads (H4).
const REPULSION: (f64, f64, f64) = (0.0, 10000.0, 100.0);
const SPRING_LEN: (f64, f64, f64) = (10.0, 200.0, 5.0);
const SPRING_K: (f64, f64, f64) = (0.01, 0.3, 0.01);
const DAMPING: (f64, f64, f64) = (0.5, 0.99, 0.01);

fn physics_rows(p: &PhysicsStyle) -> String {
    // F7: own grid for the physics rows (three columns) — in the six-column node grid the sliders
    // were squeezed to 56 px and the first row carried the meaningless label "active".
    let row = |field: &str, label: &str, min: f64, max: f64, step: f64, val: f64| {
        format!(
            r#"<div class="style-row style-row-physics" data-kind="physics">
                 <span class="style-name">{label}</span>
                 <input type="range" min="{min}" max="{max}" step="{step}" data-field="{field}" value="{val}"><span class="style-val" data-val="{field}">{val}</span>
               </div>"#
        )
    };
    let tr = |s: &str| crate::i18n::t(s);
    format!(
        r#"<div class="style-row style-row-physics" data-kind="physics"><span class="style-name">{physics}</span><label class="style-check" style="grid-column: span 2"><input type="checkbox" data-field="enabled" {en}> {physics_on}</label></div>"#,
        physics = tr("Physics"),
        physics_on = tr("Physics on"),
        en = if p.enabled { "checked" } else { "" }
    ) + &row("repulsion", &tr("Repulsion"), REPULSION.0, REPULSION.1, REPULSION.2, p.repulsion)
        + &row("spring_len", &tr("Spring length"), SPRING_LEN.0, SPRING_LEN.1, SPRING_LEN.2, p.spring_len)
        + &row("spring_k", &tr("Spring strength"), SPRING_K.0, SPRING_K.1, SPRING_K.2, p.spring_k)
        + &row("damping", &tr("Damping"), DAMPING.0, DAMPING.1, DAMPING.2, p.damping)
}

/// "#abc" -> "#aabbcc", invalid -> guava (color input needs 6 digits)
fn normalize_hex(c: &str) -> String {
    let h = c.strip_prefix('#').unwrap_or(c);
    if h.len() == 3 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
        format!("#{}{}{}{}{}{}", &h[0..1], &h[0..1], &h[1..2], &h[1..2], &h[2..3], &h[2..3])
    } else if h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
        format!("#{h}")
    } else {
        "#fa8072".into()
    }
}

fn wire_editor() {
    let Some(root) = document().get_element_by_id("style-editor") else { return };

    // Event delegation: input/change on all fields
    for evt in ["input", "change"] {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target() else { return };
            let Ok(t) = t.dyn_into::<web_sys::HtmlInputElement>() else { return };
            let Some(row) = t.closest(".style-row").ok().flatten() else { return };
            let kind = row.get_attribute("data-kind").unwrap_or_default();
            let label = row.get_attribute("data-label").unwrap_or_default();
            let field = t.get_attribute("data-field").unwrap_or_default();
            if field.is_empty() {
                return;
            }
            let mut sheet = style::current();
            match kind.as_str() {
                "node" => {
                    let idx = match sheet.nodes.iter().position(|n| n.label == label) {
                        Some(i) => i,
                        None => {
                            // F-02: effective style (incl. catch-all) as the base of the new rule
                            let def = sheet.resolve_node(&label);
                            sheet.nodes.push(NodeStyle { label: label.clone(), ..def });
                            sheet.nodes.len() - 1
                        }
                    };
                    let n = &mut sheet.nodes[idx];
                    match field.as_str() {
                        "color" => n.color = t.value(),
                        "size" => n.size = t.value().parse().unwrap_or(n.size),
                        "show_label" => n.show_label = t.checked(),
                        _ => {}
                    }
                }
                "edge" => {
                    let idx = match sheet.edges.iter().position(|x| x.edge_type == label) {
                        Some(i) => i,
                        None => {
                            let def = sheet.resolve_edge(&label);
                            sheet.edges.push(EdgeStyle { edge_type: label.clone(), ..def });
                            sheet.edges.len() - 1
                        }
                    };
                    let x = &mut sheet.edges[idx];
                    match field.as_str() {
                        "color" => x.color = t.value(),
                        "width" => x.width = t.value().parse().unwrap_or(x.width),
                        "arrows" => x.arrows = t.checked(),
                        _ => {}
                    }
                }
                "physics" => {
                    let p = &mut sheet.physics;
                    match field.as_str() {
                        "enabled" => p.enabled = t.checked(),
                        "repulsion" => p.repulsion = t.value().parse().unwrap_or(p.repulsion),
                        "spring_len" => p.spring_len = t.value().parse().unwrap_or(p.spring_len),
                        "spring_k" => p.spring_k = t.value().parse().unwrap_or(p.spring_k),
                        "damping" => p.damping = t.value().parse().unwrap_or(p.damping),
                        _ => {}
                    }
                }
                _ => return,
            }
            style::set(sheet);
            style::persist();
            // Update the value display next to the slider
            if let Ok(v) = t.value().parse::<f64>() {
                if let Some(val) = row.query_selector(&format!("[data-val=\"{field}\"]")).ok().flatten() {
                    val.set_text_content(Some(&format!("{v:.2}")));
                }
            }
            set_status(&crate::i18n::t("saved"));
        }) as Box<dyn FnMut(_)>);
        root.add_event_listener_with_callback(evt, cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Click delegation: delete (data-del) + add/reset (data-action) — survives render_editor() (F-01)
    {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target() else { return };
            let Ok(b) = t.dyn_into::<web_sys::HtmlElement>() else { return };
            if let Some(action) = b.get_attribute("data-action") {
                match action.as_str() {
                    "add-node" => {
                        let label = input_value("style-add-node");
                        let mut sheet = style::current();
                        if !sheet.nodes.iter().any(|n| n.label == label) {
                            let def = sheet.resolve_node(&label);
                            sheet.nodes.push(NodeStyle { label: label.clone(), ..def });
                            style::set(sheet);
                            style::persist();
                        }
                        render_editor();
                        set_status(&format!("{} \"{label}\" {}", crate::i18n::t("Node rule"), crate::i18n::t("added")));
                    }
                    "add-edge" => {
                        let et = input_value("style-add-edge");
                        let mut sheet = style::current();
                        if !sheet.edges.iter().any(|x| x.edge_type == et) {
                            let def = sheet.resolve_edge(&et);
                            sheet.edges.push(EdgeStyle { edge_type: et.clone(), ..def });
                            style::set(sheet);
                            style::persist();
                        }
                        render_editor();
                        set_status(&format!("{} \"{et}\" {}", crate::i18n::t("Edge rule"), crate::i18n::t("added")));
                    }
                    "reset" => {
                        style::set(StyleSheet::default());
                        style::persist();
                        render_editor();
                        set_status(&crate::i18n::t("reset"));
                    }
                    _ => {}
                }
                return;
            }
            if b.get_attribute("data-del").is_none() {
                return;
            }
            let Some(row) = b.closest(".style-row").ok().flatten() else { return };
            let kind = b.get_attribute("data-del").unwrap_or_default();
            let label = row.get_attribute("data-label").unwrap_or_default();
            let mut sheet = style::current();
            match kind.as_str() {
                "node" => sheet.nodes.retain(|n| n.label != label),
                "edge" => sheet.edges.retain(|x| x.edge_type != label),
                _ => {}
            }
            style::set(sheet);
            style::persist();
            render_editor();
            set_status(&crate::i18n::t("rule removed"));
        }) as Box<dyn FnMut(_)>);
        root.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
}
