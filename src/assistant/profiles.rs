//! Provider profiles: what a provider can do, which choices it offers and what it lacks.
//!
//! Until now all Dropdowns were unconditional — Thinking, model and approval level were
//! always there, with the same list, no matter which provider was selected. That is wrong: the
//! vocabularies belong to the respective tool and can be queried locally.
//!
//! Verified (not invented):
//! - Vibe: `vibe --help` → `--approval-policy <ask|accept-edits|smart-approve|auto-approve|custom>`,
//!   `--thinking <off|low|medium|high|xhigh|max>`; `vibe config schema` names the same policies
//!   as builtin. Model list: `$VIBE_HOME/model_catalog_cache.json`.
//! - Claude Code: `claude --help` → `--permission-mode <acceptEdits|auto|bypassPermissions|manual|
//!   dontAsk|plan>`, `--model <alias>` (aliases fable/opus/sonnet, plus haiku). A `--thinking`
//!   flag is **not** known to the CLI — there the level belongs to the session, not the call.
//! - Mistral API / OpenAI-compatible: no approval vocabulary (the level only applies to our own
//!   tools), Thinking only via the provider's endpoint → not offered here.
//!
//! Pure logic, host-testable.

use crate::assistant::config::Mode;

/// How a field of the header is treated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// Required — without a value no call.
    Required,
    /// Optional — may stay empty.
    Optional,
    /// Meaningless for this provider: hide, do not show.
    Hidden,
}

impl Field {
    pub fn shown(self) -> bool {
        self != Field::Hidden
    }
}

/// An entry of the model list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelEntry {
    /// Value passed to the provider (`--model` alias, catalog ID). Empty = provider Default.
    pub id: &'static str,
    /// Display name.
    pub label: &'static str,
}

/// Where the model list comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelSource {
    /// Fixed list in the binary.
    Static,
    /// `$VIBE_HOME` catalog via the Sidecar.
    VibeCatalog,
    /// `GET {base_url}/models` of the endpoint.
    OpenAiModels,
}

/// An approval level in the provider's vocabulary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApprovalSpec {
    /// Value for the command line or the state.
    pub id: &'static str,
    /// Display name (as in the tool).
    pub label: &'static str,
    /// Meaning for our own tool Gate.
    pub gate: Mode,
}

/// A provider with all its conditions.
#[derive(Clone, Copy, Debug)]
pub struct Profile {
    pub id: &'static str,
    pub label: &'static str,
    /// Runs as a child process (no tool loop of its own).
    pub cli: bool,
    pub models: &'static [ModelEntry],
    pub models_src: ModelSource,
    /// Allowed thinking levels; empty = hide the field.
    pub thinking: &'static [&'static str],
    /// Approval levels in the provider's vocabulary.
    pub approvals: &'static [ApprovalSpec],
    pub base_url: Field,
    /// Pre-selection when `base_url` is asked for and the user has not entered anything.
    pub default_base_url: &'static str,
    pub api_key: Field,
}

impl Profile {
    /// May the user enter a model name freely? (Catalog incomplete or empty.)
    pub fn allows_custom_model(&self) -> bool {
        matches!(self.models_src, ModelSource::VibeCatalog | ModelSource::OpenAiModels)
    }

    /// Pre-set approval level of this provider.
    pub fn default_approval(&self) -> &'static str {
        // The safest level of the respective vocabulary.
        self.approvals.first().map(|a| a.id).unwrap_or("ask")
    }

    pub fn approval(&self, id: &str) -> Option<&'static ApprovalSpec> {
        self.approvals.iter().find(|a| a.id == id)
    }

    pub fn default_model(&self) -> &'static str {
        self.models.first().map(|m| m.id).unwrap_or("")
    }
}

// ---------------------------------------------------------------- Vocabularies

const VIBE_THINKING: [&str; 6] = ["off", "low", "medium", "high", "xhigh", "max"];

/// Vibe: `--approval-policy` (from `vibe --help` and `vibe config schema`).
const VIBE_APPROVALS: [ApprovalSpec; 4] = [
    ApprovalSpec { id: "ask", label: "Ask", gate: Mode::Ask },
    ApprovalSpec { id: "accept-edits", label: "Accept edits", gate: Mode::AcceptEdits },
    ApprovalSpec { id: "smart-approve", label: "Smart approve", gate: Mode::SmartApprove },
    ApprovalSpec { id: "auto-approve", label: "Auto approve", gate: Mode::AutoApprove },
];

/// Claude Code: `--permission-mode` (from `claude --help`, order as in the selection dialog).
const CLAUDE_APPROVALS: [ApprovalSpec; 6] = [
    ApprovalSpec { id: "manual", label: "Manual", gate: Mode::Ask },
    ApprovalSpec { id: "acceptEdits", label: "Accept edits", gate: Mode::AcceptEdits },
    ApprovalSpec { id: "plan", label: "Plan", gate: Mode::Ask },
    ApprovalSpec { id: "auto", label: "Auto", gate: Mode::SmartApprove },
    ApprovalSpec { id: "bypassPermissions", label: "Bypass permissions", gate: Mode::AutoApprove },
    ApprovalSpec { id: "dontAsk", label: "Don't ask", gate: Mode::AutoApprove },
];

/// Claude models: the selection dialog of the CLI. The installed CLI documents the aliases
/// `fable`, `opus`, `sonnet`; `haiku` completes the series. Free model IDs are also accepted by `--model`.
const CLAUDE_MODELS: [ModelEntry; 5] = [
    ModelEntry { id: "", label: "Default (recommended)" },
    ModelEntry { id: "opus", label: "Opus 5.5" },
    ModelEntry { id: "fable", label: "Fable 5.1" },
    ModelEntry { id: "sonnet", label: "Sonnet 5.5" },
    ModelEntry { id: "haiku", label: "Haiku 5.5" },
];

/// Mistral API: fixed endpoint models (no catalog endpoint in the adapter).
const MISTRAL_MODELS: [ModelEntry; 5] = [
    ModelEntry { id: "mistral-large-latest", label: "Mistral Large" },
    ModelEntry { id: "mistral-medium-latest", label: "Mistral Medium" },
    ModelEntry { id: "mistral-small-latest", label: "Mistral Small" },
    ModelEntry { id: "codestral-latest", label: "Codestral" },
    ModelEntry { id: "open-mistral-nemo", label: "Mistral Nemo" },
];

/// For API providers our own ladder applies — it only controls our tool Gate.
const API_APPROVALS: [ApprovalSpec; 4] = VIBE_APPROVALS;

/// llama.cpp brings its OpenAI-compatible server up on 8080 by default; the paths
/// live under `/v1` (`/v1/models`, `/v1/chat/completions`). Model name and Thinking come
/// from the loaded model, not from a call flag — hence no levels.
pub const LLAMA_BASE: &str = "http://127.0.0.1:8080/v1";

/// Provider used when nothing else is set or the name is unknown.
pub const DEFAULT_ID: &str = "vibe-cli";

/// All providers in display order.
pub const PROFILES: [Profile; 5] = [
    Profile {
        id: "mistral-api",
        label: "Mistral API",
        cli: false,
        models: &MISTRAL_MODELS,
        models_src: ModelSource::Static,
        thinking: &[],
        approvals: &API_APPROVALS,
        base_url: Field::Hidden,
        default_base_url: "",
        api_key: Field::Required,
    },
    Profile {
        id: "openai-compatible",
        label: "OpenAI-compatible",
        cli: false,
        models: &[],
        models_src: ModelSource::OpenAiModels,
        thinking: &[],
        approvals: &API_APPROVALS,
        base_url: Field::Required,
        default_base_url: "",
        api_key: Field::Optional,
    },
    Profile {
        id: "llama-cpp",
        label: "llama.cpp (local)",
        cli: false,
        models: &[],
        models_src: ModelSource::OpenAiModels,
        thinking: &[],
        approvals: &API_APPROVALS,
        // Own server, one model loaded: the address has a default, no key needed.
        base_url: Field::Optional,
        default_base_url: LLAMA_BASE,
        api_key: Field::Hidden,
    },
    Profile {
        id: "vibe-cli",
        label: "Vibe CLI (local)",
        cli: true,
        models: &[],
        models_src: ModelSource::VibeCatalog,
        thinking: &VIBE_THINKING,
        approvals: &VIBE_APPROVALS,
        base_url: Field::Hidden,
        default_base_url: "",
        api_key: Field::Hidden,
    },
    Profile {
        id: "claude-cli",
        label: "Claude Code CLI (local)",
        cli: true,
        models: &CLAUDE_MODELS,
        models_src: ModelSource::Static,
        // The CLI has no `--thinking`; the level is a session matter. Field hidden therefore.
        thinking: &[],
        approvals: &CLAUDE_APPROVALS,
        base_url: Field::Hidden,
        default_base_url: "",
        api_key: Field::Hidden,
    },
];

pub fn profile(id: &str) -> Option<&'static Profile> {
    PROFILES.iter().find(|p| p.id == id)
}

/// Gate level for a provider approval. Unknown values fall back to the safe level.
pub fn gate_for(provider: &str, approval: &str) -> Mode {
    profile(provider)
        .and_then(|p| p.approval(approval))
        .map(|a| a.gate)
        .unwrap_or(Mode::Ask)
}

/// Command line argument for the approval level — only CLI providers have one.
pub fn approval_flag(provider: &str, approval: &str) -> Option<(&'static str, String)> {
    let p = profile(provider)?;
    let spec = p.approval(approval)?;
    match p.id {
        "vibe-cli" => Some(("--approval-policy", spec.id.to_string())),
        "claude-cli" => Some(("--permission-mode", spec.id.to_string())),
        _ => None,
    }
}

/// Reads the choices of a `--flag <value>` option from `--help` text, e.g.
/// `--permission-mode` -> `["acceptEdits", "auto", "bypassPermissions", "manual", "dontAsk", "plan"]`.
/// This makes the list of the installed tool queryable instead of guessed.
pub fn parse_choices(help: &str, flag: &str) -> Vec<String> {
    let Some(pos) = help.find(flag) else { return Vec::new() };
    let rest = &help[pos..];
    // End of the options block: the next line starting with `  -` (new option).
    let end = rest[1..]
        .match_indices("\n  -")
        .next()
        .map(|(i, _)| i + 1)
        .unwrap_or(rest.len());
    let block = &rest[..end];
    let Some(choices) = block.find("choices:") else { return Vec::new() };
    let tail = &block[choices..];
    let mut out = Vec::new();
    let mut rest = tail;
    while let Some(open) = rest.find('"') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('"') else { break };
        let val = &after[..close];
        if !val.is_empty() {
            out.push(val.to_string());
        }
        rest = &after[close + 1..];
    }
    out
}

/// Version line of a CLI (`claude --version` -> `2.1.247 (Claude Code)`).
pub fn parse_version(text: &str) -> String {
    // `claude --version` -> "2.1.247 (Claude Code)", `vibe --version` -> "vibe 1.2.3":
    // what we look for is the first token starting with a digit.
    text.split_whitespace()
        .map(|t| t.trim_start_matches('v'))
        .find(|t| t.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false))
        .unwrap_or("")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jeder_anbieter_hat_ein_vollstaendiges_profil() {
        assert_eq!(PROFILES.len(), 5);
        for p in &PROFILES {
            assert!(!p.approvals.is_empty(), "{} without approval levels", p.id);
            assert!(p.approval(p.default_approval()).is_some(), "{} default not in the list", p.id);
            // base_url visible only where the user addresses a foreign server.
            let shown = p.base_url.shown();
            assert_eq!(shown, matches!(p.id, "openai-compatible" | "llama-cpp"), "{} base_url", p.id);
            if p.base_url == Field::Required {
                assert!(p.default_base_url.is_empty(), "{}: required field needs no default", p.id);
            }
            // Thinking only where the call can transport it
            if p.id != "vibe-cli" {
                assert!(p.thinking.is_empty(), "{} must not offer thinking", p.id);
            }
        }
        assert_eq!(profile(DEFAULT_ID).map(|p| p.id), Some("vibe-cli"));
    }

    #[test]
    fn llama_cpp_ist_lokal_und_ohne_schluessel() {
        let l = profile("llama-cpp").unwrap();
        assert!(!l.cli, "llama.cpp runs over HTTP");
        assert_eq!(l.base_url, Field::Optional);
        assert_eq!(l.default_base_url, "http://127.0.0.1:8080/v1");
        assert_eq!(l.api_key, Field::Hidden, "llama.cpp needs no key");
        assert_eq!(l.default_base_url.trim_end_matches('/'), LLAMA_BASE);
        assert!(l.allows_custom_model(), "model list comes from the server");
        assert_eq!(l.default_approval(), "ask");
    }

    #[test]
    fn vokabulare_stimmen_mit_den_werkzeugen() {
        // vibe --help: ask, accept-edits, smart-approve, auto-approve
        let vibe = profile("vibe-cli").unwrap();
        let ids: Vec<&str> = vibe.approvals.iter().map(|a| a.id).collect();
        assert_eq!(ids, vec!["ask", "accept-edits", "smart-approve", "auto-approve"]);
        assert_eq!(vibe.thinking, &["off", "low", "medium", "high", "xhigh", "max"]);
        // claude --help: acceptEdits, auto, bypassPermissions, manual, dontAsk, plan
        let claude = profile("claude-cli").unwrap();
        let cids: Vec<&str> = claude.approvals.iter().map(|a| a.id).collect();
        for must in ["acceptEdits", "auto", "bypassPermissions", "manual", "dontAsk", "plan"] {
            assert!(cids.contains(&must), "claude without {must}: {cids:?}");
        }
        assert_eq!(claude.models.len(), 5);
        assert_eq!(claude.models[0].label, "Default (recommended)");
    }

    #[test]
    fn gate_mapping_ist_konservativ() {
        assert_eq!(gate_for("claude-cli", "manual"), Mode::Ask);
        assert_eq!(gate_for("claude-cli", "plan"), Mode::Ask, "Plan runs nothing");
        assert_eq!(gate_for("claude-cli", "bypassPermissions"), Mode::AutoApprove);
        assert_eq!(gate_for("claude-cli", "dontAsk"), Mode::AutoApprove);
        assert_eq!(gate_for("vibe-cli", "smart-approve"), Mode::SmartApprove);
        assert_eq!(gate_for("vibe-cli", "gibtsnicht"), Mode::Ask, "unknown = safe");
        assert_eq!(gate_for("mistral-api", "auto-approve"), Mode::AutoApprove);
    }

    #[test]
    fn hilfetext_wird_zu_auswahlliste() {
        let help = "Options:\n  --model <model>   Model for the session (e.g. 'fable').\n  --permission-mode <mode>              Permission mode to use for the session\n                                        (choices: \"acceptEdits\", \"auto\", \"bypassPermissions\", \"manual\",\n                                        \"dontAsk\", \"plan\")\n  --plugin-dir <path>   Load plugins.\n";
        let modes = parse_choices(help, "--permission-mode");
        assert_eq!(modes, vec!["acceptEdits", "auto", "bypassPermissions", "manual", "dontAsk", "plan"]);
        assert!(parse_choices(help, "--gibtsnicht").is_empty());
        assert!(parse_choices("without choices", "--permission-mode").is_empty());
        assert_eq!(parse_version("2.1.247 (Claude Code)\n"), "2.1.247");
        assert_eq!(parse_version("vibe 1.4.2\n"), "1.4.2");
        assert_eq!(parse_version("vibe\n"), "");
    }

    #[test]
    fn flags_nur_fuer_cli_anbieter() {
        assert_eq!(
            approval_flag("vibe-cli", "accept-edits"),
            Some(("--approval-policy", "accept-edits".to_string()))
        );
        assert_eq!(
            approval_flag("claude-cli", "bypassPermissions"),
            Some(("--permission-mode", "bypassPermissions".to_string()))
        );
        assert_eq!(approval_flag("mistral-api", "ask"), None);
        assert_eq!(approval_flag("vibe-cli", "invented"), None);
    }
}
