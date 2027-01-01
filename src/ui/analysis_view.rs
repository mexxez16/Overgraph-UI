//! Analysis Panel (Plan 7): Algorithm playground (PPR/Components/Shortest/TopK → graph coloring),
//! Vector-Search (dense/sparse/hybrid, graph-scoped), Temporal View, Explain (Query-Stats).

use crate::analysis::AlgoRequest;
use crate::db::client;
use crate::db::facade::DbHandle;
use crate::query::json::{self, Json};
use crate::view::canvas;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn el(id: &str) -> Option<web_sys::HtmlElement> {
    document().get_element_by_id(id).map(|e| e.unchecked_into::<web_sys::HtmlElement>())
}

fn status(t: &str) {
    if let Some(s) = el("analysis-status") {
        s.set_text_content(Some(t));
    }
}

fn active_handle() -> Option<DbHandle> {
    crate::ui::SESSION.with(|s| s.borrow().active().cloned())
}

fn val(id: &str) -> String {
    let Some(e) = document().get_element_by_id(id) else { return String::new() };
    if let Ok(i) = e.clone().dyn_into::<web_sys::HtmlInputElement>() {
        return i.value();
    }
    // <select> etc.: value property via JS
    js_sys::Reflect::get(&e, &JsValue::from_str("value"))
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default()
}

fn esc(s: &str) -> String {
    // Round 30 (N5): ONE canonical escaper (escapes & < > " ') — before there were
    // ten copies, two of them without quote escaping (analysis_view, settings_view).
    crate::view::style::esc_html(s)
}

/// Render the whole page (UX round 2, item 9): fill #page-analysis + wire up controls.
pub fn render_page() {
    wire();
}

pub fn wire() {
    render_panel();
    if let Some(btn) = document().get_element_by_id("algo-run") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| run_algo()) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(btn) = document().get_element_by_id("algo-apply") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| apply_scores()) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(btn) = document().get_element_by_id("algo-clear") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            canvas::clear_scores();
            status(&crate::i18n::t("Scores cleared"));
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(btn) = document().get_element_by_id("vec-run") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| run_vector()) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(btn) = document().get_element_by_id("temp-run") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| run_temporal()) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(btn) = document().get_element_by_id("explain-run") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| render_explain()) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
}

fn render_panel() {
    // UX round 2: Analysis is its own page (#page-analysis); Fallback to old pane #analysis-editor
    let tr = |s: &str| crate::i18n::t(s);
    let root = document()
        .get_element_by_id("page-analysis")
        .or_else(|| document().get_element_by_id("analysis-editor"));
    let Some(root) = root else { return };
    root.set_inner_html(&format!(
        r#"<div class="analysis-editor">
             <h3>{algorithm}</h3>
             <div class="style-row">
               <select id="algo-kind" class="db-url">
                 <option value="ppr">{ppr_label}</option>
                 <option value="components">{t_opt_cc}</option>
                 <option value="shortest">{shortest_label}</option>
                 <option value="topk">{topk_label}</option>
               </select>
               <input id="algo-k" class="db-url" placeholder="k" value="10">
               <input id="algo-to" class="db-url" placeholder="{target_id}">
               <select id="algo-dir" class="db-url"><option>{t_dir_out}</option><option>{t_dir_in}</option><option>{t_dir_both}</option></select>
               <span></span><span></span>
             </div>
             <div class="style-add">
               <button id="algo-run" class="btn btn-primary">{run}</button>
               <button id="algo-apply" class="btn">{apply_to_graph}</button>
               <button id="algo-clear" class="btn">{clear_scores}</button>
               <span id="analysis-status" class="conn-status"></span>
             </div>
             <div id="algo-results" class="analysis-results"></div>
             <h3>{vector_search}</h3>
             <div class="style-row">
               <select id="vec-mode" class="db-url"><option value="dense">dense (HNSW)</option><option value="sparse">sparse</option><option value="hybrid">hybrid</option></select>
               <input id="vec-k" class="db-url" placeholder="k" value="10">
               <input id="vec-labels" class="db-url" placeholder="{labels_comma}">
               <input id="vec-scope" class="db-url" placeholder="{t_vec_scope}">
               <span></span><span></span>
             </div>
             <input id="vec-dense" class="db-url" placeholder="dense query: 0.1, 0.2, …">
             <input id="vec-sparse" class="db-url" placeholder="sparse query: 3:0.7, 12:0.2, …">
             <div class="style-add"><button id="vec-run" class="btn btn-primary">{search}</button></div>
             <div id="vec-results" class="analysis-results"></div>
             <h3>{t_temporal}</h3>
             <div class="style-row">
               <input id="temp-label" class="db-url" placeholder="{t_temp_label}" value="concept">
               <input id="temp-from" type="datetime-local" class="db-url">
               <input id="temp-to" type="datetime-local" class="db-url">
               <span></span><span></span><span></span>
             </div>
             <div class="style-add"><button id="temp-run" class="btn btn-primary">{load_time_range}</button></div>
             <div id="temp-results" class="analysis-results"></div>
             <h3>Explain ({last_query})</h3>
             <div class="style-add"><button id="explain-run" class="btn">{refresh_stats}</button></div>
             <div id="explain-results" class="analysis-results"></div>
           </div>"#,
        algorithm = tr("Algorithm"),
        t_opt_cc = tr("Connected Components"),
        t_dir_out = tr("Outgoing"),
        t_dir_in = tr("Incoming"),
        t_dir_both = tr("Both"),
        t_vec_scope = tr("Scope: startId:depth"),
        t_temporal = tr("Temporal"),
        t_temp_label = tr("Label"),
        ppr_label = tr("PageRank (seed = selection)"),
        shortest_label = tr("Shortest path (selection → target ID)"),
        topk_label = tr("Top-K by degree"),
        target_id = tr("Target ID (shortest)"),
        run = tr("Run"),
        apply_to_graph = tr("Apply to graph"),
        clear_scores = tr("Clear scores"),
        vector_search = tr("Vector search"),
        labels_comma = tr("Labels (comma)"),
        search = tr("Search"),
        load_time_range = tr("Load time range"),
        last_query = tr("last Query"),
        refresh_stats = tr("Refresh stats"),
    ));
    render_explain();
    // Deep links for demos/screenshots: ?tab=analysis&analysis=topk|components|ppr|vec|temp
    let qstr = web_sys::window().unwrap().location().search().unwrap_or_default();
    if let Some(a) = web_sys::UrlSearchParams::new_with_str(&qstr).ok().and_then(|p| p.get("analysis")) {
        match a.as_str() {
            "topk" => {
                if let Some(e) = el("algo-kind") {
                    js_sys::Reflect::set(&e, &JsValue::from_str("value"), &JsValue::from_str("topk")).ok();
                }
                run_algo();
            }
            "components" => {
                if let Some(e) = el("algo-kind") {
                    js_sys::Reflect::set(&e, &JsValue::from_str("value"), &JsValue::from_str("components")).ok();
                }
                run_algo();
            }
            "vec" => run_vector(),
            "temp" => run_temporal(),
            _ => {}
        }
    }
}

fn parse_scores(body: &str) -> Vec<(u64, f64)> {
    let Ok(j) = json::parse(body) else { return Vec::new() };
    let Some(arr) = j.get("scores").and_then(|v| v.as_arr()) else { return Vec::new() };
    arr.iter()
        .filter_map(|e| {
            let p = e.as_arr()?;
            match (p.first(), p.get(1)) {
                (Some(Json::Num(id)), Some(Json::Num(sc))) => Some((*id as u64, *sc)),
                _ => None,
            }
        })
        .collect()
}

fn show_results(id: &str, body: &str) {
    let Some(root) = document().get_element_by_id(id) else { return };
    let Ok(j) = json::parse(body) else {
        root.set_inner_html(&format!("<pre>{}</pre>", esc(body)));
        return;
    };
    if let Some(err) = j.get("error").and_then(|e| e.as_str()) {
        let hint = j.get("hint").and_then(|h| h.as_str()).unwrap_or("");
        let tr = |s: &str| crate::i18n::t(s);
        root.set_inner_html(&format!("<div class=\"error\">{}: {}</div>{}", tr("Error"), esc(err), if hint.is_empty() { String::new() } else { format!("<div class=\"hint\">{}</div>", esc(hint)) }));
        return;
    }
    let mut html = String::new();
    if j.get("scores").is_some() {
        let v = parse_scores(body);
        html.push_str(&format!("<p><strong>{}</strong> Scores</p><ol>", v.len()));
        for (id, sc) in v.iter().take(25) {
            html.push_str(&format!("<li>node {} — {:.4}</li>", id, sc));
        }
        html.push_str("</ol>");
    }
    if j.get("algo").and_then(|a| a.as_str()) == Some("shortest") {
        if let Some(nodes) = j.get("nodes").and_then(|v| v.as_arr()) {
            let ids: Vec<u64> = nodes.iter().filter_map(|x| match x {
                Json::Num(f) if *f >= 0.0 => Some(*f as u64),
                _ => None,
            }).collect();
            let cost = j.get("cost").and_then(|c| match c {
                Json::Num(f) => Some(*f),
                _ => None,
            });
            html.push_str(&format!(
                "<p>Path ({} nodes, cost {}): {}</p>",
                ids.len(),
                cost.map(|c| c.to_string()).unwrap_or_else(|| crate::i18n::t("no path")),
                ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(" → ")
            ));
        }
    } else if let Some(nodes) = j.get("nodes").and_then(|v| v.as_arr()) {
        let ids: Vec<u64> = nodes.iter().filter_map(|x| match x {
            Json::Num(f) if *f >= 0.0 => Some(*f as u64),
            _ => None,
        }).collect();
        {
            html.push_str(&format!("<p><strong>{}</strong> {} (first 30): {}</p>", j.get("count").and_then(|c| match c {
                Json::Num(f) => Some(*f as usize),
                _ => None,
            }).unwrap_or(ids.len()), crate::i18n::t("Nodes in time range"), ids.iter().take(30).map(|i| i.to_string()).collect::<Vec<_>>().join(", ")));
            // Remember temporal highlight for Apply
            TEMP_NODES.with(|t| *t.borrow_mut() = ids);
        }
    }
    if let Some(hits) = j.get("hits").and_then(|v| v.as_arr()) {
        html.push_str(&format!("<p><strong>{}</strong> Hits</p><ol>", hits.len()));
        for h in hits.iter().take(25) {
            if let Some(p) = h.as_arr() {
                if let (Some(Json::Num(id)), Some(Json::Num(sc))) = (p.first(), p.get(1)) {
                    html.push_str(&format!("<li>node {} — {:.4}</li>", *id as u64, sc));
                }
            }
        }
        html.push_str("</ol>");
        let v: Vec<(u64, f64)> = hits.iter().filter_map(|h| {
            let p = h.as_arr()?;
            match (p.first(), p.get(1)) {
                (Some(Json::Num(id)), Some(Json::Num(sc))) => Some((*id as u64, *sc)),
                _ => None,
            }
        }).collect();
        LAST_SCORES.with(|s| *s.borrow_mut() = v);
    }
    if let Some(comps) = j.get("components").and_then(|v| v.as_arr()) {
        html.push_str(&format!("<p><strong>{}</strong> {}</p>", comps.len(), crate::i18n::t("nodes in components")));
        // Component ID as score
        let v: Vec<(u64, f64)> = comps.iter().filter_map(|c| {
            let p = c.as_arr()?;
            match (p.first(), p.get(1)) {
                (Some(Json::Num(id)), Some(Json::Num(cid))) => Some((*id as u64, *cid)),
                _ => None,
            }
        }).collect();
        LAST_SCORES.with(|s| *s.borrow_mut() = v.clone());
        html.push_str(&format!("<p>distinct components: {}</p>", v.iter().map(|(_, c)| *c as u64).collect::<std::collections::HashSet<u64>>().len()));
    }
    if html.is_empty() {
        html = format!("<pre>{}</pre>", esc(body));
    }
    root.set_inner_html(&html);
}

thread_local! {
    static LAST_SCORES: std::cell::RefCell<Vec<(u64, f64)>> = const { std::cell::RefCell::new(Vec::new()) };
    static TEMP_NODES: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn run_algo() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(h) = active_handle() else { status(&tr("not connected")); return };
    let kind = val("algo-kind");
    let req = match kind.as_str() {
        "ppr" => {
            let seeds = canvas::selected_node().map(|s| vec![s.0]).unwrap_or_default();
            if seeds.is_empty() {
                status(&tr("first select a Node in the graph (seed)"));
                return;
            }
            AlgoRequest::Ppr { seeds, damping: 0.85, max_iterations: 20, label_filter: vec![] }
        }
        "components" => AlgoRequest::Components { label_filter: vec![], at_epoch: None },
        "shortest" => {
            let Some((from, _, _)) = canvas::selected_node() else { status(&tr("first select a source node")); return };
            let Ok(to) = val("algo-to").parse::<u64>() else { status(&tr("Target ID missing")); return };
            AlgoRequest::Shortest { from, to, direction: val("algo-dir"), weight_field: None, max_depth: 32 }
        }
        _ => AlgoRequest::DegreeTopK { k: val("algo-k").parse().unwrap_or(10), direction: val("algo-dir") },
    };
    let endpoint = req.endpoint().to_string();
    let body = req.to_json();
    status(&tr("running …"));
    spawn_local(async move {
        match client::post_json(&h.base_url, &endpoint, &body).await {
            Ok(resp) => {
                show_results("algo-results", &resp);
                if let Ok(j) = json::parse(&resp) {
                    if j.get("scores").is_some() {
                        LAST_SCORES.with(|s| *s.borrow_mut() = parse_scores(&resp));
                    }
                }
                status(&tr("done"));
            }
            Err(e) => status(&format!("{}: {e}", tr("Error"))),
        }
    });
}

fn apply_scores() {
    let tr = |s: &str| crate::i18n::t(s);
    let scores = LAST_SCORES.with(|s| s.borrow().clone());
    if scores.is_empty() {
        // Temporal fallback
        let ids = TEMP_NODES.with(|t| t.borrow().clone());
        if ids.is_empty() {
            status(&tr("no scores — run Algorithm/Temporal first"));
            return;
        }
        canvas::set_scores(&ids.iter().map(|i| (*i, 1.0)).collect::<Vec<_>>());
    } else {
        canvas::set_scores(&scores);
    }
    // Graph Canvas is permanently visible at the top (UX round 2) — no tab switch needed
    status(&tr("Scores applied to graph"));
}

fn run_vector() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(h) = active_handle() else { status(&tr("not connected")); return };
    let dense: Vec<f32> = val("vec-dense")
        .split(',')
        .filter_map(|x| x.trim().parse::<f32>().ok())
        .collect();
    let sparse: Vec<(u32, f32)> = val("vec-sparse")
        .split(',')
        .filter_map(|x| {
            let mut it = x.trim().split(':');
            Some((it.next()?.parse::<u32>().ok()?, it.next()?.parse::<f32>().ok()?))
        })
        .collect();
    let labels: Vec<String> = val("vec-labels").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    let (scope_start, scope_depth) = match val("vec-scope").split_once(':') {
        Some((s, d)) => (s.trim().parse::<u64>().ok(), d.trim().parse::<u32>().unwrap_or(3)),
        None => (val("vec-scope").parse::<u64>().ok(), 3),
    };
    let req = AlgoRequest::Vector {
        mode: val("vec-mode"),
        dense,
        sparse,
        k: val("vec-k").parse().unwrap_or(10),
        labels,
        scope_start,
        scope_depth,
        dense_weight: 0.6,
        sparse_weight: 0.4,
    };
    let body = req.to_json();
    status(&tr("searching …"));
    spawn_local(async move {
        match client::post_json(&h.base_url, "/vector", &body).await {
            Ok(resp) => {
                show_results("vec-results", &resp);
                status(&tr("done"));
            }
            Err(e) => status(&format!("{}: {e}", tr("Error"))),
        }
    });
}

fn dt_to_ms(id: &str) -> i64 {
    let v = val(id);
    if v.is_empty() {
        return 0;
    }
    // datetime-local: "2026-12-04T10:30" -> ms since epoch; Date.parse without offset = local time (ECMA-262) — correct for datetime-local
    let js = js_sys::Date::parse(&v);
    if js.is_nan() {
        0
    } else {
        js as i64
    }
}

fn run_temporal() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(h) = active_handle() else { status(&tr("not connected")); return };
    let req = AlgoRequest::Temporal {
        label: val("temp-label"),
        from_ms: dt_to_ms("temp-from"),
        to_ms: {
            let t = dt_to_ms("temp-to");
            if t == 0 { i64::MAX } else { t }
        },
    };
    let body = req.to_json();
    spawn_local(async move {
        match client::post_json(&h.base_url, "/temporal", &body).await {
            Ok(resp) => {
                show_results("temp-results", &resp);
                status(&tr("done"));
            }
            Err(e) => status(&format!("{}: {e}", tr("Error"))),
        }
    });
}

/// Re-render the Explain panel — pub for query_view (after every run).
pub fn render_explain_pub() {
    render_explain();
}

fn render_explain() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(root) = document().get_element_by_id("explain-results") else { return };
    let Some(run) = crate::ui::query_view::last_run() else {
        root.set_inner_html(&format!("<p class=\"conn-status\">{}</p>", tr("no Query executed yet")));
        return;
    };
    if !run.ok {
        root.set_inner_html(&format!("<div class=\"error\">{}{}</div>", tr("last Query: error — "), esc(run.error.as_deref().unwrap_or(""))));
        return;
    }
    let Some(st) = &run.stats else {
        root.set_inner_html(&format!("<p class=\"conn-status\">{}</p>", tr("no stats in the response")));
        return;
    };
    let warn = if st.warnings.is_empty() {
        String::new()
    } else {
        format!("<p><strong>{}:</strong> {}</p>", crate::i18n::t("Warnings"), st.warnings.iter().map(|w| esc(w)).collect::<Vec<_>>().join("; "))
    };
    root.set_inner_html(&format!(
        r#"<table class="result-table"><tbody>
             <tr><th>rows_returned</th><td>{}</td></tr>
             <tr><th>rows_matched</th><td>{}</td></tr>
             <tr><th>rows_after_filter</th><td>{}</td></tr>
             <tr><th>db_hits</th><td>{}</td></tr>
             <tr><th>elapsed_us (Engine)</th><td>{}</td></tr>
             <tr><th>ms ({roundtrip_incl_http})</th><td>{:.1}</td></tr>
           </tbody></table>{}"#,
        st.rows_returned,
        st.rows_matched,
        st.rows_after_filter,
        st.db_hits,
        st.elapsed_us.map(|u| u.to_string()).unwrap_or_else(|| "—".into()),
        run.ms,
        warn,
        roundtrip_incl_http = tr("roundtrip incl. HTTP")
    ));
}

/// Toolbar quick-access (review, ANALYSIS group): switch to the Analysis page,
/// preselect the algorithm and run it — reuses the page's own wiring (run_algo).
pub fn run_quick(kind: &str) {
    crate::ui::pages::show_page("analysis");
    if let Some(e) = el("algo-kind") {
        js_sys::Reflect::set(&e, &JsValue::from_str("value"), &JsValue::from_str(kind)).ok();
    }
    run_algo();
}
