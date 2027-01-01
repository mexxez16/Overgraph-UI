//! Page router (UX round 2): Sidebar/quick access switches main pages.
//! All pages are rendered once at startup (so the wiring applies), the router only toggles hidden.

use crate::appearance::{self, Settings};
use wasm_bindgen::JsCast;

pub const PAGES: [&str; 8] = ["query", "schema", "analysis", "io", "library", "dbs", "settings", "appearance"];

/// Page keys with their (English) label keys — resolved through `i18n::t()` so the
/// sidebar follows the UI language.
pub const PAGE_LABELS: [(&str, &str); 8] = [
    ("query", "Query"),
    ("schema", "Schema"),
    ("analysis", "Analysis"),
    ("io", "Import / Export"),
    ("library", "Query Library"),
    ("dbs", "Databases"),
    ("settings", "Settings"),
    ("appearance", "Appearance"),
];

thread_local! {
    /// Already rendered pages — show_page does not render again (form state is preserved).
    static PAGES_RENDERED: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Forget which pages have been rendered — used by the language switch, so the
/// next `render_all_pages()` rebuilds every page in the new language.
pub fn reset_rendered() {
    PAGES_RENDERED.with(|r| r.borrow_mut().clear());
}

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

pub fn settings() -> Settings {
    appearance::web::load()
}

pub fn save(s: &Settings) {
    appearance::web::save(s);
}

/// Refill the currently visible page (Round 32): after connecting or a tab switch the
/// schema view otherwise kept showing "not connected" or the previous DB's schema.
pub fn refresh_current_page() {
    let page = settings().page;
    show_page(&page);
}

/// Show the page, hide the others, mark the Sidebar + persist Settings.
pub fn show_page(name: &str) {
    if !PAGES.contains(&name) {
        return;
    }
    for p in PAGES {
        if let Some(e) = document().get_element_by_id(&format!("page-{p}")) {
            e.unchecked_into::<web_sys::HtmlElement>().set_hidden(p != name);
        }
    }
    // Mark the Sidebar entry active
    if let Ok(items) = document().query_selector_all("[data-page]") {
        for i in 0..items.length() {
            if let Some(it) = items.item(i) {
                let it = it.unchecked_into::<web_sys::HtmlElement>();
                let on = it.get_attribute("data-page").unwrap_or_default() == name;
                let base = it.get_attribute("data-base-class").unwrap_or_else(|| "sidebar-item".to_string());
                it.set_class_name(&format!("{base}{}", if on { " active" } else { "" }));
            }
        }
    }
    let mut s = settings();
    s.page = name.to_string();
    save(&s);
    // Render the page only on first visit — otherwise forms are cleared on every switch (class F)
    let canon: Option<&'static str> = PAGES.iter().find(|p| **p == name).copied();
    let first = canon.is_some_and(|p| !PAGES_RENDERED.with(|r| r.borrow().contains(&p)));
    if let Some(p) = canon {
        if first {
            PAGES_RENDERED.with(|r| r.borrow_mut().push(p));
        }
    }
    match name {
        "schema" => {
            if first { crate::ui::schema_view::render_page(); }
            crate::ui::schema_view::render_schema(); // only fills #schema-content
        }
        "analysis" => {
            if first { crate::ui::analysis_view::render_page(); }
            crate::ui::analysis_view::render_explain_pub();
        }
        "dbs" => {
            if first { crate::ui::dbs_view::render_dbs(); } else { crate::ui::dbs_view::load_dbs(); }
        }
        "library" => crate::ui::library_view::render_library_page(), // its own RENDERED guard
        "io" if first => crate::ui::io_view::render_io_page(),
        "settings" if first => crate::ui::settings_view::render_settings(),
        "appearance" if first => crate::ui::appearance_view::render_appearance(),
        _ => {}
    }
}

/// At startup: apply the Settings page + ?page= takes precedence.
pub fn init_page() {
    let mut s = settings();
    if let Some(p) = web_sys::UrlSearchParams::new_with_str(&web_sys::window().unwrap().location().search().unwrap_or_default())
        .ok()
        .and_then(|q| q.get("page"))
    {
        if PAGES.contains(&p.as_str()) {
            s.page = p;
        }
    }
    // ?tab= compatibility: map old tab URLs onto pages
    if s.page == "query" {
        if let Some(t) = web_sys::UrlSearchParams::new_with_str(&web_sys::window().unwrap().location().search().unwrap_or_default())
            .ok()
            .and_then(|q| q.get("tab"))
        {
            if PAGES.contains(&t.as_str()) {
                s.page = t;
            }
        }
    }
    save(&s);
    show_page(&s.page.clone());
}

/// Render all pages once (so the IDs exist for wiring) + mark them as rendered.
pub fn render_all_pages() {
    crate::ui::schema_view::render_page();
    crate::ui::analysis_view::render_page();
    crate::ui::io_view::render_io_page();
    crate::ui::library_view::render_library_page();
    crate::ui::dbs_view::render_dbs();
    crate::ui::settings_view::render_settings();
    crate::ui::appearance_view::render_appearance();
    PAGES_RENDERED.with(|r| {
        let mut v = r.borrow_mut();
        for p in PAGES {
            if !v.contains(&p) {
                v.push(p);
            }
        }
    });
}
