//! Settings page (UX round 2, item 3): central Settings with persistence in localStorage.
//! Field set = appearance::Settings (SSOT) — only rendered/wired here.

use crate::appearance::{self, Settings};

/// Label source string per icon key (translated via tr at render time).
/// (phase 2, increment 2.3)
fn icon_label(key: &str) -> &'static str {
    match key {
        "query" => "Query",
        "schema" => "Schema",
        "analysis" => "Analysis",
        "io" => "Import / Export",
        "library" => "Query Library",
        "dbs" => "Manage DB",
        "settings" => "Settings",
        "appearance" => "Appearance",
        "theme" => "Toggle theme",
        "assistant" => "Assistant",
        "connect" => "Connect",
        "disconnect" => "Disconnect",
        "view" => "View",
        "show" => "Show",
        "chain" => "Chain",
        "flask" => "Analysis (Toolbar)",
        "edit" => "Edit",
        "fullscreen" => "Fullscreen",
        _ => "Icon",
    }
}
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

fn val(id: &str) -> String {
    document()
        .get_element_by_id(id)
        .map(|e| js_sys::Reflect::get(&e, &JsValue::from_str("value")).ok().and_then(|v| v.as_string()).unwrap_or_default())
        .unwrap_or_default()
}
fn checked(id: &str) -> bool {
    document()
        .get_element_by_id(id)
        .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
        .map(|e| e.checked())
        .unwrap_or(false)
}
fn status(t: &str) {
    if let Some(e) = document().get_element_by_id("set-status") {
        e.set_text_content(Some(t));
    }
}

/// Feedback with a class: ok (green) / err (red) — item 4, Round 3.
fn status_ok(t: &str) {
    if let Some(e) = document().get_element_by_id("set-status") {
        e.set_text_content(Some(t));
        e.set_class_name("conn-status ok");
    }
}
fn status_err(t: &str) {
    if let Some(e) = document().get_element_by_id("set-status") {
        e.set_text_content(Some(t));
        e.set_class_name("conn-status err");
    }
}

pub fn render_settings() {
    let Some(page) = document().get_element_by_id("page-settings") else { return };
    let s = appearance::web::load();
    let sel = |cur: &str, v: &str| if cur == v { " selected" } else { "" };
    let tr = |s: &str| crate::i18n::t(s);
    // The assistant state belongs to the dock (assistant::config); this page edits it.
    let acfg = crate::assistant::config::current();
    let profile = crate::assistant::profiles::profile(&acfg.provider)
        .copied()
        .or_else(|| crate::assistant::profiles::profile(crate::assistant::profiles::DEFAULT_ID).copied())
        .unwrap_or(crate::assistant::profiles::PROFILES[0]);
    let mut provider_opts = String::new();
    for p in crate::assistant::profiles::PROFILES.iter() {
        provider_opts.push_str(&format!(
            "<option value=\"{}\"{}>{}</option>",
            esc(p.id),
            sel(&acfg.provider, p.id),
            esc(&tr(p.label))
        ));
    }
    let thinking_opts = if profile.thinking.is_empty() {
        format!("<option value=\"off\">{}</option>", esc(&tr("provider Default")))
    } else {
        let mut o = String::new();
        for lvl in profile.thinking.iter() {
            o.push_str(&format!("<option value=\"{}\"{}>{}</option>", esc(lvl), sel(&acfg.thinking, lvl), esc(&tr(lvl))));
        }
        o
    };
    let mut approval_opts = String::new();
    for a in profile.approvals.iter() {
        approval_opts.push_str(&format!(
            "<option value=\"{}\"{}>{}</option>",
            esc(a.id),
            sel(&acfg.approval, a.id),
            esc(&tr(a.label))
        ));
    }
    // Stored profiles as a table: ID-only was unreadable ("mistral-api, llama-cpp") — the
    // page now shows what was actually remembered and offers load/delete per row.
    let mut profiles_rows = String::new();
    let mut sorted = acfg.profiles.clone();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for (id, p) in &sorted {
        let label = crate::assistant::profiles::profile(id)
            .map(|pr| tr(pr.label))
            .unwrap_or_else(|| id.clone());
        let current = *id == acfg.provider;
        let dash = "—".to_string();
        profiles_rows.push_str(&format!(
            "<tr><td>{} {}</td><td>{}</td><td>{}</td><td>{}</td>\
             <td class=\"row-actions\">\
             <button class=\"btn\" data-a-profile=\"load\" data-id=\"{}\"{}>{}</button>\
             <button class=\"btn\" data-a-profile=\"del\" data-id=\"{}\"{}>{}</button></td></tr>",
            esc(&label),
            if current { "●" } else { "" },
            esc(if p.model.is_empty() { &dash } else { &p.model }),
            esc(if p.base_url.is_empty() { &dash } else { &p.base_url }),
            esc(&if p.api_key.is_empty() {
                tr("no key")
            } else if current && acfg.remember_keys {
                tr("key stored")
            } else {
                tr("key set")
            }),
            esc(id),
            if current { " disabled" } else { "" },
            tr("Load"),
            esc(id),
            if current { " disabled" } else { "" },
            tr("Delete"),
        ));
    }
    let profiles_table = if profiles_rows.is_empty() {
        format!("<p class=\"hint\">{}</p>", tr("none yet — pick a provider, fill in the fields and press Save provider"))
    } else {
        format!(
            "<table class=\"result-table profile-table\"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th></th></tr></thead><tbody>{}</tbody></table>",
            tr("Provider"),
            tr("Model"),
            tr("Address"),
            tr("Key"),
            profiles_rows
        )
    };
    // The address is only meaningful where the provider has one.
    let base_ph = match profile.base_url {
        crate::assistant::profiles::Field::Hidden => tr("not used by this provider"),
        _ => profile.default_base_url.to_string(),
    };
    let key_ph = match profile.api_key {
        crate::assistant::profiles::Field::Hidden => tr("not used by this provider"),
        _ => tr("API key"),
    };
    let a_base = esc(&acfg.base_url);
    let a_key = esc(&acfg.api_key);
    // Vibe CLI is local: no address, no key. Rendering disabled inputs there only invited
    // people to type something that is never used (and stored),
    let hidden_row = |label: String, note: String| {
        format!("<div class=\"row\"><span>{}</span><span class=\"hint\">{}</span></div>", esc(&label), esc(&note))
    };
    let base_row = if matches!(profile.base_url, crate::assistant::profiles::Field::Hidden) {
        hidden_row(
            tr("Base URL"),
            tr("not needed — the CLI runs locally"),
        )
    } else {
        format!(
            "<label class=\"row\"><span>{}</span>\n                   <input id=\"set-a-base\" class=\"db-url\" value=\"{}\" placeholder=\"{}\"></label>",
            esc(&tr("Base URL")),
            esc(&a_base),
            esc(&base_ph)
        )
    };
    let key_row = if matches!(profile.api_key, crate::assistant::profiles::Field::Hidden) {
        hidden_row(tr("API key"), tr("not needed — no API access"))
    } else {
        format!(
            "<label class=\"row\"><span>{}</span>\n                   <input id=\"set-a-key\" type=\"password\" autocomplete=\"off\" class=\"db-url\" value=\"{}\" placeholder=\"{}\"></label>",
            esc(&tr("API key")),
            esc(&a_key),
            esc(&key_ph)
        )
    };
    let sw = format!("{:.0}", s.sidebar_width);
    let fr = format!("{:.0}", s.frac);
    // Theme options from the single registry (appearance::PREDEFINED_THEMES) + "custom".
    let theme_opts = {
        let mut o = String::new();
        for &(id, label) in appearance::PREDEFINED_THEMES {
            o.push_str(&format!("<option value=\"{id}\"{}>{label}</option>", sel(&s.theme, id)));
        }
        o.push_str(&format!("<option value=\"custom\"{}>{}</option>", sel(&s.theme, "custom"), tr("Custom")));
        o
    };
    // Icons (phase 2, increment 2.3): one checkbox per icon key; checked = icon visible.
    let icons_rows = {
        let off: Vec<&str> = s.icons_off.split(',').collect();
        let mut o = String::new();
        // "All" checkbox (phase 2, increment 2.5): checked when no icon is off;
        // the indeterminate state (partial selection) is set in the wiring.
        o.push_str(&format!(
            "<label class=\"row\"><span>{}</span><input id=\"icon-all\" type=\"checkbox\" data-icon-key=\"__all__\"{}></label>",
            esc(&tr("All icons")),
            if s.icons_off.is_empty() { " checked" } else { "" }
        ));
        for key in appearance::ICON_KEYS {
            let checked = if off.contains(key) { "" } else { " checked" };
            o.push_str(&format!(
                "<label class=\"row\"><span>{}</span><input id=\"icon-{key}\" type=\"checkbox\" data-icon-key=\"{key}\"{checked}></label>",
                esc(&tr(icon_label(key)))
            ));
        }
        o
    };
    page.set_inner_html(&format!(
        r#"<div class="card page-card">
             <h2>{title_settings}</h2>
             <p class="hint">{persist_hint}</p>
             <div class="settings-grid">
               <div class="settings-group settings-group-wide">
                 <h3>{assistant_col}</h3>
                 <p class="hint">{assistant_hint}</p>
                 <label class="row"><span>{provider}</span>
                   <select id="set-a-provider">{provider_opts}</select></label>
                 <label class="row"><span>{model}</span>
                   <input id="set-a-model" class="db-url" value="{a_model}" placeholder="{provider_default}"></label>
                 {base_row}
                 {key_row}
                 <label class="row"><span>{thinking}</span>
                   <select id="set-a-thinking">{thinking_opts}</select></label>
                 <label class="row"><span>{approval}</span>
                   <select id="set-a-approval">{approval_opts}</select></label>
                 <label class="row"><span>{max_rounds}</span>
                   <input id="set-a-rounds" type="number" min="1" max="10" step="1" value="{a_rounds}"></label>
                 <label class="row"><span>{remember_keys}</span>
                   <input id="set-a-remember" type="checkbox"{a_remember}></label>
                 <div class="profiles-block">
                   <div class="hint">{stored_profiles}</div>
                   <div id="set-a-profiles">{profiles_table}</div>
                 </div>
                 <div class="row">
                   <button id="set-a-save" class="btn btn-primary">{save_provider}</button>
                   <button id="set-a-forget" class="btn" title="{forget_title}">{forget}</button>
                 </div>
                 <div class="row">
                   <button id="set-test" class="btn" title="{test_title}">{test_assistant}</button>
                 </div>
               </div>
               <div class="settings-group">
                 <h3>{t_graph}</h3>
                 <label class="row"><span>{layout_start}</span>
                   <select id="set-layout">
                     <option value="0"{l0}>{lay_spiral}</option>
                     <option value="1"{l1}>{lay_force}</option>
                     <option value="2"{l2}>{lay_hier}</option>
                   </select></label>
                 <label class="row"><span>{physics_default}</span><input id="set-physics" type="checkbox"{ph}></label>
                 <label class="row"><span>{repulsion}</span>
                   <input id="set-p-rep" type="number" min="0" max="10000" step="100" value="{p_rep}"></label>
                 <label class="row"><span>{spring_len}</span>
                   <input id="set-p-len" type="number" min="10" max="200" step="5" value="{p_len}"></label>
                 <label class="row"><span>{spring_k}</span>
                   <input id="set-p-k" type="number" min="0.01" max="0.3" step="0.01" value="{p_k}"></label>
                 <label class="row"><span>{damping}</span>
                   <input id="set-p-damp" type="number" min="0.5" max="0.99" step="0.01" value="{p_damp}"></label>
                 <label class="row"><span>{labels_start}</span><input id="set-labels" type="checkbox"{lb}></label>
                 <label class="row"><span>{expand_hops}</span>
                   <select id="set-expand-hops">
                     <option value="1"{h1}>{hop1}</option>
                     <option value="2"{h2}>{hop2}</option>
                     <option value="3"{h3}>{hop3}</option>
                   </select></label>
                 <label class="row"><span>{expand_limit}</span>
                   <input id="set-expand-limit" type="number" min="1" max="1000" step="10" value="{e_limit}"></label>
                 <label class="row"><span>{expand_frontier}</span>
                   <input id="set-expand-frontier" type="number" min="1" max="64" step="1" value="{e_front}"></label>
                 <label class="row"><span>{export_default}</span>
                   <select id="set-export">
                     <option value="json"{e0}>JSON</option><option value="csv"{e1}>CSV</option>
                     <option value="gexf"{e2}>GEXF</option><option value="graphml"{e3}>GraphML</option>
                   </select></label>
               </div>
               <div class="settings-group">
                 <h3>{display}</h3>
                 <label class="row"><span>{t_theme}</span>
                   <select id="set-theme">
                     {theme_opts}
                   </select></label>
                 <span class="hint">{own_themes_hint}</span>
                 <label class="row"><span>{contrast}</span>
                   <select id="set-contrast"><option value="normal"{c0}>{t_normal}</option><option value="high"{c1}>{high}</option></select></label>
                 <label class="row"><span>{zoom_ui}</span><input id="set-zoom" type="number" min="0.5" max="2.0" step="0.1" value="{zoom}"></label>
                 <label class="row"><span>{text_size}</span><input id="set-text-scale" type="number" min="0.85" max="1.35" step="0.05" value="{text_scale}"></label>
                 <span class="hint">{text_size_hint}</span>
               </div>
               <div class="settings-group" id="icons-group">
                 <h3>{icons_title}</h3>
                 <span class="hint">{icons_hint}</span>
                 {icons_rows}
               </div>
               <div class="settings-group">
                 <h3>{t_layout}</h3>
                 <label class="row"><span>{sidebar_default_open}</span><input id="set-sidebar" type="checkbox"{sb}></label>
                 <label class="row"><span>{sidebar_width}</span><input id="set-sidebar-width" type="number" min="160" max="480" step="4" value="{sw}"></label>
                 <label class="row"><span>{t_split_lbl}</span>
                   <select id="set-split"><option value="none"{s0}>{none}</option><option value="h"{s1}>{t_horizontal}</option><option value="v"{s2}>{vertical}</option></select></label>
                 <label class="row"><span>{split_fraction}</span><input id="set-frac" type="number" min="10" max="90" step="5" value="{fr}"></label>
               </div>
             </div>
             <div class="dbs-toolbar" style="margin-top:14px">
               <button id="set-save" class="btn btn-primary">{save}</button>
               <button id="set-reset" class="btn">{reset}</button>
               <span id="set-status" class="conn-status"></span>
             </div>
           </div>"#,
        title_settings = tr("Settings"),
        t_graph = tr("Graph"),
        t_theme = tr("Theme"),
        t_normal = tr("normal"),
        t_layout = tr("Layout"),
        t_split_lbl = tr("Split"),
        t_horizontal = tr("horizontal"),
        persist_hint = tr("All settings are stored locally in the browser (localStorage) and survive restarts."),
        assistant_col = tr("Assistant"),
        assistant_hint = tr("One profile per provider: model, address, key, thinking and approval are remembered per provider — switching keeps the other provider's settings."),
        provider = tr("Provider"),
        model = tr("Model"),
        provider_default = tr("(provider Default)"),
        thinking = tr("Thinking"),
        approval = tr("Approval"),
        max_rounds = tr("Max. rounds (1–10)"),
        remember_keys = tr("Store API keys in this browser"),
        stored_profiles = tr("Stored profiles"),
        save_provider = tr("Save provider"),
        forget = tr("Forget profile"),
        forget_title = tr("Remove the stored settings of this provider"),
        layout_start = tr("Layout at start"),
        lay_spiral = tr("Layout: Spiral"),
        lay_force = tr("Layout: Force"),
        lay_hier = tr("Layout: Hierarchical"),
        physics_default = tr("Physics on by default"),
        repulsion = tr("Repulsion"),
        spring_len = tr("Spring length"),
        spring_k = tr("Spring strength"),
        damping = tr("Damping"),
        labels_start = tr("Node labels on"),
        expand_hops = tr("Expand hops (double-click)"),
        hop1 = tr("Expand: 1 Hop"),
        hop2 = tr("Expand: 2 Hops"),
        hop3 = tr("Expand: 3 Hops"),
        expand_limit = tr("Expand: rows per neighbour query"),
        expand_frontier = tr("Expand: frontier nodes per hop"),
        export_default = tr("Export default format"),
        display = tr("Display"),
        own_themes_hint = tr("Create/upload own themes on the \"Appearance\" page."),
        contrast = tr("Contrast"),
        high = tr("high"),
        zoom_ui = tr("Zoom (UI)"),
        text_size = tr("Text size (0.85–1.35)"),
        text_size_hint = tr("Text size scales only the letters; the UI zoom above scales the whole interface."),
        sidebar_default_open = tr("Sidebar open by default"),
        sidebar_width = tr("Sidebar width (px, 160–480)"),
        none = tr("none"),
        vertical = tr("vertical"),
        split_fraction = tr("Split fraction (%, 10–90)"),
        save = tr("Save"),
        test_title = tr("Test connection/assistant (Sidecar + model catalog)"),
        test_assistant = tr("Test Assistant"),
        reset = tr("Reset"),
        provider_opts = provider_opts,
        thinking_opts = thinking_opts,
        approval_opts = approval_opts,
        a_model = esc(&acfg.model),
        base_row = base_row,
        key_row = key_row,
        a_rounds = acfg.max_rounds,
        a_remember = if acfg.remember_keys { " checked" } else { "" },
        profiles_table = profiles_table,
        ph = if s.physics_default { " checked" } else { "" },
        lb = if s.labels_default { " checked" } else { "" },
        l0 = sel(&s.layout_kind.to_string(), "0"),
        l1 = sel(&s.layout_kind.to_string(), "1"),
        l2 = sel(&s.layout_kind.to_string(), "2"),
        h1 = sel(&s.expand_hops.to_string(), "1"),
        h2 = sel(&s.expand_hops.to_string(), "2"),
        h3 = sel(&s.expand_hops.to_string(), "3"),
        p_rep = s.physics_repulsion,
        p_len = s.physics_spring_len,
        p_k = s.physics_spring_k,
        p_damp = s.physics_damping,
        e_limit = s.expand_limit,
        e_front = s.expand_frontier,
        e0 = sel(&s.export_format, "json"),
        e1 = sel(&s.export_format, "csv"),
        e2 = sel(&s.export_format, "gexf"),
        e3 = sel(&s.export_format, "graphml"),
        theme_opts = theme_opts,
        icons_title = tr("Icons"),
        icons_hint = tr("Switch individual icons on or off — the change applies immediately."),
        icons_rows = icons_rows,
        c0 = sel(&s.contrast, "normal"),
        c1 = sel(&s.contrast, "high"),
        zoom = s.zoom,
        text_scale = s.text_scale,
        sb = if s.sidebar_open { " checked" } else { "" },
        sw = sw,
        fr = fr,
        s0 = sel(&s.split, "none"),
        s1 = sel(&s.split, "h"),
        s2 = sel(&s.split, "v"),
    ));
    wire_settings();
}

fn wire_settings() {
    let tr = |s: &str| crate::i18n::t(s);
    // Assistant: provider switch + save. The state stays in assistant::config (one owner);
    // this page only edits it and writes it back through the same path.
    if let Some(sel_el) = document().get_element_by_id("set-a-provider") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let next = val("set-a-provider");
            crate::assistant::config::update(|c| c.switch_provider(&next));
            crate::ui::assistant_view::persist_pub();
            crate::ui::assistant_view::render_dock();
            render_settings();
            status_ok(&crate::i18n::t("Provider switched — its stored settings are active."));
        }) as Box<dyn FnMut(_)>);
        sel_el.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("set-a-save") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let model = val("set-a-model");
            let base = val("set-a-base");
            let key = val("set-a-key");
            let thinking = val("set-a-thinking");
            let approval = val("set-a-approval");
            let rounds: u8 = val("set-a-rounds").parse().unwrap_or(5);
            let remember = checked("set-a-remember");
            crate::assistant::config::update(|c| {
                c.model = model.clone();
                c.base_url = base.clone();
                c.api_key = key.clone();
                c.thinking = thinking.clone();
                c.approval = approval.clone();
                c.max_rounds = rounds;
                c.remember_keys = remember;
                c.remember_profile();
            });
            crate::ui::assistant_view::persist_pub();
            crate::ui::assistant_view::render_dock();
            render_settings();
            status_ok(&tr("Provider settings saved."));
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("set-a-forget") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            crate::assistant::config::update(|c| {
                let id = c.provider.clone();
                c.profiles.retain(|(p, _)| *p != id);
                c.model.clear();
                c.base_url.clear();
                c.api_key.clear();
                c.approval.clear();
                c.thinking = "off".into();
            });
            crate::ui::assistant_view::persist_pub();
            crate::ui::assistant_view::render_dock();
            render_settings();
            status_ok(&tr("Stored profile removed."));
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Stored-profile table: load an old profile into the form, or drop it
    if let Some(box_el) = document().get_element_by_id("set-a-profiles") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) else { return };
            let Some(action) = t.get_attribute("data-a-profile") else { return };
            let Some(id) = t.get_attribute("data-id") else { return };
            match action.as_str() {
                "load" => {
                    crate::assistant::config::update(|c| c.switch_provider(&id));
                    crate::ui::assistant_view::persist_pub();
                    crate::ui::assistant_view::render_dock();
                    render_settings();
                    status_ok(&format!("{} {id}", tr("Profile loaded:")));
                }
                "del" => {
                    crate::assistant::config::update(|c| c.profiles.retain(|(p, _)| *p != id));
                    crate::ui::assistant_view::persist_pub();
                    crate::ui::assistant_view::render_dock();
                    render_settings();
                    status_ok(&format!("{} {id}", tr("Stored profile removed.")));
                }
                _ => {}
            }
        }) as Box<dyn FnMut(_)>);
        box_el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("set-save") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let mut s = appearance::web::load();
            // Assistant fields are deliberately NOT here: they belong to assistant::config and
            // are written only there (otherwise the last saved stale value wins).
            s.physics_default = checked("set-physics");
            s.export_format = val("set-export");
            s.layout_kind = val("set-layout").parse::<u8>().unwrap_or(0).min(2);
            s.labels_default = checked("set-labels");
            s.expand_hops = val("set-expand-hops").parse::<u32>().unwrap_or(1).clamp(1, 3);
            if let Ok(v) = val("set-p-rep").parse::<f64>() {
                s.physics_repulsion = v;
            }
            if let Ok(v) = val("set-p-len").parse::<f64>() {
                s.physics_spring_len = v;
            }
            if let Ok(v) = val("set-p-k").parse::<f64>() {
                s.physics_spring_k = v;
            }
            if let Ok(v) = val("set-p-damp").parse::<f64>() {
                s.physics_damping = v;
            }
            if let Ok(v) = val("set-expand-limit").parse::<u32>() {
                s.expand_limit = v;
            }
            if let Ok(v) = val("set-expand-frontier").parse::<usize>() {
                s.expand_frontier = v;
            }
            if let Ok(v) = val("set-text-scale").parse::<f64>() {
                s.text_scale = v;
            }
            s.theme = val("set-theme");
            s.contrast = val("set-contrast");
            if let Ok(z) = val("set-zoom").parse::<f64>() {
                s.zoom = z;
            }
            s.sidebar_open = checked("set-sidebar");
            if let Ok(w) = val("set-sidebar-width").parse::<f64>() {
                s.sidebar_width = w.clamp(160.0, 480.0);
            }
            s.split = val("set-split");
            if let Ok(f) = val("set-frac").parse::<f64>() {
                s.frac = f.clamp(10.0, 90.0);
            }
            s = s.sanitize();
            appearance::web::save(&s);
            appearance::web::apply(&s);
            crate::ui::layout::apply_split(&s.split, s.frac);
            crate::ui::sidebar::apply_sidebar_width(s.sidebar_width);
            crate::ui::layout::apply_dock(s.assistant_open, s.dock_width);
            crate::ui::appearance_view::apply_custom_theme();
            crate::ui::layout::apply_graph_defaults(&s);
            status_ok(&tr("Saved."));
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // "Test Assistant": CLI provider -> model catalog from the Sidecar, otherwise Sidecar/stats ping
    if let Some(b) = document().get_element_by_id("set-test") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let base = {
                let u = appearance::web::load().db_url;
                if u.is_empty() { appearance::DEFAULT_DB_URL.to_string() } else { u }
            };
            let provider = crate::assistant::config::current().provider;
            status(&tr("testing …"));
            wasm_bindgen_futures::spawn_local(async move {
                let is_cli = provider == "vibe-cli" || provider == "claude-cli";
                let res = if is_cli {
                    crate::db::client::get_assistant_models(&base).await.map(|body| {
                        let Ok(j) = crate::query::json::parse(&body) else { return crate::i18n::t("response not parseable"); };
                        let n = j.get("models").and_then(|m| m.as_arr()).map(|a| a.len()).unwrap_or(0);
                        let active = j.get("active_model").and_then(|m| m.as_str()).unwrap_or("?");
                        format!("{} {n} {}, {}: {active}", crate::i18n::t("OK —"), crate::i18n::t("models in the catalog"), crate::i18n::t("active"))
                    })
                } else {
                    let key = crate::ui::SESSION
                        .with(|sess| sess.borrow().active().map(|h| h.db_key.clone()))
                        .unwrap_or_default();
                    crate::db::client::get_stats(&base, &key).await.map(|body| {
                        let Ok(j) = crate::query::json::parse(&body) else { return crate::i18n::t("response not parseable"); };
                        let n = match j.get("nodes") { Some(crate::query::json::Json::Num(f)) => *f as u64, _ => 0 };
                        format!("{} {}, {n} Nodes", crate::i18n::t("OK —"), crate::i18n::t("Sidecar reachable"))
                    })
                };
                match res {
                    Ok(msg) => status_ok(&msg),
                    Err(e) => status_err(&format!("{}: {e}", crate::i18n::t("Error"))),
                }
            });
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("set-reset") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let s = Settings::default();
            appearance::web::save(&s);
            appearance::web::apply(&s);
            crate::assistant::config::set(crate::assistant::config::AssistantConfig::from_settings(&s));
            crate::ui::assistant_view::render_dock();
            crate::ui::layout::apply_dock(s.assistant_open, s.dock_width);
            crate::ui::appearance_view::apply_custom_theme();
            crate::ui::layout::apply_graph_defaults(&s);
            render_settings();
            status(&tr("Reset."));
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Apply the Theme select live (without saving yet)
    if let Some(sel_el) = document().get_element_by_id("set-theme") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let t = val("set-theme");
            let mut s = appearance::web::load();
            s.theme = t;
            appearance::web::apply(&s);
            crate::ui::appearance_view::apply_custom_theme();
        }) as Box<dyn FnMut(_)>);
        sel_el.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Icons (phase 2, increment 2.3): change bubbles from the checkboxes to the group;
    // rebuild icons_off from all boxes, persist and apply live.
    if let Some(group) = document().get_element_by_id("icons-group") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            // "All" checkbox (increment 2.5): first set all individual boxes to their state.
            if let Some(t) = e.target() {
                let id = js_sys::Reflect::get(&t, &wasm_bindgen::JsValue::from_str("id"))
                    .ok()
                    .and_then(|v| v.as_string())
                    .unwrap_or_default();
                if id == "icon-all" {
                    let checked = js_sys::Reflect::get(&t, &wasm_bindgen::JsValue::from_str("checked"))
                        .ok()
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    for key in appearance::ICON_KEYS {
                        if let Some(el) = document().get_element_by_id(&format!("icon-{key}")) {
                            let _ = js_sys::Reflect::set(
                                &el,
                                &wasm_bindgen::JsValue::from_str("checked"),
                                &wasm_bindgen::JsValue::from_bool(checked),
                            );
                        }
                    }
                }
            }
            let mut off: Vec<&str> = Vec::new();
            for key in appearance::ICON_KEYS {
                if let Some(el) = document().get_element_by_id(&format!("icon-{key}")) {
                    let checked = js_sys::Reflect::get(&el, &wasm_bindgen::JsValue::from_str("checked"))
                        .ok()
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if !checked {
                        off.push(*key);
                    }
                }
            }
            // Follow the "All" box: checked when nothing is off, indeterminate on partial selection.
            if let Some(all) = document().get_element_by_id("icon-all") {
                let n_off = off.len();
                let _ = js_sys::Reflect::set(
                    &all,
                    &wasm_bindgen::JsValue::from_str("checked"),
                    &wasm_bindgen::JsValue::from_bool(n_off == 0),
                );
                let _ = js_sys::Reflect::set(
                    &all,
                    &wasm_bindgen::JsValue::from_str("indeterminate"),
                    &wasm_bindgen::JsValue::from_bool(n_off > 0 && n_off < appearance::ICON_KEYS.len()),
                );
            }
            let mut s = appearance::web::load();
            s.icons_off = off.join(",");
            appearance::web::save(&s);
            appearance::web::apply(&s);
        }) as Box<dyn FnMut(_)>);
        group.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
        // Initial state of the "All" box (indeterminate on partial selection).
        if let Some(all) = document().get_element_by_id("icon-all") {
            let n_off = appearance::web::load().icons_off.split(',').filter(|k| !k.is_empty()).count();
            let _ = js_sys::Reflect::set(
                &all,
                &wasm_bindgen::JsValue::from_str("checked"),
                &wasm_bindgen::JsValue::from_bool(n_off == 0),
            );
            let _ = js_sys::Reflect::set(
                &all,
                &wasm_bindgen::JsValue::from_str("indeterminate"),
                &wasm_bindgen::JsValue::from_bool(n_off > 0 && n_off < appearance::ICON_KEYS.len()),
            );
        }
    }
}
