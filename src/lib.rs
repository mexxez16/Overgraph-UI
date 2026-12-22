mod app;
pub mod analysis;
pub mod appearance;
pub mod assistant;
pub mod db;
pub mod i18n;
pub mod icons;
pub mod io;
pub mod query;
pub mod view;
#[cfg(target_arch = "wasm32")]
mod ui;

use wasm_bindgen::prelude::*;

/// Serializes engine tests within the same process (the engine's global participant limit).
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) static ENGINE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Round 21: make panics in the browser visible. Without a hook, a Rust panic in wasm ends as
/// `RuntimeError: unreachable` without a message — then the rAF loop dies and the Canvas stays
/// seemingly empty for no reason (exactly that was the cause of the empty 2D/3D view).
#[cfg(target_arch = "wasm32")]
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&wasm_bindgen::JsValue::from_str(&format!("PANIC in UI: {info}")));
    }));
}

/// Diagnostic/check gate (Round 30, N7): `window.__ogDrawStats()` returns
/// `{ draws, ticks }` — the UI smoke test compares both while idle, so an idle render stands out.
#[cfg(target_arch = "wasm32")]
fn install_debug_hooks() {
    let stats = Closure::wrap(Box::new(|| {
        let (d, t) = view::canvas::draw_stats();
        let o = js_sys::Object::new();
        let put = |k: &str, v: f64| {
            let _ = js_sys::Reflect::set(&o, &JsValue::from_str(k), &JsValue::from_f64(v));
        };
        put("draws", d as f64);
        put("ticks", t as f64);
        let st = view::canvas::render_stats();
        put("nodes", st[view::canvas::STAT_NODES] as f64);
        put("nodesCulled", st[view::canvas::STAT_NODES_CULLED] as f64);
        put("edges", st[view::canvas::STAT_EDGES] as f64);
        put("edgesCulled", st[view::canvas::STAT_EDGES_CULLED] as f64);
        put("labels", st[view::canvas::STAT_LABELS] as f64);
        put("edgeLabels", st[view::canvas::STAT_EDGE_LABELS] as f64);
        put("arrows", st[view::canvas::STAT_ARROWS] as f64);
        put("labelsSkipped", st[view::canvas::STAT_LABEL_SKIPPED] as f64);
        put("zoom", view::canvas::zoom_level());
        put("bhTicks", view::graph2d::barnes_hut_ticks() as f64);
        o.into()
    }) as Box<dyn FnMut() -> JsValue>);
    if let Some(w) = web_sys::window() {
        let _ = js_sys::Reflect::set(&w, &JsValue::from_str("__ogDrawStats"), stats.as_ref());
    }
    stats.forget();
    // Set/read the Query timeout (Round 31, A26) — check gate for the timeout path.
    let set_timeout = Closure::wrap(Box::new(|ms: f64| {
        crate::ui::query_view::set_run_timeout_pub(ms as i32);
        crate::ui::query_view::run_timeout_pub() as f64
    }) as Box<dyn FnMut(f64) -> f64>);
    let get_timeout = Closure::wrap(Box::new(|| crate::ui::query_view::run_timeout_pub() as f64)
        as Box<dyn FnMut() -> f64>);
    if let Some(w) = web_sys::window() {
        let _ = js_sys::Reflect::set(&w, &JsValue::from_str("__ogSetRunTimeout"), set_timeout.as_ref());
        let _ = js_sys::Reflect::set(&w, &JsValue::from_str("__ogRunTimeout"), get_timeout.as_ref());
    }
    set_timeout.forget();
    get_timeout.forget();
    // Assistant gates: state, Prompt, tool catalog, documentation index. The Smoke-Test
    // uses these to check the things that previously could not be checked at all (Dropdowns, Prompt, docs).
    let asst_state = Closure::wrap(Box::new(|| JsValue::from_str(&crate::ui::assistant_view::debug_state()))
        as Box<dyn FnMut() -> JsValue>);
    let asst_prompt = Closure::wrap(Box::new(|| JsValue::from_str(&crate::ui::assistant_view::debug_prompt()))
        as Box<dyn FnMut() -> JsValue>);
    let asst_tools = Closure::wrap(Box::new(|| {
        JsValue::from_str(&assistant::bridge::names_for(assistant::bridge::Surface::Ui).join(","))
    }) as Box<dyn FnMut() -> JsValue>);
    let asst_docs = Closure::wrap(Box::new(|| {
        let parts: Vec<String> = assistant::docs::DOCS
            .iter()
            .map(|d| format!("{}:{}", d.id, assistant::docs::index_doc(d).len()))
            .collect();
        JsValue::from_str(&parts.join(","))
    }) as Box<dyn FnMut() -> JsValue>);
    if let Some(w) = web_sys::window() {
        let _ = js_sys::Reflect::set(&w, &JsValue::from_str("__ogAssistant"), asst_state.as_ref());
        let _ = js_sys::Reflect::set(&w, &JsValue::from_str("__ogAssistantPrompt"), asst_prompt.as_ref());
        let _ = js_sys::Reflect::set(&w, &JsValue::from_str("__ogAssistantTools"), asst_tools.as_ref());
        let _ = js_sys::Reflect::set(&w, &JsValue::from_str("__ogAssistantDocs"), asst_docs.as_ref());
    }
    asst_state.forget();
    asst_prompt.forget();
    asst_tools.forget();
    asst_docs.forget();
    // Hit-test gate (Round 32): `__ogNodeAt(x, y)` names the node under the Canvas coordinates,
    // `__ogNodeScreen(id)` its screen position — the smoke test clicks the node with these,
    // instead of guessing points.
    let node_at = Closure::wrap(Box::new(|x: f64, y: f64| match view::canvas::node_at_screen(x, y) {
        Some(id) => JsValue::from_f64(id as f64),
        None => JsValue::NULL,
    }) as Box<dyn FnMut(f64, f64) -> JsValue>);
    let node_screen = Closure::wrap(Box::new(|id: f64| match view::canvas::node_screen_pos(id as u64) {
        Some((x, y)) => {
            let o = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&o, &JsValue::from_str("x"), &JsValue::from_f64(x));
            let _ = js_sys::Reflect::set(&o, &JsValue::from_str("y"), &JsValue::from_f64(y));
            o.into()
        }
        None => JsValue::NULL,
    }) as Box<dyn FnMut(f64) -> JsValue>);
    if let Some(w) = web_sys::window() {
        let _ = js_sys::Reflect::set(&w, &JsValue::from_str("__ogNodeAt"), node_at.as_ref());
        let _ = js_sys::Reflect::set(&w, &JsValue::from_str("__ogNodeScreen"), node_screen.as_ref());
    }
    node_at.forget();
    node_screen.forget();
}

#[wasm_bindgen(start)]
pub fn start() {
    #[cfg(target_arch = "wasm32")]
    {
        install_panic_hook();
        install_debug_hooks();
    }
    app::render();
}
