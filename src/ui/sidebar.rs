//! Sidebar (UX round 2): sections — views (pages), databases (quicklist), settings.
//! Entries switch pages (ui::pages), databases connect directly, collapse as before.

use crate::appearance::{self, Settings};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn el(id: &str) -> Option<web_sys::HtmlElement> {
    document().get_element_by_id(id).map(|e| e.unchecked_into::<web_sys::HtmlElement>())
}

fn settings() -> Settings {
    appearance::web::load()
}

fn save_and_apply(mut s: Settings) {
    s = s.sanitize();
    appearance::web::save(&s);
    appearance::web::apply(&s);
    crate::ui::layout::apply_split(&s.split, s.frac);
    apply_sidebar_class(s.sidebar_open);
    crate::ui::layout::apply_dock(s.assistant_open, s.dock_width);
    crate::ui::pages::show_page(&s.page.clone());
}

/// Set the Sidebar width as CSS var. Stored in px **at zoom 100 %**, applied in rem — a px
/// width ignored the UI zoom, so the sidebar stayed the only element that never grew.
pub fn apply_sidebar_width(w: f64) {
    if let Some(sb) = document().get_element_by_id("sidebar") {
        let rem = w.clamp(160.0, 480.0) / crate::appearance::BASE_FONT_PX;
        sb.unchecked_into::<web_sys::HtmlElement>()
            .style()
            .set_property("--sb-w", &format!("{rem:.3}rem"))
            .ok();
    }
}

fn apply_sidebar_class(open: bool) {
    if let Some(body) = document().body() {
        let cl = body.class_list();
        if open {
            cl.remove_1("sidebar-collapsed").ok();
        } else {
            cl.add_1("sidebar-collapsed").ok();
        }
    }
}

pub fn render() {
    let t = |s: &str| crate::i18n::t(s);
    let Some(sb) = document().get_element_by_id("sidebar") else { return };
    let mut html = format!(
        r#"<div class="sidebar-head"><strong>Overgraph</strong>
             <button id="sidebar-collapse" class="btn" title="{collapse}">«</button>
           </div>
           <div id="sidebar-resize" title="{drag_width}"></div>
           <nav class="sidebar-nav">
             <div class="sidebar-section">{views}</div>"#,
        collapse = t("Collapse sidebar"),
        drag_width = t("Drag sidebar width"),
        views = t("Views"),
    );
    for (page, label) in crate::ui::pages::PAGE_LABELS {
        // "dbs" belongs to the Databases section below, not to the Views list — the tree and
        // its entry sit together.
        if page == "settings" || page == "appearance" || page == "dbs" {
            continue;
        }
        html.push_str(&format!(
            "<button class=\"sidebar-item\" data-base-class=\"sidebar-item\" data-page=\"{page}\">{}</button>",
            t(label)
        ));
    }
    // Increment 3.1: theme options from the single registry (appearance::PREDEFINED_THEMES)
    // + "custom" — the same source as the settings-page select, so no predefined theme
    // (e.g. Space) can be missing here again.
    let theme_opts = {
        let mut o = String::new();
        for &(id, label) in appearance::PREDEFINED_THEMES {
            o.push_str(&format!("<option value=\"{id}\">{label}</option>"));
        }
        o.push_str(&format!("<option value=\"custom\">{}</option>", t("Custom")));
        o
    };
    html.push_str(&format!(
        r#"</nav>
           <nav class="sidebar-nav">
             <div class="sidebar-section">{databases}</div>
             <div id="sidebar-dbs" class="sidebar-dbs"><span class="hint">{loading}</span></div>
             <button class="sidebar-item" data-base-class="sidebar-item" data-page="dbs">{manage}</button>
           </nav>
           <nav class="sidebar-nav">
             <div class="sidebar-section">{settings}</div>
             <button class="sidebar-item" data-base-class="sidebar-item" data-page="settings">{settings}</button>
             <button class="sidebar-item" data-base-class="sidebar-item" data-page="appearance">{appearance}</button>
             <button class="sidebar-item" id="sidebar-assistant" data-base-class="sidebar-item">{assistant_toggle}</button>
           </nav>
           <div class="appearance">
             <div class="sidebar-section">{appearance}</div>
             <div class="appearance-body">
               <div class="appearance-row"><span>{zoom}</span>
                 <div class="zoom-row">
                   <button id="sb-zoom-out" class="btn" title="{zoom_out}">−</button>
                   <span id="sb-zoom-label" class="conn-status">100%</span>
                   <button id="sb-zoom-in" class="btn" title="{zoom_in}">+</button>
                 </div>
               </div>
               <label class="appearance-row"><span>{theme}</span>
                 <select id="sb-theme" class="db-url">
                   {theme_opts}
                 </select>
               </label>
               <label class="appearance-row"><span>{contrast}</span>
                 <select id="sb-contrast" class="db-url">
                   <option value="normal">{normal}</option>
                   <option value="high">{high}</option>
                 </select>
               </label>
             </div>
           </div>"#,
        databases = t("Databases"),
        loading = t("loading …"),
        manage = t("Manage DB"),
        settings = t("Settings"),
        appearance = t("Appearance"),
        assistant_toggle = t("Assistant on/off"),
        theme = t("Theme"),
        theme_opts = theme_opts,
        contrast = t("Contrast"),
        zoom = t("Zoom"),
        zoom_in = t("Zoom in"),
        zoom_out = t("Zoom out"),
        normal = t("normal"),
        high = t("high"),
    ));
    sb.set_inner_html(&html);
}

/// Quicklist of databases in the Sidebar (from GET /projects).
pub fn render_sidebar_dbs() {
    let Some(box_el) = document().get_element_by_id("sidebar-dbs") else { return };
    let Some(h) = crate::ui::SESSION.with(|s| s.borrow().active().cloned()) else {
        box_el.set_inner_html(&format!("<span class=\"hint\">{}</span>", crate::i18n::t("not connected")));
        return;
    };
    let base = h.base_url.clone();
    spawn_local(async move {
        match crate::db::client::get_projects(&base).await {
            Ok(body) => {
                if let Ok(j) = crate::query::json::parse(&body) {
                    let mut html = String::new();
                    let current = crate::ui::SESSION
                        .with(|sess| sess.borrow().active().map(|h| h.db_key.clone()))
                        .unwrap_or_default();
                    let mut offen: Vec<String> = Vec::new();
                    if let Some(nodes) = j.get("nodes").and_then(|v| v.as_arr()) {
                        for n in nodes {
                            let key = n.get("key").and_then(|v| v.as_str()).unwrap_or("");
                            if key.is_empty() {
                                continue;
                            }
                            let name = n.get("name").and_then(|v| v.as_str()).unwrap_or(key);
                            let is_group = n.get("kind").and_then(|v| v.as_str()) == Some("group");
                            // Offene Gruppen schließen, die nicht mehr Vorfahr sind
                            while let Some(top) = offen.last() {
                                let prefix = format!("{top}/");
                                if key.starts_with(&prefix) {
                                    break;
                                }
                                html.push_str("</div></details>");
                                offen.pop();
                            }
                            if is_group {
                                let dbs = match n.get("databases") {
                                    Some(crate::query::json::Json::Num(f)) => *f as u64,
                                    _ => 0,
                                };
                                html.push_str(&format!(
                                    "<details class=\"db-group\" data-key=\"{}\"><summary>{} <span class=\"hint\">({dbs})</span></summary><div class=\"db-group-body\">",
                                    esc(key),
                                    esc(name)
                                ));
                                offen.push(key.to_string());
                                continue;
                            }
                            let active = key == current;
                            let linked = matches!(n.get("linked"), Some(crate::query::json::Json::Bool(true)));
                            html.push_str(&format!(
                                "<button class=\"db-item{}\" data-key=\"{}\" title=\"{}{}\">{} {}{}</button>",
                                if active { " active" } else { "" },
                                esc(key),
                                esc(key),
                                if linked { " (verlinkt)" } else { "" },
                                if active { "●" } else { "○" },
                                esc(name),
                                if linked { " ↗" } else { "" }
                            ));
                        }
                    }
                    while offen.pop().is_some() {
                        html.push_str("</div></details>");
                    }
                    if html.is_empty() {
                        html = format!("<span class=\"hint\">{}</span>", crate::i18n::t("no DBs"));
                    }
                    box_el.set_inner_html(&html);
                }
            }
            Err(e) => box_el.set_inner_html(&format!(
                "<span class=\"hint\">{}: {}</span>",
                crate::i18n::t("Error"),
                esc(&e)
            )),
        }
    });
}

fn esc(s: &str) -> String {
    // Round 30 (N5): ONE canonical escaper (escapes & < > " ') — before there were
    // ten copies, two of them without quote escaping (analysis_view, settings_view).
    crate::view::style::esc_html(s)
}

pub fn wire() {
    render();
    let s = settings();
    apply_sidebar_class(s.sidebar_open);
    apply_sidebar_width(s.sidebar_width);
    // Sidebar width via drag (handle on the right) — persisted in Settings
    if let Some(h) = document().get_element_by_id("sidebar-resize") {
        let h = h.unchecked_into::<web_sys::HtmlElement>();
        let dragging = std::rc::Rc::new(std::cell::Cell::new(false));
        let w = std::rc::Rc::new(std::cell::Cell::new(208.0f64));
        let d2 = dragging.clone();
        let w2 = w.clone();
        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            d2.set(true);
            w2.set((e.client_x() as f64).clamp(160.0, 480.0));
            e.prevent_default();
        }) as Box<dyn FnMut(_)>);
        h.add_event_listener_with_callback("mousedown", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
        let win = web_sys::window().unwrap();
        let d2 = dragging.clone();
        let w2 = w.clone();
        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            if d2.get() {
                let nw = (e.client_x() as f64).clamp(160.0, 480.0);
                w2.set(nw);
                apply_sidebar_width(nw);
            }
        }) as Box<dyn FnMut(_)>);
        win.add_event_listener_with_callback("mousemove", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
        let cb = Closure::wrap(Box::new(move |_: web_sys::MouseEvent| {
            if dragging.replace(false) {
                let mut s = settings();
                // Screen pixels -> "pixels at zoom 100 %", so a later zoom change scales it
                s.sidebar_width = w.get() / s.zoom.max(0.1);
                appearance::web::save(&s);
            }
        }) as Box<dyn FnMut(_)>);
        win.add_event_listener_with_callback("mouseup", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    crate::ui::layout::apply_dock(s.assistant_open, s.dock_width);
    crate::ui::pages::show_page(&s.page.clone());
    render_sidebar_dbs();

    // Page buttons
    if let Ok(items) = document().query_selector_all("[data-page]") {
        for i in 0..items.length() {
            let Some(item) = items.item(i) else { continue };
            let item = item.unchecked_into::<web_sys::HtmlElement>();
            let page = item.get_attribute("data-page").unwrap_or_default();
            let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
                crate::ui::pages::show_page(&page);
            }) as Box<dyn FnMut(_)>);
            item.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
            cb.forget();
        }
    }

    // DB quicklist (delegation)
    if let Some(box_el) = document().get_element_by_id("sidebar-dbs") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            // `closest` statt `e.target`: ein Klick auf den Text der Zeile muss zählen.
            let Some(target) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
            let Some(item) = target.closest(".db-item[data-key]").ok().flatten() else { return };
            let Some(key) = item.get_attribute("data-key") else { return };
            let Some(h) = crate::ui::SESSION.with(|s| s.borrow().active().cloned()) else { return };
            crate::ui::topbar::open_db_tab(&h.base_url, &key);
        }) as Box<dyn FnMut(_)>);
        box_el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Assistant on/off
    if let Some(btn) = document().get_element_by_id("sidebar-assistant") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let mut s = settings();
            s.assistant_open = !s.assistant_open;
            save_and_apply(s);
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Collapse
    if let Some(btn) = el("sidebar-collapse") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let mut s = settings();
            s.sidebar_open = !s.sidebar_open;
            save_and_apply(s);
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Appearance quick settings at the bottom left (item 1, Round 3)
    {
        let s = settings();
        if let Some(sel) = document().get_element_by_id("sb-theme") {
            let _ = js_sys::Reflect::set(&sel, &JsValue::from_str("value"), &JsValue::from_str(&s.theme));
        }
        if let Some(sel) = document().get_element_by_id("sb-contrast") {
            let _ = js_sys::Reflect::set(&sel, &JsValue::from_str("value"), &JsValue::from_str(&s.contrast));
        }
        if let Some(l) = el("sb-zoom-label") {
            l.set_text_content(Some(&format!("{:.0}%", s.zoom * 100.0)));
        }
    }
    if let Some(sel) = document().get_element_by_id("sb-theme") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let t = sel_value("sb-theme");
            let mut s = settings();
            s.theme = t;
            s = s.sanitize();
            appearance::web::save(&s);
            appearance::web::apply(&s);
            crate::ui::appearance_view::apply_custom_theme();
        }) as Box<dyn FnMut(_)>);
        sel.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(sel) = document().get_element_by_id("sb-contrast") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let c = sel_value("sb-contrast");
            let mut s = settings();
            s.contrast = c;
            appearance::web::save(&s);
            appearance::web::apply(&s);
        }) as Box<dyn FnMut(_)>);
        sel.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    for (id, dir) in [("sb-zoom-in", 1i32), ("sb-zoom-out", -1)] {
        if let Some(btn) = el(id) {
            let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
                let mut s = settings();
                s.zoom = if dir > 0 { crate::appearance::zoom_in(s.zoom) } else { crate::appearance::zoom_out(s.zoom) };
                appearance::web::save(&s);
                appearance::web::apply(&s);
                if let Some(l) = el("sb-zoom-label") {
                    l.set_text_content(Some(&format!("{:.0}%", s.zoom * 100.0)));
                }
            }) as Box<dyn FnMut(_)>);
            btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
            cb.forget();
        }
    }
}

fn sel_value(id: &str) -> String {
    document()
        .get_element_by_id(id)
        .map(|e| js_sys::Reflect::get(&e, &JsValue::from_str("value")).ok().and_then(|v| v.as_string()).unwrap_or_default())
        .unwrap_or_default()
}
