//! One owner for the Assistant state.
//!
//! Previously provider, model and thinking lived in three places at once: in the DOM, in
//! `localStorage` and in two renderers that did not know each other. Every selection was therefore
//! a race. The state lives here once; all surfaces render from it and write
//! exclusively here (`set`/`update`). `localStorage` is only a mirror.
//!
//! Also here, because both are state of the Assistant and not of the window:
//! **Grants** (which DB the Assistant may read — session-bound, intentionally not
//! persisted) and the **audit ring** of tool calls.
//!
//! Pure logic, host-testable.

use std::cell::RefCell;

use crate::assistant::profiles;
use crate::query::json::{self, Json};

/// Approval mode — the four levels from the role model Zed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Every tool call is presented.
    Ask,
    /// Reading and view run, everything mutating asks.
    AcceptEdits,
    /// Additionally uncritical graph changes up to the row threshold.
    SmartApprove,
    /// Everything except destructive operations.
    AutoApprove,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Ask, Mode::AcceptEdits, Mode::SmartApprove, Mode::AutoApprove];

    pub fn id(self) -> &'static str {
        match self {
            Mode::Ask => "ask",
            Mode::AcceptEdits => "accept-edits",
            Mode::SmartApprove => "smart-approve",
            Mode::AutoApprove => "auto-approve",
        }
    }

    /// Display name — deliberately the terms from Zed so the meaning is immediately clear.
    pub fn label(self) -> &'static str {
        match self {
            Mode::Ask => "Ask",
            Mode::AcceptEdits => "Accept edits",
            Mode::SmartApprove => "Smart approve",
            Mode::AutoApprove => "Auto approve",
        }
    }

    pub fn hint(self) -> String {
        let tr = |s: &str| crate::i18n::t(s);
        match self {
            Mode::Ask => tr("Every tool call is presented."),
            Mode::AcceptEdits => tr("Reading and view run; everything mutating asks."),
            Mode::SmartApprove => tr("Uncritical graph changes run up to the row threshold."),
            Mode::AutoApprove => tr("Everything except destructive operations runs."),
        }
    }

    pub fn parse(s: &str) -> Option<Mode> {
        let k = s.trim().to_ascii_lowercase();
        Mode::ALL.into_iter().find(|m| m.id() == k || m.label().to_ascii_lowercase() == k)
    }

    /// The mode that applies without a user decision. `Ask` is the safe Default.
    pub fn default_mode() -> Mode {
        Mode::Ask
    }
}

impl Default for Mode {
    fn default() -> Self {
        Mode::default_mode()
    }
}

/// How many tools may run per message at most — together with `max_rounds` the cost brake.
pub const MAX_CALLS_PER_ROUND: usize = 8;
/// Row cap per DB tool; corresponds to `GqlExecutionOptions::max_rows` in the Sidecar.
pub const MAX_ROWS: usize = 500;
/// Length cap for a Query delivered by the model (bytes).
pub const MAX_QUERY_BYTES: usize = 8192;
/// Retained audit entries.
pub const AUDIT_CAP: usize = 200;

/// Settings of one provider, kept across a provider switch (H-4: several APIs side by side).
/// The API key is only stored when the user allows it (`remember_keys`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProviderProfile {
    pub model: String,
    pub base_url: String,
    pub api_key: String,
    pub thinking: String,
    pub approval: String,
}

/// The one Assistant state.
#[derive(Clone, Debug, PartialEq)]
pub struct AssistantConfig {
    pub provider: String,
    pub model: String,
    pub thinking: String,
    pub base_url: String,
    /// Only for the running session — never written (see `to_settings`).
    pub api_key: String,
    /// Approval level in the provider's vocabulary (`ask` for Vibe, `manual` for Claude, …).
    pub approval: String,
    /// Gate level for our tools — derived from `approval` (see `profiles::gate_for`).
    pub mode: Mode,
    /// Header density: `default` (with descriptions), `minimal` (controls only) or `hidden`.
    pub head: String,
    pub max_rounds: u8,
    pub open: bool,
    pub dock_width: f64,
    /// One profile per provider id — so a model/address chosen for one API survives a switch.
    pub profiles: Vec<(String, ProviderProfile)>,
    /// Store API keys in the browser (localStorage). Off by default: the key then lives only
    /// in this session.
    pub remember_keys: bool,
}

/// Allowed header densities: `default` (with descriptions), `minimal` (controls only) and
/// `hidden` (the header collapses to its switch — three states, cycled by the header button).
pub const HEAD_MODES: [&str; 3] = ["default", "minimal", "hidden"];

/// Cycles the densities: default -> minimal -> hidden -> default.
pub fn toggle_head(head: &str) -> &'static str {
    match head {
        "minimal" => "hidden",
        "hidden" => "default",
        _ => "minimal",
    }
}

impl Default for AssistantConfig {
    fn default() -> Self {
        Self {
            provider: profiles::DEFAULT_ID.into(),
            model: String::new(),
            thinking: "off".into(),
            base_url: String::new(),
            api_key: String::new(),
            approval: "ask".into(),
            mode: Mode::default_mode(),
            head: "default".into(),
            max_rounds: 5,
            open: false,
            dock_width: crate::appearance::DOCK_DEFAULT_W,
            profiles: Vec::new(),
            remember_keys: false,
        }
    }
}

impl AssistantConfig {
    /// Draw boundaries and fall unknown values back to the default. Idempotent.
    pub fn sanitize(mut self) -> Self {
        use crate::assistant::profiles;
        if crate::assistant::providers::parse_provider(&self.provider, Some("https://x"), None).is_err() {
            self.provider = profiles::DEFAULT_ID.into();
        }
        let profile = profiles::profile(&self.provider)
            .copied()
            .or_else(|| profiles::profile(profiles::DEFAULT_ID).copied())
            .unwrap_or(profiles::PROFILES[0]);
        // Approval level in the provider's vocabulary; unknown -> that provider's safest level.
        if profile.approval(&self.approval).is_none() {
            self.approval = profile.default_approval().to_string();
        }
        // The Gate always follows the approval level — never the other way round.
        self.mode = profiles::gate_for(&self.provider, &self.approval);
        // Thinking only where the provider offers it.
        if profile.thinking.is_empty() {
            self.thinking = "off".into();
        } else if !profile.thinking.contains(&self.thinking.as_str()) {
            self.thinking = profile.thinking[0].to_string();
        }
        self.max_rounds = self.max_rounds.clamp(1, 10);
        self.dock_width = self.dock_width.clamp(crate::appearance::DOCK_MIN_W, crate::appearance::DOCK_MAX_W);
        if !HEAD_MODES.contains(&self.head.as_str()) {
            self.head = "default".into();
        }
        // base_url: only where the provider knows an address; empty -> the provider's default.
        if profile.base_url == profiles::Field::Hidden {
            self.base_url.clear();
        } else if self.base_url.trim().is_empty() {
            self.base_url = profile.default_base_url.to_string();
        }
        self.base_url = crate::appearance::sanitize_base_url(&self.base_url);
        self.model = self.model.trim().to_string();
        if self.model.chars().count() > 200 {
            self.model = self.model.chars().take(200).collect();
        }
        // Stored profiles: unknown providers are dropped, the rest is normalized like the active
        // fields (so a stale profile cannot produce an invalid provider state later on).
        let mut clean: Vec<(String, ProviderProfile)> = Vec::with_capacity(self.profiles.len());
        for (id, prof) in std::mem::take(&mut self.profiles) {
            let Some(p) = profiles::profile(&id) else { continue };
            let mut prof = prof;
            prof.model = prof.model.trim().chars().take(200).collect();
            if p.base_url == profiles::Field::Hidden {
                prof.base_url.clear();
            } else {
                prof.base_url = crate::appearance::sanitize_base_url(&prof.base_url);
            }
            if p.approval(&prof.approval).is_none() {
                prof.approval = p.default_approval().to_string();
            }
            if p.thinking.is_empty() {
                prof.thinking = "off".into();
            } else if !p.thinking.contains(&prof.thinking.as_str()) {
                prof.thinking = p.thinking[0].to_string();
            }
            if !self.remember_keys {
                prof.api_key.clear();
            }
            clean.retain(|(existing, _)| *existing != id);
            clean.push((id, prof));
        }
        clean.sort_by(|a, b| a.0.cmp(&b.0));
        self.profiles = clean;
        if !self.remember_keys {
            // forgotten on purpose: the key never reaches the storage
            self.profiles.iter_mut().for_each(|(_, p)| p.api_key.clear());
        }
        self
    }

    /// The stored profile of `id` (empty if the provider was never configured).
    pub fn stored_profile(&self, id: &str) -> ProviderProfile {
        self.profiles
            .iter()
            .find(|(p, _)| p == id)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }

    /// Writes the active fields into the profile entry of the current provider.
    pub fn remember_profile(&mut self) {
        let prof = ProviderProfile {
            model: self.model.clone(),
            base_url: self.base_url.clone(),
            api_key: self.api_key.clone(),
            thinking: self.thinking.clone(),
            approval: self.approval.clone(),
        };
        match self.profiles.iter_mut().find(|(id, _)| *id == self.provider) {
            Some(slot) => slot.1 = prof,
            None => self.profiles.push((self.provider.clone(), prof)),
        }
        self.profiles.sort_by(|a, b| a.0.cmp(&b.0));
    }

    /// Switches to `id` and takes over its stored profile (or the provider's defaults).
    /// Several API providers can therefore be configured side by side without retyping.
    pub fn switch_provider(&mut self, id: &str) {
        if id == self.provider {
            return;
        }
        self.remember_profile();
        let prof = self.stored_profile(id);
        self.provider = id.to_string();
        self.model = prof.model;
        self.base_url = prof.base_url;
        self.api_key = prof.api_key;
        self.thinking = prof.thinking;
        self.approval = prof.approval;
        *self = self.clone().sanitize();
    }

    /// Profiles as JSON for the settings mirror (the key only when `remember_keys`).
    pub fn profiles_json(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (id, p) in &self.profiles {
            let key = if self.remember_keys { p.api_key.clone() } else { String::new() };
            parts.push(format!(
                "\"{}\":{{\"model\":\"{}\",\"base_url\":\"{}\",\"api_key\":\"{}\",\"thinking\":\"{}\",\"approval\":\"{}\"}}",
                json::escape(id),
                json::escape(&p.model),
                json::escape(&p.base_url),
                json::escape(&key),
                json::escape(&p.thinking),
                json::escape(&p.approval)
            ));
        }
        format!("{{{}}}", parts.join(","))
    }

    /// Reads the profiles back from the settings mirror; broken entries are skipped.
    pub fn profiles_from_json(text: &str) -> Vec<(String, ProviderProfile)> {
        let mut out: Vec<(String, ProviderProfile)> = Vec::new();
        let Ok(Json::Obj(map)) = json::parse(text) else { return out };
        for (id, v) in &map {
            let get = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            out.push((
                id.clone(),
                ProviderProfile {
                    model: get("model"),
                    base_url: get("base_url"),
                    api_key: get("api_key"),
                    thinking: get("thinking"),
                    approval: get("approval"),
                },
            ));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// From the persisted settings (mirror -> owner, once at startup).
    pub fn from_settings(s: &crate::appearance::Settings) -> Self {
        Self {
            provider: s.assistant_provider.clone(),
            model: s.assistant_model.clone(),
            thinking: s.assistant_thinking.clone(),
            base_url: s.assistant_base_url.clone(),
            api_key: String::new(),
            approval: s.assistant_approval.clone(),
            mode: Mode::parse(&s.assistant_mode).unwrap_or_default(),
            head: s.assistant_head.clone(),
            max_rounds: s.assistant_max_rounds,
            open: s.assistant_open,
            dock_width: s.dock_width,
            profiles: AssistantConfig::profiles_from_json(&s.assistant_profiles),
            remember_keys: s.assistant_remember_keys,
        }
        .sanitize()
    }

    /// Write into the persisted settings (owner -> mirror). The API key stays
    /// out: `Settings::to_json` writes it as an empty string anyway.
    pub fn to_settings(&self, s: &mut crate::appearance::Settings) {
        s.assistant_provider = self.provider.clone();
        s.assistant_model = self.model.clone();
        s.assistant_thinking = self.thinking.clone();
        s.assistant_base_url = self.base_url.clone();
        s.assistant_mode = self.mode.id().to_string();
        s.assistant_approval = self.approval.clone();
        s.assistant_head = self.head.clone();
        s.assistant_max_rounds = self.max_rounds;
        s.assistant_open = self.open;
        s.dock_width = self.dock_width;
        s.assistant_remember_keys = self.remember_keys;
        s.assistant_profiles = self.profiles_json();
    }

    /// Provider object for adapters and the CLI call.
    pub fn provider(&self) -> Result<crate::assistant::providers::Provider, String> {
        crate::assistant::providers::parse_provider(
            &self.provider,
            if self.base_url.is_empty() { None } else { Some(self.base_url.as_str()) },
            if self.model.is_empty() { None } else { Some(self.model.as_str()) },
        )
    }
}

thread_local! {
    static CURRENT: RefCell<Option<AssistantConfig>> = const { RefCell::new(None) };
}

/// Current state (the default on first access).
pub fn current() -> AssistantConfig {
    CURRENT.with(|c| c.borrow().clone()).unwrap_or_default()
}

/// Set the state (sanitized). The only write path.
pub fn set(cfg: AssistantConfig) {
    let cfg = cfg.sanitize();
    CURRENT.with(|c| *c.borrow_mut() = Some(cfg));
}

/// Read-modify-write the state.
pub fn update(f: impl FnOnce(&mut AssistantConfig)) {
    let mut cfg = current();
    f(&mut cfg);
    set(cfg);
}

// ---------------------------------------------------------------- Grants

/// Scope of a grant. Two levels, because reading and writing are two different doors:
/// whoever only wants to look at a DB should not have to allow the Assistant to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    /// Read: queries, schema, neighborhood.
    Read,
    /// Edit: additionally mutations (`CREATE`, `MERGE`, `SET`, `DELETE`, …).
    Write,
}

impl Access {
    pub fn id(self) -> &'static str {
        match self {
            Access::Read => "read",
            Access::Write => "write",
        }
    }

    pub fn label(self) -> String {
        let tr = |s: &str| crate::i18n::t(s);
        match self {
            Access::Read => tr("Read"),
            Access::Write => tr("Edit"),
        }
    }
}

/// A grant for exactly one database, with scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub project: String,
    pub db: String,
    pub access: Access,
}

thread_local! {
    /// Session-bound: after a reload everything is closed again. A persisted grant would
    /// be a grant nobody granted anymore.
    static GRANTS: RefCell<Vec<Grant>> = const { RefCell::new(Vec::new()) };
}

/// Grant access. An existing grant is only ever **extended**, never silently
/// revoked — revoking goes exclusively through [`revoke`].
pub fn grant(project: &str, db: &str, access: Access) {
    GRANTS.with(|v| {
        let mut v = v.borrow_mut();
        match v.iter_mut().find(|g| g.project == project && g.db == db) {
            Some(g) => {
                if access > g.access {
                    g.access = access;
                }
            }
            None => v.push(Grant { project: project.into(), db: db.into(), access }),
        }
    });
}

pub fn revoke(project: &str, db: &str) {
    GRANTS.with(|v| v.borrow_mut().retain(|g| !(g.project == project && g.db == db)));
}

pub fn revoke_all() {
    GRANTS.with(|v| v.borrow_mut().clear());
}

/// Scope of the grant for this DB (`None` = no grant).
pub fn access(project: &str, db: &str) -> Option<Access> {
    GRANTS.with(|v| {
        v.borrow()
            .iter()
            .find(|g| g.project == project && g.db == db)
            .map(|g| g.access)
    })
}

/// Any grant — enough for read tools.
pub fn granted(project: &str, db: &str) -> bool {
    access(project, db).is_some()
}

/// Grant with write access.
pub fn granted_write(project: &str, db: &str) -> bool {
    access(project, db) == Some(Access::Write)
}

pub fn grants() -> Vec<Grant> {
    GRANTS.with(|v| v.borrow().clone())
}

// ---------------------------------------------------------------- Audit

/// A logged tool call.
#[derive(Clone, Debug, PartialEq)]
pub struct AuditEntry {
    /// Running number, starts at 1.
    pub n: u64,
    pub tool: String,
    /// Short form of the arguments (truncated, no secrets).
    pub args: String,
    /// `auto`, `approved`, `denied`, `error`.
    pub decision: String,
    /// First line of the result.
    pub outcome: String,
}

thread_local! {
    static AUDIT: RefCell<(u64, Vec<AuditEntry>)> = const { RefCell::new((0, Vec::new())) };
}

pub fn audit_push(tool: &str, args: &str, decision: &str, outcome: &str) {
    let args = preview(args, 120);
    let outcome = preview(outcome, 160);
    AUDIT.with(|a| {
        let mut a = a.borrow_mut();
        a.0 += 1;
        let n = a.0;
        a.1.push(AuditEntry { n, tool: tool.into(), args, decision: decision.into(), outcome });
        let len = a.1.len();
        if len > AUDIT_CAP {
            a.1.drain(0..len - AUDIT_CAP);
        }
    });
}

pub fn audit_snapshot() -> Vec<AuditEntry> {
    AUDIT.with(|a| a.borrow().1.clone())
}

pub fn audit_clear() {
    AUDIT.with(|a| {
        let mut a = a.borrow_mut();
        a.1.clear();
        a.0 = 0;
    });
}

/// Truncates to `max` characters, single line.
fn preview(s: &str, max: usize) -> String {
    let one = s.replace(['\n', '\r', '\t'], " ");
    let one = one.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > max {
        format!("{}…", one.chars().take(max).collect::<String>())
    } else {
        one
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freigabe_und_gate_bleiben_konsistent() {
        // Claude vocabulary
        let c = AssistantConfig { provider: "claude-cli".into(), approval: "plan".into(), ..Default::default() }.sanitize();
        assert_eq!(c.approval, "plan");
        assert_eq!(c.mode, Mode::Ask);
        let c = AssistantConfig { provider: "claude-cli".into(), approval: "acceptEdits".into(), ..Default::default() }.sanitize();
        assert_eq!(c.mode, Mode::AcceptEdits);
        // Vibe vocabulary, incl. rejection of a foreign value
        let c = AssistantConfig { provider: "vibe-cli".into(), approval: "bypassPermissions".into(), ..Default::default() }
            .sanitize();
        assert_eq!(c.approval, "ask", "claude level is unknown at vibe");
        // Thinking disappears where the provider does not offer it
        let c = AssistantConfig { provider: "claude-cli".into(), thinking: "max".into(), ..Default::default() }.sanitize();
        assert_eq!(c.thinking, "off");
        let c = AssistantConfig { provider: "vibe-cli".into(), thinking: "max".into(), ..Default::default() }.sanitize();
        assert_eq!(c.thinking, "max");
    }

    #[test]
    fn modi_roundtrip_und_vorgabe() {
        for m in Mode::ALL {
            assert_eq!(Mode::parse(m.id()), Some(m));
            assert_eq!(Mode::parse(m.label()), Some(m));
        }
        assert_eq!(Mode::parse("gibtsnicht"), None);
        assert_eq!(Mode::default(), Mode::Ask, "the default must be the safe level");
        assert_eq!(Mode::ALL.len(), 4);
    }

    #[test]
    fn sanitize_zieht_grenzen() {
        let c = AssistantConfig {
            provider: "bogus".into(),
            model: "  x  ".into(),
            thinking: "gibtsnicht".into(),
            base_url: "ftp://x".into(),
            api_key: "k".into(),
            approval: "gibtsnicht".into(),
            mode: Mode::AutoApprove,
            head: "gibtsnicht".into(),
            max_rounds: 99,
            open: true,
            dock_width: 5000.0,
            profiles: Vec::new(),
            remember_keys: false,
        }
        .sanitize();
        assert_eq!(c.provider, "vibe-cli");
        assert_eq!(c.model, "x");
        assert_eq!(c.thinking, "off");
        assert_eq!(c.head, "default");
        assert_eq!(c.base_url, "");
        assert_eq!(c.max_rounds, 10);
        assert_eq!(c.dock_width, crate::appearance::DOCK_MAX_W);
        // Approval falls back to the provider's safest level (vibe: ask), the Gate follows it
        assert_eq!(c.approval, "ask");
        assert_eq!(c.mode, Mode::Ask);
    }

    #[test]
    fn einziger_eigentuemer_haelt_den_wert() {
        set(AssistantConfig { provider: "mistral-api".into(), model: "m1".into(), ..Default::default() });
        assert_eq!(current().provider, "mistral-api");
        update(|c| c.model = "m2".into());
        assert_eq!(current().model, "m2", "update must work on the set state");
        // sanitize also applies when setting
        set(AssistantConfig { max_rounds: 0, ..Default::default() });
        assert_eq!(current().max_rounds, 1);
    }

    #[test]
    fn grants_sind_sitzungsgebunden_und_adressierbar() {
        revoke_all();
        assert!(!granted("p", "a"));
        grant("p", "a", Access::Read);
        assert!(granted("p", "a"));
        assert_eq!(access("p", "a"), Some(Access::Read));
        assert!(!granted("p", "b"), "the grant only applies to the one DB");
        assert!(!granted("q", "a"), "the project belongs to the grant");
        grant("p", "a", Access::Read); // duplicate -> no duplicate entry
        assert_eq!(grants().len(), 1);
        revoke("p", "a");
        assert!(!granted("p", "a"));
    }

    #[test]
    fn freigabe_kennt_zwei_stufen_und_erweitert_nur() {
        revoke_all();
        grant("p", "a", Access::Read);
        assert!(!granted_write("p", "a"), "read is not write access");
        // Extend to editing
        grant("p", "a", Access::Write);
        assert_eq!(access("p", "a"), Some(Access::Write));
        assert_eq!(grants().len(), 1, "Erweitern legt keinen zweiten Eintrag an");
        // A second read does not take back the write access — only revoke takes back
        grant("p", "a", Access::Read);
        assert_eq!(access("p", "a"), Some(Access::Write), "no silent downgrade");
        revoke_all();
        assert_eq!(access("p", "a"), None);
    }

    #[test]
    fn kopf_dichte_und_base_url_vorgabe() {
        let c = AssistantConfig { head: "riesig".into(), ..Default::default() }.sanitize();
        assert_eq!(c.head, "default", "unbekannte Dichte faellt auf default");
        let c = AssistantConfig { head: "minimal".into(), ..Default::default() }.sanitize();
        assert_eq!(c.head, "minimal");
        assert_eq!(toggle_head("default"), "minimal");
        assert_eq!(toggle_head("minimal"), "hidden");
        assert_eq!(toggle_head("hidden"), "default", "drei Varianten, dann wieder von vorn");
        let c = AssistantConfig { head: "hidden".into(), ..Default::default() }.sanitize();
        assert_eq!(c.head, "hidden", "die dritte Variante ist erlaubt");
        // llama.cpp: address of the local server as default, no key
        let c = AssistantConfig { provider: "llama-cpp".into(), ..Default::default() }.sanitize();
        assert_eq!(c.base_url, crate::assistant::profiles::LLAMA_BASE);
        // Switching to a provider without an address clears the field
        let c = AssistantConfig { provider: "vibe-cli".into(), base_url: "http://127.0.0.1:9999".into(), ..Default::default() }
            .sanitize();
        assert_eq!(c.base_url, "", "a CLI provider knows no base_url");
    }

    #[test]
    fn audit_ring_ist_begrenzt_und_nummeriert() {
        audit_clear();
        for i in 0..(AUDIT_CAP + 25) {
            audit_push("view_focus", &format!("{{\"id\":{i}}}"), "auto", "ok");
        }
        let a = audit_snapshot();
        assert_eq!(a.len(), AUDIT_CAP, "the ring must cap at {AUDIT_CAP}");
        assert_eq!(a.last().unwrap().n, (AUDIT_CAP + 25) as u64, "numbers keep counting");
        assert_eq!(a[0].n, 26, "the oldest entries have fallen out");
        audit_clear();
        assert!(audit_snapshot().is_empty());
    }

    #[test]
    fn audit_kuerzt_und_bleibt_einzeilig() {
        audit_clear();
        let long = "x\n".repeat(500);
        audit_push("t", &long, "auto", &long);
        let a = audit_snapshot();
        assert!(!a[0].args.contains('\n'));
        assert!(a[0].args.chars().count() <= 121);
        assert!(a[0].outcome.chars().count() <= 161);
        audit_clear();
    }
}
