//! Query Library (UX round 2, item 10): its own page with editable Queries,
//! seed Queries, and a "/" picker in the editor (see query_view).

use crate::query::json;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

const STORAGE_KEY: &str = "ogui-library";

#[derive(Debug, Clone, PartialEq)]
pub struct LibItem {
    pub name: String,
    pub gql: String,
    pub tags: Vec<String>,
}

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn esc(s: &str) -> String {
    // Round 30 (N5): ONE canonical escaper (escapes & < > " ') — before there were
    // ten copies, two of them without quote escaping (analysis_view, settings_view).
    crate::view::style::esc_html(s)
}

pub fn seed_items() -> Vec<LibItem> {
    vec![
        LibItem { name: "all Nodes (limit)".into(), gql: "MATCH (n) RETURN n LIMIT 100".into(), tags: vec!["basics".into()] },
        LibItem { name: "Count labels".into(), gql: "MATCH (n) RETURN labels(n) AS labels, count(n) AS c ORDER BY c DESC".into(), tags: vec!["schema".into()] },
        LibItem { name: "Top 10 by degree".into(), gql: "MATCH (n)-[e]-() RETURN n, count(e) AS grad ORDER BY grad DESC LIMIT 10".into(), tags: vec!["analysis".into()] },
        LibItem { name: "PREREQUISITE chain".into(), gql: "MATCH (a:concept)-[e:PREREQUISITE]->(b:concept) RETURN a, e, b LIMIT 100".into(), tags: vec!["mathua".into()] },
        LibItem { name: "Shortest path".into(), gql: "MATCH (a), (b) WHERE id(a) = 1 AND id(b) = 1016 RETURN a, b".into(), tags: vec!["analysis".into()] },
        LibItem { name: "Fulltext properties".into(), gql: "MATCH (n) WHERE n.label CONTAINS 'group' RETURN n LIMIT 50".into(), tags: vec!["search".into()] },
    ]
}

/// Stored items whose GQL is a seed keep the seed's English name: earlier builds persisted
/// translated titles ("Top 10 nach Grad") and those must not survive a reload.
fn english_seed_names(items: &mut [LibItem]) {
    let seeds = seed_items();
    for it in items.iter_mut() {
        if let Some(seed) = seeds.iter().find(|s| s.gql == it.gql) {
            if it.name != seed.name {
                it.name = seed.name.clone();
                it.tags = seed.tags.clone();
            }
        }
    }
}

pub fn load() -> Vec<LibItem> {
    let Some(w) = web_sys::window() else { return seed_items() };
    let Ok(Some(storage)) = w.local_storage() else { return seed_items() };
    match storage.get_item(STORAGE_KEY) {
        Ok(Some(text)) => match json::parse(&text) {
            Ok(j) => {
                let mut items = j
                .get("items")
                .and_then(|v| v.as_arr())
                .map(|a| {
                    a.iter()
                        .filter_map(|it| {
                            Some(LibItem {
                                name: it.get("name").and_then(|v| v.as_str())?.to_string(),
                                gql: it.get("gql").and_then(|v| v.as_str())?.to_string(),
                                tags: it
                                    .get("tags")
                                    .and_then(|v| v.as_arr())
                                    .map(|t| t.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                                    .unwrap_or_default(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_else(seed_items);
                english_seed_names(&mut items);
                items
            }
            Err(_) => seed_items(),
        },
        _ => {
            let items = seed_items();
            persist(&items);
            items
        }
    }
}

pub fn persist(items: &[LibItem]) {
    if let Some(w) = web_sys::window() {
        if let Ok(Some(storage)) = w.local_storage() {
            let arr = items
                .iter()
                .map(|i| {
                    let tags = i.tags.iter().map(|t| format!("\"{}\"", json::escape(t))).collect::<Vec<_>>().join(",");
                    format!(
                        "{{\"name\":\"{}\",\"gql\":\"{}\",\"tags\":[{tags}]}}",
                        json::escape(&i.name),
                        json::escape(&i.gql)
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            let _ = storage.set_item(STORAGE_KEY, &format!("{{\"items\":[{arr}]}}"));
        }
    }
}

thread_local! {
    /// Only HTML + wiring on first render — otherwise every page switch would wipe the open editor (item 6, Round 3).
    static RENDERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Clears the "render once" flags — after a full DOM rebuild (`crate::app::rerender`) the
/// Library page and the Library pane are empty elements again and must be drawn from scratch.
pub fn reset_wiring() {
    RENDERED.with(|r| r.set(false));
    TAB_WIRED.with(|w| w.set(false));
}

pub fn render_library_page() {
    let Some(page) = document().get_element_by_id("page-library") else { return };
    if RENDERED.with(|r| r.get()) {
        draw_list(&input_val("lib-page-search"), &select_val("lib-page-tag")); // only refresh the list, keep the editor state
        return;
    }
    RENDERED.with(|r| r.set(true));
    let tr = |s: &str| crate::i18n::t(s);
    page.set_inner_html(&format!(
        r#"<div class="card page-card">
             <h2>Query Library</h2>
             <p class="hint">{library_hint}</p>
             <div class="lib-toolbar">
               <input id="lib-page-search" class="db-url" placeholder="{search_placeholder}">
               <select id="lib-page-tag" class="db-url" title="{tag_filter_title}"></select>
               <button id="lib-new" class="btn btn-primary">{new_query}</button>
               <span id="lib-status" class="conn-status"></span>
               <span id="lib-page-count" class="conn-status"></span>
             </div>
             <div class="lib-editor" id="lib-editor" hidden>
               <input id="lib-name" class="db-url" placeholder="{name_placeholder}">
               <input id="lib-tags" class="db-url" placeholder="{tags_placeholder}">
               <textarea id="lib-gql" class="editor" rows="6" placeholder="MATCH (n) RETURN n LIMIT 100"></textarea>
               <div class="lib-toolbar">
                 <button id="lib-save" class="btn btn-primary">{save}</button>
                 <button id="lib-cancel" class="btn">{cancel}</button>
               </div>
             </div>
             <div id="lib-list-page" class="lib-list-page"></div>
           </div>"#,
        search_placeholder = tr("search (name, tag, GQL) …"),
        tag_filter_title = tr("Filter by tag"),
        library_hint = tr("Enter <code>/</code> in the Query editor to search and insert Queries (e.g. <code>/label</code> or <code>/top</code>). Create/edit/delete here."),
        new_query = tr("+ New Query"),
        name_placeholder = tr("Name, e.g. Top 10 by degree"),
        tags_placeholder = tr("Tags (comma-separated)"),
        save = tr("Save"),
        cancel = tr("Cancel"),
    ));
    wire_library();
    draw_list("", "");
}

thread_local! {
    /// Tags currently offered in the filter select — rebuilt only when the set changed, so a
    /// running filter is not reset on every redraw.
    static TAG_CACHE: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn all_tags(items: &[LibItem]) -> Vec<String> {
    let mut tags: Vec<String> = items.iter().flat_map(|i| i.tags.iter().cloned()).collect();
    tags.sort();
    tags.dedup();
    tags
}

fn sync_tag_filter(items: &[LibItem]) {
    let Some(sel_el) = document().get_element_by_id("lib-page-tag") else { return };
    let want = all_tags(items);
    let sel = sel_el.unchecked_into::<web_sys::HtmlSelectElement>();
    let prev = sel.value();
    let changed = TAG_CACHE.with(|c| *c.borrow() != want);
    if !changed {
        return;
    }
    let mut html = format!("<option value=\"\">{}</option>", esc(&crate::i18n::t("all tags")));
    for tag in &want {
        html.push_str(&format!("<option value=\"{}\">{}</option>", esc(tag), esc(tag)));
    }
    sel.set_inner_html(&html);
    if want.contains(&prev) {
        sel.set_value(&prev);
    }
    TAG_CACHE.with(|c| *c.borrow_mut() = want);
}

fn draw_list(filter: &str, tag: &str) {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(list) = document().get_element_by_id("lib-list-page") else { return };
    let items = load();
    sync_tag_filter(&items);
    let f = filter.trim().to_lowercase();
    let mut html = String::new();
    let mut shown = 0usize;
    for (i, it) in items.iter().enumerate() {
        let hay = format!("{} {} {}", it.name, it.tags.join(" "), it.gql).to_lowercase();
        if !f.is_empty() && !hay.contains(&f) {
            continue;
        }
        if !tag.is_empty() && !it.tags.iter().any(|t| t == tag) {
            continue;
        }
        shown += 1;
        let tags = it.tags.join(", ");
        html.push_str(&format!(
            "<div class=\"lib-card\"><div class=\"lib-card-head\"><strong>{}</strong> <span class=\"hint\">{}</span></div>
             <pre class=\"lib-gql\">{}</pre>
             <div class=\"lib-toolbar\">
               <button class=\"btn lib-insert\" data-idx=\"{i}\">{insert_editor}</button>
               <button class=\"btn lib-edit\" data-idx=\"{i}\">{edit}</button>
               <button class=\"btn lib-del\" data-idx=\"{i}\">{delete}</button>
             </div></div>",
            esc(&it.name),
            esc(&tags),
            esc(&it.gql),
            insert_editor = tr("Insert in editor"),
            edit = tr("Edit"),
            delete = tr("Delete"),
        ));
    }
    if shown == 0 && !items.is_empty() {
        html = format!("<p class=\"hint\">{} \"{}\".</p>", tr("No matches for"), esc(filter.trim()));
    }
    list.set_inner_html(&html);
    if let Some(c) = document().get_element_by_id("lib-page-count") {
        c.set_text_content(Some(&format!("{shown}/{}", items.len())));
    }
}

fn lib_status(t: &str) {
    if let Some(e) = document().get_element_by_id("lib-status") {
        e.set_text_content(Some(t));
    }
}

fn input_val(id: &str) -> String {
    document().get_element_by_id(id).and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok()).map(|i| i.value()).unwrap_or_default()
}

/// Tag filter values come from a `<select>`, which is not an `HtmlInputElement`.
fn select_val(id: &str) -> String {
    document().get_element_by_id(id).and_then(|e| e.dyn_into::<web_sys::HtmlSelectElement>().ok()).map(|s| s.value()).unwrap_or_default()
}

fn wire_library() {
    // Round 13: name/tags are app fields — the browser had filled in contact data there
    crate::ui::guard_autofill(&["lib-name", "lib-tags"]);
    // Search + tag filter: only the list is redrawn, the open editor keeps its state
    if let Some(inp) = document().get_element_by_id("lib-page-search") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let v = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
                .map(|i| i.value())
                .unwrap_or_default();
            draw_list(&v, &input_val("lib-page-tag"));
        }) as Box<dyn FnMut(_)>);
        inp.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(sel) = document().get_element_by_id("lib-page-tag") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            draw_list(&input_val("lib-page-search"), &select_val("lib-page-tag"));
        }) as Box<dyn FnMut(_)>);
        sel.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("lib-new") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            if let Some(e) = document().get_element_by_id("lib-editor") {
                e.unchecked_into::<web_sys::HtmlElement>().set_hidden(false);
            }
            for id in ["lib-name", "lib-tags"] {
                if let Some(i) = document().get_element_by_id(id) {
                    i.unchecked_into::<web_sys::HtmlInputElement>().set_value("");
                }
            }
            if let Some(t) = document().get_element_by_id("lib-gql") {
                t.unchecked_into::<web_sys::HtmlTextAreaElement>().set_value("");
            }
            if let Some(t) = document().get_element_by_id("lib-gql") {
                t.set_attribute("data-edit-idx", "").ok();
            }
            lib_status(&crate::i18n::t("new"));
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("lib-save") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let name = input_val("lib-name");
            let tags_raw = input_val("lib-tags");
            let gql = document()
                .get_element_by_id("lib-gql")
                .and_then(|e| e.dyn_into::<web_sys::HtmlTextAreaElement>().ok())
                .map(|t| t.value())
                .unwrap_or_default();
            if name.is_empty() || gql.is_empty() {
                lib_status(&crate::i18n::t("enter name and Query"));
                return;
            }
            let edit_idx = document()
                .get_element_by_id("lib-gql")
                .and_then(|e| e.get_attribute("data-edit-idx"))
                .and_then(|s| s.parse::<usize>().ok());
            let mut items = load();
            let tags: Vec<String> = tags_raw.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
            let item = LibItem { name, gql, tags };
            match edit_idx {
                Some(i) if i < items.len() => items[i] = item,
                _ => items.push(item),
            }
            persist(&items);
            draw_list(&input_val("lib-page-search"), &select_val("lib-page-tag"));
            if let Some(e) = document().get_element_by_id("lib-editor") {
                e.unchecked_into::<web_sys::HtmlElement>().set_hidden(true);
            }
            lib_status(&crate::i18n::t("saved"));
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("lib-cancel") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            if let Some(e) = document().get_element_by_id("lib-editor") {
                e.unchecked_into::<web_sys::HtmlElement>().set_hidden(true);
            }
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(list) = document().get_element_by_id("lib-list-page") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) else { return };
            let cls = t.class_name();
            let Some(idx) = t.get_attribute("data-idx").and_then(|s| s.parse::<usize>().ok()) else { return };
            let mut items = load();
            if items.len() <= idx {
                return;
            }
            if cls.contains("lib-insert") {
                crate::ui::query_view::set_editor_pub(&items[idx].gql);
                crate::ui::pages::show_page("query");
                lib_status(&format!("{}: {}", crate::i18n::t("inserted"), items[idx].name));
            } else if cls.contains("lib-edit") {
                let it = &items[idx];
                if let Some(i) = document().get_element_by_id("lib-name") {
                    i.unchecked_into::<web_sys::HtmlInputElement>().set_value(&it.name);
                }
                if let Some(i) = document().get_element_by_id("lib-tags") {
                    i.unchecked_into::<web_sys::HtmlInputElement>().set_value(&it.tags.join(", "));
                }
                if let Some(ta) = document().get_element_by_id("lib-gql") {
                    let ta = ta.unchecked_into::<web_sys::HtmlTextAreaElement>();
                    ta.set_value(&it.gql);
                    ta.set_attribute("data-edit-idx", &idx.to_string()).ok();
                }
                if let Some(e) = document().get_element_by_id("lib-editor") {
                    e.unchecked_into::<web_sys::HtmlElement>().set_hidden(false);
                }
            } else if cls.contains("lib-del") {
                items.remove(idx);
                persist(&items);
                draw_list(&input_val("lib-page-search"), &select_val("lib-page-tag"));
                lib_status(&crate::i18n::t("deleted"));
            }
        }) as Box<dyn FnMut(_)>);
        list.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
}

/// For the "/" picker in the editor: items as (name, gql).
pub fn items_for_picker() -> Vec<(String, String)> {
    load().into_iter().map(|i| (i.name, i.gql)).collect()
}

// ---------- In-tab view (Round 14) ----------

thread_local! {
    static TAB_WIRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Query Library as a pane in the editor tab (instead of a page switch): search, insert,
/// create, edit, delete — all without leaving the Query page.
pub fn render_library_tab() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(box_el) = document().get_element_by_id("lib-pane-content") else { return };
    box_el.set_inner_html(&format!(
        r#"<div class="lib-tab-bar">
             <input id="lib-tab-search" class="db-url" placeholder="{filter_placeholder}">
             <button class="btn btn-primary" data-lib-action="new">{new_query}</button>
             <span id="lib-tab-status" class="conn-status"></span>
           </div>
           <div id="lib-tab-form" class="lib-editor" hidden>
             <input id="lib-tab-name" class="db-url" placeholder="{name_placeholder}">
             <input id="lib-tab-tags" class="db-url" placeholder="{tags_placeholder}">
             <textarea id="lib-tab-gql" class="editor" rows="4" placeholder="MATCH (n) RETURN n LIMIT 100"></textarea>
             <div class="lib-toolbar">
               <button class="btn btn-primary" data-lib-action="save">{save}</button>
               <button class="btn" data-lib-action="cancel">{cancel}</button>
             </div>
           </div>
           <div id="lib-tab-list"></div>"#,
        filter_placeholder = tr("filter (name, tag, GQL) …"),
        new_query = tr("+ New Query"),
        name_placeholder = tr("Name, e.g. Top 10 by degree"),
        tags_placeholder = tr("Tags (comma-separated)"),
        save = tr("Save"),
        cancel = tr("Cancel"),
    ));
    crate::ui::guard_autofill(&["lib-tab-name", "lib-tab-tags"]);
    draw_tab_list("");
    wire_library_tab();
}

fn tab_status(t: &str) {
    if let Some(e) = document().get_element_by_id("lib-tab-status") {
        e.set_text_content(Some(t));
    }
}

fn draw_tab_list(filter: &str) {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(list) = document().get_element_by_id("lib-tab-list") else { return };
    let f = filter.trim().to_lowercase();
    let items = load();
    let mut html = String::new();
    let mut shown = 0usize;
    for (i, it) in items.iter().enumerate() {
        let hay = format!("{} {} {}", it.name, it.tags.join(" "), it.gql).to_lowercase();
        if !f.is_empty() && !hay.contains(&f) {
            continue;
        }
        shown += 1;
        html.push_str(&format!(
            "<div class=\"lib-card\"><div class=\"lib-card-head\"><strong>{}</strong> <span class=\"hint\">{}</span></div>\
             <pre class=\"lib-gql\">{}</pre>\
             <div class=\"lib-toolbar\">\
               <button class=\"btn\" data-lib-action=\"insert\" data-idx=\"{i}\">{insert_editor}</button>\
               <button class=\"btn\" data-lib-action=\"edit\" data-idx=\"{i}\">{edit}</button>\
               <button class=\"btn\" data-lib-action=\"del\" data-idx=\"{i}\">{delete}</button>\
             </div></div>",
            esc(&it.name),
            esc(&it.tags.join(", ")),
            esc(&it.gql),
            insert_editor = tr("Insert in editor"),
            edit = tr("Edit"),
            delete = tr("Delete"),
        ));
    }
    if shown == 0 {
        html = format!("<p class=\"hint\">{} \"{}\".</p>", crate::i18n::t("No matches for"), esc(filter.trim()));
    }
    list.set_inner_html(&html);
}

fn tab_form_values() -> (String, Vec<String>, String) {
    let get = |id: &str| -> String {
        document()
            .get_element_by_id(id)
            .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
            .map(|e| e.value())
            .unwrap_or_default()
    };
    let gql = document()
        .get_element_by_id("lib-tab-gql")
        .and_then(|e| e.dyn_into::<web_sys::HtmlTextAreaElement>().ok())
        .map(|e| e.value())
        .unwrap_or_default();
    let tags: Vec<String> = get("lib-tab-tags")
        .split(',')
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    (get("lib-tab-name"), tags, gql)
}

fn wire_library_tab() {
    if TAB_WIRED.with(|w| w.replace(true)) {
        return;
    }
    let Some(box_el) = document().get_element_by_id("lib-pane-content") else { return };
    // Search only refilters the list (form state is preserved)
    if let Some(inp) = document().get_element_by_id("lib-tab-search") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let v = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
                .map(|i| i.value())
                .unwrap_or_default();
            draw_tab_list(&v);
        }) as Box<dyn FnMut(_)>);
        inp.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let Some(t) = e.target() else { return };
        let Ok(b) = t.dyn_into::<web_sys::HtmlElement>() else { return };
        let Some(action) = b.get_attribute("data-lib-action") else { return };
        let idx = b.get_attribute("data-idx").and_then(|v| v.parse::<usize>().ok());
        let items = load();
        match action.as_str() {
            "insert" => {
                if let Some(i) = idx {
                    if let Some(it) = items.get(i) {
                        crate::ui::query_view::set_editor_pub(&it.gql);
                        crate::ui::query_view::activate_editor_tab("query");
                        tab_status(&format!("\"{}\" {}", it.name, crate::i18n::t("inserted")));
                    }
                }
            }
            "edit" => {
                if let Some(i) = idx {
                    if let Some(it) = items.get(i) {
                        let hide = |id: &str| document().get_element_by_id(id).map(|e| e.unchecked_into::<web_sys::HtmlElement>());
                        if let Some(f) = document().get_element_by_id("lib-tab-form") {
                            f.set_attribute("data-idx", &i.to_string()).ok();
                            f.unchecked_into::<web_sys::HtmlElement>().set_hidden(false);
                        }
                        if let Some(n) = hide("lib-tab-name") {
                            n.unchecked_into::<web_sys::HtmlInputElement>().set_value(&it.name);
                        }
                        if let Some(tg) = hide("lib-tab-tags") {
                            tg.unchecked_into::<web_sys::HtmlInputElement>().set_value(&it.tags.join(", "));
                        }
                        if let Some(g) = document().get_element_by_id("lib-tab-gql") {
                            g.unchecked_into::<web_sys::HtmlTextAreaElement>().set_value(&it.gql);
                        }
                        tab_status(&crate::i18n::t("editing …"));
                    }
                }
            }
            "del" => {
                if let Some(i) = idx {
                    let mut items2 = items.clone();
                    if i < items2.len() {
                        let it = items2.remove(i);
                        persist(&items2);
                        draw_tab_list("");
                        tab_status(&format!("\"{}\" {}", it.name, crate::i18n::t("deleted")));
                    }
                }
            }
            "new" => {
                if let Some(f) = document().get_element_by_id("lib-tab-form") {
                    f.remove_attribute("data-idx").ok();
                    f.unchecked_into::<web_sys::HtmlElement>().set_hidden(false);
                }
                for id in ["lib-tab-name", "lib-tab-tags", "lib-tab-gql"] {
                    if let Some(e) = document().get_element_by_id(id) {
                        let _ = js_sys::Reflect::set(&e, &JsValue::from_str("value"), &JsValue::from_str(""));
                    }
                }
                tab_status(&crate::i18n::t("new Query …"));
            }
            "save" => {
                let (name, tags, gql) = tab_form_values();
                if name.trim().is_empty() {
                    tab_status(&crate::i18n::t("name missing"));
                    return;
                }
                if gql.trim().is_empty() {
                    tab_status(&crate::i18n::t("Query missing"));
                    return;
                }
                let mut items2 = items.clone();
                let item = LibItem { name: name.trim().to_string(), gql, tags };
                let form_idx = document()
                    .get_element_by_id("lib-tab-form")
                    .and_then(|f| f.get_attribute("data-idx"))
                    .and_then(|v| v.parse::<usize>().ok());
                match form_idx {
                    Some(i) if i < items2.len() => items2[i] = item,
                    _ => items2.push(item),
                }
                persist(&items2);
                draw_tab_list("");
                tab_status(&crate::i18n::t("saved"));
                if let Some(f) = document().get_element_by_id("lib-tab-form") {
                    f.unchecked_into::<web_sys::HtmlElement>().set_hidden(true);
                }
            }
            "cancel" => {
                if let Some(f) = document().get_element_by_id("lib-tab-form") {
                    f.unchecked_into::<web_sys::HtmlElement>().set_hidden(true);
                }
                tab_status("");
            }
            _ => {}
        }
    }) as Box<dyn FnMut(_)>);
    box_el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
}
