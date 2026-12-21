//! App shell: Topbar + Theme toggle + Stats (Steps 1–3).

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

pub fn render() {
    let window = web_sys::window().expect("no global window");
    let document = window.document().expect("no document");
    let root = document.get_element_by_id("root").expect("no #root element");

    #[cfg(target_arch = "wasm32")]
    {
        // Before building the DOM: UI language (localStorage, ?lang= wins on first load)
        // and theme from Settings/?theme= (replaces the earlier inline script, which
        // otherwise caused a bright flash before the dark theme).
        crate::i18n::init();
        crate::ui::layout::apply_theme_early();
        crate::ui::topbar::render_shell(&root);
        crate::ui::topbar::wire_topbar();
        if let Some(panel) = document.get_element_by_id("query-panel-host") {
            crate::ui::query_view::render(&panel);
        }
        // UX round 2: render all pages (so the IDs exist for wiring), then apply ?page=
        crate::ui::pages::render_all_pages();
        crate::ui::pages::init_page();
        // Step 10: Layout init loads+applies the appearance Settings, renders the Sidebar, wires Splits/Zoom/Fullscreen
        crate::ui::layout::init();
        // UX round 2: inject the active custom theme (if Settings.theme == "custom")
        crate::ui::appearance_view::init();
            // Theme toggle: based on Settings (the legacy key "theme" is migrated by appearance::web::load itself)
            if let Some(btn) = document.get_element_by_id("theme-toggle") {
            let cb = Closure::wrap(Box::new(move || {
                let window = web_sys::window().expect("no window");
                let document = window.document().expect("no document");
                let html = document
                    .document_element()
                    .expect("no html")
                    .dyn_into::<web_sys::HtmlElement>()
                    .expect("no html element");
                let cur = html.get_attribute("data-theme").unwrap_or_default();
                let next = if cur == "dark" { "light" } else { "dark" };
                let mut st = crate::appearance::web::load();
                st.theme = next.to_string();
                crate::appearance::web::save(&st);
                crate::appearance::web::apply(&st);
                // Synchronize the sidebar select
                if let Some(sel) = document.get_element_by_id("set-theme") {
                    let _ = js_sys::Reflect::set(&sel, &JsValue::from_str("value"), &JsValue::from_str(next));
                }
            }) as Box<dyn FnMut()>);
            btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref())
                .expect("listener");
            cb.forget();
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        root.set_inner_html("<h1>Overgraph UI</h1><p>The UI runs in the browser (wasm32).</p>");
    }

}

/// Rebuild the whole UI in place — used after a language switch. No page reload:
/// the session (DB tabs), canvas state and settings survive, only the DOM is
/// rebuilt. The query editor text is carried over; result views are rebuilt
/// empty (they re-render from the session on the next interaction).
#[cfg(target_arch = "wasm32")]
pub fn rerender() {
    let query_text = crate::ui::query_view::editor_text();
    crate::ui::pages::reset_rendered();
    // The rebuild below replaces every element the listeners sit on. Every module that wires
    // "once" has to forget that now — otherwise the fresh Toolbar, Canvas, popups and the
    // Assistant dock stay dead after a language switch (F1).
    crate::view::canvas::reset_wiring();
    crate::view::canvas3d::reset_wiring();
    crate::ui::query_view::reset_wiring();
    crate::ui::assistant_view::reset_wiring();
    crate::ui::library_view::reset_wiring();
    render();
    crate::ui::query_view::set_editor_text_pub(&query_text);
    // The Graph Canvas is a fresh, empty element: draw the last result again, otherwise the
    // picture disappears although the data is still there.
    crate::ui::query_view::remount_last_result();
    crate::ui::topbar::restore_session_ui();
}
