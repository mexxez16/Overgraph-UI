//! Schema browser + Import/Export (Plan Step 9): Labels/Edge types/Properties/Indexes,
//! Export as JSON/CSV/GEXF/GraphML (download), import from JSON/CSV file.

use crate::db::facade::DbHandle;
use crate::query::json::{self, Json};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn el(id: &str) -> Option<web_sys::HtmlElement> {
    document().get_element_by_id(id).map(|e| e.unchecked_into::<web_sys::HtmlElement>())
}

fn active_handle() -> Option<DbHandle> {
    crate::ui::SESSION.with(|s| s.borrow().active().cloned())
}

fn status(t: &str) {
    if let Some(s) = el("schema-status") {
        s.set_text_content(Some(t));
    }
}

fn esc(s: &str) -> String {
    // Round 30 (N5): ONE canonical escaper (escapes & < > " ') — before there were
    // ten copies, two of them without quote escaping (analysis_view, settings_view).
    crate::view::style::esc_html(s)
}

fn select_value(id: &str) -> String {
    let Some(e) = document().get_element_by_id(id) else { return String::new() };
    js_sys::Reflect::get(&e, &JsValue::from_str("value"))
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default()
}

/// Render the whole page (UX round 2, item 9): fill #page-schema + wire controls + load.
pub fn render_page() {
    let Some(page) = document().get_element_by_id("page-schema") else { return };
    let container: web_sys::Element = page.unchecked_into();
    render_into(&container);
    wire();
    render_schema();
}

/// Pane HTML (query_view places it in #schema-editor; here only controls + container).
pub fn render_into(container: &web_sys::Element) {
    let tr = |s: &str| crate::i18n::t(s);
    container.set_inner_html(&format!(
        r#"<div class="schema-toolbar">
             <button id="schema-refresh" class="btn">{refresh_schema}</button>
             <select id="export-format" class="db-url">
               <option value="json">{t_exp_json}</option>
               <option value="csv">{t_exp_csv}</option>
               <option value="gexf">{t_exp_gexf}</option>
               <option value="graphml">{t_exp_graphml}</option>
             </select>
             <button id="export-btn" class="btn">{export_graph}</button>
             <label class="btn" for="import-file">{import_graph}</label>
             <input id="import-file" type="file" accept=".json,.csv" hidden />
             <input id="schema-filter" class="db-url" placeholder="{filter_placeholder}" />
             <span id="schema-status" class="conn-status"></span>
           </div>
           <div id="schema-content" class="schema-content"><p class="hint">{loading_schema}</p></div>"#,
        refresh_schema = tr("Refresh schema"),
        export_graph = tr("Export graph"),
        t_exp_json = tr("Export: JSON"),
        t_exp_csv = tr("Export: CSV"),
        t_exp_gexf = tr("Export: GEXF"),
        t_exp_graphml = tr("Export: GraphML"),
        import_graph = tr("Import graph (JSON/CSV)"),
        filter_placeholder = tr("Filter: label, Edge type, property, index …"),
        loading_schema = tr("loading schema …"),
    ));
}

/// Fetch the schema from the Sidecar and render it (9-a). Public for tab switches + after import.
pub fn render_schema() {
    let Some(h) = active_handle() else {
        if let Some(c) = document().get_element_by_id("schema-content") {
            c.set_inner_html(&format!("<p class=\"error\">{}</p>", crate::i18n::t("not connected — connect at the top first")));
        }
        return;
    };
    let base = h.base_url.clone();
    let key = h.db_key.clone();
    spawn_local(async move {
        match crate::db::client::get_schema(&base, &key).await {
            Ok(body) => {
                let Some(c) = document().get_element_by_id("schema-content") else { return };
                c.set_inner_html(&schema_html(&body));
                status(&crate::i18n::t("schema loaded"));
            }
            Err(e) => status(&format!("{}: {e}", crate::i18n::t("schema error"))),
        }
    });
}

fn props_cell(props: &[Json]) -> String {
    if props.is_empty() {
        return "<em>—</em>".into();
    }
    let items = props
        .iter()
        .map(|p| {
            let key = p.get("key").and_then(|v| v.as_str()).unwrap_or("?");
            let types = p
                .get("types")
                .and_then(|v| v.as_arr())
                .map(|a| a.iter().filter_map(|t| t.as_str()).collect::<Vec<_>>().join(" | "))
                .unwrap_or_default();
            format!("<code>{}</code>: {}", esc(key), esc(&types))
        })
        .collect::<Vec<_>>()
        .join("<br>");
    items
}

fn detail_table(items: Option<&[Json]>, with_props: bool, kind: &str) -> String {
    let Some(items) = items else { return "<p class=\"hint\">—</p>".into() };
    let mut h = format!(
        "<table class=\"result-table\"><thead><tr><th>{}</th><th>{}</th><th>{}</th>",
        crate::i18n::t("Label"),
        crate::i18n::t("ID"),
        crate::i18n::t("Count")
    );
    if with_props {
        h.push_str(&format!("<th>{}</th>", crate::i18n::t("Properties")));
    }
    h.push_str(&format!("<th>{}</th></tr></thead><tbody>", crate::i18n::t("Actions")));
    for it in items {
        let label = it.get("label").and_then(|v| v.as_str()).unwrap_or("?");
        let lid = match it.get("label_id") {
            Some(Json::Num(f)) => *f as u64,
            _ => 0,
        };
        let count = match it.get("count") {
            Some(Json::Num(f)) => *f as u64,
            _ => 0,
        };
        h.push_str(&format!("<tr><td><strong>{}</strong></td><td>{}</td><td>{}</td>", esc(label), lid, count));
        if with_props {
            let props = it.get("props").and_then(|v| v.as_arr()).unwrap_or(&[]);
            h.push_str(&format!("<td>{}</td>", props_cell(props)));
        }
        // Round 15: open Label/Edge type directly as a query
        let qtitle = format!(
            "{} {} {}",
            crate::i18n::t("open query for"),
            esc(label),
            crate::i18n::t("in the editor")
        );
        h.push_str(&format!(
            "<td class=\"row-actions\"><button class=\"btn\" data-schema-query=\"{}:{}\" title=\"{}\">→ Query</button></td>",
            kind,
            esc(label),
            qtitle
        ));
        h.push_str("</tr>");
    }
    h.push_str("</tbody></table>");
    h
}

fn index_table(items: Option<&[Json]>) -> String {
    let Some(items) = items else { return "<p class=\"hint\">—</p>".into() };
    if items.is_empty() {
        return format!("<p class=\"hint\">{}</p>", crate::i18n::t("no secondary indexes"));
    }
    let mut h = format!(
        "<table class=\"result-table\"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>Compound</th></tr></thead><tbody>",
        crate::i18n::t("ID"),
        crate::i18n::t("Label"),
        crate::i18n::t("Fields"),
        crate::i18n::t("Kind"),
        crate::i18n::t("State")
    );
    for it in items {
        let g = |k: &str| it.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let num = |k: &str| match it.get(k) {
            Some(Json::Num(f)) => *f as u64,
            _ => 0,
        };
        let fields = it
            .get("fields")
            .and_then(|v| v.as_arr())
            .map(|a| a.iter().filter_map(|t| t.as_str()).collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        let compound = matches!(it.get("compound"), Some(Json::Bool(true)));
        h.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            num("index_id"),
            esc(&g("label")),
            esc(&fields),
            esc(&g("kind")),
            esc(&g("state")),
            compound
        ));
    }
    h.push_str("</tbody></table>");
    h
}

fn schema_html(body: &str) -> String {
    let Ok(j) = json::parse(body) else {
        return format!("<p class=\"error\">{}: {}</p>", crate::i18n::t("schema not parseable"), esc(body));
    };
    let nodes = j.get("node_labels_detail").and_then(|v| v.as_arr());
    let edges = j.get("edge_labels_detail").and_then(|v| v.as_arr());
    let nidx = j.get("indexes").and_then(|v| v.get("node")).and_then(|v| v.as_arr());
    let eidx = j.get("indexes").and_then(|v| v.get("edge")).and_then(|v| v.as_arr());
    let vector = j.get("vector").map(|v| match v {
        Json::Obj(entries) => entries
            .iter()
            .map(|(k, v)| {
                let vs = match v {
                    Json::Num(f) => f.to_string(),
                    Json::Str(s) => s.clone(),
                    other => format!("{other:?}"),
                };
                format!("<code>{}</code>: {}", esc(k), esc(&vs))
            })
            .collect::<Vec<_>>()
            .join(" · "),
        _ => "—".into(),
    });
    format!(
        r#"<section class="schema-section"><h3>{node_labels}</h3>{}</section>
           <section class="schema-section"><h3>{edge_types}</h3>{}</section>
           <section class="schema-section"><h3>{t_idx_node}</h3>{}</section>
           <section class="schema-section"><h3>{t_idx_edge}</h3>{}</section>
           <section class="schema-section"><h3>{vector_index}</h3><p>{}</p></section>"#,
        detail_table(nodes, true, "node"),
        detail_table(edges, true, "edge"),
        index_table(nidx),
        index_table(eidx),
        vector.unwrap_or_else(|| crate::i18n::t("no dense vector index")),
        node_labels = crate::i18n::t("Node labels"),
        edge_types = crate::i18n::t("Edge types"),
        vector_index = crate::i18n::t("Vector index"),
        t_idx_node = crate::i18n::t("Indexes (Node)"),
        t_idx_edge = crate::i18n::t("Indexes (Edge)")
    )
}

fn download_text(text: &str, filename: &str) {
    let parts = js_sys::Array::new();
    parts.push(&JsValue::from_str(text));
    let Ok(blob) = web_sys::Blob::new_with_str_sequence(&parts) else {
        status(&crate::i18n::t("blob error during export"));
        return;
    };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
        status(&crate::i18n::t("URL error during export"));
        return;
    };
    let doc = document();
    let Ok(a) = doc.create_element("a") else { return };
    let a = a.unchecked_into::<web_sys::HtmlElement>();
    a.set_attribute("href", &url).ok();
    a.set_attribute("download", filename).ok();
    let _ = doc.body().map(|b| b.append_child(&a));
    a.click();
    a.remove();
    let _ = web_sys::Url::revoke_object_url(&url);
}

pub fn wire() {
    let doc = document();

    // Round 15: "→ Query" per Label/Edge type (delegated, because #schema-content is re-rendered)
    if let Some(content) = doc.get_element_by_id("schema-content") {
        let cb = Closure::wrap(Box::new(move |ev: web_sys::Event| {
            let Some(t) = ev.target() else { return };
            let Ok(t) = t.dyn_into::<web_sys::Element>() else { return };
            let Ok(Some(btn)) = t.closest("[data-schema-query]") else { return };
            let spec = btn.get_attribute("data-schema-query").unwrap_or_default();
            let (kind, label) = spec.split_once(':').unwrap_or(("node", ""));
            let q = match kind {
                "edge" => format!("MATCH (a)-[e:{label}]->(b) RETURN a, e, b LIMIT 100"),
                _ => format!("MATCH (n:{label}) RETURN n LIMIT 100"),
            };
            crate::ui::query_view::set_editor_pub(&q);
            crate::ui::pages::show_page("query");
            status(&format!("{} {label} {}", crate::i18n::t("Query for"), crate::i18n::t("in the editor")));
        }) as Box<dyn FnMut(_)>);
        content.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Round 15: filter across all schema tables (display only, no reload)
    if let Some(inp) = doc.get_element_by_id("schema-filter") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let q = select_value("schema-filter").trim().to_lowercase();
            let Some(content) = document().get_element_by_id("schema-content") else { return };
            let Ok(rows) = content.query_selector_all("tbody tr") else { return };
            for i in 0..rows.length() {
                let Some(r) = rows.item(i) else { continue };
                let Ok(r) = r.dyn_into::<web_sys::HtmlElement>() else { continue };
                let text = r.text_content().unwrap_or_default().to_lowercase();
                r.set_hidden(!q.is_empty() && !text.contains(&q));
            }
        }) as Box<dyn FnMut(_)>);
        inp.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    if let Some(btn) = doc.get_element_by_id("schema-refresh") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| render_schema()) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Export: format from the select, download as file
    if let Some(btn) = doc.get_element_by_id("export-btn") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let Some(h) = active_handle() else { status(&crate::i18n::t("not connected")); return };
            let base = h.base_url.clone();
            let key = h.db_key.clone();
            let fmt = select_value("export-format");
            status(&format!("{} {fmt} …", crate::i18n::t("Export")));
            spawn_local(async move {
                match crate::db::client::get_export(&base, &key, &fmt).await {
                    Ok(text) => {
                        download_text(&text, &format!("graph.{fmt}"));
                        status(&format!("{} {fmt}: {} Bytes", crate::i18n::t("Export"), text.len()));
                    }
                    Err(e) => status(&format!("{}: {e}", crate::i18n::t("Export error"))),
                }
            });
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Import: read file (FileReader), format from extension, POST /import
    if let Some(input) = doc.get_element_by_id("import-file") {
        let input = input.unchecked_into::<web_sys::HtmlInputElement>();
        let input2 = input.clone();
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let input = &input2;
            let Some(h) = active_handle() else { status(&crate::i18n::t("not connected")); return };
            let base = h.base_url.clone();
            let key = h.db_key.clone();
            let files = input.files();
            let Some(files) = files else { return };
            let Some(file) = files.get(0) else { return };
            let name = file.name();
            let format = if name.ends_with(".csv") { "csv" } else { "json" };
            let reader = match web_sys::FileReader::new() {
                Ok(r) => r,
                Err(_) => { status(&crate::i18n::t("FileReader not available")); return }
            };
            input.set_value(""); // L6: otherwise selecting the same file again fires no change
            let reader2 = reader.clone();
            let onload = Closure::wrap(Box::new(move |_: web_sys::Event| {
                let Ok(text) = reader2.result() else { status(&crate::i18n::t("reading failed")); return };
                let Some(text) = text.as_string() else { status(&crate::i18n::t("file is not text")); return };
                let base = base.clone();
                let key = key.clone();
                let format = format.to_string();
                status(&format!("{} {format} … ({} Bytes)", crate::i18n::t("Import"), text.len()));
                spawn_local(async move {
                    match crate::db::client::post_import(&base, &key, &format, &text).await {
                        Ok(resp) => {
                            status(&format!("{}: {resp}", crate::i18n::t("Import ok")));
                            crate::ui::topbar::refresh_stats();
                            render_schema();
                        }
                        Err(e) => status(&format!("{}: {e}", crate::i18n::t("Import error"))),
                    }
                });
            }) as Box<dyn FnMut(_)>);
            reader.set_onload(Some(onload.as_ref().unchecked_ref()));
            onload.forget();
            let _ = reader.read_as_text(&file);
        }) as Box<dyn FnMut(_)>);
        input.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
}
