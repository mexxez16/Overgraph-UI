//! Appearance page (UX round 2, item 8): Themes — predefined (light/dark), creating/editing/deleting
//! custom themes, uploading/downloading as JSON, applying via :root[data-theme="custom"].
//! Pure logic (sanitize/JSON/CSS) lives host-testable in appearance::themes.

use crate::appearance::{self, themes};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn esc(s: &str) -> String {
    // Round 30 (N5): ONE canonical escaper (escapes & < > " ') — before there were
    // ten copies, two of them without quote escaping (analysis_view, settings_view).
    crate::view::style::esc_html(s)
}

fn status(t: &str) {
    if let Some(e) = document().get_element_by_id("theme-status") {
        e.set_text_content(Some(t));
    }
}

fn tr(s: &str) -> String {
    crate::i18n::t(s)
}

fn load_themes() -> Vec<(String, Vec<(String, String)>)> {
    let w = web_sys::window().unwrap();
    if let Ok(Some(storage)) = w.local_storage() {
        if let Ok(Some(text)) = storage.get_item(themes::STORAGE_KEY) {
            if let Ok(t) = themes::themes_from_json(&text) {
                return t;
            }
        }
    }
    Vec::new()
}

fn save_themes(t: &[(String, Vec<(String, String)>)]) {
    if let Some(w) = web_sys::window() {
        if let Ok(Some(storage)) = w.local_storage() {
            let _ = storage.set_item(themes::STORAGE_KEY, &themes::themes_to_json(t));
        }
    }
}

fn active_theme_name() -> String {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(themes::ACTIVE_KEY).ok().flatten())
        .unwrap_or_default()
}

/// Applies the active custom theme (injects <style id="ogui-custom-theme">) or removes it.
/// Called by settings_view/layout after every Theme switch.
pub fn apply_custom_theme() {
    let doc = match web_sys::window().and_then(|w| w.document()) {
        Some(d) => d,
        None => return,
    };
    let s = appearance::web::load();
    let existing = doc.get_element_by_id("ogui-custom-theme");
    if s.theme != "custom" {
        if let Some(e) = existing {
            e.remove();
        }
        return;
    }
    let name = active_theme_name();
    let themes_list = load_themes();
    let Some((_, vars)) = themes_list.iter().find(|(n, _)| *n == name) else {
        // active Theme missing -> take the first one or remove injection
        if let Some((n, vars)) = themes_list.first() {
            let css = themes::build_custom_css(vars);
            inject_style(&doc, &css);
            if let Ok(Some(storage)) = web_sys::window().unwrap().local_storage() {
                let _ = storage.set_item(themes::ACTIVE_KEY, n);
            }
        } else if let Some(e) = existing {
            e.remove();
        }
        return;
    };
    inject_style(&doc, &themes::build_custom_css(vars));
}

fn inject_style(doc: &web_sys::Document, css: &str) {
    if let Some(e) = doc.get_element_by_id("ogui-custom-theme") {
        e.set_text_content(Some(css));
        return;
    }
    if let Ok(style) = doc.create_element("style") {
        style.set_id("ogui-custom-theme");
        style.set_text_content(Some(css));
        if let Some(body) = doc.body() {
            let _ = body.append_child(&style);
        }
    }
}

pub fn render_appearance() {
    let Some(page) = document().get_element_by_id("page-appearance") else { return };
    let s = appearance::web::load();
    let themes_list = load_themes();
    let active = active_theme_name();

    let mut predefined = String::new();
    for &(id, label) in appearance::PREDEFINED_THEMES {
        let on = if s.theme == id { " active" } else { "" };
        predefined.push_str(&format!(
            "<button class=\"btn theme-predef{on}\" data-theme=\"{id}\">{label}</button>"
        ));
    }
    let custom_on = if s.theme == "custom" { " active" } else { "" };
    predefined.push_str(&format!(
        "<button class=\"btn theme-predef{}\" data-theme=\"custom\">{}</button>",
        custom_on,
        tr("Custom")
    ));

    // Icon style (phase 2, increment 2.4): Glyphen (Rust-SVG, Default) vs Icons (Emoji, Opt-in).
    let mut icon_style_btns = String::new();
    for (id, label) in [("glyphs", tr("Glyphs (SVG)")), ("emoji", tr("Icons (Emoji)"))] {
        let on = if s.icon_style == id { " active" } else { "" };
        icon_style_btns.push_str(&format!(
            "<button class=\"btn icon-style{on}\" data-icon-style=\"{id}\">{}</button>",
            esc(&label)
        ));
    }

    let mut list_html = String::new();
    if themes_list.is_empty() {
        list_html.push_str(&format!("<p class=\"hint\">{}</p>", tr("No custom themes yet — create one below or upload JSON.")));
    }
    for (name, vars) in &themes_list {
        let is_active = s.theme == "custom" && active == *name;
        let swatches: String = vars
            .iter()
            .filter(|(k, _)| *k == "--color-bg-page" || *k == "--color-surface-base" || *k == "--color-ink-primary" || *k == "--color-accent-guava")
            .map(|(_, v)| format!("<span class=\"theme-swatch\" style=\"background:{}\"></span>", esc(v)))
            .collect();
        list_html.push_str(&format!(
            "<div class=\"lib-card theme-card{}\"><div class=\"lib-card-head\"><strong>{}</strong> <span class=\"hint\">{} {}</span> {}</div>
             <div class=\"lib-toolbar\">
               <button class=\"btn th-apply\" data-name=\"{}\">{}</button>
               <button class=\"btn th-edit\" data-name=\"{}\">{}</button>
               <button class=\"btn th-download\" data-name=\"{}\">{}</button>
               <button class=\"btn th-del\" data-name=\"{}\">{}</button>
             </div></div>",
            if is_active { " active" } else { "" },
            esc(name),
            vars.len(),
            tr("variables"),
            swatches,
            esc(name),
            esc(name),
            esc(name),
            esc(name),
            tr("Apply"),
            tr("Edit"),
            tr("Download JSON"),
            tr("Delete"),
        ));
    }

    // Editor: fields from EDITABLE_VARS (labels go through t(), translations in src/i18n.rs)
    let mut fields = String::new();
    for (i, (var, label)) in themes::EDITABLE_VARS.iter().enumerate() {
        fields.push_str(&format!(
            "<label class=\"row\"><span>{} <code>{var}</code></span><input id=\"th-var-{i}\" class=\"db-url th-var\" data-var=\"{var}\" type=\"text\" placeholder=\"#faf8f4\"></label>",
            tr(label)
        ));
    }

    page.set_inner_html(&format!(
        r#"<div class="card page-card">
             <h2>{t_app_title}</h2>
             <p class="hint">{predefined_hint} {custom_themes_hint}
             {active_theme} <strong id="theme-current">{cur}</strong></p>
             <h3>{predefined}</h3>
             <div class="dbs-toolbar">{predefined_html}</div>
             <h3>{icon_style_title}</h3>
             <div class="dbs-toolbar">{icon_style_btns}</div>
             <p class="hint">{icon_style_hint}</p>
             <h3>{own_themes}</h3>
             <div id="theme-list">{list_html}</div>
             <h3>{typography}</h3>
             <div class="settings-group">
               <label class="row"><span>{ui_zoom}</span>
                 <input id="ap-zoom" type="number" min="0.5" max="2.0" step="0.05" value="{ui_zoom_val}"></label>
               <label class="row"><span>{text_size}</span>
                 <input id="ap-text-scale" type="number" min="0.85" max="1.35" step="0.05" value="{text_scale_val}"></label>
               <p class="hint">{typography_hint}</p>
               <div class="row"><button id="ap-typography-save" class="btn btn-primary">{save}</button>
                 <span id="ap-typography-status" class="conn-status"></span></div>
             </div>
             <h3>{theme_editor}</h3>
             <div class="dbs-toolbar">
               <input id="th-name" class="db-url" placeholder="{theme_name}">
               <button id="th-new" class="btn">{new}</button>
               <button id="th-save" class="btn btn-primary">{save}</button>
               <label class="btn" for="th-upload">{upload_json}</label>
               <input id="th-upload" type="file" accept=".json,application/json" hidden>
               <span id="theme-status" class="conn-status"></span>
             </div>
             <div class="settings-group" id="th-editor">{fields}</div>
           </div>"#,
        predefined_hint = tr("Predefined themes or custom themes (CSS variables). Custom themes are stored locally in the browser,"),
        custom_themes_hint = tr("exportable/importable as JSON."),
        active_theme = tr("Active Theme:"),
        predefined = tr("Predefined"),
        t_app_title = tr("Appearance / Themes"),
        predefined_html = predefined,
        icon_style_title = tr("Icon style"),
        icon_style_btns = icon_style_btns,
        icon_style_hint = tr("Glyphs are monochrome SVG icons defined in Rust (default). Icons (Emoji) are the colorful emoji set. The choice applies immediately and is stored with the other settings."),
        own_themes = tr("Own Themes"),
        list_html = list_html,
        typography = tr("Typography"),
        ui_zoom = tr("Zoom (UI, scales the whole interface)"),
        ui_zoom_val = s.zoom,
        text_size = tr("Text size (only the letters, 0.85–1.35)"),
        text_scale_val = s.text_scale,
        typography_hint = tr("Both values are stored with the other Settings and apply immediately."),
        theme_editor = tr("Theme Editor"),
        theme_name = tr("Theme name"),
        new = tr("+ New"),
        save = tr("Save"),
        upload_json = tr("Upload JSON"),
        fields = fields,
        cur = {
            let label = if s.theme == "custom" { format!("custom ({active})") } else { s.theme.clone() };
            esc(&label)
        },
    ));
    wire_appearance();
}

fn download_text(text: &str, filename: &str) {
    let parts = js_sys::Array::new();
    parts.push(&JsValue::from_str(text));
    let Ok(blob) = web_sys::Blob::new_with_str_sequence(&parts) else { return };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else { return };
    let doc = document();
    let Ok(a) = doc.create_element("a") else { return };
    let a = a.unchecked_into::<web_sys::HtmlElement>();
    a.set_attribute("href", &url).ok();
    a.set_attribute("download", filename).ok();
    if let Some(b) = doc.body() {
        let _ = b.append_child(&a);
    }
    a.click();
    a.remove();
    let _ = web_sys::Url::revoke_object_url(&url);
}

fn apply_theme(theme: &str) {
    let mut s = appearance::web::load();
    s.theme = theme.to_string();
    s = s.sanitize();
    appearance::web::save(&s);
    appearance::web::apply(&s);
    apply_custom_theme();
    render_appearance();
}

fn set_active(name: &str) {
    if let Ok(Some(storage)) = web_sys::window().unwrap().local_storage() {
        let _ = storage.set_item(themes::ACTIVE_KEY, name);
    }
}

/// Typography controls of the Appearance page — same Settings fields as Settings → Display.
fn wire_typography() {
    let Some(b) = document().get_element_by_id("ap-typography-save") else { return };
    let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
        let num = |id: &str| -> Option<f64> {
            document()
                .get_element_by_id(id)
                .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
                .and_then(|i| i.value().parse::<f64>().ok())
        };
        let mut s = appearance::web::load();
        if let Some(z) = num("ap-zoom") {
            s.zoom = z;
        }
        if let Some(t) = num("ap-text-scale") {
            s.text_scale = t;
        }
        s = s.sanitize();
        appearance::web::save(&s);
        appearance::web::apply(&s);
        if let Some(e) = document().get_element_by_id("ap-typography-status") {
            e.set_text_content(Some(&crate::i18n::t("Saved.")));
        }
    }) as Box<dyn FnMut(_)>);
    b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
}

fn wire_appearance() {
    wire_typography();
    // Icon style (phase 2, increment 2.4): Glyphen (SVG, default) vs Icons (Emoji, opt-in).
    if let Ok(items) = document().query_selector_all(".icon-style") {
        for i in 0..items.length() {
            let Some(it) = items.item(i) else { continue };
            let it = it.unchecked_into::<web_sys::HtmlElement>();
            let mode = it.get_attribute("data-icon-style").unwrap_or_default();
            let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
                let mut s = appearance::web::load();
                s.icon_style = mode.clone();
                appearance::web::save(&s);
                appearance::web::apply(&s);
                render_appearance();
                status(&format!("{} \"{}\" {}", tr("Icon style"), mode, tr("active")));
            }) as Box<dyn FnMut(_)>);
            it.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
            cb.forget();
        }
    }
    // Predefined
    if let Ok(items) = document().query_selector_all(".theme-predef") {
        for i in 0..items.length() {
            let Some(it) = items.item(i) else { continue };
            let it = it.unchecked_into::<web_sys::HtmlElement>();
            let theme = it.get_attribute("data-theme").unwrap_or_default();
            let cb = Closure::wrap(Box::new(move |_: web_sys::Event| apply_theme(&theme)) as Box<dyn FnMut(_)>);
            it.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
            cb.forget();
        }
    }
    // List (delegation)
    if let Some(list) = document().get_element_by_id("theme-list") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) else { return };
            let Some(name) = t.get_attribute("data-name") else { return };
            let cls = t.class_name();
            let mut list = load_themes();
            if cls.contains("th-apply") {
                set_active(&name);
                apply_theme("custom");
                status(&format!("{} \"{}\" {}", tr("Theme"), name, tr("active")));
            } else if cls.contains("th-edit") {
                if let Some((_, vars)) = list.iter().find(|(n, _)| *n == name) {
                    if let Some(n) = document().get_element_by_id("th-name") {
                        n.unchecked_into::<web_sys::HtmlInputElement>().set_value(&name);
                    }
                    for (i, (var, _)) in themes::EDITABLE_VARS.iter().enumerate() {
                        let v = vars.iter().find(|(k, _)| k == var).map(|(_, v)| v.clone()).unwrap_or_default();
                        if let Some(inp) = document().get_element_by_id(&format!("th-var-{i}")) {
                            inp.unchecked_into::<web_sys::HtmlInputElement>().set_value(&v);
                        }
                    }
                    status(&format!("{} \"{}\" {}", tr("loading"), name, tr("for editing")));
                }
            } else if cls.contains("th-download") {
                if let Some((_, vars)) = list.iter().find(|(n, _)| *n == name) {
                    let json = themes::themes_to_json(&[(name.clone(), vars.clone())]);
                    download_text(&json, &format!("theme-{}.json", name.replace(' ', "_")));
                    status(&tr("Theme exported as JSON"));
                }
            } else if cls.contains("th-del") {
                list.retain(|(n, _)| *n != name);
                save_themes(&list);
                if active_theme_name() == name {
                    if let Ok(Some(storage)) = web_sys::window().unwrap().local_storage() {
                        let _ = storage.remove_item(themes::ACTIVE_KEY);
                    }
                }
                render_appearance();
                status(&format!("{} \"{}\" {}", tr("Theme"), name, tr("deleted")));
            }
        }) as Box<dyn FnMut(_)>);
        list.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // New: clear the editor
    if let Some(b) = document().get_element_by_id("th-new") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            if let Some(n) = document().get_element_by_id("th-name") {
                n.unchecked_into::<web_sys::HtmlInputElement>().set_value("");
            }
            for i in 0..themes::EDITABLE_VARS.len() {
                if let Some(inp) = document().get_element_by_id(&format!("th-var-{i}")) {
                    inp.unchecked_into::<web_sys::HtmlInputElement>().set_value("");
                }
            }
            status(&tr("new theme — enter name + values, then save"));
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Save (upsert by name)
    if let Some(b) = document().get_element_by_id("th-save") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let name = document()
                .get_element_by_id("th-name")
                .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
                .map(|i| i.value().trim().to_string())
                .unwrap_or_default();
            if name.is_empty() {
                status(&tr("Theme name missing"));
                return;
            }
            let mut vars = Vec::new();
            for i in 0..themes::EDITABLE_VARS.len() {
                if let Some(inp) = document().get_element_by_id(&format!("th-var-{i}")) {
                    let inp = inp.unchecked_into::<web_sys::HtmlInputElement>();
                    let var = inp.get_attribute("data-var").unwrap_or_default();
                    let v = inp.value();
                    if !v.trim().is_empty() {
                        vars.push((var, v.trim().to_string()));
                    }
                }
            }
            if vars.is_empty() {
                status(&tr("fill in at least one variable"));
                return;
            }
            let mut list = load_themes();
            match list.iter_mut().find(|(n, _)| *n == name) {
                Some(entry) => entry.1 = vars,
                None => list.push((name.clone(), vars)),
            }
            save_themes(&list);
            set_active(&name);
            render_appearance();
            status(&format!("{} \"{}\" {}", tr("Theme"), name, tr("saved")));
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Upload JSON (one theme or {"themes":[...]})
    if let Some(input) = document().get_element_by_id("th-upload") {
        let input = input.unchecked_into::<web_sys::HtmlInputElement>();
        let input2 = input.clone();
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let input = &input2;
            input.set_value("");
            let Some(files) = input.files() else { return };
            let Some(file) = files.get(0) else { return };
            let reader = match web_sys::FileReader::new() {
                Ok(r) => r,
                Err(_) => return,
            };
            let reader2 = reader.clone();
            let onload = Closure::wrap(Box::new(move |_: web_sys::Event| {
                let Ok(text) = reader2.result() else { return };
                let Some(text) = text.as_string() else { return };
                // accepts {"themes":[...]} or a single theme {...}
                let parsed = themes::themes_from_json(&text).or_else(|_| {
                    // robust: wrap the complete single theme object into a list
                    let wrapped = format!("{{\"themes\":[{text}]}}");
                    themes::themes_from_json(&wrapped)
                });
                match parsed {
                    Ok(new_themes) if !new_themes.is_empty() => {
                        let mut list = load_themes();
                        for (n, vars) in new_themes {
                            match list.iter_mut().find(|(en, _)| *en == n) {
                                Some(entry) => entry.1 = vars,
                                None => list.push((n, vars)),
                            }
                        }
                        save_themes(&list);
                        render_appearance();
                        status(&tr("Theme(s) imported"));
                    }
                    _ => status(&tr("Upload: no valid theme JSON")),
                }
            }) as Box<dyn FnMut(_)>);
            reader.set_onload(Some(onload.as_ref().unchecked_ref()));
            onload.forget();
            let _ = reader.read_as_text(&file);
        }) as Box<dyn FnMut(_)>);
        input.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
}

/// Call at startup (app/layout): inject the custom Theme if active.
pub fn init() {
    apply_custom_theme();
}
