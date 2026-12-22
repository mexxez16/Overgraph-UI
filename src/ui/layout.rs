//! Layout (Plan Step 10-a): Splits (horizontal/vertical via drag divider), Fullscreen, Zoom,
//! URL params (?split=h|v&frac=..&zoom=..&contrast=..&sidebar=0&fullscreen=1) for screenshots/deep links.

use crate::appearance::{self, Settings};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn qpanel() -> Option<web_sys::HtmlElement> {
    document().query_selector(".query-panel").ok().flatten().map(|e| e.unchecked_into::<web_sys::HtmlElement>())
}

fn settings() -> Settings {
    appearance::web::load()
}

/// Apply split class + divider visibility to .query-panel; frac as CSS var.
pub fn apply_split(split: &str, frac: f64) {
    let Some(p) = qpanel() else { return };
    let cls = match split {
        "h" => "query-panel split-h",
        "v" => "query-panel split-v",
        _ => "query-panel",
    };
    p.set_class_name(cls);
    p.style().set_property("--frac", &format!("{frac}%")).ok();
    if let Some(d) = document().get_element_by_id("split-divider") {
        d.unchecked_into::<web_sys::HtmlElement>().set_hidden(split == "none");
    }
}

/// Wire up the drag divider (mouse events). F6: capture split mode on mousedown,
/// keep the last frac in a Cell, write localStorage only on mouseup.
fn wire_divider() {
    let Some(div) = document().get_element_by_id("split-divider") else { return };
    let div = div.unchecked_into::<web_sys::HtmlElement>();
    let dragging = std::rc::Rc::new(std::cell::Cell::new(false));
    let mode = std::rc::Rc::new(std::cell::RefCell::new(String::from("h")));
    let frac = std::rc::Rc::new(std::cell::Cell::new(45.0f64));
    {
        let dragging = dragging.clone();
        let mode = mode.clone();
        let cb = Closure::wrap(Box::new(move |_: web_sys::MouseEvent| {
            dragging.set(true);
            mode.replace(settings().split.clone());
        }) as Box<dyn FnMut(_)>);
        div.add_event_listener_with_callback("mousedown", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    let window = web_sys::window().unwrap();
    {
        let dragging = dragging.clone();
        let mode = mode.clone();
        let frac = frac.clone();
        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            if !dragging.get() {
                return;
            }
            let Some(p) = qpanel() else { return };
            let rect = p.clone().unchecked_into::<web_sys::Element>().get_bounding_client_rect();
            let f = if mode.borrow().as_str() == "v" {
                (e.client_x() as f64 - rect.left()) / rect.width().max(1.0) * 100.0
            } else {
                (e.client_y() as f64 - rect.top()) / rect.height().max(1.0) * 100.0
            };
            let f = f.clamp(10.0, 90.0);
            frac.set(f);
            p.style().set_property("--frac", &format!("{f:.1}%")).ok();
        }) as Box<dyn FnMut(_)>);
        window.add_event_listener_with_callback("mousemove", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    {
        let dragging = dragging.clone();
        let frac = frac.clone();
        let cb = Closure::wrap(Box::new(move |_: web_sys::MouseEvent| {
            if dragging.replace(false) {
                let mut s = settings();
                s.frac = frac.get();
                appearance::web::save(&s);
            }
        }) as Box<dyn FnMut(_)>);
        window.add_event_listener_with_callback("mouseup", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
}

/// Show/hide the assistant dock (right column) and set its width (UX round 2, item 1).
/// The state is persisted in the Settings (sidebar.rs / settings_view.rs).
pub fn apply_dock(open: bool, width: f64) {
    let doc = document();
    if let Some(dock) = doc.get_element_by_id("assistant-dock") {
        let dock = dock.unchecked_into::<web_sys::HtmlElement>();
        dock.set_hidden(!open);
        let w = width.clamp(crate::appearance::DOCK_MIN_W, crate::appearance::DOCK_MAX_W);
        dock.style().set_property("width", &format!("{w}px")).ok();
        dock.style().set_property("flex", &format!("0 0 {w}px")).ok();
    }
    if let Some(body) = doc.body() {
        let cl = body.class_list();
        if open {
            cl.add_1("assistant-open").ok();
            cl.remove_1("assistant-closed").ok();
        } else {
            cl.add_1("assistant-closed").ok();
            cl.remove_1("assistant-open").ok();
        }
    }
}

/// Applies the graph defaults of the Settings: layout, physics values, node labels and the
/// default hop count of the Expand select. Called after Save/Reset in the Settings page.
pub fn apply_graph_defaults(s: &crate::appearance::Settings) {
    crate::view::canvas::set_layout(s.layout_kind);
    crate::view::canvas::set_node_labels_visible(s.labels_default);
    let mut sheet = crate::view::style::current();
    sheet.physics.repulsion = s.physics_repulsion;
    sheet.physics.spring_len = s.physics_spring_len;
    sheet.physics.spring_k = s.physics_spring_k;
    sheet.physics.damping = s.physics_damping;
    crate::view::style::set(sheet);
    crate::view::style::persist();
    crate::ui::style_view::render_editor();
    if let Some(sel) = document().get_element_by_id("expand-hops") {
        js_sys::Reflect::set(
            &sel,
            &JsValue::from_str("value"),
            &JsValue::from_str(&s.expand_hops.to_string()),
        )
        .ok();
    }
    crate::ui::query_view::sync_mode_toggles();
}

/// Set the Theme as early as possible (Round 34): `app::render` calls this first so that
/// `?theme=dark` already applies before the panels are built. Previously an inline script in
/// `index.html` did this; the remaining URL params are still applied by `init()`.
pub fn apply_theme_early() {
    let mut s = settings();
    let search = web_sys::window().unwrap().location().search().unwrap_or_default();
    if let Ok(params) = web_sys::UrlSearchParams::new_with_str(&search) {
        if let Some(t) = params.get("theme") {
            if appearance::is_predefined_theme(&t) {
                s.theme = t;
            }
        }
    }
    appearance::web::apply(&s);
}

/// Init: load Settings, apply URL params (?zoom&contrast&sidebar&split&frac&fullscreen), persist.
/// Fullscreen: ?fullscreen=1 sets the zen class (see init); real Fullscreen API optional via F11.
pub fn init() {
    let mut s = settings();
    let search = web_sys::window().unwrap().location().search().unwrap_or_default();
    let params = web_sys::UrlSearchParams::new_with_str(&search).ok();
    let get = |k: &str| params.as_ref().and_then(|p| p.get(k));
    // URL params take precedence over the persisted Settings (deep links/screenshots)
    if let Some(t) = get("theme") {
        if appearance::is_predefined_theme(&t) {
            s.theme = t;
        }
    }
    if let Some(z) = get("zoom").and_then(|v| v.parse::<f64>().ok()) {
        s.zoom = z;
    }
    if let Some(c) = get("contrast") {
        s.contrast = c;
    }
    if let Some(sb) = get("sidebar") {
        s.sidebar_open = sb != "0";
    }
    if let Some(sp) = get("split") {
        s.split = sp;
    }
    if let Some(f) = get("frac").and_then(|v| v.parse::<f64>().ok()) {
        s.frac = f;
    }
    s = s.sanitize();
    appearance::web::save(&s);
    appearance::web::apply(&s);
    // Test hook: ?storage-dump=1 puts the persisted Settings string into the title (evidence)
    if get("storage-dump") == Some("1".to_string()) {
        if let Some(w) = web_sys::window() {
            if let Ok(Some(storage)) = w.local_storage() {
                if let Ok(Some(v)) = storage.get_item(appearance::STORAGE_KEY) {
                    // Prefix so the test hook is never confused with app title/traces
                    document().set_title(&format!("HARNESS:STORAGE:{v}"));
                }
            }
        }
    }
    apply_split(&s.split, s.frac);
    if let Some(body) = document().body() {
        // F1: class_list instead of set_class_name so zen is not wiped
        let cl = body.class_list();
        if s.sidebar_open { cl.remove_1("sidebar-collapsed").ok(); } else { cl.add_1("sidebar-collapsed").ok(); }
    }
    wire_divider();
    // Render/wire the Sidebar (calls apply_sidebar_class — hence set zen only AFTERWARDS)
    crate::ui::sidebar::wire();
    // F1: ?fullscreen=1 -> add the zen class last
    if get("fullscreen") == Some("1".to_string()) {
        if let Some(body) = document().body() {
            body.class_list().add_1("zen").ok();
        }
    }
}
