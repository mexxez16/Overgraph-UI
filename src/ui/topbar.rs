//! Topbar (Plan 3-c): connection status, DB tabs, stats (Nodes/Edges/Segments).

use crate::db::facade::DbHandle;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use super::SESSION;

thread_local! {
    /// DB selection deferred until the connect succeeds (quick-DBs select picked a managed
    /// DB while no session existed — the select must run AFTER the session is up, otherwise
    /// connect and select race over the status line).
    static PENDING_SELECT: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

/// Connection status of the topbar pill: neutral (initial), pending (connecting),
/// ok (connected), err (failed). Purely visual — the text content is set separately.
fn set_status_state(el: &web_sys::Element, state: &str) {
    let cl = el.class_list();
    cl.remove_2("status-ok", "status-err").ok();
    cl.remove_1("status-pending").ok();
    match state {
        "ok" => {
            cl.add_1("status-ok").ok();
        }
        "err" => {
            cl.add_1("status-err").ok();
        }
        "pending" => {
            cl.add_1("status-pending").ok();
        }
        _ => {}
    }
}

pub fn render_shell(root: &web_sys::Element) {
    let t = |s: &str| crate::i18n::t(s);
    // The toggle shows the language it switches TO (EN active -> offer DE).
    let lang_label = match crate::i18n::current() {
        crate::i18n::Lang::En => "DE",
        crate::i18n::Lang::De => "EN",
    };
    // Increment 3.8 (user feedback "option 1"): the toggle shows the CURRENT theme —
    // button and sidebar select (sb-theme) always display the same name, so the linkage
    // reads as consistent. The click still cycles to the next theme (next_theme_id, app.rs).
    // apply_theme_early has already set data-theme, so the label is correct on first paint;
    // appearance::web::apply keeps it in sync on every later theme change.
    let cur_theme = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
        .and_then(|h| h.get_attribute("data-theme"))
        .unwrap_or_default();
    let theme_now = crate::appearance::theme_label(&cur_theme);
    let stats_initial = format!("{} — · {} — · {} —", t("nodes:"), t("edges:"), t("segments:"));
    root.set_inner_html(&format!(
        r#"<header class="topbar">
             <h1>Overgraph UI <span class="app-version">v{version}</span></h1>
             <div class="topbar-group topbar-db">
               <div id="db-tabs" class="db-tabs"></div>
               <button id="db-connect" class="btn btn-connect">{connect}</button>
               <span id="conn-status" class="conn-status status-pill">{not_connected}</span>
               <button id="conn-action" class="btn btn-tiny" hidden>{open_dbs}</button>
             </div>
             <div class="topbar-group topbar-actions">
               <button id="theme-toggle" class="btn" title="{toggle_theme}">{theme_now}</button>
               <button id="assistant-toggle" class="btn">{assistant}</button>
               <button id="lang-toggle" class="btn lang-toggle" title="{switch_language}">{lang}</button>
             </div>
           </header>
           <div id="app-body">
             <aside id="sidebar" class="sidebar"></aside>
             <div id="main-col">
               <div id="stats-bar" class="stats-bar">{stats_initial}</div>
               <div id="page-query" class="page">
                 <div id="query-panel-host" class="query-panel-host"></div>
                 <main>
                   <div class="card">
                     <h2>Overgraph UI</h2>
                     <p>{db_facade_active} <code>overgraphd --db ./my-graph --port 8091</code> — {projects_dbs} <code>--root</code> {and_sidebar} "{databases}".</p>
                   </div>
                 </main>
               </div>
               <div id="page-schema" class="page" hidden></div>
               <div id="page-analysis" class="page" hidden></div>
               <div id="page-io" class="page" hidden></div>
               <div id="page-library" class="page" hidden></div>
               <div id="page-dbs" class="page" hidden></div>
               <div id="page-settings" class="page" hidden></div>
               <div id="page-appearance" class="page" hidden></div>
             </div>
             <aside id="assistant-dock" class="assistant-dock" hidden></aside>
           </div>"#,
        version = env!("CARGO_PKG_VERSION"),
        connect = t("Connect"),
        not_connected = t("not connected"),
        open_dbs = t("Open Databases page"),
        toggle_theme = t("Toggle theme"),
        theme_now = theme_now,
        assistant = t("Assistant"),
        switch_language = t("Switch language"),
        lang = lang_label,
        db_facade_active = t("DB facade active. Sidecar:"),
        projects_dbs = t("Projects/DBs:"),
        and_sidebar = t("and the sidebar"),
        databases = t("Databases"),
    ));
}

pub fn wire_topbar() {
    let window = web_sys::window().expect("no window");
    let document = window.document().expect("no document");

    wire_db_tabs(&document);

    let btn = document.get_element_by_id("db-connect").expect("no connect btn");
    let cb = Closure::wrap(Box::new(move || {
        let window = web_sys::window().expect("no window");
        let document = window.document().expect("no document");
        // The button mirrors the intent: connected on the configured address -> Disconnect,
        // otherwise Connect. The address itself is a setting (Databases page / Settings).
        if session_matches_saved_address() {
            disconnect_active(&document);
            return;
        }
        let url = saved_address();
        start_connect(&document, &url);
    }) as Box<dyn FnMut()>);
    btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref())
        .expect("listener");
    cb.forget();

    // The action next to the pill: only shown when the address answered without a database.
    // It leads to the one page where that can be fixed.
    if let Some(action) = document.get_element_by_id("conn-action") {
        let cb = Closure::wrap(Box::new(move || {
            crate::ui::pages::show_page("dbs");
            crate::ui::dbs_view::load_dbs();
            if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
                if let Some(btn) = doc.get_element_by_id("conn-action") {
                    btn.set_attribute("hidden", "true").ok();
                }
            }
        }) as Box<dyn FnMut()>);
        action.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref())
            .expect("listener");
        cb.forget();
    }

    // Auto-connect via query param (e.g. for screenshots/tests): ?connect=http://127.0.0.1:8091
    // IMPORTANT: click only after the listener wiring, otherwise the click fires into the void.
    // Only on the very first wiring — a language re-render must not re-trigger the connect.
    static AUTO_CONNECTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if AUTO_CONNECTED
        .compare_exchange(false, true, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst)
        .is_ok()
    {
        if let Some(url) = web_sys::UrlSearchParams::new_with_str(&window.location().search().unwrap_or_default())
            .ok()
            .and_then(|p| p.get("connect"))
        {
            connect_to(&url);
        }
    }

    wire_lang_toggle(&document);
}

/// The Sidecar address the UI talks to: a setting, not a field in the topbar.
pub fn saved_address() -> String {
    let saved = crate::appearance::web::load().db_url;
    if saved.trim().is_empty() { crate::appearance::DEFAULT_DB_URL.to_string() } else { saved }
}

/// Connect to `url`: remember it as the address, then connect (used by the Databases page,
/// `?connect=` and the topbar button).
pub fn connect_to(url: &str) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
        start_connect(&doc, url);
    }
}

/// Open a session for `url` (or activate the existing tab for it), persist the address
/// as "last connection" and fetch the stats (the connect flow for the Connect button,
/// `?connect=` and the Databases page).
fn start_connect(document: &web_sys::Document, url: &str) {
    // Watchlist class E: persist the address (sanitize falls back to the default on garbage)
    let mut settings = crate::appearance::web::load();
    settings.db_url = url.to_string();
    crate::appearance::web::save(&settings.sanitize());
    let status = document.get_element_by_id("conn-status").expect("no status");
    set_status_state(&status, "pending");
    status.set_text_content(Some(&crate::i18n::t("connecting …")));
    // A connection is a Sidecar address, not a database: the database is picked afterwards.
    // The tab therefore starts on the database the Sidecar declares as its default (`--db`),
    // or on the first one it finds under its root. Which one, decides the Databases page.
    let base = url.to_string();
    spawn_local(async move {
        let body = match crate::db::client::get_projects(&base).await {
            Ok(body) => body,
            Err(e) => {
                report_error(&format!("{}: {e}", crate::i18n::t("Error")));
                return;
            }
        };
        let Ok(j) = crate::query::json::parse(&body) else {
            report_error(&format!("{}: {}", crate::i18n::t("Error"), crate::i18n::t("response not parseable")));
            return;
        };
        let pending = PENDING_SELECT.with(|p| p.borrow_mut().take());
        match crate::db::connect::target(&j, pending) {
            crate::db::connect::Target::Db(key) => open_db_tab(&base, &key),
            // The address answered — there is simply nothing to open yet. That is a state, not
            // an error: green pill, the root it looked at, and the way out next to it.
            crate::db::connect::Target::Empty { root } => connected_without_database(&base, &root),
        }
    });
}

/// Connected, but nothing to open: state it as connected, name the root, and offer the page
/// where the first database is created. Without the action the UI was a dead end — a Sidecar
/// with an empty root could not be filled, because every action needed an open database.
fn connected_without_database(base: &str, root: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    if let Some(status) = doc.get_element_by_id("conn-status") {
        set_status_state(&status, "ok");
        status.set_text_content(Some(&format!(
            "{} {base} · {} · {} {root}",
            crate::i18n::t("connected"),
            crate::i18n::t("no database"),
            crate::i18n::t("Root")
        )));
    }
    show_conn_action(&doc, true);
    sync_connect_button(&doc);
    // The Databases page works on the address (not on a session), so the tree and the
    // "create database" path are usable right now.
    crate::ui::dbs_view::note_reachable_without_db(base);
    crate::ui::dbs_view::load_dbs();
    crate::ui::pages::refresh_current_page();
}

/// Shows or hides the button next to the connection pill (`#conn-action`).
fn show_conn_action(document: &web_sys::Document, visible: bool) {
    let Some(btn) = document.get_element_by_id("conn-action") else { return };
    if visible {
        btn.remove_attribute("hidden").ok();
    } else {
        btn.set_attribute("hidden", "true").ok();
    }
}

fn report_error(text: &str) {
    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
        if let Some(status) = doc.get_element_by_id("conn-status") {
            set_status_state(&status, "err");
            status.set_text_content(Some(text));
        }
        sync_connect_button(&doc);
    }
}

/// Open `key` (`projekt/db`) on `base` as a tab — or activate the tab that already holds it.
/// The same address may carry several databases; each has its own tab, and none of them
/// changes the database of another tab.
pub fn open_db_tab(base: &str, key: &str) {
    let key = key.trim().trim_matches('/').to_string();
    if key.is_empty() {
        return;
    }
    let handle = DbHandle::rw(key.clone(), base, key.clone());
    // Round 32: the same database on the same address activates the existing tab.
    let (idx, created) = SESSION.with(|s| s.borrow_mut().open_or_activate(handle.clone()));
    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
        if created {
            render_tab(&doc, idx, &handle);
        } else {
            mark_active_tab(&doc);
        }
        // A tab exists now — the "no database" action has done its job.
        show_conn_action(&doc, false);
        if let Some(status) = doc.get_element_by_id("conn-status") {
            set_status_state(&status, "pending");
            status.set_text_content(Some(&crate::i18n::t("connecting …")));
        }
    }
    let base = base.to_string();
    let key2 = key.clone();
    spawn_local(async move {
        // An explicit open: the Sidecar answers with the counts or with the reason
        // (missing manifest, name rejected). The database is not created here.
        if let Err(e) = crate::db::client::post_db_open(&base, &key2).await {
            report_error(&format!("{}: {e}", crate::i18n::t("Error")));
            return;
        }
        match handle.stats().await {
            Ok(s) => {
                if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
                    if let Some(status) = doc.get_element_by_id("conn-status") {
                        set_status_state(&status, "ok");
                        status.set_text_content(Some(&format!("{} {key2}", crate::i18n::t("connected"))));
                    }
                    if let Some(bar) = doc.get_element_by_id("stats-bar") {
                        bar.set_text_content(Some(&format_stats(&s)));
                    }
                    sync_connect_button(&doc);
                }
                SESSION.with(|sess| sess.borrow_mut().cache_stats(idx, s));
                crate::ui::query_view::refresh_db_select();
                crate::ui::sidebar::render_sidebar_dbs();
                crate::ui::dbs_view::load_dbs();
                // Round 32: re-render the open page — previously "not connected" stayed
                // in the schema view even though the connection had just been established.
                crate::ui::pages::refresh_current_page();
                // The graph belongs to the database: show its data on open.
                crate::ui::query_view::show_active_db();
            }
            Err(e) => report_error(&format!("{}: {e}", crate::i18n::t("Error"))),
        }
    });
}

/// Disconnect the active session: close it, rebuild the tabs, reset status/stats.
/// Remaining tabs (if any) become active and keep their cached stats.
fn disconnect_active(document: &web_sys::Document) {
    let idx = SESSION.with(|s| s.borrow().active_idx());
    SESSION.with(|s| s.borrow_mut().close(idx));
    rebuild_tabs(document);
    // Status/stats/button from the now-active session (or a clean "not connected" state)
    restore_session_ui();
    crate::ui::query_view::refresh_db_select();
    crate::ui::sidebar::render_sidebar_dbs();
    crate::ui::pages::refresh_current_page();
}

/// Connect/Disconnect button state: the button mirrors the user's intent. Connected and
/// the URL input still holds the active address -> Disconnect (guava). No session, or the
/// input was changed to another address -> Connect (sky, opens a further tab).
fn sync_connect_button(document: &web_sys::Document) {
    let Some(btn) = document.get_element_by_id("db-connect").and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) else { return };
    let disconnect = session_matches_saved_address();
    let label = if disconnect {
        crate::i18n::t("Disconnect")
    } else {
        crate::i18n::t("Connect")
    };
    btn.set_class_name(if disconnect { "btn btn-disconnect" } else { "btn btn-connect" });
    btn.set_text_content(Some(&label));
}

/// True when a session exists and it runs on the configured Sidecar address.
pub fn session_matches_saved_address() -> bool {
    let saved = saved_address();
    let norm = |s: &str| s.trim().trim_end_matches('/').to_ascii_lowercase();
    SESSION.with(|s| match s.borrow().active() {
        Some(h) => norm(&h.base_url) == norm(&saved),
        None => false,
    })
}

/// Wire the language toggle (top right): switch EN/DE, persist, rebuild the UI.
fn wire_lang_toggle(document: &web_sys::Document) {
    let Some(btn) = document.get_element_by_id("lang-toggle") else { return };
    let cb = Closure::wrap(Box::new(move || {
        let next = match crate::i18n::current() {
            crate::i18n::Lang::En => crate::i18n::Lang::De,
            crate::i18n::Lang::De => crate::i18n::Lang::En,
        };
        crate::i18n::store(next);
        crate::i18n::set(next);
        crate::app::rerender();
    }) as Box<dyn FnMut()>);
    btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref())
        .expect("listener");
    cb.forget();
}

/// After a language re-render (or a disconnect): rebuild DB tabs, connection status,
/// stats bar and Connect/Disconnect button from the live session — the freshly rendered
/// shell starts empty, a remaining session restores its cached stats.
pub fn restore_session_ui() {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else { return };
    rebuild_tabs(&document);
    // Connection status + stats from the session cache (the cache holds the raw
    // stats JSON, same as after a successful connect)
    let active = SESSION.with(|s| s.borrow().active_idx());
    let stats_cached = SESSION.with(|s| {
        let s = s.borrow();
        s.stats_cache.get(active).cloned().flatten().unwrap_or_default()
    });
    if let Some(status) = document.get_element_by_id("conn-status") {
        if !stats_cached.is_empty() {
            set_status_state(&status, "ok");
            status.set_text_content(Some(&crate::i18n::t("connected")));
        } else {
            set_status_state(&status, "none");
            status.set_text_content(Some(&crate::i18n::t("not connected")));
        }
    }
    if let Some(bar) = document.get_element_by_id("stats-bar") {
        if !stats_cached.is_empty() {
            bar.set_text_content(Some(&format_stats(&stats_cached)));
        } else {
            bar.set_text_content(Some(format!("{} — · {} — · {} —", crate::i18n::t("nodes:"), crate::i18n::t("edges:"), crate::i18n::t("segments:")).as_str()));
        }
    }
    sync_connect_button(&document);
}

/// Rebuild the #db-tabs container from the session list (after re-renders and disconnects).
fn rebuild_tabs(document: &web_sys::Document) {
    let tabs = SESSION.with(|s| {
        let s = s.borrow();
        s.dbs
            .iter()
            .enumerate()
            .map(|(i, h)| (i, h.name.clone(), h.base_url.clone()))
            .collect::<Vec<_>>()
    });
    if let Some(list) = document.get_element_by_id("db-tabs") {
        list.set_inner_html("");
        for (idx, name, base) in tabs {
            let tab = document.create_element("button").expect("el");
            tab.set_class_name("btn db-tab");
            tab.set_text_content(Some(&tab_label(&name)));
            tab.set_attribute("title", &format!("{name} @ {base}")).ok();
            tab.set_attribute("data-idx", &idx.to_string()).ok();
            list.append_child(&tab).ok();
        }
    }
    mark_active_tab(document);
}

/// Reload the stats of the active connection (e.g. after edit operations).
pub fn refresh_stats() {
    let handle = SESSION.with(|s| s.borrow().active().cloned());
    let Some(handle) = handle else { return };
    let idx = SESSION.with(|s| s.borrow().active_idx());
    spawn_local(async move {
        if let Ok(s) = handle.stats().await {
            if let Some(bar) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("stats-bar")) {
                bar.set_text_content(Some(&format_stats(&s)));
            }
            SESSION.with(|sess| sess.borrow_mut().cache_stats(idx, s));
        }
    });
}

/// Label of a DB tab: the database key (`projekt/db`). The address sits in the tooltip —
/// with several databases per address, the database is what a tab stands for.
fn tab_label(name: &str) -> String {
    name.to_string()
}

fn render_tab(document: &web_sys::Document, idx: usize, handle: &DbHandle) {
    if let Some(tabs) = document.get_element_by_id("db-tabs") {
        let tab = document.create_element("button").expect("el");
        tab.set_class_name("btn db-tab");
        tab.set_text_content(Some(&tab_label(&handle.name)));
        tab.set_attribute("title", &format!("{} @ {}", handle.name, handle.base_url)).ok();
        tab.set_attribute("data-idx", &idx.to_string()).ok();
        tabs.append_child(&tab).ok();
    }
    mark_active_tab(document);
}

/// Clicking a DB tab switches the session (Watchlist class H: the tabs were
/// rendered but had no listener — clicking did nothing).
fn wire_db_tabs(document: &web_sys::Document) {
    let Some(tabs) = document.get_element_by_id("db-tabs") else { return };
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let Some(target) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
        let Some(idx) = target.get_attribute("data-idx").and_then(|s| s.parse::<usize>().ok()) else { return };
        let changed = SESSION.with(|s| {
            let before = s.borrow().active_idx();
            s.borrow_mut().set_active(idx);
            before != idx
        });
        if !changed {
            return;
        }
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            mark_active_tab(&doc);
            sync_connect_button(&doc);
        }
        refresh_stats();
        crate::ui::query_view::refresh_db_select();
        crate::ui::sidebar::render_sidebar_dbs();
        // Round 32: otherwise the open page keeps showing the previous DB's schema.
        crate::ui::pages::refresh_current_page();
        // A tab switch is a database switch: the canvas must show that database, not the
        // previous one's graph.
        crate::ui::query_view::show_active_db();
    }) as Box<dyn FnMut(_)>);
    tabs.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
}

/// Mark the active tab — otherwise it is not recognizable which DB currently applies.
fn mark_active_tab(document: &web_sys::Document) {
    let active = SESSION.with(|s| s.borrow().active_idx());
    let Some(tabs) = document.get_element_by_id("db-tabs") else { return };
    let Ok(list) = tabs.query_selector_all(".db-tab") else { return };
    for i in 0..list.length() {
        let Some(el) = list.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) else { continue };
        let on = el.get_attribute("data-idx").and_then(|s| s.parse::<usize>().ok()) == Some(active);
        el.unchecked_into::<web_sys::HtmlElement>()
            .set_class_name(if on { "btn db-tab active" } else { "btn db-tab" });
    }
}

fn format_stats(json: &str) -> String {
    let get = |key: &str| -> String {
        let pat = format!("\"{key}\":");
        json.find(&pat)
            .and_then(|i| {
                json[i + pat.len()..]
                    .trim_start()
                    .split([',', '}'])
                    .next()
                    .map(|s| s.trim().to_string())
            })
            .unwrap_or_else(|| "—".into())
    };
    format!(
        "{} {} · {} {} · {} {}",
        crate::i18n::t("nodes:"),
        get("nodes"),
        crate::i18n::t("edges:"),
        get("edges"),
        crate::i18n::t("segments:"),
        get("segments")
    )
}
