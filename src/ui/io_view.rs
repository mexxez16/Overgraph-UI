//! Import/Export page (UX round 2, item 9): its own page with format selection, preview info, file import.

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn status(t: &str) {
    if let Some(e) = document().get_element_by_id("io-status") {
        e.set_text_content(Some(t));
    }
}

fn select_val(id: &str) -> String {
    document()
        .get_element_by_id(id)
        .map(|e| js_sys::Reflect::get(&e, &JsValue::from_str("value")).ok().and_then(|v| v.as_string()).unwrap_or_default())
        .unwrap_or_default()
}

fn active_key() -> Option<String> {
    crate::ui::SESSION.with(|s| s.borrow().active().map(|h| h.db_key.clone()))
}

fn active_base() -> Option<String> {
    crate::ui::SESSION.with(|s| s.borrow().active().map(|h| h.base_url.clone()))
}

pub fn render_io_page() {
    let Some(page) = document().get_element_by_id("page-io") else { return };
    let default_fmt = crate::appearance::web::load().export_format;
    page.set_inner_html(&format!(
        r#"<div class="card page-card">
             <h2>{t_io_title}</h2>
             <p class="hint">{export_hint}</p>
             <h3>{t_io_export}</h3>
             <div class="dbs-toolbar">
               <select id="io-export-format" class="db-url">
                 <option value="json"{s_json}>{json_label}</option>
                 <option value="csv"{s_csv}>{csv_label}</option>
                 <option value="gexf"{s_gexf}>GEXF (Gephi)</option>
                 <option value="graphml"{s_graphml}>GraphML</option>
               </select>
               <button id="io-export-btn" class="btn btn-primary">{export_graph}</button>
               <span class="hint">{default_format_hint}</span>
             </div>
             <h3>{t_io_import}</h3>
             <div class="dbs-toolbar">
               <label class="btn" for="io-file">{choose_file}</label>
               <input id="io-file" type="file" accept=".json,.csv" hidden>
               <span id="io-file-name" class="hint">{no_file}</span>
               <button id="io-import-btn" class="btn btn-primary" disabled>{import}</button>
               <span id="io-status" class="conn-status"></span>
             </div>
             <div id="io-preview" class="hint"></div>
           </div>"#,
        export_hint = crate::i18n::t("Exports the currently connected graph completely (all Nodes/Edges incl. properties, vectors, temporal fields). Import is idempotent (upsert via elementKey, edges are replaced)."),
        json_label = crate::i18n::t("JSON (complete, roundtrip)"),
        csv_label = crate::i18n::t("CSV (one file, 13 columns)"),
        export_graph = crate::i18n::t("Export graph"),
        t_io_title = crate::i18n::t("Import / Export"),
        t_io_export = crate::i18n::t("Export"),
        t_io_import = crate::i18n::t("Import"),
        default_format_hint = crate::i18n::t("Default format configurable in Settings."),
        choose_file = crate::i18n::t("Choose file (JSON/CSV)"),
        no_file = crate::i18n::t("no file"),
        import = crate::i18n::t("Import"),
        s_json = if default_fmt == "json" { " selected" } else { "" },
        s_csv = if default_fmt == "csv" { " selected" } else { "" },
        s_gexf = if default_fmt == "gexf" { " selected" } else { "" },
        s_graphml = if default_fmt == "graphml" { " selected" } else { "" },
    ));
    wire_io();
}

fn wire_io() {
    if let Some(b) = document().get_element_by_id("io-export-btn") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let (Some(base), Some(key)) = (active_base(), active_key()) else { status(&crate::i18n::t("not connected")); return };
            let fmt = select_val("io-export-format");
            status(&format!("{} {fmt} …", crate::i18n::t("Export")));
            spawn_local(async move {
                match crate::db::client::get_export(&base, &key, &fmt).await {
                    Ok(text) => {
                        let parts = js_sys::Array::new();
                        parts.push(&JsValue::from_str(&text));
                        if let Ok(blob) = web_sys::Blob::new_with_str_sequence(&parts) {
                            if let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) {
                                let doc = document();
                                if let Ok(a) = doc.create_element("a") {
                                    let a = a.unchecked_into::<web_sys::HtmlElement>();
                                    a.set_attribute("href", &url).ok();
                                    a.set_attribute("download", &format!("graph.{fmt}")).ok();
                                    if let Some(body) = doc.body() {
                                        let _ = body.append_child(&a);
                                    }
                                    a.click();
                                    a.remove();
                                    let _ = web_sys::Url::revoke_object_url(&url);
                                }
                            }
                        }
                        status(&format!("{} {fmt}: {} Bytes", crate::i18n::t("Export"), text.len()));
                    }
                    Err(e) => status(&format!("{}: {e}", crate::i18n::t("Export error"))),
                }
            });
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    if let Some(input) = document().get_element_by_id("io-file") {
        let input = input.unchecked_into::<web_sys::HtmlInputElement>();
        let input2 = input.clone();
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let input = &input2;
            // Read first: `set_value("")` empties `files()` — clearing before the read lost
            // the chosen file (the Import button then said "no file chosen").
            let Some(files) = input.files() else { return };
            let Some(file) = files.get(0) else { return };
            input.set_value("");
            let name = file.name();
            if let Some(e) = document().get_element_by_id("io-file-name") {
                e.set_text_content(Some(&format!("{} ({} B)", name, file.size() as u64)));
            }
            if let Some(b) = document().get_element_by_id("io-import-btn") {
                b.remove_attribute("disabled").ok();
            }
            let reader = match web_sys::FileReader::new() {
                Ok(r) => r,
                Err(_) => return,
            };
            let reader2 = reader.clone();
            let onload = Closure::wrap(Box::new(move |_: web_sys::Event| {
                let Ok(text) = reader2.result() else { return };
                let Some(text) = text.as_string() else { return };
                if let Some(p) = document().get_element_by_id("io-preview") {
                    let fmt = if name.ends_with(".csv") { "csv" } else { "json" };
                    let (nodes, edges) = match fmt {
                        "json" => match crate::query::json::parse(&text) {
                            Ok(j) => (
                                j.get("nodes").and_then(|v| v.as_arr()).map(|a| a.len()).unwrap_or(0),
                                j.get("edges").and_then(|v| v.as_arr()).map(|a| a.len()).unwrap_or(0),
                            ),
                            Err(e) => { p.set_text_content(Some(&format!("{}: {e}", crate::i18n::t("Preview: parse error")))); return }
                        },
                        _ => {
                            let rows = text.lines().count().saturating_sub(1);
                            (rows, 0)
                        }
                    };
                    p.set_text_content(Some(&format!("{} ({fmt}): {nodes} Nodes, {edges} Edges — {}", crate::i18n::t("Preview"), crate::i18n::t("ready to import"))));
                }
                // Remember file contents for the import button
                if let Some(w) = web_sys::window() {
                    let _ = w.session_storage().ok().flatten().map(|s| s.set_item("ogui-io-pending", &text));
                    let _ = w.session_storage().ok().flatten().map(|s| s.set_item("ogui-io-pending-name", &name));
                }
            }) as Box<dyn FnMut(_)>);
            reader.set_onload(Some(onload.as_ref().unchecked_ref()));
            onload.forget();
            let _ = reader.read_as_text(&file);
        }) as Box<dyn FnMut(_)>);
        input.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    if let Some(b) = document().get_element_by_id("io-import-btn") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let (Some(base), Some(key)) = (active_base(), active_key()) else { status(&crate::i18n::t("not connected")); return };
            let w = web_sys::window().unwrap();
            let Some(storage) = w.session_storage().ok().flatten() else { return };
            let Ok(Some(name)) = storage.get_item("ogui-io-pending-name") else { status(&crate::i18n::t("no file chosen")); return };
            let Ok(Some(text)) = storage.get_item("ogui-io-pending") else { status(&crate::i18n::t("file not read")); return };
            let fmt = if name.ends_with(".csv") { "csv" } else { "json" };
            status(&format!("{} {fmt} … ({} Bytes)", crate::i18n::t("Import"), text.len()));
            spawn_local(async move {
                match crate::db::client::post_import(&base, &key, fmt, &text).await {
                    Ok(resp) => {
                        status(&format!("{}: {resp}", crate::i18n::t("Import ok")));
                        crate::ui::topbar::refresh_stats();
                        crate::ui::schema_view::render_schema();
                        crate::ui::sidebar::render_sidebar_dbs();
                    }
                    Err(e) => status(&format!("{}: {e}", crate::i18n::t("Import error"))),
                }
            });
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
}
