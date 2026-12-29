//! Appearance Settings (Plan Step 10-b): Theme, Zoom (rem-based), contrast, Sidebar, Split.
//! Persisted in localStorage (WASM); corrupt/unreadable Settings -> Defaults, never a crash.
//!
//! Pure logic (parse/sanitize/clamp) runs on both targets and is host-testable;
//! the guard test ensures that the CSS modules in styles/ use no px fonts (rem mandatory).

use crate::query::json::{self, Json};

pub const MIN_ZOOM: f64 = 0.5;
/// Text size range of the UI (independent of the layout `zoom`).
pub const MIN_TEXT_SCALE: f64 = 0.85;
pub const MAX_TEXT_SCALE: f64 = 1.35;
pub const MAX_ZOOM: f64 = 2.0;
pub const ZOOM_STEP: f64 = 0.1;
pub const BASE_FONT_PX: f64 = 16.0;
pub const STORAGE_KEY: &str = "ogui-settings";
/// Assistant dock: bounds and default in ONE place (Watchlist class A — previously
/// `240.0`/`900.0` appeared in five and `380.0` in four places in the code).
pub const DOCK_MIN_W: f64 = 240.0;
pub const DOCK_MAX_W: f64 = 900.0;
pub const DOCK_DEFAULT_W: f64 = 380.0;
/// Default address of the Sidecar (Watchlist class E: previously only existed as an HTML attribute).
pub const DEFAULT_DB_URL: &str = "http://127.0.0.1:8091";

/// Predefined themes in ONE place: (id, label). Adding a theme = one entry here plus one
/// CSS block `[data-theme="<id>"]` in styles/modules/01-base-tokens.css. "custom" (user JSON themes) is
/// deliberately NOT in this list — it needs injected CSS, see the `themes` module below.
/// Increment 3.4 added midnight (indigo/violet), navy (classic navy per user screenshot)
/// and classic-white (neutral white); the topbar toggle cycles through all of them.
pub const PREDEFINED_THEMES: &[(&str, &str)] = &[
    ("light", "Light"),
    ("dark", "Dark"),
    ("dark-space", "Space"),
    ("midnight", "Midnight"),
    ("navy", "Navy"),
    ("classic-white", "Classic White"),
];

/// True when `id` is a predefined theme (not "custom").
pub fn is_predefined_theme(id: &str) -> bool {
    PREDEFINED_THEMES.iter().any(|(tid, _)| *tid == id)
}

/// True for every selectable theme id (predefined or "custom").
pub fn is_valid_theme(id: &str) -> bool {
    id == "custom" || is_predefined_theme(id)
}

/// Next predefined theme in registry order, cyclic (increment 3.1: the topbar toggle
/// cycles through ALL predefined themes instead of hard-coded dark<->light).
/// "custom" or an unknown id wraps to the first registry entry.
pub fn next_theme_id(current: &str) -> &'static str {
    match PREDEFINED_THEMES.iter().position(|(id, _)| *id == current) {
        Some(i) => PREDEFINED_THEMES[(i + 1) % PREDEFINED_THEMES.len()].0,
        None => PREDEFINED_THEMES[0].0,
    }
}

/// Display label of a theme id (registry label; "custom"/unknown -> "Custom").
pub fn theme_label(id: &str) -> &'static str {
    PREDEFINED_THEMES
        .iter()
        .find(|(tid, _)| *tid == id)
        .map(|(_, label)| *label)
        .unwrap_or("Custom")
}

/// Icon keys that can be switched off in Settings (phase 2, increment 2.3).
/// "analysis" = sidebar chart icon, "analyse" = toolbar microscope icon.
pub const ICON_KEYS: &[&str] = &[
    "query", "schema", "analysis", "io", "library", "dbs", "settings", "appearance",
    "theme", "assistant", "connect", "disconnect", "view", "show", "chain", "analyse", "edit",
    "fullscreen",
];

/// Sanitized comma-separated list of disabled icon keys: unknown/empty entries dropped,
/// duplicates removed (first wins). Empty result = all icons visible.
pub fn sanitize_icons_off(raw: &str) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for k in raw.split(',').map(|k| k.trim()).filter(|k| !k.is_empty()) {
        if ICON_KEYS.contains(&k) && !seen.contains(&k) {
            seen.push(k);
        }
    }
    seen.join(",")
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub theme: String,      // predefined (PREDEFINED_THEMES) | "custom"
    pub zoom: f64,          // MIN_ZOOM..=MAX_ZOOM
    pub contrast: String,   // "normal" | "high"
    pub sidebar_open: bool,
    pub sidebar_width: f64,          // px (160..=480), adjustable via drag
    pub split: String,      // "none" | "h" | "v"
    pub frac: f64,          // Split position in percent (10..90)
    // UX round 2:
    pub page: String,              // active page: query|schema|analyse|io|library|dbs|settings|appearance
    pub assistant_open: bool,      // Assistant column on the right visible
    pub dock_width: f64,           // Assistant width in px (240..900)
    pub physics_default: bool,     // physics in the graph on by default (Round 9: off = Layout stays a spiral, 3D looks like a ring)
    pub export_format: String,     // default export format: json|csv|gexf|graphml
    pub db_url: String,            // Sidecar address (Round 28, Watchlist class E: persisted)
    pub assistant_provider: String,
    pub assistant_model: String,
    pub assistant_thinking: String, // off|low|medium|high|xhigh|max
    /// Gate level of the assistant: ask|accept-edits|smart-approve|auto-approve
    /// (the owner is `assistant::config`; only the mirror for the restart lives here).
    pub assistant_mode: String,
    /// Approval level in the provider's vocabulary (vibe: ask…, claude: manual, plan, …).
    pub assistant_approval: String,
    pub assistant_base_url: String, // API provider: base_url (empty = provider Default)
    pub assistant_api_key: String,  // API provider: key (browser only, never sent to the Sidecar)
    /// Header density of the dock: `default` (with descriptions) or `minimal`.
    pub assistant_head: String,
    pub assistant_max_rounds: u8,   // tool loop rounds (1..=10)
    /// Expand by double-click: rows per neighbour query (H3 — was the literal 200).
    pub expand_limit: u32,
    /// Expand by double-click: how many frontier nodes one hop may visit (was the literal 12).
    pub expand_frontier: usize,
    /// Expand by double-click: default hop count in the toolbar select (1..=3).
    pub expand_hops: u32,
    /// Default layout of the graph: 0 spiral, 1 force, 2 hierarchical.
    pub layout_kind: u8,
    /// Physics parameters of the graph (the same values the Style editor shows).
    pub physics_repulsion: f64,
    pub physics_spring_len: f64,
    pub physics_spring_k: f64,
    pub physics_damping: f64,
    /// Node labels on when the graph appears.
    pub labels_default: bool,
    /// Text size of the UI, independent of the layout zoom (`zoom`).
    pub text_scale: f64,
    /// Assistant: one stored profile per provider (JSON, owned by assistant::config).
    pub assistant_profiles: String,
    /// Assistant: store API keys in this browser (off = session only).
    pub assistant_remember_keys: bool,
    /// Icons switched off in Settings (phase 2, increment 2.3): comma-separated keys from
    /// ICON_KEYS; empty = all icons visible.
    pub icons_off: String,
    /// Icon style (phase 2, increment 2.4): "glyphs" (Rust-defined SVG masks, default)
    /// or "emoji" (opt-in colorful set). Applied as data-icon-style + injected CSS.
    pub icon_style: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "light".into(),
            zoom: 1.0,
            contrast: "normal".into(),
            sidebar_open: true,
            sidebar_width: 208.0,
            split: "none".into(),
            frac: 45.0,
            page: "query".into(),
            assistant_open: false,
            dock_width: DOCK_DEFAULT_W,
            physics_default: true,
            export_format: "json".into(),
            db_url: DEFAULT_DB_URL.into(),
            assistant_provider: "vibe-cli".into(),
            assistant_model: String::new(),
            assistant_thinking: "off".into(),
            assistant_mode: "ask".into(),
            assistant_approval: "ask".into(),
            assistant_base_url: String::new(),
            assistant_api_key: String::new(),
            assistant_head: "default".into(),
            assistant_max_rounds: 5,
            expand_limit: 200,
            expand_frontier: 12,
            expand_hops: 1,
            layout_kind: 0,
            physics_repulsion: 4000.0,
            physics_spring_len: 60.0,
            physics_spring_k: 0.08,
            physics_damping: 0.92,
            labels_default: true,
            text_scale: 1.0,
            assistant_profiles: String::new(),
            assistant_remember_keys: false,
            icons_off: String::new(),
            icon_style: "glyphs".into(),
        }
    }
}

impl Settings {
    /// Clamping + whitelist — no matter what is in localStorage, the result is valid.
    pub fn sanitize(mut self) -> Self {
        // "custom" is a valid theme (user JSON themes, see ui::appearance_view);
        // everything else must be predefined (single source: PREDEFINED_THEMES).
        if !is_valid_theme(&self.theme) {
            self.theme = "light".into();
        }
        self.icons_off = sanitize_icons_off(&self.icons_off);
        if self.icon_style != "emoji" {
            self.icon_style = "glyphs".into();
        }
        if self.contrast != "high" {
            self.contrast = "normal".into();
        }
        if !self.zoom.is_finite() {
            self.zoom = 1.0;
        }
        self.zoom = self.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        if !(10.0..=90.0).contains(&self.frac) || !self.frac.is_finite() {
            self.frac = 45.0;
        }
        if !["none", "h", "v"].contains(&self.split.as_str()) {
            self.split = "none".into();
        }
        if !["query", "schema", "analyse", "io", "library", "dbs", "settings", "appearance"].contains(&self.page.as_str()) {
            self.page = "query".into();
        }
        if !self.sidebar_width.is_finite() {
            self.sidebar_width = 208.0;
        }
        self.sidebar_width = self.sidebar_width.clamp(160.0, 480.0);
        if !self.dock_width.is_finite() {
            self.dock_width = DOCK_DEFAULT_W;
        }
        self.dock_width = self.dock_width.clamp(DOCK_MIN_W, DOCK_MAX_W);
        if !["json", "csv", "gexf", "graphml"].contains(&self.export_format.as_str()) {
            self.export_format = "json".into();
        }
        // Empty/invalid Sidecar address -> Default (never connect into the void)
        let url = sanitize_base_url(&self.db_url);
        self.db_url = if url.is_empty() { DEFAULT_DB_URL.into() } else { url };
        if !crate::assistant::providers::THINKING_LEVELS.contains(&self.assistant_thinking.as_str()) {
            self.assistant_thinking = "off".into();
        }
        self.assistant_max_rounds = self.assistant_max_rounds.clamp(1, 10);
        self.expand_limit = self.expand_limit.clamp(1, 1000);
        self.expand_frontier = self.expand_frontier.clamp(1, 64);
        self.expand_hops = self.expand_hops.clamp(1, 3);
        if self.layout_kind > 2 {
            self.layout_kind = 0;
        }
        if !self.physics_repulsion.is_finite() {
            self.physics_repulsion = 4000.0;
        }
        self.physics_repulsion = self.physics_repulsion.clamp(0.0, 10000.0);
        if !self.physics_spring_len.is_finite() {
            self.physics_spring_len = 60.0;
        }
        self.physics_spring_len = self.physics_spring_len.clamp(10.0, 200.0);
        if !self.physics_spring_k.is_finite() {
            self.physics_spring_k = 0.08;
        }
        self.physics_spring_k = self.physics_spring_k.clamp(0.01, 0.3);
        if !self.physics_damping.is_finite() {
            self.physics_damping = 0.92;
        }
        self.physics_damping = self.physics_damping.clamp(0.5, 0.99);
        if !self.text_scale.is_finite() {
            self.text_scale = 1.0;
        }
        self.text_scale = self.text_scale.clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE);
        self.assistant_mode = crate::assistant::config::Mode::parse(&self.assistant_mode)
            .unwrap_or_default()
            .id()
            .to_string();
        if self.assistant_approval.trim().is_empty() {
            self.assistant_approval = "ask".into();
        }
        if !crate::assistant::config::HEAD_MODES.contains(&self.assistant_head.as_str()) {
            self.assistant_head = "default".into();
        }
        self.assistant_base_url = sanitize_base_url(&self.assistant_base_url);
        self
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"theme\":\"{}\",\"zoom\":{},\"contrast\":\"{}\",\"sidebar_open\":{},\"sidebar_width\":{},\"split\":\"{}\",\"frac\":{},\"page\":\"{}\",\"assistant_open\":{},\"dock_width\":{},\"physics_default\":{},\"export_format\":\"{}\",\"db_url\":\"{}\",\"assistant_provider\":\"{}\",\"assistant_model\":\"{}\",\"assistant_thinking\":\"{}\",\"assistant_mode\":\"{}\",\"assistant_approval\":\"{}\",\"assistant_base_url\":\"{}\",\"assistant_api_key\":\"{}\",\"assistant_head\":\"{}\",\"assistant_max_rounds\":{},\"expand_limit\":{},\"expand_frontier\":{},\"expand_hops\":{},\"layout_kind\":{},\"physics_repulsion\":{},\"physics_spring_len\":{},\"physics_spring_k\":{},\"physics_damping\":{},\"labels_default\":{},\"text_scale\":{},\"assistant_profiles\":\"{}\",\"assistant_remember_keys\":{},\"icons_off\":\"{}\",\"icon_style\":\"{}\"}}",
            json::escape(&self.theme),
            fmt_num(self.zoom),
            json::escape(&self.contrast),
            self.sidebar_open,
            fmt_num(self.sidebar_width),
            json::escape(&self.split),
            fmt_num(self.frac),
            json::escape(&self.page),
            self.assistant_open,
            fmt_num(self.dock_width),
            self.physics_default,
            json::escape(&self.export_format),
            json::escape(&self.db_url),
            json::escape(&self.assistant_provider),
            json::escape(&self.assistant_model),
            json::escape(&self.assistant_thinking),
            json::escape(&self.assistant_mode),
            json::escape(&self.assistant_approval),
            json::escape(&self.assistant_base_url),
            "", // Round 8: API key is NOT persisted (session only, see from_json)
            json::escape(&self.assistant_head),
            self.assistant_max_rounds,
            self.expand_limit,
            self.expand_frontier,
            self.expand_hops,
            self.layout_kind,
            fmt_num(self.physics_repulsion),
            fmt_num(self.physics_spring_len),
            fmt_num(self.physics_spring_k),
            fmt_num(self.physics_damping),
            self.labels_default,
            fmt_num(self.text_scale),
            json::escape(&self.assistant_profiles),
            self.assistant_remember_keys,
            json::escape(&self.icons_off),
            json::escape(&self.icon_style)
        )
    }

    /// Parse; on broken JSON/types -> Err (the caller falls back to the Default — no crash).
    pub fn from_json(text: &str) -> Result<Settings, String> {
        let j = json::parse(text).map_err(|e| format!("settings json: {e}"))?;
        let get_str = |k: &str, def: &str| -> Result<String, String> {
            match j.get(k) {
                None | Some(Json::Null) => Ok(def.to_string()),
                Some(Json::Str(s)) => Ok(s.clone()),
                _ => Err(format!("settings.{k}: not a string")),
            }
        };
        let get_num = |k: &str, def: f64| -> Result<f64, String> {
            match j.get(k) {
                None | Some(Json::Null) => Ok(def),
                Some(Json::Num(f)) => Ok(*f),
                _ => Err(format!("settings.{k}: not a number")),
            }
        };
        let get_bool = |k: &str, def: bool| -> Result<bool, String> {
            match j.get(k) {
                None | Some(Json::Null) => Ok(def),
                Some(Json::Bool(b)) => Ok(*b),
                _ => Err(format!("settings.{k}: not a bool")),
            }
        };
        Ok(Settings {
            theme: get_str("theme", "light")?,
            zoom: get_num("zoom", 1.0)?,
            contrast: get_str("contrast", "normal")?,
            sidebar_open: get_bool("sidebar_open", true)?,
            sidebar_width: get_num("sidebar_width", 208.0)?,
            split: get_str("split", "none")?,
            frac: get_num("frac", 45.0)?,
            page: get_str("page", "query")?,
            assistant_open: get_bool("assistant_open", false)?,
            dock_width: get_num("dock_width", DOCK_DEFAULT_W)?,
            physics_default: get_bool("physics_default", true)?,
            export_format: get_str("export_format", "json")?,
            db_url: get_str("db_url", DEFAULT_DB_URL)?,
            assistant_provider: get_str("assistant_provider", "vibe-cli")?,
            assistant_model: get_str("assistant_model", "")?,
            assistant_thinking: get_str("assistant_thinking", "off")?,
            assistant_mode: get_str("assistant_mode", "ask")?,
            assistant_approval: get_str("assistant_approval", "ask")?,
            assistant_base_url: get_str("assistant_base_url", "")?,
            assistant_api_key: String::new(), // Round 8: a stored key is ignored (never loaded)
            assistant_head: get_str("assistant_head", "default")?,
            assistant_max_rounds: get_num("assistant_max_rounds", 5.0)? as u8,
            expand_limit: get_num("expand_limit", 200.0)? as u32,
            expand_frontier: get_num("expand_frontier", 12.0)? as usize,
            expand_hops: get_num("expand_hops", 1.0)? as u32,
            layout_kind: get_num("layout_kind", 0.0)? as u8,
            physics_repulsion: get_num("physics_repulsion", 4000.0)?,
            physics_spring_len: get_num("physics_spring_len", 60.0)?,
            physics_spring_k: get_num("physics_spring_k", 0.08)?,
            physics_damping: get_num("physics_damping", 0.92)?,
            labels_default: get_bool("labels_default", true)?,
            text_scale: get_num("text_scale", 1.0)?,
            assistant_profiles: get_str("assistant_profiles", "")?,
            assistant_remember_keys: get_bool("assistant_remember_keys", false)?,
            icons_off: get_str("icons_off", "")?,
            icon_style: get_str("icon_style", "glyphs")?,
        }
        .sanitize())
    }
}

/// Keep only real http(s) URLs as `assistant_base_url`. Browser autofill had already
/// left an email address there — it was saved via an input listener
/// and then displayed again in Settings/Dock (Round 13).
pub fn sanitize_base_url(v: &str) -> String {
    let t = v.trim();
    if t.is_empty() {
        return String::new();
    }
    let ok = (t.starts_with("http://") || t.starts_with("https://"))
        && t.len() <= 200
        && !t.chars().any(|c| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''));
    if ok {
        t.trim_end_matches('/').to_string()
    } else {
        String::new()
    }
}

/// Corrupt/unreadable Settings -> Defaults (Plan failure mode 10: never crash).
pub fn settings_or_default(text: Option<&str>) -> Settings {
    text.and_then(|t| Settings::from_json(t).ok()).unwrap_or_default()
}

fn fmt_num(f: f64) -> String {
    if f.is_finite() {
        format!("{f}")
    } else {
        "1".into()
    }
}

/// Root font size for zoom: 1rem = BASE_FONT_PX * zoom (everything else is rem-based).
pub fn root_font_size_px(zoom: f64) -> f64 {
    BASE_FONT_PX * zoom.clamp(MIN_ZOOM, MAX_ZOOM)
}

pub fn zoom_in(z: f64) -> f64 {
    (z + ZOOM_STEP).clamp(MIN_ZOOM, MAX_ZOOM)
}

pub fn zoom_out(z: f64) -> f64 {
    (z - ZOOM_STEP).clamp(MIN_ZOOM, MAX_ZOOM)
}

// ---------- WASM glue: localStorage + applying ----------

#[cfg(target_arch = "wasm32")]
pub mod web {
    use super::*;
    use wasm_bindgen::JsCast;

    pub fn load() -> Settings {
        let window = web_sys::window().expect("no window");
        let storage = match window.local_storage() {
            Ok(Some(s)) => s,
            _ => return Settings::default(),
        };
        let text = storage.get_item(STORAGE_KEY).ok().flatten();
        // Round 8: legacy cleanup — an old, persisted API key is actively removed
        // Round 13: likewise a stored base_url that is not an http(s) URL (autofill garbage)
        if let Some(t) = &text {
            if let Ok(j) = crate::query::json::parse(t) {
                let dirty_key = matches!(j.get("assistant_api_key"), Some(crate::query::json::Json::Str(k)) if !k.is_empty());
                let dirty_url = matches!(j.get("assistant_base_url"), Some(crate::query::json::Json::Str(u)) if !u.is_empty() && sanitize_base_url(u).is_empty());
                if dirty_key || dirty_url {
                    let _ = storage.set_item(STORAGE_KEY, &settings_or_default(Some(t)).to_json());
                }
            }
        }
        let mut s = settings_or_default(text.as_deref());
        // Legacy: old "theme" key without a Settings object
        if text.is_none() {
            if let Ok(Some(t)) = storage.get_item("theme") {
                if t == "dark" || t == "light" {
                    s.theme = t;
                }
            }
        }
        s
    }

    pub fn save(s: &Settings) {
        if let Some(w) = web_sys::window() {
            if let Ok(Some(storage)) = w.local_storage() {
                let _ = storage.set_item(STORAGE_KEY, &s.to_json());
            }
        }
    }

    /// Apply to <html>: data-theme, data-contrast, font-size (Zoom). Split/Sidebar see ui::layout.
    pub fn apply(s: &Settings) {
        let document = web_sys::window().expect("no window").document().expect("no document");
        let html = document.document_element().expect("no html").unchecked_into::<web_sys::HtmlElement>();
        let _ = html.set_attribute("data-theme", &s.theme);
        let _ = html.set_attribute("data-contrast", &s.contrast);
        html.style().set_property("font-size", &format!("{}px", root_font_size_px(s.zoom))).ok();
        // Text size independent of the layout zoom: body font-size multiplies the root size
        html.style()
            .set_property("--text-scale", &format!("{:.2}", s.text_scale.clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE)))
            .ok();
        // Icons (phase 2, increment 2.3): one class per disabled icon on <html>;
        // 17-icons.css suppresses the ::before content per class (content: none).
        let off: Vec<&str> = s.icons_off.split(',').collect();
        for key in ICON_KEYS {
            let cls = format!("icon-off-{key}");
            if off.contains(key) {
                let _ = html.class_list().add_1(&cls);
            } else {
                let _ = html.class_list().remove_1(&cls);
            }
        }
        // Icon style (phase 2, increment 2.4): mode attribute + Rust-injected icon CSS
        // (icons.rs generates the mode stylesheet; 17-icons.css off-rules out-specify it).
        let _ = html.set_attribute("data-icon-style", &s.icon_style);
        crate::icons::apply_icon_style(&s.icon_style);
        // Increment 3.1: central theme-UI sync. Every theme change (topbar toggle, sidebar
        // select, settings select, appearance buttons) funnels through apply(), so all
        // controls stay consistent no matter which one was used.
        sync_theme_controls(&document, &s.theme);
    }

    /// Increment 3.1: sync every theme control with the active theme.
    /// - sb-theme (sidebar) and set-theme (settings page) select values
    /// - .theme-predef buttons on the appearance page (active class)
    /// - #theme-toggle label: shows the CURRENT theme (increment 3.8, user feedback —
    ///   button and selects always display the same name)
    fn sync_theme_controls(document: &web_sys::Document, theme: &str) {
        use wasm_bindgen::JsValue;
        for id in ["sb-theme", "set-theme"] {
            if let Some(sel) = document.get_element_by_id(id) {
                let _ = js_sys::Reflect::set(&sel, &JsValue::from_str("value"), &JsValue::from_str(theme));
            }
        }
        if let Ok(buttons) = document.query_selector_all(".theme-predef") {
            for i in 0..buttons.length() {
                let Some(el) = buttons.item(i) else { continue };
                let el = el.unchecked_into::<web_sys::HtmlElement>();
                let on = el.get_attribute("data-theme").as_deref() == Some(theme);
                let _ = el.class_list().toggle_with_force("active", on);
            }
        }
        if let Some(btn) = document.get_element_by_id("theme-toggle") {
            // Increment 3.8: label = current theme (was: next theme, looked "desynced"
            // next to the selects — user feedback "Möglichkeit 1").
            btn.set_text_content(Some(super::theme_label(theme)));
        }
    }
}

// ---------- Custom Themes (UX round 2, item 8) ----------
// Pure logic (host-testable); WASM glue see ui::appearance_view.

pub mod themes {
    use crate::query::json::{self};

    pub const STORAGE_KEY: &str = "ogui-themes";
    pub const ACTIVE_KEY: &str = "ogui-theme-active";

    /// (name, [(var, value)]) — alias to appease clippy::type_complexity.
    pub type ThemeList = Vec<(String, Vec<(String, String)>)>;

    /// Editable CSS variables of a custom Theme (var, label).
    pub const EDITABLE_VARS: [(&str, &str); 12] = [
        ("--color-bg-page", "Page background"),
        ("--color-surface-base", "Surface base"),
        ("--color-surface-elevated", "Surface elevated"),
        ("--color-surface-dark", "Dark surface"),
        ("--color-ink-primary", "Text primary"),
        ("--color-ink-secondary", "Text secondary"),
        ("--color-ink-inverse", "Text inverse"),
        ("--color-accent-guava", "Accent guava"),
        ("--color-accent-matcha", "Accent matcha"),
        ("--color-accent-yuzu", "Accent yuzu"),
        ("--color-accent-sky", "Accent sky"),
        ("--color-interactive", "Interactive"),
    ];

    pub fn sanitize_var_name(name: &str) -> Option<String> {
        let n = name.trim();
        if n.starts_with("--")
            && n.len() <= 64
            && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            Some(n.to_string())
        } else {
            None
        }
    }

    /// CSS values must not contain block/control characters (injection protection).
    pub fn sanitize_value(v: &str) -> Option<String> {
        let v = v.trim();
        if v.is_empty() || v.len() > 128 {
            return None;
        }
        if v.chars().any(|c| matches!(c, '{' | '}' | '<' | '>' | ';')) {
            return None;
        }
        Some(v.to_string())
    }

    /// Builds the CSS for :root[data-theme="custom"] — only sanitized pairs end up in the output.
    pub fn build_custom_css(vars: &[(String, String)]) -> String {
        let mut body = String::new();
        for (k, v) in vars {
            if let (Some(k), Some(v)) = (sanitize_var_name(k), sanitize_value(v)) {
                body.push_str(&format!("{k}:{v};"));
            }
        }
        format!(":root[data-theme=\"custom\"]{{{body}}}")
    }

    pub fn themes_to_json(themes: &[(String, Vec<(String, String)>)]) -> String {
        let arr = themes
            .iter()
            .map(|(name, vars)| {
                format!(
                    "{{\"name\":\"{}\",\"vars\":[{}]}}",
                    json::escape(name),
                    vars.iter()
                        .map(|(k, v)| format!("[\"{}\",\"{}\"]", json::escape(k), json::escape(v)))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!("{{\"themes\":[{arr}]}}")
    }

    /// Parse; invalid entries are discarded, broken JSON -> Err.
    pub fn themes_from_json(text: &str) -> Result<ThemeList, String> {
        let j = json::parse(text).map_err(|e| format!("themes json: {e}"))?;
        let arr = j.get("themes").and_then(|v| v.as_arr()).ok_or("themes: not an array")?;
        let mut out = Vec::new();
        for t in arr {
            let Some(name) = t.get("name").and_then(|v| v.as_str()) else { continue };
            let mut vars = Vec::new();
            if let Some(vs) = t.get("vars").and_then(|v| v.as_arr()) {
                for pair in vs {
                    let Some(p) = pair.as_arr() else { continue };
                    if p.len() != 2 {
                        continue;
                    }
                    if let (Some(k), Some(v)) = (p[0].as_str(), p[1].as_str()) {
                        if sanitize_var_name(k).is_some() && sanitize_value(v).is_some() {
                            vars.push((k.to_string(), v.to_string()));
                        }
                    }
                }
            }
            out.push((name.to_string(), vars));
        }
        Ok(out)
    }

    /// Seed: an example Theme so the editor does not start empty.
    pub fn seed_theme() -> (String, Vec<(String, String)>) {
        (
            "Mein Theme".to_string(),
            EDITABLE_VARS
                .iter()
                .map(|(k, _)| (k.to_string(), "#faf8f4".to_string()))
                .collect(),
        )
    }
}

// ---------- Tests ----------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip() {
        let s = Settings { theme: "dark".into(), zoom: 1.5, contrast: "high".into(), sidebar_open: false, sidebar_width: 300.0, split: "v".into(), frac: 60.0, page: "schema".into(), assistant_open: true, dock_width: 500.0, physics_default: true, export_format: "gexf".into(), db_url: "http://127.0.0.1:8199".into(), assistant_provider: "mistral-api".into(), assistant_model: "m".into(), assistant_thinking: "high".into(), assistant_mode: "smart-approve".into(), assistant_approval: "smart-approve".into(), assistant_base_url: "https://api.example".into(), assistant_api_key: "sk-test".into(), assistant_head: "minimal".into(), assistant_max_rounds: 7, expand_limit: 200, expand_frontier: 12,
            expand_hops: 1, layout_kind: 0, physics_repulsion: 4000.0, physics_spring_len: 60.0,
            physics_spring_k: 0.08, physics_damping: 0.92, labels_default: true, text_scale: 1.0,
            assistant_profiles: String::new(), assistant_remember_keys: false, icons_off: "query,edit".into(), icon_style: "emoji".into() };
        let back = Settings::from_json(&s.to_json()).unwrap();
        assert_eq!(back.assistant_api_key, ""); // Round 8: key is not persisted
        assert_eq!(back.assistant_mode, "smart-approve", "Freigabemodus ueberlebt den Roundtrip");
        let mut expected = s.clone();
        expected.assistant_api_key = String::new();
        assert_eq!(expected, back);
    }

    #[test]
    fn api_key_in_storage_is_dropped_on_load() {
        // Round 8: an old localStorage entry with a key is not loaded
        let s = settings_or_default(Some("{\"theme\":\"dark\",\"assistant_api_key\":\"sk-alt\"}"));
        assert_eq!(s.theme, "dark");
        assert_eq!(s.assistant_api_key, "");
        // and to_json is guaranteed to write it empty
        assert!(s.to_json().contains("\"assistant_api_key\":\"\""));
    }

    #[test]
    fn corrupt_settings_fall_back_to_defaults_never_panic() {
        assert_eq!(settings_or_default(None), Settings::default());
        assert_eq!(settings_or_default(Some("kaputt{")), Settings::default());
        assert_eq!(settings_or_default(Some("{\"zoom\":\"viel\"}")), Settings::default());
        // partially broken -> rest defaults
        let s = settings_or_default(Some("{\"theme\":\"dark\"}"));
        assert_eq!(s.theme, "dark");
        assert_eq!(s.zoom, 1.0);
    }

    #[test]
    fn sanitize_clamps_and_whitelists() {
        let s = Settings { theme: "neon".into(), zoom: 99.0, contrast: "ultra".into(), split: "diag".into(), frac: 500.0, ..Default::default() }.sanitize();
        assert_eq!(s.theme, "light");
        assert_eq!(s.zoom, MAX_ZOOM);
        assert_eq!(s.contrast, "normal");
        assert_eq!(s.split, "none");
        assert_eq!(s.frac, 45.0);
        let s2 = Settings { zoom: 0.01, frac: -3.0, ..Default::default() }.sanitize();
        assert_eq!(s2.zoom, MIN_ZOOM);
        assert_eq!(s2.frac, 45.0);
        let s3 = Settings { zoom: f64::NAN, ..Default::default() }.sanitize();
        assert_eq!(s3.zoom, 1.0);
    }

    /// Round 28 (Watchlist class E): the Sidecar address survives a reload.
    #[test]
    fn db_url_is_persisted_and_validated() {
        let s = Settings { db_url: "http://10.0.0.5:8091/".into(), ..Default::default() };
        let back = Settings::from_json(&s.to_json()).unwrap();
        assert_eq!(back.db_url, "http://10.0.0.5:8091"); // trailing slash removed, value kept
        // Garbage falls back to the Default instead of connecting into the void
        for bad in ["", "   ", "sidecar.local", "max.pestemer@gmail.com", "javascript:alert(1)"] {
            let s = Settings { db_url: bad.into(), ..Default::default() }.sanitize();
            assert_eq!(s.db_url, DEFAULT_DB_URL, "expected Default for {bad:?}");
        }
        // all dock bounds now come from the constants
        let s = Settings { dock_width: 5000.0, ..Default::default() }.sanitize();
        assert_eq!(s.dock_width, DOCK_MAX_W);
        let s = Settings { dock_width: 1.0, ..Default::default() }.sanitize();
        assert_eq!(s.dock_width, DOCK_MIN_W);
    }

    #[test]
    fn base_url_keeps_only_http_urls() {
        assert_eq!(sanitize_base_url("https://api.mistral.ai/"), "https://api.mistral.ai");
        assert_eq!(sanitize_base_url("  http://127.0.0.1:11434  "), "http://127.0.0.1:11434");
        // Autofill garbage (email, free text, schemes without http) is discarded
        assert_eq!(sanitize_base_url("max.pestemer@gmail.com"), "");
        assert_eq!(sanitize_base_url("api.example.com"), "");
        assert_eq!(sanitize_base_url(""), "");
        let s = Settings { assistant_base_url: "max.pestemer@gmail.com".into(), ..Default::default() }.sanitize();
        assert_eq!(s.assistant_base_url, "");
    }

    #[test]
    fn zoom_steps_and_root_font() {
        assert_eq!(zoom_in(1.0), 1.1);
        assert_eq!(zoom_out(1.0), 0.9);
        assert_eq!(zoom_in(MAX_ZOOM), MAX_ZOOM);
        assert_eq!(zoom_out(MIN_ZOOM), MIN_ZOOM);
        assert_eq!(root_font_size_px(1.0), 16.0);
        assert_eq!(root_font_size_px(1.5), 24.0);
        assert_eq!(root_font_size_px(0.9), 14.4);
    }

    /// Guard (Plan 10-b): no px fonts anywhere in styles/ — everything is rem-based.
    /// Scans every CSS module (styles/*.css + styles/modules/*.css); the modules are the
    /// consecutive chunks of the former single styles/theme.css (phase 1, increment 1.1).
    #[test]
    fn guard_no_px_fonts_in_theme_css() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/styles");
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        for dir in [root.to_string(), format!("{root}/modules")] {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().map(|e| e == "css").unwrap_or(false) {
                        files.push(path);
                    }
                }
            }
        }
        files.sort();
        let mut offenders = Vec::new();
        for file in &files {
            let css = std::fs::read_to_string(file).expect("CSS-Modul lesbar");
            for (i, line) in css.lines().enumerate() {
                // F5: strip comments first, detect the declaration as a substring (also single-line `.x { font-size: 1px; }`)
                let no_comment = match line.find("/*") {
                    Some(c) => &line[..c],
                    None => line,
                };
                let t = no_comment.trim();
                let is_font = t.contains("font-size:") || t.contains("font:");
                if is_font && t.contains("px") {
                    offenders.push(format!("{}:{}: {t}", file.display(), i + 1));
                }
            }
        }
        assert!(offenders.is_empty(), "px-Fonts verboten (rem-Pflicht): {}", offenders.join(" | "));
    }

    #[test]
    fn custom_theme_allowed_and_css_sanitized() {
        let s = Settings { theme: "custom".into(), ..Default::default() }.sanitize();
        assert_eq!(s.theme, "custom");
        let css = themes::build_custom_css(&[
            ("--color-bg-page".into(), "#123456".into()),
            ("--evil".into(), "red;}</style><script>".into()),
            ("color-bg".into(), "#fff".into()), // no -- prefix
        ]);
        assert!(css.contains(":root[data-theme=\"custom\"]"));
        assert!(css.contains("--color-bg-page:#123456;"));
        assert!(!css.contains("--evil"));
        assert!(!css.contains("script"));
        assert!(!css.contains("color-bg:#fff")); // without -- discarded
    }

    #[test]
    fn themes_json_roundtrip_and_reject_garbage() {
        let t = vec![("t1".to_string(), vec![("--color-bg-page".to_string(), "#000".to_string())])];
        let back = themes::themes_from_json(&themes::themes_to_json(&t)).unwrap();
        assert_eq!(back, t);
        assert!(themes::themes_from_json("kaputt{").is_err());
        // dangerous values are dropped during parsing
        let evil = "{\"themes\":[{\"name\":\"x\",\"vars\":[[\"--a\",\"red;<script>\"],[[\"--b\",\"#fff\"]]]}]}";
        let parsed = themes::themes_from_json(evil).unwrap();
        assert_eq!(parsed[0].1.len(), 0);
    }

    #[test]
    fn next_theme_cycles_registry_and_wraps() {
        // Increment 3.1: the toggle walks the whole registry in order and wraps around.
        let ids: Vec<&str> = PREDEFINED_THEMES.iter().map(|(id, _)| *id).collect();
        assert!(ids.len() >= 2, "registry needs at least two themes for the cycle");
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(next_theme_id(id), ids[(i + 1) % ids.len()], "cycle after {id}");
        }
        // custom/unknown wrap to the first entry
        assert_eq!(next_theme_id("custom"), ids[0]);
        assert_eq!(next_theme_id("gibts-nicht"), ids[0]);
        assert_eq!(next_theme_id(""), ids[0]);
    }

    #[test]
    fn theme_label_reads_registry() {
        for &(id, label) in PREDEFINED_THEMES {
            assert_eq!(theme_label(id), label);
        }
        assert_eq!(theme_label("custom"), "Custom");
        assert_eq!(theme_label("gibts-nicht"), "Custom");
    }
}
