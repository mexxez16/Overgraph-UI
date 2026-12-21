//! UI components (wasm32 only — rendered in the browser).

#[cfg(target_arch = "wasm32")]
pub mod analysis_view;
#[cfg(target_arch = "wasm32")]
pub mod appearance_view;
pub mod assistant_view;
#[cfg(target_arch = "wasm32")]
pub mod dbs_view;
pub mod edit_view;
#[cfg(target_arch = "wasm32")]
pub mod io_view;
#[cfg(target_arch = "wasm32")]
pub mod layout;
#[cfg(target_arch = "wasm32")]
pub mod library_view;
#[cfg(target_arch = "wasm32")]
pub mod pages;
pub mod query_view;
#[cfg(target_arch = "wasm32")]
pub mod schema_view;
#[cfg(target_arch = "wasm32")]
pub mod settings_view;
#[cfg(target_arch = "wasm32")]
pub mod sidebar;
pub mod style_view;
#[cfg(target_arch = "wasm32")]
pub mod topbar;

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;

/// Keeps app fields out of browser autofill (Round 13): the field is `readonly` until
/// the first focus, so Chrome/Safari do not fill in contact data.
/// In addition, `name`/`autocomplete`/`spellcheck` are set to neutral values.
#[cfg(target_arch = "wasm32")]
pub fn guard_autofill(ids: &[&str]) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    for id in ids {
        let Some(el) = doc.get_element_by_id(id) else { continue };
        el.set_attribute("autocomplete", "off").ok();
        el.set_attribute("spellcheck", "false").ok();
        el.set_attribute("autocapitalize", "off").ok();
        el.set_attribute("name", &format!("og-{id}")).ok();
        el.set_attribute("readonly", "readonly").ok();
        let target = el.clone();
        let cb = wasm_bindgen::closure::Closure::wrap(Box::new(move |_: web_sys::Event| {
            target.remove_attribute("readonly").ok();
        }) as Box<dyn FnMut(_)>);
        use wasm_bindgen::JsCast;
        el.add_event_listener_with_callback("focus", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    /// Global session (DB tabs) — single-threaded in the browser.
    pub static SESSION: RefCell<crate::db::session::SessionManager> =
        RefCell::new(crate::db::session::SessionManager::new());
}

