//! Databases page: the Sidecar connection and the tree below its root.
//!
//! Structure of the page, top to bottom:
//! 1. **Sidecar** — address, static vs. dynamic port, a check button and the explanation of
//!    what the sidecar is. The address is a setting, not a per-tab thing, so the topbar shows
//!    only the connection state.
//! 2. **Tree** — groups (plain folders) and databases (folders with `manifest.current`), at any
//!    depth. A database opens in its own tab; a group offers "new database" and "attach folder".
//! 3. **Dialog** — one modal for both actions, with a folder browser for attaching, because the
//!    browser itself has no filesystem access (`GET /fs/list` on the sidecar).

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn esc(s: &str) -> String {
    crate::view::style::esc_html(s)
}

fn tr(s: &str) -> String {
    crate::i18n::t(s)
}

/// The address this page acts on: the one in the address field (what the user typed and what
/// "Connect" persisted), otherwise the saved setting. Deliberately *not* the active session's
/// address — a connection without a database has no session, and when a session for another
/// address is still open, acting on it would create the database on the wrong Sidecar (found
/// by the empty-sidecar check: the group and its database landed on 8091 instead of the empty
/// one the user had just connected to).
fn sidecar_base() -> String {
    crate::db::connect::base_from(Some(input_val("dbs-url")), &crate::ui::topbar::saved_address())
}

/// Tells the Sidecar block that the address answered although it holds no database. The
/// tree below it is loaded right after, from the same address.
pub fn note_reachable_without_db(base: &str) {
    set_conn(&format!("{} {base} · {}", tr("connected"), tr("no database")), "ok");
}

fn status(t: &str) {
    if let Some(e) = document().get_element_by_id("dbs-status") {
        e.set_text_content(Some(t));
    }
}

fn set_conn(text: &str, state: &str) {
    if let Some(e) = document().get_element_by_id("dbs-conn") {
        e.set_text_content(Some(text));
        e.set_class_name(&format!("conn-status status-pill status-{state}"));
    }
}

fn input_val(id: &str) -> String {
    document()
        .get_element_by_id(id)
        .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
        .map(|i| i.value())
        .unwrap_or_default()
}

fn set_input(id: &str, value: &str) {
    if let Some(e) = document()
        .get_element_by_id(id)
        .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
    {
        e.set_value(value);
    }
}

fn show(id: &str, visible: bool) {
    if let Some(e) = document().get_element_by_id(id) {
        e.set_attribute("hidden", if visible { "false" } else { "true" }).ok();
        if visible {
            e.remove_attribute("hidden").ok();
        }
    }
}

pub fn render_dbs() {
    let Some(page) = document().get_element_by_id("page-dbs") else { return };
    let saved = crate::appearance::web::load().db_url;
    let saved = if saved.is_empty() { crate::appearance::DEFAULT_DB_URL.to_string() } else { saved };
    page.set_inner_html(&format!(
        r#"<div class="card page-card">
             <h2>{databases}</h2>

             <section class="dbs-section">
               <h3>{sidecar}</h3>
               <div class="dbs-row">
                 <label for="dbs-url" class="dbs-label">{address}</label>
                 <input id="dbs-url" class="db-url" value="{saved}" placeholder="http://127.0.0.1:8091">
                 <button id="dbs-connect" class="btn btn-primary">{connect}</button>
                 <button id="dbs-check" class="btn">{check}</button>
                 <span id="dbs-conn" class="conn-status status-pill">{not_connected}</span>
               </div>
               <div class="dbs-row">
                 <label for="dbs-mode" class="dbs-label">{port_mode}</label>
                 <select id="dbs-mode" class="db-url">
                   <option value="static">{mode_static}</option>
                   <option value="dynamic">{mode_dynamic}</option>
                 </select>
                 <span id="dbs-mode-hint" class="hint">{mode_static_hint}</span>
               </div>
               <p class="hint">{sidecar_what}</p>
               <p class="hint">{sidecar_gate}</p>
             </section>

             <section class="dbs-section">
               <div class="dbs-row">
                 <h3>{tree_title}</h3>
                 <input id="dbs-search" class="db-url" placeholder="{search_ph}" title="{search_title}">
                 <button id="dbs-refresh" class="btn">{refresh}</button>
                 <span id="dbs-count" class="hint"></span>
               </div>
               <p class="hint">{root}: <span id="dbs-root">—</span> · {default_db}: <strong id="dbs-default">—</strong></p>
               <div class="dbs-row">
                 <label for="dbs-new-group" class="dbs-label">{new_group_label}</label>
                 <input id="dbs-new-group" class="db-url" placeholder="{new_group}" title="{new_group_title}">
                 <button id="dbs-create-group" class="btn">{create_group}</button>
               </div>
               <div id="dbs-tree" class="dbs-tree"><p class="hint">{loading}</p></div>
               <p class="hint">{menu_hint}</p>
               <p id="dbs-status" class="conn-status"></p>
             </section>

             <div id="db-dialog" class="db-dialog" hidden>
               <div class="db-dialog-card">
                 <h3 id="db-dialog-title">—</h3>
                 <p class="hint" id="db-dialog-group"></p>
                 <div id="db-dialog-create">
                   <div class="dbs-row">
                     <label for="db-dialog-name" class="dbs-label">{name}</label>
                     <input id="db-dialog-name" class="db-url" placeholder="{name_ph}">
                   </div>
                 </div>
                 <div id="db-dialog-attach" hidden>
                   <div class="dbs-row">
                     <label for="db-dialog-path" class="dbs-label">{source}</label>
                     <input id="db-dialog-path" class="db-url" placeholder="{db_path_ph}">
                     <button id="db-browse" class="btn">{browse}</button>
                   </div>
                   <div id="db-browser" class="db-browser" hidden>
                     <div class="dbs-row">
                       <button id="db-browser-up" class="btn btn-tiny" title="{up_title}">↑</button>
                       <button id="db-browser-root" class="btn btn-tiny" title="{root_title}">{root}</button>
                       <button id="db-browser-home" class="btn btn-tiny" title="{home_title}">{home}</button>
                       <input id="db-browser-path" class="db-url" placeholder="{browser_path_ph}" title="{path_title}">
                       <button id="db-browser-use" class="btn btn-tiny" title="{use_title}">{use_folder}</button>
                     </div>
                     <span id="db-browser-crumbs" class="db-crumbs"></span>
                     <div id="db-browser-list" class="db-browser-list"></div>
                   </div>
                   <p class="hint">{attach_hint}</p>
                 </div>
                 <div class="dbs-row db-dialog-actions">
                   <button id="db-dialog-ok" class="btn btn-primary">{ok}</button>
                   <button id="db-dialog-cancel" class="btn">{cancel}</button>
                 </div>
               </div>
             </div>

             <div id="db-import" class="db-dialog" hidden>
               <div class="db-dialog-card">
                 <h3 id="db-import-title">—</h3>
                 <p class="hint">{import_hint}</p>
                 <div class="dbs-row">
                   <label class="dbs-label" for="db-import-file">{file}</label>
                   <input id="db-import-file" type="file" accept=".json,.csv">
                 </div>
                 <p class="hint" id="db-import-preview"></p>
                 <div class="dbs-row db-dialog-actions">
                   <button id="db-import-ok" class="btn btn-primary" disabled>{import_go}</button>
                   <button id="db-import-cancel" class="btn">{cancel}</button>
                 </div>
               </div>
             </div>

             <div id="db-menu" class="db-menu" hidden></div>

             <details class="dbs-guide">
               <summary>{guide_title}</summary>
               <div class="hint">
                 <p>{guide_1}</p>
                 <p><code>overgraphd --root &lt;root&gt; --port 8091</code> · {guide_2}</p>
                 <p><code>overgraphd --root &lt;root&gt; --port 0</code> · {guide_port}</p>
                 <p><code>{path_scheme}</code> · {guide_3}</p>
                 <p>{guide_4}</p>
               </div>
             </details>
           </div>"#,
        databases = tr("Databases"),
        path_scheme = tr("&lt;root&gt;/&lt;group&gt;/&lt;db&gt;"),
        sidecar = tr("Sidecar"),
        address = tr("Address"),
        connect = tr("Connect"),
        check = tr("Check"),
        not_connected = tr("not connected"),
        port_mode = tr("Port"),
        mode_static = tr("static (fixed address)"),
        mode_dynamic = tr("dynamic (--port 0)"),
        mode_static_hint = tr("The address above is used as entered."),
        sidecar_what = tr("A sidecar (overgraphd) is the process that holds the Overgraph databases on this machine. The UI runs in the browser and cannot read folders itself, so every request goes to this address."),
        sidecar_gate = tr("Only local origins are answered; for another host start the sidecar with --bind and --allow-origin."),
        tree_title = tr("Groups & databases"),
        search_ph = tr("Search …"),
        search_title = tr("Filters the tree below"),
        refresh = tr("Refresh"),
        root = tr("Root"),
        default_db = tr("default"),
        new_group_label = tr("Group"),
        new_group = tr("New group, a/b allowed …"),
        new_group_title = tr("A group is a folder; spaces are allowed (\"Test Group 1\")"),
        create_group = tr("Create"),
        loading = tr("loading …"),
        name = tr("Name"),
        name_ph = tr("database name"),
        db_path_ph = tr("/path/to/database"),
        source = tr("Folder"),
        browse = tr("Browse …"),
        up_title = tr("One folder up"),
        root_title = tr("Jump to the sidecar root"),
        home_title = tr("Jump to the home folder of the sidecar user"),
        path_title = tr("Type a path and press Enter"),
        browser_path_ph = tr("/path/to/folder"),
        home = tr("Home"),
        use_folder = tr("Use this folder"),
        use_title = tr("Takes the folder shown in the browser as the source"),
        menu_hint = tr("Right-click a group or a database for its actions."),
        import_hint = tr("A database holds nodes and edges. A JSON or CSV file (Overgraph export, GEXF-converted or hand-written) is imported into this database — elementKey decides whether an element is created or updated."),
        file = tr("File"),
        import_go = tr("Import"),
        attach_hint = tr("Attaching links the folder instead of copying it: the data stays where it is, so no other program may have that database open at the same time."),
        ok = tr("Create"),
        cancel = tr("Cancel"),
        guide_title = tr("How do I get my local database in here?"),
        guide_1 = tr("The UI does not read files itself: a sidecar (overgraphd) serves the databases that lie under its root directory. Start it with"),
        guide_2 = tr("the root is a normal folder on this machine."),
        guide_port = tr("--port 0 lets the OS pick a free port; the sidecar writes the address to <root>/.overgraphd-port and prints it."),
        guide_3 = tr("one folder per database (deeper nesting allowed). Copy or attach an existing database there."),
        guide_4 = tr("After that: Refresh — click a database to open it."),
    ));
    wire_dbs();
    sync_sidecar_block();
    load_dbs();
}

/// The dialog remembers what it was opened for: a database to create, or a folder to attach.
#[derive(Clone, Default)]
struct Dialog {
    mode: String,
    group: String,
    path: String,
}

thread_local! {
    static DIALOG: std::cell::RefCell<Dialog> = std::cell::RefCell::new(Dialog::default());
}

fn open_dialog(mode: &str, group: &str) {
    DIALOG.with(|d| {
        let mut d = d.borrow_mut();
        d.mode = mode.to_string();
        d.group = group.to_string();
        d.path.clear();
    });
    let title = if mode == "attach" { tr("Attach a folder to") } else { tr("New database in") };
    if let Some(t) = document().get_element_by_id("db-dialog-title") {
        t.set_text_content(Some(&format!("{title}: {}", if group.is_empty() { tr("(root)") } else { group.to_string() })));
    }
    if let Some(g) = document().get_element_by_id("db-dialog-group") {
        g.set_text_content(Some(&tr(if mode == "attach" {
            "the folder must hold manifest.current — a database, not a folder of databases"
        } else {
            "a new database starts empty and opens in its own tab"
        })));
    }
    show("db-dialog-create", mode != "attach");
    show("db-dialog-attach", mode == "attach");
    show("db-browser", false);
    set_input("db-dialog-name", "");
    set_input("db-dialog-path", "");
    if let Some(b) = document().get_element_by_id("db-dialog-ok") {
        b.set_text_content(Some(&tr(if mode == "attach" { "Attach" } else { "Create" })));
    }
    show("db-dialog", true);
}

fn close_dialog() {
    show("db-dialog", false);
}

// ---------------------------------------------------------------- Context menu

/// What the context menu was opened on: a database, a group, or nothing (empty area).
#[derive(Clone, Default)]
struct MenuTarget {
    kind: String,
    key: String,
}

thread_local! {
    static MENU_TARGET: std::cell::RefCell<MenuTarget> = std::cell::RefCell::new(MenuTarget::default());
    /// The document-wide listeners (Escape, click-away) are attached once — `wire_dbs` runs
    /// again after every re-render, and a listener per render would pile up.
    static MENU_DOC_WIRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn close_menu() {
    show("db-menu", false);
}

// ---------------------------------------------------------------- Import in ein db-item

// The database the import dialog writes into, plus the file content read from disk (the
// browser can read the file, the Sidecar cannot see it).
thread_local! {
    static IMPORT_TARGET: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static IMPORT_DATA: std::cell::RefCell<(String, String)> = const { std::cell::RefCell::new((String::new(), String::new())) };
}

fn close_import() {
    show("db-import", false);
}

/// A database item is not only a folder: it holds nodes and edges. This dialog adds data to an
/// existing database — before, a database could only be created empty or linked as a folder.
fn open_import(key: &str) {
    IMPORT_TARGET.with(|t| *t.borrow_mut() = key.to_string());
    IMPORT_DATA.with(|d| *d.borrow_mut() = (String::new(), String::new()));
    if let Some(t) = document().get_element_by_id("db-import-title") {
        t.set_text_content(Some(&format!("{}: {key}", tr("Add data"))));
    }
    if let Some(p) = document().get_element_by_id("db-import-preview") {
        p.set_text_content(Some(""));
    }
    if let Some(b) = document().get_element_by_id("db-import-ok").and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
        let _ = b.set_attribute("disabled", "true");
    }
    if let Some(i) = document().get_element_by_id("db-import-file").and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok()) {
        i.set_value("");
    }
    show("db-import", true);
}

/// Opens the menu at the pointer. The entries depend on what was right-clicked — a database
/// offers what you do with a database, a group what you create inside it.
fn open_menu(kind: &str, key: &str, x: i32, y: i32) {
    MENU_TARGET.with(|m| {
        let mut m = m.borrow_mut();
        m.kind = kind.to_string();
        m.key = key.to_string();
    });
    let Some(menu) = document().get_element_by_id("db-menu") else { return };
    let item = |id: &str, label: &str| {
        format!("<button class=\"db-menu-item\" data-menu=\"{id}\">{}</button>", esc(label))
    };
    let mut html = String::new();
    match kind {
        "db" => {
            html.push_str(&item("open", &tr("Open in a tab")));
            html.push_str(&item("import", &tr("Add data (import a file) …")));
            html.push_str(&item("browse", &tr("Show the folder in the browser")));
        }
        "group" => {
            html.push_str(&item("create", &tr("New database here …")));
            html.push_str(&item("attach", &tr("Attach a folder here …")));
            html.push_str(&item("subgroup", &tr("New sub-group …")));
        }
        _ => html.push_str(&item("newgroup", &tr("New group …"))),
    }
    html.push_str(&item("refresh", &tr("Refresh")));
    menu.set_inner_html(&html);
    let Some(el) = menu.dyn_ref::<web_sys::HtmlElement>() else { return };
    let _ = el.style().set_property("left", &format!("{x}px"));
    let _ = el.style().set_property("top", &format!("{y}px"));
    show("db-menu", true);
    // Keep it inside the viewport: a menu opened at the right or bottom edge would hang out.
    let rect = el.get_bounding_client_rect();
    if let Some(win) = web_sys::window() {
        let w = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
        let h = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
        if rect.right() > w {
            let _ = el.style().set_property("left", &format!("{}px", (x as f64 - rect.width()).max(0.0)));
        }
        if rect.bottom() > h {
            let _ = el.style().set_property("top", &format!("{}px", (y as f64 - rect.height()).max(0.0)));
        }
    }
}

/// The parent group of a key (`a/b/c` -> `a/b`; `db` -> "").
fn parent_group(key: &str) -> String {
    key.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default()
}

fn run_menu_action(action: &str) {
    let (_kind, key) = MENU_TARGET.with(|m| {
        let m = m.borrow();
        (m.kind.clone(), m.key.clone())
    });
    close_menu();
    match action {
        "open" => {
            let base = sidecar_base();
            status(&format!("{} {key} …", tr("opening")));
            crate::ui::topbar::open_db_tab(&base, &key);
            load_dbs();
        }
        "create" => open_dialog("create", &key),
        "import" => open_import(&key),
        "attach" => open_dialog("attach", &key),
        "subgroup" => {
            set_input("dbs-new-group", &format!("{key}/"));
            focus("dbs-new-group");
            status(&tr("name the sub-group — \"group/sub\" creates it below \"group\""));
        }
        "newgroup" => {
            focus("dbs-new-group");
            status(&tr("name the group — \"a/b\" is allowed"));
        }
        "browse" => {
            // The database lives at <root>/<key>; its parent is where the browser should look.
            let root = TREE.with(|t| t.borrow().root.clone());
            let abs = format!("{}/{}", root.trim_end_matches('/'), key);
            open_dialog("attach", &parent_group(&key));
            browse_to(&parent_of(&abs));
            status(&format!("{} {abs}", tr("database folder")));
        }
        "refresh" => load_dbs(),
        _ => {}
    }
}

fn focus(id: &str) {
    if let Some(e) = document().get_element_by_id(id).and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
        let _ = e.focus();
    }
}

fn parent_of(path: &str) -> String {
    std::path::Path::new(path)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "/".to_string())
}

fn wire_dbs() {
    // ---- Sidecar: connect / verify address
    if let Some(b) = document().get_element_by_id("dbs-connect") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let url = input_val("dbs-url").trim().to_string();
            if url.is_empty() {
                set_conn(&tr("enter an address"), "err");
                return;
            }
            set_conn(&tr("connecting …"), "pending");
            crate::ui::topbar::connect_to(&url);
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("dbs-check") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let url = input_val("dbs-url").trim().to_string();
            if url.is_empty() {
                set_conn(&tr("enter an address"), "err");
                return;
            }
            set_conn(&tr("checking …"), "pending");
            spawn_local(async move {
                match crate::db::client::get_projects(&url).await {
                    Ok(_) => set_conn(&format!("{} {}", tr("reachable at"), url), "ok"),
                    Err(e) => set_conn(&format!("{}: {e}", tr("Error")), "err"),
                }
            });
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Port-Modus erklaert sich selbst: statisch = Adresse gilt, dynamisch = --port 0
    if let Some(sel) = document().get_element_by_id("dbs-mode") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let mode = document()
                .get_element_by_id("dbs-mode")
                .and_then(|e| e.dyn_into::<web_sys::HtmlSelectElement>().ok())
                .map(|s| s.value())
                .unwrap_or_default();
            let text = if mode == "dynamic" {
                tr("Start the sidecar with --port 0: it picks a free port and writes the address to <root>/.overgraphd-port. Paste that address here — the UI cannot read the file itself.")
            } else {
                tr("The address above is used as entered.")
            };
            if let Some(h) = document().get_element_by_id("dbs-mode-hint") {
                h.set_text_content(Some(&text));
            }
        }) as Box<dyn FnMut(_)>);
        sel.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // ---- Suche / Aktualisieren
    if let Some(inp) = document().get_element_by_id("dbs-search") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let v = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
                .map(|i| i.value())
                .unwrap_or_default();
            render_tree(&v);
        }) as Box<dyn FnMut(_)>);
        inp.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("dbs-refresh") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| load_dbs()) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // ---- Create group
    if let Some(b) = document().get_element_by_id("dbs-create-group") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let name = input_val("dbs-new-group").trim().to_string();
            let base = sidecar_base();
            if name.is_empty() {
                status(&tr("enter a group name"));
                return;
            }
            status(&format!("{} {name} …", tr("creating group")));
            spawn_local(async move {
                match crate::db::client::post_group(&base, &name).await {
                    Ok(_) => {
                        status(&format!("{} {name} {}", tr("group"), tr("created")));
                        set_input("dbs-new-group", "");
                        load_dbs();
                        crate::ui::sidebar::render_sidebar_dbs();
                    }
                    Err(e) => status(&format!("{}: {e}", tr("Error"))),
                }
            });
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // ---- Tree: click on database = tab; click on a group action = dialog.
    // `closest` instead of `e.target`: a click on the text of a row must count, not only
    // the edge — most clicks failed exactly because of that.
    if let Some(tree) = document().get_element_by_id("dbs-tree") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(target) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
            if let Some(action) = target.closest("[data-action]").ok().flatten() {
                e.prevent_default(); // a click on the action must not collapse the group
                let mode = action.get_attribute("data-action").unwrap_or_default();
                let group = action.get_attribute("data-group").unwrap_or_default();
                open_dialog(&mode, &group);
                return;
            }
            let Some(item) = target.closest(".db-item[data-key]").ok().flatten() else { return };
            let Some(key) = item.get_attribute("data-key") else { return };
            let base = sidecar_base();
            status(&format!("{} {key} …", tr("opening")));
            crate::ui::topbar::open_db_tab(&base, &key);
            load_dbs();
        }) as Box<dyn FnMut(_)>);
        tree.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // ---- Context menu
    if let Some(page) = document().get_element_by_id("page-dbs") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(ev) = e.dyn_ref::<web_sys::MouseEvent>() else { return };
            let Some(target) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
            // In input fields the native menu remains (copy/paste).
            if target.closest("input, textarea, select").ok().flatten().is_some() {
                return;
            }
            e.prevent_default();
            if let Some(db) = target.closest(".db-item[data-key]").ok().flatten() {
                open_menu("db", &db.get_attribute("data-key").unwrap_or_default(), ev.client_x(), ev.client_y());
            } else if let Some(g) = target.closest(".db-group[data-key]").ok().flatten() {
                open_menu("group", &g.get_attribute("data-key").unwrap_or_default(), ev.client_x(), ev.client_y());
            } else if target.closest("#dbs-tree").ok().flatten().is_some() {
                open_menu("", "", ev.client_x(), ev.client_y());
            } else {
                close_menu();
            }
        }) as Box<dyn FnMut(_)>);
        page.add_event_listener_with_callback("contextmenu", cb.as_ref().unchecked_ref()).ok();
        cb.forget();

        // A click next to the menu closes it (the menu stops its own clicks).
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let inside = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                .and_then(|t| t.closest("#db-menu").ok().flatten())
                .is_some();
            if !inside {
                close_menu();
            }
        }) as Box<dyn FnMut(_)>);
        page.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(menu) = document().get_element_by_id("db-menu") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(target) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
            let Some(item) = target.closest("[data-menu]").ok().flatten() else { return };
            e.prevent_default();
            e.stop_propagation();
            run_menu_action(&item.get_attribute("data-menu").unwrap_or_default());
        }) as Box<dyn FnMut(_)>);
        menu.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Escape closes menu and dialog — attached once, not once per render.
    MENU_DOC_WIRED.with(|wired| {
        if wired.get() {
            return;
        }
        wired.set(true);
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
                let Some(ke) = e.dyn_ref::<web_sys::KeyboardEvent>() else { return };
                if ke.key() == "Escape" {
                    close_menu();
                    close_dialog();
                    close_import();
                }
            }) as Box<dyn FnMut(_)>);
            doc.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref()).ok();
            cb.forget();
        }
    });

    // ---- Import in ein vorhandenes db-item
    if let Some(input) = document().get_element_by_id("db-import-file") {
        let input = input.unchecked_into::<web_sys::HtmlInputElement>();
        let input2 = input.clone();
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let input = &input2;
            // Read FIRST: setting `value` to "" resets the file list, so a clear before the
            // read throws the chosen file away — the handler then never saw a file at all.
            let Some(files) = input.files() else { return };
            let Some(file) = files.get(0) else { return };
            input.set_value("");
            let name = file.name();
            let fmt = if name.to_ascii_lowercase().ends_with(".csv") { "csv" } else { "json" };
            let reader = match web_sys::FileReader::new() {
                Ok(r) => r,
                Err(_) => return,
            };
            let reader2 = reader.clone();
            let onload = Closure::wrap(Box::new(move |_: web_sys::Event| {
                let Ok(res) = reader2.result() else { return };
                let Some(text) = res.as_string() else { return };
                IMPORT_DATA.with(|d| *d.borrow_mut() = (fmt.to_string(), text.clone()));
                let preview = match fmt {
                    "csv" => format!("{} CSV · {} Bytes", text.lines().count().saturating_sub(1), text.len()),
                    _ => match crate::query::json::parse(&text) {
                        Ok(j) => {
                            let n = j.get("nodes").and_then(|v| v.as_arr()).map(|a| a.len()).unwrap_or(0);
                            let e = j.get("edges").and_then(|v| v.as_arr()).map(|a| a.len()).unwrap_or(0);
                            format!("{n} {} · {e} {} · {} Bytes", tr("nodes"), tr("edges"), text.len())
                        }
                        Err(e) => format!("{}: {e}", tr("Preview: parse error")),
                    },
                };
                if let Some(p) = document().get_element_by_id("db-import-preview") {
                    p.set_text_content(Some(&format!("{}: {name} — {preview}", tr("File"))));
                }
                if let Some(b) = document().get_element_by_id("db-import-ok").and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
                    let _ = b.remove_attribute("disabled");
                }
            }) as Box<dyn FnMut(_)>);
            reader.set_onload(Some(onload.as_ref().unchecked_ref()));
            onload.forget();
            let _ = reader.read_as_text(&file);
        }) as Box<dyn FnMut(_)>);
        input.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("db-import-cancel") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| close_import()) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("db-import-ok") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let key = IMPORT_TARGET.with(|t| t.borrow().clone());
            let (fmt, text) = IMPORT_DATA.with(|d| d.borrow().clone());
            if key.is_empty() || text.is_empty() {
                status(&tr("choose a file first"));
                return;
            }
            let base = sidecar_base();
            status(&format!("{} {fmt} → {key} …", tr("Import")));
            let key2 = key.clone();
            spawn_local(async move {
                match crate::db::client::post_import(&base, &key2, &fmt, &text).await {
                    Ok(body) => {
                        // The Sidecar answers with the number of imported elements.
                        let ok = crate::query::json::parse(&body).ok();
                        let num = |k: &str| ok.as_ref().and_then(|j| j.get(k)).and_then(|v| match v {
                            crate::query::json::Json::Num(n) => Some(*n as u64),
                            _ => None,
                        });
                        let (n, e) = (num("nodes").unwrap_or(0), num("edges").unwrap_or(0));
                        status(&format!("{}: {n} {} · {e} {} → {key2}", tr("imported"), tr("nodes"), tr("edges")));
                        close_import();
                        load_dbs();
                        // Show the data that just arrived — a tab that stays empty otherwise.
                        let active = crate::ui::SESSION
                            .with(|s| s.borrow().active().map(|h| h.db_key.clone()))
                            .unwrap_or_default();
                        if active == key2 {
                            crate::ui::query_view::show_active_db();
                        }
                    }
                    Err(e) => status(&format!("{}: {e}", tr("Error"))),
                }
            });
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // ---- Dialog
    if let Some(b) = document().get_element_by_id("db-dialog-cancel") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| close_dialog()) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("db-dialog-ok") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let (mode, group) = DIALOG.with(|d| (d.borrow().mode.clone(), d.borrow().group.clone()));
            let base = sidecar_base();
            if mode == "attach" {
                let from = input_val("db-dialog-path").trim().to_string();
                let name = input_val("db-dialog-name").trim().to_string();
                let name = if name.is_empty() {
                    from.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
                } else {
                    name
                };
                if from.is_empty() || name.is_empty() {
                    status(&tr("choose a folder first"));
                    return;
                }
                status(&format!("{} {group}/{name} …", tr("attaching")));
                spawn_local(async move {
                    match crate::db::client::post_attach(&base, &from, &group, &name).await {
                        Ok(_) => {
                            status(&format!("{}: {group}/{name}", tr("folder attached")));
                            close_dialog();
                            load_dbs();
                            crate::ui::sidebar::render_sidebar_dbs();
                        }
                        Err(e) => status(&format!("{}: {e}", tr("Error"))),
                    }
                });
                return;
            }
            let name = input_val("db-dialog-name").trim().trim_matches('/').to_string();
            if name.is_empty() {
                status(&tr("enter a database name"));
                return;
            }
            let key = if group.is_empty() { name.clone() } else { format!("{group}/{name}") };
            status(&format!("{} {key} …", tr("creating")));
            let base2 = base.clone();
            let key2 = key.clone();
            spawn_local(async move {
                match crate::db::client::post_db_create(&base2, &key2).await {
                    Ok(_) => {
                        status(&format!("{}: {key2}", tr("database created")));
                        close_dialog();
                        crate::ui::topbar::open_db_tab(&base2, &key2);
                        load_dbs();
                        crate::ui::sidebar::render_sidebar_dbs();
                    }
                    Err(e) => status(&format!("{}: {e}", tr("Error"))),
                }
            });
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("db-browse") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            show("db-browser", true);
            browse_to(&input_val("db-dialog-path"));
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("db-browser-up") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let path = DIALOG.with(|d| d.borrow().path.clone());
            let parent = std::path::Path::new(&path)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| "/".to_string());
            browse_to(&parent);
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Shortcuts: the sidecar's home directory is rarely what one is looking for — the
    // sidecar's root is the place where the databases live.
    if let Some(b) = document().get_element_by_id("db-browser-root") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let root = TREE.with(|t| t.borrow().root.clone());
            if root.is_empty() {
                status(&tr("the root is unknown — connect and refresh first"));
                return;
            }
            browse_to(&root);
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(b) = document().get_element_by_id("db-browser-home") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| browse_to("")) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // A path can also be typed or pasted — otherwise one would have to click down to a deep
    // folder by clicking.
    if let Some(inp) = document().get_element_by_id("db-browser-path") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(ke) = e.dyn_ref::<web_sys::KeyboardEvent>() else { return };
            if ke.key() != "Enter" {
                return;
            }
            e.prevent_default();
            let path = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
                .map(|i| i.value())
                .unwrap_or_default();
            browse_to(&path);
        }) as Box<dyn FnMut(_)>);
        inp.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(crumbs) = document().get_element_by_id("db-browser-crumbs") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(target) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
            let Some(crumb) = target.closest(".db-crumb[data-path]").ok().flatten() else { return };
            e.prevent_default();
            browse_to(&crumb.get_attribute("data-path").unwrap_or_default());
        }) as Box<dyn FnMut(_)>);
        crumbs.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // "Adopt this folder": without it, only a folder *with* a database was selectable
    // in the browser — the open folder itself could not be set as source.
    if let Some(b) = document().get_element_by_id("db-browser-use") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let here = DIALOG.with(|d| d.borrow().path.clone());
            if here.is_empty() {
                status(&tr("browse to a folder first"));
                return;
            }
            set_input("db-dialog-path", &here);
            if input_val("db-dialog-name").trim().is_empty() {
                let name = here.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
                set_input("db-dialog-name", &name);
            }
            status(&format!("{} {here}", tr("selected")));
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Selection in the browser: open folder or adopt as source
    if let Some(list) = document().get_element_by_id("db-browser-list") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(target) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
            let Some(row) = target.closest("[data-path]").ok().flatten() else { return };
            let path = row.get_attribute("data-path").unwrap_or_default();
            let is_db = row.get_attribute("data-database").is_some();
            if is_db {
                set_input("db-dialog-path", &path);
                let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
                set_input("db-dialog-name", &name);
                status(&format!("{} {path}", tr("selected")));
            } else {
                browse_to(&path);
            }
        }) as Box<dyn FnMut(_)>);
        list.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
}

/// Loads a directory into the dialog's browser. Directories holding a database are marked and
/// selectable; a plain folder is entered.
fn browse_to(path: &str) {
    let base = sidecar_base();
    let path = path.trim().to_string();
    spawn_local(async move {
        match crate::db::client::get_fs_list(&base, &path).await {
            Ok(body) => {
                let Ok(j) = crate::query::json::parse(&body) else { return };
                let here = j.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
                DIALOG.with(|d| d.borrow_mut().path = here.clone());
                set_input("db-browser-path", &here);
                // Breadcrumb: every level clickable, so a folder deep down is reachable in one
                // click instead of pressing "up" ten times.
                let mut crumbs = String::new();
                let mut acc = String::new();
                for seg in here.split('/').filter(|s| !s.is_empty()) {
                    acc.push('/');
                    acc.push_str(seg);
                    crumbs.push_str(&format!(
                        "<button class=\"db-crumb\" data-path=\"{}\" title=\"{}\">/{}</button>",
                        esc(&acc),
                        esc(&acc),
                        esc(seg)
                    ));
                }
                if let Some(c) = document().get_element_by_id("db-browser-crumbs") {
                    c.set_inner_html(&crumbs);
                }
                if input_val("db-dialog-path").is_empty() {
                    set_input("db-dialog-path", &here);
                }
                let mut html = String::new();
                if let Some(list) = j.get("entries").and_then(|v| v.as_arr()) {
                    for e in list {
                        let name = e.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        let path = e.get("path").and_then(|v| v.as_str()).unwrap_or("");
                        let is_db = matches!(e.get("database"), Some(crate::query::json::Json::Bool(true)));
                        html.push_str(&format!(
                            "<button class=\"db-browser-row{}\" data-path=\"{}\"{} title=\"{}\"><span class=\"db-browser-icon\">{}</span> {}</button>",
                            if is_db { " is-db" } else { "" },
                            esc(path),
                            if is_db { " data-database=\"1\"" } else { "" },
                            esc(path),
                            if is_db { "▣" } else { "▸" },
                            esc(name)
                        ));
                    }
                }
                if html.is_empty() {
                    html = format!("<p class=\"hint\">{}</p>", tr("no subfolders"));
                }
                if let Some(l) = document().get_element_by_id("db-browser-list") {
                    l.set_inner_html(&html);
                }
            }
            Err(e) => status(&format!("{}: {e}", tr("Error"))),
        }
    });
}

/// One node of the tree, as the sidecar reports it.
#[derive(Clone)]
struct Row {
    key: String,
    name: String,
    is_group: bool,
    databases: u64,
    linked: bool,
    nodes: Option<u64>,
    edges: Option<u64>,
}

#[derive(Default)]
struct Tree {
    root: String,
    default: String,
    open: Vec<String>,
    current: String,
    rows: Vec<Row>,
}

thread_local! {
    static TREE: std::cell::RefCell<Tree> = std::cell::RefCell::new(Tree::default());
}

/// Fills the Sidecar block from the settings: the address field holds the address the user
/// connected to last (or the default), the pill says whether *that* address is the one a tab
/// is open on. Rendering must not overwrite the field with another address — the address is
/// the setting, and a second sidecar next to the first one is exactly what this page is for.
fn sync_sidecar_block() {
    let saved = crate::ui::topbar::saved_address();
    set_input("dbs-url", &saved);
    let same = crate::ui::topbar::session_matches_saved_address();
    if same {
        set_conn(&format!("{} {saved}", tr("connected")), "ok");
    } else {
        set_conn(&tr("not connected"), "none");
    }
}

pub fn load_dbs() {
    let base = sidecar_base();
    spawn_local(async move {
        match crate::db::client::get_projects(&base).await {
            Ok(body) => {
                let Ok(j) = crate::query::json::parse(&body) else { status(&tr("response not parseable")); return };
                let root = j.get("root").and_then(|v| v.as_str()).unwrap_or("—").to_string();
                let default = j.get("default").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let mut open: Vec<String> = Vec::new();
                if let Some(list) = j.get("open").and_then(|v| v.as_arr()) {
                    open = list.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect();
                }
                if let Some(r) = document().get_element_by_id("dbs-root") {
                    r.set_text_content(Some(&root));
                }
                if let Some(d) = document().get_element_by_id("dbs-default") {
                    d.set_text_content(Some(if default.is_empty() { "—" } else { &default }));
                }
                let current = crate::ui::SESSION
                    .with(|s| s.borrow().active().map(|h| h.db_key.clone()))
                    .unwrap_or_default();
                let mut rows: Vec<Row> = Vec::new();
                if let Some(list) = j.get("nodes").and_then(|v| v.as_arr()) {
                    for n in list {
                        let key = n.get("key").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        if key.is_empty() {
                            continue;
                        }
                        let num = |field: &str| match n.get(field) {
                            Some(crate::query::json::Json::Num(f)) => Some(*f as u64),
                            _ => None,
                        };
                        rows.push(Row {
                            name: n.get("name").and_then(|v| v.as_str()).unwrap_or(&key).to_string(),
                            is_group: n.get("kind").and_then(|v| v.as_str()) == Some("group"),
                            databases: num("databases").unwrap_or(0),
                            linked: matches!(n.get("linked"), Some(crate::query::json::Json::Bool(true))),
                            nodes: num("nodes"),
                            edges: num("edges"),
                            key,
                        });
                    }
                }
                TREE.with(|t| {
                    let mut t = t.borrow_mut();
                    t.root = root;
                    t.default = default;
                    t.open = open;
                    t.current = current;
                    t.rows = rows;
                });
                let filter = input_val("dbs-search");
                render_tree(&filter);
                if TREE.with(|t| t.borrow().rows.is_empty()) {
                    status(&tr("the root is empty — create a group, or attach an existing database folder"));
                } else {
                    status(&tr("updated"));
                }
            }
            Err(e) => {
                status(&format!("{}: {e}", tr("Error")));
                set_conn(&format!("{}: {e}", tr("Error")), "err");
            }
        }
    });
}

/// Renders the tree. Rows arrive sorted by key, so a group is always followed by its children —
/// the renderer walks them with a stack of open groups and nests `<details>` accordingly.
fn render_tree(filter: &str) {
    let Some(tree) = document().get_element_by_id("dbs-tree") else { return };
    let (default, open, current, rows) = TREE.with(|t| {
        let t = t.borrow();
        (t.default.clone(), t.open.clone(), t.current.clone(), t.rows.clone())
    });
    let f = filter.trim().to_lowercase();
    let hit = |r: &Row| f.is_empty() || r.key.to_lowercase().contains(&f);
    let visible: Vec<bool> = rows
        .iter()
        .map(|r| {
            if hit(r) {
                return true;
            }
            let prefix = format!("{}/", r.key);
            rows.iter().any(|c| c.key.starts_with(&prefix) && hit(c))
        })
        .collect();

    let mut html = String::new();
    let mut stack: Vec<String> = Vec::new();
    let mut gezeigt = 0usize;
    for (i, r) in rows.iter().enumerate() {
        if !visible[i] {
            continue;
        }
        // Close groups that are no longer ancestors
        while let Some(top) = stack.last() {
            if r.key.starts_with(&format!("{top}/")) {
                break;
            }
            html.push_str("</div></details>");
            stack.pop();
        }
        if r.is_group {
            let label = if r.databases == 1 {
                format!("1 {}", tr("database"))
            } else {
                format!("{} {}", r.databases, tr("databases"))
            };
            html.push_str(&format!(
                "<details class=\"db-group\" data-key=\"{}\" open><summary>\
                   <span class=\"db-group-name\">{}</span>\
                   <span class=\"hint db-group-count\">{label}</span>\
                   <span class=\"db-group-actions\">\
                     <button class=\"btn btn-tiny\" data-action=\"create\" data-group=\"{}\" title=\"{}\">{}</button>\
                     <button class=\"btn btn-tiny\" data-action=\"attach\" data-group=\"{}\" title=\"{}\">{}</button>\
                   </span>\
                 </summary><div class=\"db-group-body\">",
                esc(&r.key),
                esc(&r.name),
                esc(&r.key),
                esc(&tr("create a database in this group")),
                esc(&tr("+ Database")),
                esc(&r.key),
                esc(&tr("attach an existing folder into this group")),
                esc(&tr("+ Folder")),
            ));
            stack.push(r.key.clone());
            continue;
        }
        gezeigt += 1;
        let mut badges = String::new();
        if r.key == default {
            badges.push_str(&format!(" <span class=\"hint\">· {}</span>", tr("default")));
        }
        if open.iter().any(|k| k == &r.key) {
            badges.push_str(&format!(" <span class=\"hint\">· {}</span>", tr("open")));
        }
        if r.linked {
            badges.push_str(&format!(
                " <span class=\"hint\" title=\"{}\">· {}</span>",
                esc(&tr("linked: the data stays outside the sidecar root")),
                tr("linked")
            ));
        }
        let counts = match (r.nodes, r.edges) {
            (Some(n), Some(e)) => format!("{n} {} · {e} {}", tr("nodes"), tr("edges")),
            _ => tr("counts appear once it is open"),
        };
        html.push_str(&format!(
            "<button class=\"db-item big{}\" data-key=\"{}\" title=\"{}\"><strong>{}</strong> <span class=\"hint\">{}</span>{}</button>",
            if r.key == current { " active" } else { "" },
            esc(&r.key),
            esc(&r.key),
            esc(&r.name),
            esc(&counts),
            badges
        ));
    }
    while stack.pop().is_some() {
        html.push_str("</div></details>");
    }
    if html.is_empty() {
        html = format!(
            "<p class=\"hint\">{}</p>",
            tr("No groups or databases yet — create a group above, or attach an existing database folder.")
        );
    }
    tree.set_inner_html(&html);
    if let Some(c) = document().get_element_by_id("dbs-count") {
        let database_count = rows.iter().filter(|r| !r.is_group).count();
        let text = if f.is_empty() {
            format!("{database_count} {}", tr("databases"))
        } else {
            format!("{gezeigt}/{database_count}")
        };
        c.set_text_content(Some(&text));
    }
}
