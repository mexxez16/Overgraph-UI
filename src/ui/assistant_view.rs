//! Overgraph Assistant — chat dock on the right.
//!
//! Built in three layers, each with exactly one job:
//! 1. **State** lives in [`crate::assistant::config`] — provider, model, thinking, mode,
//!    grants, audit. This module only reads it and writes through `config::update`.
//! 2. **Rendering** happens from that state (`render_head`, `render_messages`,
//!    `render_pending`, `render_audit`). No control is patched individually anymore; the
//!    selection is stored as `selected` in the HTML currently being generated.
//! 3. **Wiring** is a single delegation on the dock: one `click`, one `change` and one
//!    `input` listener that dispatch via `id`/`data-act`. A re-render therefore cannot lose
//!    listeners.
//!
//! Tools run where they belong: view and documentation in the browser (in-process
//! via the existing `pub fn`s), database in the Sidecar. The approval is decided by
//! [`crate::assistant::bridge::decide_call`] according to the selected mode; requests are
//! presented as a card in the dock, not as a `confirm()`.

use crate::assistant::bridge::{self, Decision, Facts, Surface};
use crate::assistant::config::{self, AssistantConfig, Mode};
use crate::assistant::profiles;
use crate::assistant::{docs, markdown, prompt, providers, sse};
use crate::db::client;
use crate::query::json::{self, Json};
use std::cell::{Cell, RefCell};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

/// One entry of the conversation. `Raw` keeps the provider message with `tool_calls` unchanged —
/// it must go back verbatim in the next round, otherwise the reference breaks.
#[derive(Clone, Debug)]
enum Msg {
    User(String),
    Assistant(String),
    Tool { id: String, name: String, content: String },
    Raw(String),
}

/// What the Sidecar reports about a provider (models, approval levels, required fields).
#[derive(Clone, Debug, Default)]
struct ProviderInfo {
    id: String,
    models: Vec<(String, String)>,
    thinking: Vec<String>,
    approvals: Vec<(String, String)>,
    models_source: String,
    note: String,
    cli_version: String,
}

fn provider_info(id: &str) -> Option<ProviderInfo> {
    PROVIDERS.with(|p| p.borrow().iter().find(|i| i.id == id).cloned())
}

/// A tool call waiting for the user's decision.
#[derive(Clone, Debug)]
struct Pending {
    id: String,
    name: String,
    args: String,
    risk: String,
}

thread_local! {
    static MESSAGES: RefCell<Vec<Msg>> = const { RefCell::new(Vec::new()) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
    /// Active DB reported by the Sidecar: (project, db).
    // No cache: the database comes from the active tab on every read (`current_db`). A cached
    // copy survived tab switches and kept the Assistant on a database that was no longer open.
    /// Catalogs per provider from `GET /assistant/providers`.
    static PROVIDERS: RefCell<Vec<ProviderInfo>> = const { RefCell::new(Vec::new()) };
    static ROUNDS: Cell<u8> = const { Cell::new(0) };
    static WIRED: Cell<bool> = const { Cell::new(false) };
}

// ---------------------------------------------------------------- DOM helpers

fn document() -> Option<web_sys::Document> {
    web_sys::window().and_then(|w| w.document())
}

fn el(id: &str) -> Option<web_sys::Element> {
    document().and_then(|d| d.get_element_by_id(id))
}

fn val(id: &str) -> String {
    let Some(e) = el(id) else { return String::new() };
    if let Ok(i) = e.clone().dyn_into::<web_sys::HtmlInputElement>() {
        return i.value();
    }
    js_sys::Reflect::get(&e, &JsValue::from_str("value"))
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default()
}

/// HTML escaping for everything that goes from model or database text into markup.
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Sidecar address from the settings (not from an open DB connection — the model choice
/// must not depend on whether a DB is currently open).
fn sidecar() -> String {
    let s = crate::appearance::web::load();
    if s.db_url.is_empty() {
        crate::appearance::DEFAULT_DB_URL.to_string()
    } else {
        s.db_url
    }
}

fn persist() {
    // Every change of the active fields also lands in the profile of the current provider, so a
    // switch back later restores exactly these values (H-4).
    config::update(|c| c.remember_profile());
    let mut s = crate::appearance::web::load();
    config::current().to_settings(&mut s);
    crate::appearance::web::save(&s.sanitize());
}

// ---------------------------------------------------------------- Rendering

/// Rebuilds the dock from scratch. Called once during wiring and on structural changes.
pub fn render_dock() {
    let Some(dock) = el("assistant-dock") else { return };
    let cfg = config::current();
    // The header contains the description *and* the log — both belong to the head, not to the
    // message area. The log is filled after setting the HTML (render_head).
    dock.set_inner_html(&format!(
        r#"<div id="assistant-resize" class="assistant-resize" title="{drag_width}"></div>
           <div class="assistant-head-top">
             <strong>{t_assistant_title}</strong>
             <button id="assistant-close" class="btn" title="{hide}" data-act="close">×</button>
           </div>
           <div id="assistant-head" class="assistant-head"></div>
           <div id="assistant-messages" class="assistant-messages"></div>
           <div id="assistant-pending" class="assistant-pending"></div>
           <div class="assistant-input-row">
             <input id="assistant-input" class="db-url" placeholder="{ask}">
             <button id="assistant-send" class="btn btn-primary" data-act="send">{send}</button>
           </div>"#,
        drag_width = crate::i18n::t("Drag width"),
        hide = crate::i18n::t("Hide assistant"),
        t_assistant_title = crate::i18n::t("Overgraph Assistant"),
        ask = crate::i18n::t("Ask a question …"),
        send = crate::i18n::t("Send"),
    ));
    crate::ui::layout::apply_dock(cfg.open, cfg.dock_width);
    render_head();
    render_messages();
    render_pending();
}

fn option(value: &str, label: &str, current: &str) -> String {
    let sel = if value == current { " selected" } else { "" };
    format!("<option value=\"{}\"{}>{}</option>", esc(value), sel, esc(label))
}

/// Header: all controls are built from state **and** the provider profile.
///
/// "Conditional" here means: whatever the provider does not offer is not shown — thinking only
/// for Vibe, base_url only for the API providers, API key not for CLIs, model list per provider.
fn render_head() {
    let Some(head) = el("assistant-head") else { return };
    let cfg = config::current();
    // Density: `minimal` shows only controls in a single row — no explanatory sentences.
    let minimal = cfg.head == "minimal";
    // Third variant (F-head): the header collapses to its switch, hint and log stay hidden
    let hidden = cfg.head == "hidden";
    let profile = profiles::profile(&cfg.provider)
        .copied()
        .or_else(|| profiles::profile(profiles::DEFAULT_ID).copied())
        .unwrap_or(profiles::PROFILES[0]);
    let info = provider_info(&cfg.provider);
    let extra_models: Vec<(String, String)> = info.as_ref().map(|i| i.models.clone()).unwrap_or_default();
    let thinking_levels: Vec<String> = match info.as_ref().map(|i| i.thinking.clone()) {
        Some(v) if !v.is_empty() => v,
        _ => profile.thinking.iter().map(|t| t.to_string()).collect(),
    };
    let approvals: Vec<(String, String)> = if profile.approvals.is_empty() {
        info.as_ref().map(|i| i.approvals.clone()).unwrap_or_default()
    } else {
        profile.approvals.iter().map(|a| (a.id.to_string(), a.label.to_string())).collect()
    };

    // Model list: static profile list + what the Sidecar delivered (duplicates removed).
    // A profile entry with an empty value IS the provider default — its label replaces the
    // prefix, otherwise "Default" would appear twice in the list (Claude: "Default (recommended)").
    let mut list: Vec<(String, String)> = profile
        .models
        .iter()
        .filter(|m| !m.id.is_empty())
        .map(|m| (m.id.to_string(), m.label.to_string()))
        .collect();
    for (id, label) in extra_models {
        if id.is_empty() || list.iter().any(|(i, _)| *i == id) {
            continue;
        }
        list.push((id, label));
    }
    let default_label = profile
        .models
        .first()
        .filter(|m| m.id.is_empty())
        .map(|m| m.label)
        .unwrap_or("(provider default)");
    let mut models = String::new();
    models.push_str(&option("", default_label, &cfg.model));
    let mut model_known = cfg.model.is_empty();
    for (id, label) in &list {
        if *id == cfg.model {
            model_known = true;
        }
        let text = if label == id { id.clone() } else { format!("{label} ({id})") };
        models.push_str(&option(id, &text, &cfg.model));
    }
    if profile.allows_custom_model() {
        models.push_str(&option("__custom__", &crate::i18n::t("Custom …"), &cfg.model));
    }

    let thinking = if thinking_levels.is_empty() {
        String::new()
    } else {
        let mut t = String::new();
        for l in &thinking_levels {
            t.push_str(&option(l, l, &cfg.thinking));
        }
        format!(
            r#"<div class="assistant-row"><select id="assistant-thinking" class="db-url" title="{}">{t}</select></div>"#,
            crate::i18n::t("Thinking level")
        )
    };

    let mut approval_opts = String::new();
    for (id, label) in &approvals {
        approval_opts.push_str(&option(id, label, &cfg.approval));
    }

    let (db_label, grant_btns) = match current_db() {
        Some((p, d)) => {
            let access = config::access(&p, &d);
            let mut btns = String::new();
            // Two levels: read and edit are separate doors. Only what is still missing is
            // offered — otherwise "allow read" would appear next to an existing read grant.
            let tr = |s: &str| crate::i18n::t(s);
            let (read_label, write_label) = if minimal {
                (tr("Read"), tr("Edit"))
            } else {
                (tr("Allow DB access: Read"), tr("Allow DB access: Edit"))
            };
            if access.is_none() {
                btns.push_str(&format!(
                    r#"<button class="btn" data-act="grant" title="{}">{read_label}</button>"#,
                    tr("The assistant may read this DB")
                ));
            }
            if access != Some(config::Access::Write) {
                btns.push_str(&format!(
                    r#"<button class="btn" data-act="grant-write" title="{}">{write_label}</button>"#,
                    tr("The assistant may read and modify this DB")
                ));
            }
            if access.is_some() {
                btns.push_str(&format!(r#"<button class="btn" data-act="revoke">{}</button>"#, tr("Revoke")));
            }
            let label = if minimal {
                format!("<code>{}/{}</code>", esc(&p), esc(&d))
            } else {
                let state = match access {
                    None => tr("no grant"),
                    Some(config::Access::Read) => tr("grant: read"),
                    Some(config::Access::Write) => tr("grant: read and write"),
                };
                format!("DB <code>{}/{}</code> · {}", esc(&p), esc(&d), esc(&state))
            };
            (label, btns)
        }
        None => (crate::i18n::t("DB: no selection"), String::new()),
    };

    // Hint line: what the mode means and what the provider reports.
    let mut hint = format!("{} · {}", esc(&cfg.approval), esc(&approval_hint(&cfg.provider, &cfg.approval)));
    if let Some(i) = &info {
        if !i.cli_version.is_empty() {
            hint.push_str(&format!(" · CLI {} ", esc(&i.cli_version)));
        }
        if !i.note.is_empty() {
            hint.push_str(&format!(" · {}", esc(&i.note)));
        }
        if !i.models_source.is_empty() && i.models_source != "static" {
            hint.push_str(&format!(" · {}: {}", crate::i18n::t("Models"), esc(&i.models_source)));
        }
    }
    if !cfg.mode.id().eq(cfg.approval.as_str()) && !profile.cli {
        hint.push_str(&format!(" ({}: {})", crate::i18n::t("tool gate"), cfg.mode.id()));
    }

    let custom_row = if profile.allows_custom_model() && !model_known {
        format!(
            r#"<div class="assistant-row"><input id="assistant-model-custom" class="db-url" placeholder="{}" value="{}"></div>"#,
            crate::i18n::t("Model (free)"),
            esc(&cfg.model)
        )
    } else {
        String::new()
    };

    // Credential fields only where the provider needs them.
    let mut cred = String::new();
    if profile.base_url.shown() {
        cred.push_str(&format!(
            r#"<input id="assistant-baseurl" class="db-url" autocomplete="off" placeholder="base_url{}" value="{}">"#,
            if profile.base_url == profiles::Field::Required {
                format!(" ({})", crate::i18n::t("required"))
            } else {
                String::new()
            },
            esc(&cfg.base_url)
        ));
    }
    if profile.api_key.shown() {
        let suffix = if profile.api_key == profiles::Field::Required {
            format!(" ({})", crate::i18n::t("required, this session only"))
        } else {
            format!(" ({})", crate::i18n::t("optional"))
        };
        cred.push_str(&format!(
            r#"<input id="assistant-apikey" class="db-url" type="password" autocomplete="off" placeholder="API-Key{suffix}" value="{}">"#,
            esc(&cfg.api_key)
        ));
    }
    let cred_row = if cred.is_empty() {
        String::new()
    } else {
        format!(r#"<div class="assistant-row cred-field">{cred}</div>"#)
    };

    // The log belongs in the head: state survives a re-render (open/closed).
    let audit_open = el("assistant-audit").map(|d| d.has_attribute("open")).unwrap_or(false);
    let audit = format!(
        r#"<details id="assistant-audit" class="assistant-audit"{}><summary>{}</summary><div id="assistant-audit-body"></div></details>"#,
        if audit_open { " open" } else { "" },
        crate::i18n::t("Log")
    );

    let (next_label, next_title) = match crate::assistant::config::toggle_head(&cfg.head) {
        "minimal" => ("Minimal", "Minimal (controls only)"),
        "hidden" => ("Hidden", "Hidden (only the switch)"),
        _ => ("Default", "Default (with descriptions)"),
    };
    let toggle_title = format!("{}: {}", crate::i18n::t("Toggle header"), crate::i18n::t(next_title));
    let approval_title = format!(
        "{} ({})",
        crate::i18n::t("Approval level"),
        crate::i18n::t(profile.label)
    );
    // Everything below the switch row. The `hidden` variant keeps only the switch, so the header
    // can be collapsed to one line without losing the way back.
    let rest = if hidden {
        String::new()
    } else {
        format!(
            r#"<div class="assistant-row">
             <select id="assistant-approval" class="db-url" title="{approval_title}">{approvals}</select>
           </div>
           <div class="assistant-row">
             <select id="assistant-model" class="db-url" title="{model_title}">{models}</select>
           </div>
           {thinking}
           {custom_row}
           {cred_row}
           <div class="assistant-row assistant-db-row"><span id="assistant-db">{db_label}</span>{grant_btns}</div>
           <div class="assistant-row assistant-hint" id="assistant-mode-hint">{hint}</div>
           {audit}"#,
            approval_title = approval_title,
            approvals = approval_opts,
            model_title = crate::i18n::t("Model"),
            models = models,
            thinking = thinking,
            custom_row = custom_row,
            cred_row = cred_row,
            db_label = db_label,
            grant_btns = grant_btns,
            hint = hint,
            audit = audit
        )
    };
    head.set_inner_html(&format!(
        r#"<div class="assistant-row assistant-head-tools">
             <select id="assistant-provider" class="db-url" title="{provider_title}">{providers}</select>
             <button id="assistant-head-toggle" class="btn head-toggle" data-act="head-toggle" title="{toggle_title}">{next_label}</button>
           </div>
           {rest}"#,
        provider_title = crate::i18n::t("Provider"),
        toggle_title = toggle_title,
        providers = {
            let mut p = String::new();
            for prof in profiles::PROFILES.iter() {
                p.push_str(&option(prof.id, &crate::i18n::t(prof.label), &cfg.provider));
            }
            p
        },
        next_label = crate::i18n::t(next_label),
        rest = rest,
    ));
    // Class names on the container instead of the inner HTML — the CSS hangs on them.
    head.set_class_name(&match cfg.head.as_str() {
        "minimal" => "assistant-head assistant-head-minimal".to_string(),
        "hidden" => "assistant-head assistant-head-hidden".to_string(),
        _ => "assistant-head".to_string(),
    });
    render_audit();
    crate::ui::guard_autofill(&["assistant-baseurl", "assistant-apikey"]);
}

/// What the selected level means for this provider.
fn approval_hint(provider: &str, approval: &str) -> String {
    let tr = |s: &str| crate::i18n::t(s);
    match profiles::profile(provider).and_then(|p| p.approval(approval)) {
        Some(a) => match a.gate {
            Mode::Ask => tr("every tool call is presented for approval"),
            Mode::AcceptEdits => tr("read and view run, changes ask"),
            Mode::SmartApprove => tr("uncritical calls run, risky ones ask"),
            Mode::AutoApprove => tr("everything runs except destructive calls"),
        },
        None => tr("unknown level"),
    }
}

fn messages_html() -> String {
    let tr = |s: &str| crate::i18n::t(s);
    let mut html = String::new();
    MESSAGES.with(|m| {
        for msg in m.borrow().iter() {
            match msg {
                Msg::User(t) => html.push_str(&format!(
                    "<div class=\"assistant-msg msg-user\"><div class=\"msg-role\">{}</div><div class=\"msg-body\">{}</div></div>",
                    tr("You"),
                    markdown::sanitize(t)
                )),
                Msg::Assistant(t) => {
                    html.push_str(&format!(
                        "<div class=\"assistant-msg msg-assistant\"><div class=\"msg-role\">{}</div><div class=\"msg-body\">{}</div>",
                        tr("Assistant"),
                        markdown::sanitize(t)
                    ));
                    if let Some(gql) = extract_gql_fence(t) {
                        html.push_str(&format!(
                            "<button class=\"btn msg-gql\" data-act=\"to-editor\" data-gql=\"{}\">{}</button>",
                            esc(&gql),
                            tr("Use query in editor")
                        ));
                    }
                    html.push_str("</div>");
                }
                Msg::Tool { name, content, .. } => html.push_str(&format!(
                    "<div class=\"assistant-msg msg-tool\"><div class=\"msg-role\">{} · {}</div><div class=\"msg-body\">{}</div></div>",
                    tr("Tool"),
                    esc(name),
                    esc(&preview(content, 400))
                )),
                Msg::Raw(_) => {}
            }
        }
    });
    if html.is_empty() {
        html.push_str(&format!(
            "<div class=\"assistant-hint\">{}</div>",
            tr("Ask about queries, labels and edges. Tool calls are listed in the log.")
        ));
    }
    html
}

fn render_messages() {
    let Some(list) = el("assistant-messages") else { return };
    list.set_inner_html(&messages_html());
    list.set_scroll_top(list.scroll_height());
}

fn render_pending() {
    let Some(host) = el("assistant-pending") else { return };
    let p = PENDING.with(|p| p.borrow().clone());
    let Some(p) = p else {
        host.set_inner_html("");
        return;
    };
    host.set_inner_html(&format!(
        r#"<div class="assistant-approval">
             <div class="approval-head">{} · <code>{}</code> <span class="approval-risk">{}</span></div>
             <pre class="approval-args">{}</pre>
             <button class="btn btn-primary" data-act="approve">{}</button>
             <button class="btn" data-act="deny">{}</button>
           </div>"#,
        crate::i18n::t("Approval"),
        esc(&p.name),
        esc(&p.risk),
        esc(&preview(&p.args, 400)),
        crate::i18n::t("Run"),
        crate::i18n::t("Deny")
    ));
}

fn render_audit() {
    let Some(body) = el("assistant-audit-body") else { return };
    let entries = config::audit_snapshot();
    if entries.is_empty() {
        body.set_inner_html(&format!(
            "<div class=\"assistant-hint\">{}</div>",
            crate::i18n::t("no calls yet")
        ));
        return;
    }
    let mut html = String::from("<ol class=\"audit-list\">");
    for e in entries.iter().rev().take(40) {
        html.push_str(&format!(
            "<li><code>{}</code> <span class=\"audit-decision\">{}</span> {} <span class=\"audit-out\">{}</span></li>",
            esc(&e.tool),
            esc(&e.decision),
            esc(&e.args),
            esc(&e.outcome)
        ));
    }
    html.push_str(&format!(
        "</ol><button class=\"btn\" data-act=\"audit-clear\">{}</button>",
        crate::i18n::t("Clear log")
    ));
    body.set_inner_html(&html);
}

fn preview(s: &str, max: usize) -> String {
    let one = s.replace('\n', " ");
    if one.chars().count() > max {
        format!("{}…", one.chars().take(max).collect::<String>())
    } else {
        one
    }
}

// ---------------------------------------------------------------- Wiring

/// Once: delegation on the dock + initial fill.
pub fn wire() {
    if WIRED.with(|w| w.replace(true)) {
        // Second call (e.g. after a page change): only re-render, do not wire twice.
        render_dock();
        return;
    }
    config::set(AssistantConfig::from_settings(&crate::appearance::web::load()));

    if let Some(dock) = el("assistant-dock") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
            if let Some(act) = t.get_attribute("data-act") {
                on_action(&act, &t);
            }
        }) as Box<dyn FnMut(_)>);
        dock.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();

        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
            on_change(&t.id());
        }) as Box<dyn FnMut(_)>);
        dock.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();

        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
            on_input(&t.id());
        }) as Box<dyn FnMut(_)>);
        dock.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // collapse/expand the assistant (the button sits in the topbar, not in the dock)
    if let Some(btn) = el("assistant-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let open = !config::current().open;
            config::update(|c| c.open = open);
            persist();
            crate::ui::layout::apply_dock(open, config::current().dock_width);
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // drag the width; on release store it in the state (and from there into the settings)
    install_resize();

    // Enter in the input field sends, Shift+Enter adds a line
    if let Some(input) = el("assistant-input") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::KeyboardEvent| {
            let key = js_sys::Reflect::get(e.as_ref(), &JsValue::from_str("key"))
                .ok()
                .and_then(|v| v.as_string())
                .unwrap_or_default();
            if key == "Enter" && !e.shift_key() {
                e.prevent_default();
                send();
            }
        }) as Box<dyn FnMut(_)>);
        input.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    render_dock();
    refresh_db();
    load_providers();

    // deep links: ?assistant=1 opens, ?assistantdemo=1 sends a demo question
    let qstr = web_sys::window().map(|w| w.location().search().unwrap_or_default()).unwrap_or_default();
    let params = web_sys::UrlSearchParams::new_with_str(&qstr).ok();
    let open = params.as_ref().and_then(|p| p.get("assistant")).as_deref() == Some("1")
        || params.as_ref().and_then(|p| p.get("assistantdemo")).as_deref() == Some("1");
    if open {
        config::update(|c| c.open = true);
        persist();
        crate::ui::layout::apply_dock(true, config::current().dock_width);
    }
    if params.as_ref().and_then(|p| p.get("assistantdemo")).as_deref() == Some("1") {
        config::update(|c| {
            c.provider = "vibe-cli".into();
            c.model.clear();
        });
        persist();
        render_head();
        if let Some(inp) = el("assistant-input").and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok()) {
            inp.set_value("Which node labels does the database have? Answer in one line.");
        }
        send();
    }
}

thread_local! {
    /// Dock drag state — module-level so the window listeners (installed once) and the handler on
    /// the current dock share it across `render_dock` and a full re-render.
    static DOCK_DRAG: Cell<bool> = const { Cell::new(false) };
    static DOCK_W: Cell<f64> = const { Cell::new(crate::appearance::DOCK_DEFAULT_W) };
    static RESIZE_WIN_WIRED: Cell<bool> = const { Cell::new(false) };
}

/// Width drag of the Assistant dock (F2).
///
/// The handle lives inside the dock and is recreated by every `render_dock`, so the mouse-down is
/// wired as a delegation on the dock (once per dock element), while the window listeners are
/// installed exactly once — no listener pile-up, no dead handle after a re-render.
fn install_resize() {
    let Some(dock) = el("assistant-dock") else { return };
    if dock.get_attribute("data-resize-wired").is_none() {
        dock.set_attribute("data-resize-wired", "1").ok();
        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            let is_handle = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                .and_then(|t| t.closest(".assistant-resize").ok().flatten())
                .is_some();
            if !is_handle {
                return;
            }
            DOCK_DRAG.with(|d| d.set(true));
            DOCK_W.with(|w| {
                w.set((e.client_x() as f64).clamp(crate::appearance::DOCK_MIN_W, crate::appearance::DOCK_MAX_W))
            });
            e.prevent_default();
        }) as Box<dyn FnMut(_)>);
        dock.add_event_listener_with_callback("mousedown", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if RESIZE_WIN_WIRED.with(|w| w.replace(true)) {
        return;
    }
    let Some(win) = web_sys::window() else { return };
    let win2 = win.clone();
    let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
        if DOCK_DRAG.with(|d| d.get()) {
            let inner = win2.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1200.0);
            let w = (inner - e.client_x() as f64).clamp(crate::appearance::DOCK_MIN_W, crate::appearance::DOCK_MAX_W);
            DOCK_W.with(|x| x.set(w));
            crate::ui::layout::apply_dock(true, w);
        }
    }) as Box<dyn FnMut(_)>);
    win.add_event_listener_with_callback("mousemove", cb.as_ref().unchecked_ref()).ok();
    cb.forget();

    let cb = Closure::wrap(Box::new(move |_: web_sys::MouseEvent| {
        if DOCK_DRAG.with(|d| d.replace(false)) {
            let w = DOCK_W.with(|x| x.get());
            config::update(|c| c.dock_width = w);
            persist();
        }
    }) as Box<dyn FnMut(_)>);
    win.add_event_listener_with_callback("mouseup", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
}

/// Persists the assistant state (used by the Settings page, which edits the same state).
pub fn persist_pub() {
    persist();
}

/// Clears the "wire once" flags — a rebuilt DOM (`crate::app::rerender`) brings a fresh dock,
/// and without the reset no click, change or input in it would reach a handler.
pub fn reset_wiring() {
    // Only the click/change/input delegation on the dock — the resize wiring is guarded by an
    // attribute on the dock element and by the window-listeners flag, so it cannot pile up.
    WIRED.with(|w| w.set(false));
}

fn on_action(act: &str, t: &web_sys::Element) {
    match act {
        "close" => {
            config::update(|c| c.open = false);
            persist();
            crate::ui::layout::apply_dock(false, config::current().dock_width);
        }
        "send" => send(),
        "head-toggle" => {
            config::update(|c| c.head = config::toggle_head(&c.head).to_string());
            persist();
            render_head();
        }
        "grant" => {
            if let Some((p, d)) = current_db() {
                config::grant(&p, &d, config::Access::Read);
                render_head();
            }
        }
        "grant-write" => {
            if let Some((p, d)) = current_db() {
                config::grant(&p, &d, config::Access::Write);
                render_head();
            }
        }
        "revoke" => {
            if let Some((p, d)) = current_db() {
                config::revoke(&p, &d);
                render_head();
            }
        }
        "approve" => approve(),
        "deny" => deny(),
        "audit-clear" => {
            config::audit_clear();
            render_audit();
        }
        "to-editor" => {
            if let Some(gql) = t.get_attribute("data-gql") {
                crate::ui::query_view::set_editor_pub(&gql);
                if let Some(tab) = document()
                    .and_then(|d| d.query_selector(".editor-tabs .tab[data-tab=\"query\"]").ok().flatten())
                {
                    tab.unchecked_into::<web_sys::HtmlElement>().click();
                }
            }
        }
        _ => {}
    }
}

fn on_change(id: &str) {
    match id {
        "assistant-provider" => {
            let next = val("assistant-provider");
            // Switching takes over the stored profile of the new provider (model, address, key,
            // thinking, approval) or its defaults — no retyping when several APIs are in use.
            config::update(|c| c.switch_provider(&next));
            persist();
            render_head();
            load_providers();
        }
        "assistant-approval" => {
            config::update(|c| c.approval = val("assistant-approval"));
            persist();
            render_head();
        }
        "assistant-model" => {
            let pick = val("assistant-model");
            if pick == "__custom__" {
                render_head();
                if let Some(i) = el("assistant-model-custom").and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok()) {
                    i.focus().ok();
                }
                return;
            }
            config::update(|c| c.model = pick);
            persist();
            render_head();
        }
        "assistant-thinking" => {
            config::update(|c| c.thinking = val("assistant-thinking"));
            persist();
        }
        _ => {}
    }
}

fn on_input(id: &str) {
    match id {
        "assistant-model-custom" => {
            config::update(|c| c.model = val("assistant-model-custom"));
            persist();
        }
        "assistant-baseurl" => {
            config::update(|c| c.base_url = val("assistant-baseurl"));
            persist();
            // The model list of an OpenAI-compatible endpoint hangs on this address.
            load_providers();
        }
        "assistant-apikey" => {
            config::update(|c| c.api_key = val("assistant-apikey"));
            // The key stays in the session: `persist` does not write it (see Settings::to_json).
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- Loading data

/// The database the Assistant works on: the one of the active tab. Every request carries it
/// as `X-OG-Db`, so there is no process-wide "current" to ask the Sidecar about — and nothing
/// to go stale when a tab is closed or another database is opened.
fn current_db() -> Option<(String, String)> {
    let key = crate::ui::SESSION.with(|s| {
        s.borrow().active().map(|h| h.db_key.trim_matches('/').to_string())
    })?;
    if key.is_empty() {
        return None;
    }
    Some(match key.rsplit_once('/') {
        // `projekt/db`; deeper keys keep their group levels in the project part.
        Some((p, d)) => (p.to_string(), d.to_string()),
        None => (String::new(), key),
    })
}

/// Re-render the head (the DB label and the grant buttons follow the active tab).
fn refresh_db() {
    render_head();
}

/// Provider catalogs from the Sidecar: models, approval levels, thinking, required fields.
/// One request for all four — the header needs them together.
fn load_providers() {
    let base = sidecar();
    let cfg = config::current();
    let url = if cfg.base_url.is_empty() {
        "/assistant/providers".to_string()
    } else {
        format!("/assistant/providers?base_url={}", urlencode(&cfg.base_url))
    };
    spawn_local(async move {
        let Ok(body) = client::get(&base, &url).await else { return };
        let Ok(j) = json::parse(&body) else { return };
        let Some(arr) = j.get("providers").and_then(|p| p.as_arr()) else { return };
        let mut list: Vec<ProviderInfo> = Vec::new();
        for p in arr {
            let txt = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let pairs = |k: &str| -> Vec<(String, String)> {
                p.get(k)
                    .and_then(|v| v.as_arr())
                    .map(|a| {
                        a.iter()
                            .filter_map(|m| {
                                let id = m.get("id").and_then(|v| v.as_str())?.to_string();
                                let label = m.get("label").and_then(|v| v.as_str()).unwrap_or(&id).to_string();
                                Some((id, label))
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let strs = |k: &str| -> Vec<String> {
                p.get(k)
                    .and_then(|v| v.as_arr())
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default()
            };
            list.push(ProviderInfo {
                id: txt("id"),
                models: pairs("models"),
                thinking: strs("thinking"),
                approvals: pairs("approvals"),
                models_source: txt("models_source"),
                note: txt("note"),
                cli_version: txt("cli_version"),
            });
        }
        PROVIDERS.with(|p| *p.borrow_mut() = list);
        render_head();
    });
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

// ---------------------------------------------------------------- Sending

fn set_busy(on: bool) {
    BUSY.with(|b| b.set(on));
    if let Some(btn) = el("assistant-send") {
        if on {
            btn.set_attribute("disabled", "").ok();
        } else {
            btn.remove_attribute("disabled").ok();
        }
    }
}

fn send() {
    if BUSY.with(|b| b.get()) {
        return;
    }
    let text = val("assistant-input").trim().to_string();
    if text.is_empty() {
        return;
    }
    if let Some(inp) = el("assistant-input").and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok()) {
        inp.set_value("");
    }
    MESSAGES.with(|m| m.borrow_mut().push(Msg::User(text)));
    render_messages();
    ROUNDS.with(|r| r.set(0));
    set_busy(true);
    spawn_local(run());
}

/// Send one message through the tool loop as long as rounds remain.
async fn run() {
    let cfg = config::current();
    let max = cfg.max_rounds.max(1) as u32;

    // CLI provider: one call, no tools — the prompt says so too.
    let provider = match cfg.provider() {
        Ok(p) => p,
        Err(e) => return finish_err(e),
    };
    if provider.is_cli() {
        let res = chat_cli(&cfg).await;
        match res {
            Ok(t) => MESSAGES.with(|m| m.borrow_mut().push(Msg::Assistant(t))),
            Err(e) => MESSAGES.with(|m| m.borrow_mut().push(Msg::Assistant(format!("**{}:** {e}", crate::i18n::t("Error"))))),
        }
        return finish();
    }

    while ROUNDS.with(|r| r.get()) < max as u8 {
        ROUNDS.with(|r| r.set(r.get() + 1));
        match tick(&cfg).await {
            Step::Done => break,
            Step::Next => continue,
            Step::Awaiting => return, // busy stays off, the card is there
            Step::Fail(e) => {
                MESSAGES.with(|m| m.borrow_mut().push(Msg::Assistant(format!("**{}:** {e}", crate::i18n::t("Error")))));
                break;
            }
        }
    }
    finish();
}

enum Step {
    Done,
    Next,
    Awaiting,
    Fail(String),
}

fn finish() {
    set_busy(false);
    render_messages();
    render_pending();
    render_audit();
    refresh_db();
}

fn finish_err(e: String) {
    MESSAGES.with(|m| m.borrow_mut().push(Msg::Assistant(format!("**{}:** {e}", crate::i18n::t("Error")))));
    finish();
}

/// One round: request, response, tool calls.
async fn tick(cfg: &AssistantConfig) -> Step {
    let provider = match cfg.provider() {
        Ok(p) => p,
        Err(e) => return Step::Fail(e),
    };
    let body = match providers::chat_request_json(&provider, &conversation_json(cfg), &bridge::schema_json()) {
        Ok(b) => b,
        Err(e) => return Step::Fail(e),
    };
    let endpoint = match providers::chat_endpoint(&provider) {
        Ok(e) => e,
        Err(e) => return Step::Fail(e),
    };
    let resp = match api_post(&endpoint, &cfg.api_key, &body, 120_000).await {
        Ok(r) => r,
        Err(e) => return Step::Fail(e),
    };
    let j = match json::parse(&resp) {
        Ok(j) => j,
        Err(e) => return Step::Fail(format!("{}: {e}", crate::i18n::t("provider response not parseable"))),
    };
    if let Some(err) = j.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()) {
        return Step::Fail(format!("{}: {err}", crate::i18n::t("Provider error")));
    }
    let Some(msg) = j
        .get("choices")
        .and_then(|c| c.as_arr())
        .and_then(|c| c.first())
        .and_then(|c| c.get("message"))
    else {
        return Step::Fail(crate::i18n::t("no choices in the provider response"));
    };
    let content = msg.get("content").and_then(|c| c.as_str()).unwrap_or("").trim().to_string();
    let calls: Vec<Json> = msg
        .get("tool_calls")
        .and_then(|t| t.as_arr())
        .map(|a| a.to_vec())
        .unwrap_or_default();

    if !content.is_empty() {
        MESSAGES.with(|m| m.borrow_mut().push(Msg::Assistant(content)));
        render_messages();
    }
    if calls.is_empty() {
        return Step::Done;
    }
    // The assistant message with the calls must go into the next round verbatim.
    MESSAGES.with(|m| m.borrow_mut().push(Msg::Raw(crate::assistant::write_json(msg))));

    for call in calls.iter().take(config::MAX_CALLS_PER_ROUND) {
        let name = call
            .get("function")
            .and_then(|f| f.get("name"))
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        let args = call
            .get("function")
            .and_then(|f| f.get("arguments"))
            .and_then(|a| a.as_str())
            .unwrap_or("{}")
            .to_string();
        let id = call.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();

        let parsed = json::parse(&args).unwrap_or(Json::Null);
        if let Err(e) = bridge::validate(&name, &parsed) {
            push_tool(&id, &name, &e);
            config::audit_push(&name, &args, "error", &e);
            continue;
        }
        let risk = bridge::risk_of(&name, &parsed);
        let surface = bridge::spec(&name).map(|t| t.surface).unwrap_or(Surface::Db);
        if surface == Surface::Db && !db_granted() {
            let e = "403 database access not granted — ask the user to allow reading this database in the assistant dock";
            push_tool(&id, &name, e);
            config::audit_push(&name, &args, "denied", e);
            continue;
        }
        // Second door: read is not enough for mutations. `run_gql` with CREATE/SET/DELETE
        // needs the "edit" level — regardless of how permissive the mode otherwise is.
        if bridge::is_write_call(&name, &parsed) && !db_write_granted() {
            let e = "403 write access not granted — ask the user to allow editing this database in the assistant dock";
            push_tool(&id, &name, e);
            config::audit_push(&name, &args, "denied", e);
            continue;
        }
        match bridge::decide_call(cfg.mode, surface, risk, Facts::default()) {
            Decision::Auto => match exec_call(&name, &args, &parsed).await {
                Ok(out) => {
                    config::audit_push(&name, &args, "auto", &out);
                    push_tool(&id, &name, &out);
                }
                Err(e) => {
                    config::audit_push(&name, &args, "error", &e);
                    push_tool(&id, &name, &e);
                }
            },
            Decision::Ask => {
                PENDING.with(|p| {
                    *p.borrow_mut() = Some(Pending { id, name, args, risk: risk.id().to_string() })
                });
                set_busy(false);
                render_pending();
                render_messages();
                return Step::Awaiting;
            }
        }
    }
    Step::Next
}

fn push_tool(id: &str, name: &str, content: &str) {
    MESSAGES.with(|m| {
        m.borrow_mut().push(Msg::Tool { id: id.to_string(), name: name.to_string(), content: content.to_string() })
    });
    render_messages();
}

fn db_granted() -> bool {
    match current_db() {
        Some((p, d)) => config::granted(&p, &d),
        None => false,
    }
}

/// Is the grant sufficient for mutations? (level "edit")
fn db_write_granted() -> bool {
    match current_db() {
        Some((p, d)) => config::granted_write(&p, &d),
        None => false,
    }
}

fn approve() {
    let Some(p) = PENDING.with(|p| p.borrow_mut().take()) else { return };
    let parsed = json::parse(&p.args).unwrap_or(Json::Null);
    set_busy(true);
    spawn_local(async move {
        let res = exec_call(&p.name, &p.args, &parsed).await;
        match res {
            Ok(out) => {
                config::audit_push(&p.name, &p.args, "approved", &out);
                push_tool(&p.id, &p.name, &out);
            }
            Err(e) => {
                config::audit_push(&p.name, &p.args, "error", &e);
                push_tool(&p.id, &p.name, &e);
            }
        }
        render_pending();
        run().await;
    });
}

fn deny() {
    let Some(p) = PENDING.with(|p| p.borrow_mut().take()) else { return };
    let msg = "The user denied this tool call. Do not repeat it; explain what you would need.";
    config::audit_push(&p.name, &p.args, "denied", msg);
    push_tool(&p.id, &p.name, msg);
    render_pending();
    set_busy(true);
    spawn_local(run());
}

// ---------------------------------------------------------------- Executing

async fn exec_call(name: &str, args_raw: &str, parsed: &Json) -> Result<String, String> {
    let spec = bridge::check_tool(name)?;
    match spec.surface {
        Surface::Docs => exec_docs(name, parsed),
        Surface::Ui => exec_ui(name, parsed),
        Surface::Db => {
            let (project, db) = current_db()
                .ok_or("no database selected — the sidecar reports none")?;
            let key = if project.is_empty() { db.clone() } else { format!("{project}/{db}") };
            let body = format!(
                "{{\"name\":\"{}\",\"args\":{},\"key\":\"{}\",\"project\":\"{}\",\"db\":\"{}\",\"granted\":{},\"write\":{}}}",
                json::escape(name),
                json::escape(args_raw),
                json::escape(&key),
                json::escape(&project),
                json::escape(&db),
                config::granted(&project, &db),
                config::granted_write(&project, &db)
            );
            let key = format!("{project}/{db}");
            client::post_json_timeout(&sidecar(), Some(&key), "/assistant/tool", &body, 60_000).await
        }
    }
}

fn exec_docs(name: &str, a: &Json) -> Result<String, String> {
    match name {
        "docs_index" => Ok(docs::index_lines().join("\n")),
        "docs_get" => {
            let doc = a.get("doc").and_then(|v| v.as_str()).unwrap_or("");
            let sec = a.get("section").and_then(|v| v.as_str()).unwrap_or("");
            docs::get(doc, sec)
        }
        "docs_search" => {
            let q = a.get("q").and_then(|v| v.as_str()).unwrap_or("");
            let limit = a.get("limit").and_then(|v| match v {
                Json::Num(f) => Some(*f as usize),
                _ => None,
            }).unwrap_or(10);
            Ok(docs::search_text(q, limit))
        }
        other => Err(format!("400 {other}: no documentation tool")),
    }
}

fn int_arg(a: &Json, key: &str) -> Option<i64> {
    match a.get(key) {
        Some(Json::Num(f)) if f.is_finite() => Some(*f as i64),
        _ => None,
    }
}

fn str_arg(a: &Json, key: &str) -> String {
    a.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string()
}

fn bool_arg(a: &Json, key: &str) -> Option<bool> {
    match a.get(key) {
        Some(Json::Bool(b)) => Some(*b),
        _ => None,
    }
}

/// View tools: call the existing canvas/page functions directly.
fn exec_ui(name: &str, a: &Json) -> Result<String, String> {
    use crate::view::canvas;
    match name {
        "view_stats" => {
            let (n, e) = canvas::graph_counts();
            let (vn, ve) = canvas::visible_counts();
            let focus = canvas::focus_info()
                .map(|(id, hops, size)| format!("{{\"id\":{id},\"hops\":{hops},\"size\":{size}}}"))
                .unwrap_or_else(|| "null".into());
            let chain = canvas::chain_hops()
                .map(|(nodes, edges)| format!("{{\"nodes\":{nodes},\"edges\":{edges},\"step\":{}}}", canvas::chain_step()))
                .unwrap_or_else(|| "null".into());
            Ok(format!(
                "{{\"nodes\":{n},\"edges\":{e},\"visible_nodes\":{vn},\"visible_edges\":{ve},\"focus\":{focus},\"chain\":{chain},\"zoom\":{:.2},\"edges_visible\":{},\"axes_visible\":{},\"aggregate\":{},\"isolate\":{},\"physics\":{}}}",
                canvas::zoom_level(),
                canvas::edges_visible(),
                canvas::axes_visible(),
                canvas::aggregate_on(),
                canvas::isolate_on(),
                canvas::is_running()
            ))
        }
        "view_focus" => {
            let id = int_arg(a, "id").ok_or("400 view_focus: missing id")? as u64;
            let hops = int_arg(a, "hops").unwrap_or(1).clamp(1, 3) as u32;
            let size = canvas::set_focus(id, hops);
            if size == 0 {
                return Err(format!("no node with id {id} in the loaded graph"));
            }
            Ok(format!("{{\"focused\":{id},\"hops\":{hops},\"neighbourhood\":{size}}}"))
        }
        "view_clear_focus" => {
            canvas::clear_focus();
            canvas::clear_path();
            Ok("{\"cleared\":true}".into())
        }
        "view_chain" => {
            let from = int_arg(a, "from").ok_or("400 view_chain: missing from")? as u64;
            let to = int_arg(a, "to").ok_or("400 view_chain: missing to")? as u64;
            match canvas::set_path(from, to) {
                Some((nodes, edges)) => {
                    canvas::set_chain(true);
                    Ok(format!(
                        "{{\"from\":{from},\"to\":{to},\"nodes\":{nodes},\"edges\":{edges},\"step\":{}}}",
                        canvas::chain_step()
                    ))
                }
                None => Err(format!("no chain between {from} and {to} in the loaded graph")),
            }
        }
        "view_chain_step" => {
            let step = int_arg(a, "step").ok_or("400 view_chain_step: missing step")?;
            canvas::set_chain_step(step.max(0) as usize);
            let len = canvas::chain_len();
            Ok(format!("{{\"step\":{},\"length\":{len}}}", canvas::chain_step()))
        }
        "view_chain_pattern" => {
            let types: Vec<String> = a
                .get("types")
                .and_then(|v| v.as_arr())
                .map(|arr| arr.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            let limit = int_arg(a, "limit").unwrap_or(20).clamp(1, 50) as usize;
            let g = canvas::graph_snapshot().ok_or("no graph loaded")?;
            let hits = crate::view::graph2d::match_chains(&g, &types, limit, "out");
            if let Some((nodes, edges)) = hits.first() {
                canvas::set_chain_path(nodes.clone(), edges.clone());
                canvas::set_chain(true);
            }
            let list: Vec<String> = hits
                .iter()
                .map(|(nodes, _)| format!("[{}]", nodes.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(",")))
                .collect();
            Ok(format!("{{\"hits\":{},\"paths\":[{}]}}", hits.len(), list.join(",")))
        }
        "view_search" => {
            let q = str_arg(a, "q");
            if q.is_empty() {
                return Err("400 view_search: missing q".into());
            }
            let limit = int_arg(a, "limit").unwrap_or(20).clamp(1, 100) as usize;
            let hits = canvas::search_nodes(&q, limit);
            let list: Vec<String> = hits
                .iter()
                .map(|(id, label, key)| format!("{{\"id\":{id},\"label\":\"{}\",\"key\":\"{}\"}}", esc(label), esc(key)))
                .collect();
            Ok(format!("{{\"hits\":{},\"nodes\":[{}]}}", hits.len(), list.join(",")))
        }
        "node_info" => {
            let id = int_arg(a, "id").ok_or("400 node_info: missing id")? as u64;
            canvas::node_info_table(id)
                .map(|t| t.replace("\n", " | "))
                .ok_or_else(|| format!("no node with id {id} in the loaded graph"))
        }
        "view_layout" => {
            let kind = match str_arg(a, "kind").to_ascii_lowercase().as_str() {
                "force" => 1,
                "layered" => 2,
                "spiral" => 0,
                other => return Err(format!("400 view_layout: unknown kind {other}")),
            };
            canvas::set_layout(kind);
            Ok(format!("{{\"layout\":{kind}}}"))
        }
        "view_toggle" => {
            let what = str_arg(a, "what").to_ascii_lowercase();
            let on = bool_arg(a, "on").ok_or("400 view_toggle: missing on")?;
            match what.as_str() {
                "edges" => canvas::set_edges_visible(on),
                "axes" => canvas::set_axes_visible(on),
                "labels" => canvas::set_all_labels_hidden(!on),
                "edge_labels" => canvas::set_edge_labels_visible(on),
                "aggregate" => canvas::set_aggregate(on),
                "physics" => canvas::set_running(on),
                "isolate" => {
                    canvas::set_isolate(on);
                }
                other => return Err(format!("400 view_toggle: unknown option {other}")),
            }
            Ok(format!("{{\"what\":\"{}\",\"on\":{on}}}", esc(&what)))
        }
        "view_select" => {
            let ids: Vec<u64> = a
                .get("ids")
                .and_then(|v| v.as_arr())
                .map(|arr| arr.iter().filter_map(|x| match x { Json::Num(f) => Some(*f as u64), _ => None }).collect())
                .unwrap_or_default();
            if ids.is_empty() {
                return Err("400 view_select: missing ids".into());
            }
            canvas::clear_multi();
            canvas::set_selected(Some(ids[0]));
            for id in ids.iter().skip(1) {
                canvas::toggle_multi(*id);
            }
            canvas::set_focus_group(&ids);
            Ok(format!("{{\"selected\":{}}}", ids.len()))
        }
        "view_fit" => {
            canvas::fit_view();
            Ok("{\"fitted\":true}".into())
        }
        "view_zoom" => {
            let f = match a.get("factor") {
                Some(Json::Num(f)) if *f > 0.0 => *f,
                _ => return Err("400 view_zoom: factor must be > 0".into()),
            };
            canvas::zoom_by(f);
            Ok(format!("{{\"zoom\":{:.2}}}", canvas::zoom_level()))
        }
        "view_export" => match str_arg(a, "format").to_ascii_lowercase().as_str() {
            "png" => canvas::export_png().map(|n| format!("{{\"file\":\"{}\"}}", esc(&n))),
            "json" => canvas::export_json().map(|n| format!("{{\"file\":\"{}\"}}", esc(&n))),
            other => Err(format!("400 view_export: unknown format {other}")),
        },
        "ui_page" => {
            let page = str_arg(a, "page");
            if !["query", "schema", "analysis", "io", "library", "dbs", "settings", "appearance"].contains(&page.as_str()) {
                return Err(format!("400 ui_page: unknown page {page}"));
            }
            crate::ui::pages::show_page(&page);
            Ok(format!("{{\"page\":\"{page}\"}}"))
        }
        "ui_editor" => {
            let gql = str_arg(a, "gql");
            bridge::check_query_text(&gql)?;
            crate::ui::query_view::set_editor_pub(&gql);
            crate::ui::pages::show_page("query");
            let mut warn = String::new();
            if bridge::classify_gql(&gql) != bridge::Risk::Read {
                warn = ",\"warning\":\"statement is a mutation — it is in the editor, not run\"".into();
            }
            Ok(format!("{{\"inserted\":true,\"bytes\":{}{warn}}}", gql.len()))
        }
        other => Err(format!("400 {other}: no view tool")),
    }
}

/// CLI provider: one call via the Sidecar. Without tools — the prompt says so.
async fn chat_cli(cfg: &AssistantConfig) -> Result<String, String> {
    let (project, db) = current_db().unwrap_or((String::new(), String::new()));
    let body = format!(
        "{{\"provider\":\"{}\",\"model\":\"{}\",\"thinking\":\"{}\",\"approval\":\"{}\",\"messages\":{},\"project\":\"{}\",\"db\":\"{}\",\"granted\":{},\"write\":{}}}",
        json::escape(&cfg.provider),
        json::escape(&cfg.model),
        json::escape(&cfg.thinking),
        json::escape(&cfg.approval),
        conversation_json(cfg),
        json::escape(&project),
        json::escape(&db),
        config::granted(&project, &db),
        config::granted_write(&project, &db)
    );
    // CLI calls may take longer, but need a limit (otherwise the dock hangs).
    let key = format!("{project}/{db}");
    let resp = client::post_json_timeout(&sidecar(), Some(&key), "/assistant/chat", &body, 180_000).await?;
    let mut text = String::new();
    let mut err = None;
    for ev in sse::parse(&resp) {
        match ev.event.as_str() {
            "delta" => {
                if let Ok(j) = json::parse(&ev.data) {
                    if let Some(t) = j.get("text").and_then(|v| v.as_str()) {
                        text.push_str(t);
                    }
                }
            }
            "error" => {
                if let Ok(j) = json::parse(&ev.data) {
                    err = Some(j.get("message").and_then(|v| v.as_str()).unwrap_or(&crate::i18n::t("unknown error")).to_string());
                }
            }
            _ => {}
        }
    }
    if let Some(e) = err {
        return Err(e);
    }
    if text.trim().is_empty() {
        return Err(crate::i18n::t("empty response from CLI"));
    }
    Ok(text)
}

/// Conversation as a provider message list, with the system prompt up front.
fn conversation_json(cfg: &AssistantConfig) -> String {
    let db = current_db();
    let granted = db.as_ref().map(|(p, d)| config::granted(p, d)).unwrap_or(false);
    let write = db.as_ref().map(|(p, d)| config::granted_write(p, d)).unwrap_or(false);
    let ctx = prompt::Ctx {
        db: db.as_ref().map(|(p, d)| (p.as_str(), d.as_str())),
        granted,
        write,
        mode: cfg.mode,
        approval: &cfg.approval,
        provider: &cfg.provider,
        tool_capable: cfg.provider().map(|p| !p.is_cli()).unwrap_or(false),
        max_rounds: cfg.max_rounds,
    };
    let mut out = String::from("[");
    out.push_str(&format!(
        "{{\"role\":\"system\",\"content\":\"{}\"}}",
        json::escape(&prompt::build(&ctx))
    ));
    MESSAGES.with(|m| {
        for msg in m.borrow().iter() {
            match msg {
                Msg::User(t) => out.push_str(&format!(
                    ",{{\"role\":\"user\",\"content\":\"{}\"}}",
                    json::escape(t)
                )),
                Msg::Assistant(t) => out.push_str(&format!(
                    ",{{\"role\":\"assistant\",\"content\":\"{}\"}}",
                    json::escape(t)
                )),
                Msg::Tool { id, content, .. } => out.push_str(&format!(
                    ",{{\"role\":\"tool\",\"tool_call_id\":\"{}\",\"content\":\"{}\"}}",
                    json::escape(id),
                    json::escape(content)
                )),
                Msg::Raw(raw) => {
                    out.push(',');
                    out.push_str(raw);
                }
            }
        }
    });
    out.push(']');
    out
}

fn extract_gql_fence(content: &str) -> Option<String> {
    let mut rest = content;
    while let Some(i) = rest.find("```") {
        let after = &rest[i + 3..];
        let lang_end = after.find('\n').unwrap_or(after.len());
        let lang = after[..lang_end].trim();
        let body_start = i + 3 + lang_end + 1;
        if body_start > rest.len() {
            return None;
        }
        let j = rest[body_start..].find("```")?;
        let body = rest[body_start..body_start + j].trim();
        if lang.eq_ignore_ascii_case("gql") || lang.eq_ignore_ascii_case("cypher") || body.starts_with("MATCH") {
            return Some(body.to_string());
        }
        rest = &rest[body_start + j + 3..];
    }
    None
}

/// API POST from the browser (CORS-capable providers like Mistral), with a time limit.
async fn api_post(endpoint: &str, api_key: &str, body: &str, ms: i32) -> Result<String, String> {
    let window = web_sys::window().ok_or("no window")?;
    let headers = web_sys::Headers::new().map_err(|e| format!("{e:?}"))?;
    headers.set("Content-Type", "application/json").map_err(|e| format!("{e:?}"))?;
    if !api_key.is_empty() {
        headers.set("Authorization", &format!("Bearer {api_key}")).map_err(|e| format!("{e:?}"))?;
    }
    let opts = web_sys::RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&JsValue::from_str(body));
    opts.set_headers(&headers);
    let abort = web_sys::AbortController::new().ok();
    if let Some(a) = &abort {
        opts.set_signal(Some(&a.signal()));
    }
    let req = web_sys::Request::new_with_str_and_init(endpoint, &opts).map_err(|e| format!("{e:?}"))?;
    if let Some(a) = abort {
        let cb = wasm_bindgen::closure::Closure::once_into_js(move || a.abort());
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), ms);
    }
    let resp_val = wasm_bindgen_futures::JsFuture::from(window.fetch_with_request(&req))
        .await
        .map_err(|e| format!("fetch: {e:?}"))?;
    let resp: web_sys::Response = resp_val.dyn_into().map_err(|_| "not a Response")?;
    let text = wasm_bindgen_futures::JsFuture::from(resp.text().map_err(|e| format!("{e:?}"))?)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let text = text.as_string().ok_or("body not string")?;
    if !resp.ok() {
        return Err(format!("HTTP {} from {endpoint}: {}", resp.status(), preview(&text, 300)));
    }
    Ok(text)
}

/// State for test gates (`window.__ogAssistant()`); read-only.
pub fn debug_state() -> String {
    let cfg = config::current();
    let (db, granted, access) = match current_db() {
        Some((p, d)) => {
            let a = config::access(&p, &d);
            (
                format!("\"{}/{}\"", esc(&p), esc(&d)),
                a.is_some(),
                a.map(|a| a.id()).unwrap_or("none"),
            )
        }
        None => ("null".to_string(), false, "none"),
    };
    format!(
        "{{\"provider\":\"{}\",\"model\":\"{}\",\"thinking\":\"{}\",\"approval\":\"{}\",\"mode\":\"{}\",\"busy\":{},\"db\":{db},\"granted\":{granted},\"access\":\"{access}\",\"head\":\"{}\",\"pending\":{},\"audit\":{},\"catalog\":{},\"messages\":{}}}",
        esc(&cfg.provider),
        esc(&cfg.model),
        esc(&cfg.thinking),
        esc(&cfg.approval),
        cfg.mode.id(),
        BUSY.with(|b| b.get()),
        esc(&cfg.head),
        PENDING.with(|p| p.borrow().is_some()),
        config::audit_snapshot().len(),
        PROVIDERS.with(|c| c.borrow().len()),
        MESSAGES.with(|m| m.borrow().len())
    )
}

/// The prompt as it would currently go to a model (test gate).
pub fn debug_prompt() -> String {
    let cfg = config::current();
    let db = current_db();
    let granted = db.as_ref().map(|(p, d)| config::granted(p, d)).unwrap_or(false);
    let write = db.as_ref().map(|(p, d)| config::granted_write(p, d)).unwrap_or(false);
    let ctx = prompt::Ctx {
        db: db.as_ref().map(|(p, d)| (p.as_str(), d.as_str())),
        granted,
        write,
        mode: cfg.mode,
        approval: &cfg.approval,
        provider: &cfg.provider,
        tool_capable: cfg.provider().map(|p| !p.is_cli()).unwrap_or(false),
        max_rounds: cfg.max_rounds,
    };
    prompt::build(&ctx)
}
