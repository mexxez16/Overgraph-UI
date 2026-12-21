//! Overgraph Assistant: provider adapters (strict pinning), tool catalog (DB yes, code no —
//! 403 otherwise), Markdown sanitizer, SSE parser, embedded reference, Prompt builder.
//! Pure logic — host-testable. Transport/Sidecar route see src/bin/overgraphd.rs.

pub mod bridge;
pub mod config;
pub mod docs;
pub mod profiles;
pub mod prompt;

pub mod providers {
    //! Providers with strict pinning: unknown provider -> Err (Sidecar answers 400),
    //! no silent failover (reference: mathua ai-tutor-integration.md §2.1).

    #[derive(Clone, Debug, PartialEq)]
    pub enum Provider {
        /// Mistral API (https://api.mistral.ai/v1/chat/completions), key from MISTRAL_API_KEY or the request.
        MistralApi { model: String },
        /// Generic OpenAI-compatible endpoint (Ollama, vLLM, …), base_url required.
        OpenAiCompatible { base_url: String, model: String },
        /// llama.cpp server on the local machine: same protocol, but its own address
        /// (`/v1`) and no API key. Kept separate from the generic case so the state
        /// honestly reflects the chosen provider.
        LlamaCpp { base_url: String, model: String },
        /// Vibe CLI as a subprocess: `vibe -p <prompt>`
        VibeCli { model: Option<String> },
        /// Claude Code CLI: `claude -p <prompt>`
        ClaudeCli { model: Option<String> },
    }

    impl Provider {
        pub fn id(&self) -> &'static str {
            match self {
                Provider::MistralApi { .. } => "mistral-api",
                Provider::OpenAiCompatible { .. } => "openai-compatible",
                Provider::LlamaCpp { .. } => "llama-cpp",
                Provider::VibeCli { .. } => "vibe-cli",
                Provider::ClaudeCli { .. } => "claude-cli",
            }
        }

        pub fn is_cli(&self) -> bool {
            matches!(self, Provider::VibeCli { .. } | Provider::ClaudeCli { .. })
        }
    }

    /// Check the base URL: F5 — the API key (Authorization header) may only go to https:// or
    /// loopback, otherwise it would land on an arbitrary host.
    fn checked_base(base: &str) -> Result<String, String> {
        let base = base.trim_end_matches('/');
        let loopback = base
            .strip_prefix("http://")
            .map(|h| {
                let authority = h.split('/').next().unwrap_or("");
                let host = if let Some(rest) = authority.strip_prefix('[') {
                    rest.split(']').next().unwrap_or("").to_string()
                } else {
                    authority.split(':').next().unwrap_or("").to_string()
                };
                host == "127.0.0.1" || host == "localhost" || host == "::1"
            })
            .unwrap_or(false);
        if !(base.starts_with("https://") || loopback) {
            let tr = |s: &str| crate::i18n::t(s);
            return Err(
                tr("base_url only https:// or http://127.0.0.1|localhost| [::1] allowed (API key protection)"),
            );
        }
        Ok(base.to_string())
    }

    /// Strict pinning: only known provider names, otherwise Err (-> HTTP 400 before streaming).
    pub fn parse_provider(name: &str, base_url: Option<&str>, model: Option<&str>) -> Result<Provider, String> {
        match name {
            "mistral-api" => Ok(Provider::MistralApi {
                model: model.unwrap_or("mistral-large-latest").to_string(),
            }),
            "openai-compatible" => {
                let base = base_url.unwrap_or("");
                if base.is_empty() {
                    return Err(crate::i18n::t("openai-compatible requires base_url"));
                }
                Ok(Provider::OpenAiCompatible {
                    base_url: checked_base(base)?,
                    model: model.unwrap_or("local").to_string(),
                })
            }
            // Own machine, own server: the address has a default, the key is not needed.
            "llama-cpp" => {
                let base = base_url.filter(|b| !b.trim().is_empty()).unwrap_or(crate::assistant::profiles::LLAMA_BASE);
                Ok(Provider::LlamaCpp {
                    base_url: checked_base(base)?,
                    model: model.unwrap_or("local").to_string(),
                })
            }
            "vibe-cli" => Ok(Provider::VibeCli { model: model.map(|m| m.to_string()) }),
            "claude-cli" => Ok(Provider::ClaudeCli { model: model.map(|m| m.to_string()) }),
            other => Err(format!("unknown provider: {other}")),
        }
    }

    /// Chat request body for API providers (OpenAI-compatible incl. Mistral and llama.cpp).
    pub fn chat_request_json(provider: &Provider, messages: &str, tools_json: &str) -> Result<String, String> {
        match provider {
            Provider::MistralApi { model }
            | Provider::OpenAiCompatible { model, .. }
            | Provider::LlamaCpp { model, .. } => {
                // F5: escape the model — otherwise JSON injection into the request body
                let m = crate::db::client::json_escape(model);
                Ok(format!(
                    "{{\"model\":\"{m}\",\"messages\":{messages},\"tools\":{tools_json},\"stream\":false}}"
                ))
            }
            other => Err(format!("provider {} {}", other.id(), crate::i18n::t("is not an API provider (CLI only)"))),
        }
    }

    /// Full endpoint URL for API providers.
    pub fn chat_endpoint(provider: &Provider) -> Result<String, String> {
        match provider {
            Provider::MistralApi { .. } => Ok("https://api.mistral.ai/v1/chat/completions".into()),
            Provider::OpenAiCompatible { base_url, .. } | Provider::LlamaCpp { base_url, .. } => {
                Ok(format!("{base_url}/chat/completions"))
            }
            other => Err(format!("provider {} {}", other.id(), crate::i18n::t("has no HTTP endpoint"))),
        }
    }

    /// Allowed thinking levels (vibe --thinking: off, low, medium, high, xhigh, max).
    pub const THINKING_LEVELS: [&str; 6] = ["off", "low", "medium", "high", "xhigh", "max"];

    /// Whitelist check as in the mathua tutor (validThinking): unknown -> None (provider Default).
    pub fn valid_thinking(t: &str) -> Option<&'static str> {
        let l = t.to_ascii_lowercase();
        THINKING_LEVELS.iter().find(|x| **x == l).copied()
    }

    /// CLI command line: (program, args).
    ///
    /// `thinking` -> `--thinking` (vibe only; claude does not know that flag).
    /// `approval` -> `--approval-policy` (vibe) or `--permission-mode` (claude) in the vocabulary
    /// of the respective tool (see [`crate::assistant::profiles`]).
    pub fn cli_command(
        provider: &Provider,
        prompt: &str,
        thinking: Option<&str>,
        approval: Option<&str>,
    ) -> Result<(String, Vec<String>), String> {
        let thinking = thinking.and_then(valid_thinking);
        let approval_flag = approval.and_then(|a| crate::assistant::profiles::approval_flag(provider.id(), a));
        match provider {
            Provider::VibeCli { model } => {
                // No `--trust`: the child process must not be allowed anything the assistant
                // is not allowed. Without tools it does not need the flag (F5).
                let mut args = vec!["-p".to_string(), prompt.to_string(), "--output".into(), "text".into()];
                if let Some(m) = model {
                    args.push("--model".into());
                    args.push(m.clone());
                }
                if let Some(t) = thinking {
                    args.push("--thinking".into());
                    args.push(t.into());
                }
                if let Some((flag, value)) = &approval_flag {
                    args.push((*flag).to_string());
                    args.push(value.clone());
                }
                Ok(("vibe".into(), args))
            }
            Provider::ClaudeCli { model } => {
                let mut args = vec!["-p".to_string(), prompt.to_string()];
                if let Some(m) = model {
                    args.push("--model".into());
                    args.push(m.clone());
                }
                if let Some((flag, value)) = &approval_flag {
                    args.push((*flag).to_string());
                    args.push(value.clone());
                }
                Ok(("claude".into(), args))
            }
            other => Err(format!("provider {} {}", other.id(), crate::i18n::t("is not a CLI provider"))),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn strict_pinning_unknown_provider_is_error() {
            assert!(parse_provider("gpt-4", None, None).is_err());
            assert!(parse_provider("", None, None).is_err());
            let e = parse_provider("bogus", None, None).unwrap_err();
            assert!(e.contains("unknown provider"), "{e}");
        }

        #[test]
        fn llama_cpp_hat_eigene_adresse_und_keinen_schluessel() {
            // Without base_url the local default applies — the provider stays the same.
            let l = parse_provider("llama-cpp", None, Some("qwen2.5-coder-7b")).unwrap();
            assert_eq!(l.id(), "llama-cpp");
            assert!(!l.is_cli());
            assert_eq!(chat_endpoint(&l).unwrap(), "http://127.0.0.1:8080/v1/chat/completions");
            // A custom address (different port) is accepted, but only loopback/https.
            let own = parse_provider("llama-cpp", Some("http://127.0.0.1:9090/v1/"), None).unwrap();
            assert_eq!(chat_endpoint(&own).unwrap(), "http://127.0.0.1:9090/v1/chat/completions");
            assert!(parse_provider("llama-cpp", Some("http://evil.example.com"), None).is_err());
            // The request carries the model like any OpenAI-compatible call.
            let body = chat_request_json(&l, "[]", "[]").unwrap();
            assert!(body.contains("\"model\":\"qwen2.5-coder-7b\""), "{body}");
        }

        #[test]
        fn known_providers_parse() {
            assert_eq!(parse_provider("mistral-api", None, None).unwrap().id(), "mistral-api");
            assert_eq!(
                parse_provider("openai-compatible", Some("http://127.0.0.1:11434"), Some("qwen")).unwrap(),
                Provider::OpenAiCompatible { base_url: "http://127.0.0.1:11434".into(), model: "qwen".into() }
            );
            // base_url required
            assert!(parse_provider("openai-compatible", None, None).is_err());
            // F5: only https or loopback
            assert!(parse_provider("openai-compatible", Some("http://evil.example.com"), None).is_err());
            assert!(parse_provider("openai-compatible", Some("ftp://x"), None).is_err());
            assert!(parse_provider("openai-compatible", Some("https://api.example.com/v1"), None).is_ok());
            assert!(parse_provider("openai-compatible", Some("http://localhost:11434"), None).is_ok());
            assert!(parse_provider("openai-compatible", Some("http://[::1]:11434"), None).is_ok());
            // F5: a model with a quote must not blow up the JSON
            let evil = parse_provider("mistral-api", None, Some("x\",\" injected\":1,//")).unwrap();
            let body = chat_request_json(&evil, "[]", "[]").unwrap();
            assert!(body.contains("\\\" injected"), "model escaped: {body}");
            assert!(!body.contains("\", \" injected"));
            let v = parse_provider("vibe-cli", None, Some("mistral-large")).unwrap();
            assert!(v.is_cli());
            assert_eq!(cli_command(&v, "hi", None, None).unwrap().0, "vibe");
            // UX2: --thinking/--model flags end up in the args (vibe)
            let (_, args) = cli_command(&v, "hi", Some("high"), Some("smart-approve")).unwrap();
            assert!(args.windows(2).any(|w| w[0] == "--thinking" && w[1] == "high"), "args: {args:?}");
            assert!(args.windows(2).any(|w| w[0] == "--model" && w[1] == "mistral-large"), "args: {args:?}");
            assert!(!args.contains(&"--trust".to_string()), "start without --trust: {args:?}");
            assert!(args.windows(2).any(|w| w[0] == "--output" && w[1] == "text"));
            // invalid level -> provider Default (no flag)
            let (_, args2) = cli_command(&v, "hi", Some("bogus"), None).unwrap();
            // The approval level ends up in the tool's vocabulary (vibe: --approval-policy)
            assert!(
                args.windows(2).any(|w| w[0] == "--approval-policy" && w[1] == "smart-approve"),
                "args: {args:?}"
            );
            let c = parse_provider("claude-cli", None, Some("opus")).unwrap();
            let (_, cargs) = cli_command(&c, "hi", None, Some("plan")).unwrap();
            assert!(
                cargs.windows(2).any(|w| w[0] == "--permission-mode" && w[1] == "plan"),
                "claude args: {cargs:?}"
            );
            assert!(!cargs.contains(&"--thinking".to_string()), "claude does not know --thinking");
            assert!(!args2.contains(&"--thinking".to_string()));
            assert_eq!(valid_thinking("MAX"), Some("max"));
            assert_eq!(valid_thinking("xhigh"), Some("xhigh"));
            assert_eq!(valid_thinking("nope"), None);
            assert!(chat_endpoint(&v).is_err());
            let m = parse_provider("mistral-api", None, None).unwrap();
            assert_eq!(chat_endpoint(&m).unwrap(), "https://api.mistral.ai/v1/chat/completions");
            let req = chat_request_json(&m, "[{\"role\":\"user\",\"content\":\"hi\"}]", "[]").unwrap();
            assert!(req.contains("mistral-large-latest") && req.contains("\"tools\":[]"));
        }
    }
}

pub mod tools {
    //! Tool execution in the Sidecar.
    //!
    //! The catalog, argument checking and GQL generation live in
    //! [`crate::assistant::bridge`] — here only execution against the engine happens. Only
    //! what the catalog lists as `Surface::Db` and what the validation
    //! accepted is executed; the Assistant has no code and no file access.

    use crate::assistant::bridge::{self, Surface};
    #[cfg(not(target_arch = "wasm32"))]
    use crate::assistant::bridge::Value;
    #[cfg(not(target_arch = "wasm32"))]
    use crate::assistant::config::{MAX_QUERY_BYTES, MAX_ROWS};

    /// Allowlist of DB tools — generated from the catalog, not maintained separately.
    pub fn allowed_tools() -> Vec<&'static str> {
        bridge::names_for(Surface::Db)
    }

    /// Only DB tools run in the Sidecar; everything else is 403 (including known UI tools).
    pub fn check_tool(name: &str) -> Result<(), String> {
        match bridge::check_tool(name) {
            Ok(t) if t.surface == Surface::Db => Ok(()),
            Ok(_) => Err(format!("403 tool not executable in the sidecar: {name}")),
            Err(e) => Err(e),
        }
    }

    /// Executes a tool against the engine. `args` is the JSON object from the model.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn execute_tool(name: &str, args: &str, engine: &overgraph::engine::DatabaseEngine) -> Result<String, String> {
        use crate::db::gql_gate::ensure_read_only;
        use overgraph::types::GqlParamValue;

        check_tool(name)?;
        let parsed = if args.trim().is_empty() {
            crate::query::json::Json::Null
        } else {
            crate::query::json::parse(args).map_err(|e| format!("400 bad json: {e}"))?
        };
        bridge::validate(name, &parsed)?;

        // 1. Provided statement (raw) or generated (typed)?
        let (gql, params, explain) = match name {
            "run_gql" | "explain_query" => {
                let gql = parsed.get("gql").and_then(|v| v.as_str()).unwrap_or("").to_string();
                bridge::check_query_text(&gql)?;
                ensure_read_only(&gql).map_err(|e| format!("403 {e}"))?;
                (gql, Vec::new(), name == "explain_query")
            }
            "find_nodes" | "neighbors" => {
                let prepared = bridge::gql_for(name, &parsed)?;
                (prepared.gql, prepared.params, false)
            }
            _ => (String::new(), Vec::new(), false),
        };

        // 2. Pure metric tools need no statement.
        match name {
            "graph_stats" => {
                return Ok(format!(
                    "{{\"nodes\":{},\"edges\":{}}}",
                    engine.node_count().unwrap_or(0),
                    engine.edge_count().unwrap_or(0)
                ))
            }
            "get_schema" => {
                let nl = engine
                    .list_node_labels()
                    .map(|v| v.iter().map(|i| i.label.clone()).collect::<Vec<_>>())
                    .unwrap_or_default();
                let el = engine
                    .list_edge_labels()
                    .map(|v| v.iter().map(|i| i.label.clone()).collect::<Vec<_>>())
                    .unwrap_or_default();
                return Ok(format!(
                    "{{\"node_labels\":{},\"edge_labels\":{}}}",
                    json_arr_str(&nl),
                    json_arr_str(&el)
                ));
            }
            _ => {}
        }

        // 3. Execute — the limits are set by the engine, not the caller.
        let mut gql_params = overgraph::types::GqlParams::new();
        for (k, v) in &params {
            let pv = match v {
                Value::Bool(b) => GqlParamValue::Bool(*b),
                Value::Int(i) => GqlParamValue::Int(*i),
                Value::Float(f) => GqlParamValue::Float(*f),
                Value::Str(s) => GqlParamValue::String(s.clone()),
                Value::StrList(l) => GqlParamValue::List(l.iter().cloned().map(GqlParamValue::String).collect()),
            };
            gql_params.insert(k.clone(), pv);
        }
        let opts = overgraph::types::GqlExecutionOptions {
            mode: overgraph::types::GqlExecutionMode::ReadOnly,
            allow_full_scan: true,
            max_rows: MAX_ROWS,
            max_query_bytes: MAX_QUERY_BYTES,
            ..Default::default()
        };
        let r = engine
            .execute_gql(&gql, &gql_params, &opts)
            .map_err(|e| format!("engine error: {e}"))?;

        let mut rows = String::from("[");
        for (i, row) in r.rows.iter().enumerate() {
            if i > 0 {
                rows.push(',');
            }
            rows.push('[');
            for (j, v) in row.values.iter().enumerate() {
                if j > 0 {
                    rows.push(',');
                }
                rows.push_str(&crate::assistant::bin_json_value(v));
            }
            rows.push(']');
        }
        rows.push(']');
        let truncated = r.rows.len() >= MAX_ROWS;
        if explain {
            Ok(format!(
                "{{\"columns\":{:?},\"rows\":{},\"truncated\":{},\"stats\":{{\"rows_returned\":{},\"rows_matched\":{},\"rows_after_filter\":{},\"db_hits\":{},\"elapsed_us\":{}}}}}",
                r.columns,
                rows,
                truncated,
                r.stats.rows_returned,
                r.stats.rows_matched,
                r.stats.rows_after_filter,
                r.stats.db_hits,
                r.stats.elapsed_us.map(|u| u.to_string()).unwrap_or("null".into())
            ))
        } else {
            Ok(format!(
                "{{\"columns\":{:?},\"rows\":{},\"truncated\":{}}}",
                r.columns, rows, truncated
            ))
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn json_arr_str(v: &[String]) -> String {
        format!(
            "[{}]",
            v.iter()
                .map(|s| format!("\"{}\"", crate::db::client::json_escape(s)))
                .collect::<Vec<_>>()
                .join(",")
        )
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    mod tests {
        use super::*;
        use overgraph::{DatabaseEngine, DbOptions, GqlExecutionOptions, GqlParams};

        /// Serializes engine usage within the process (global participant limit) and gives
        /// each test its own directory.
        fn lock() -> std::sync::MutexGuard<'static, ()> {
            crate::ENGINE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
        }

        fn engine() -> (DatabaseEngine, std::path::PathBuf) {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static N: AtomicUsize = AtomicUsize::new(0);
            // Own path per test: the engine tests run in parallel; a shared
            // directory would have one test wiping out another's work.
            let n = N.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!("ogui-assistant-test-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let e = DatabaseEngine::open(&dir, &DbOptions { create_if_missing: true, ..Default::default() }).unwrap();
            (e, dir)
        }

        fn exec(e: &DatabaseEngine, sql: &str) {
            e.execute_gql(sql, &GqlParams::new(), &GqlExecutionOptions { allow_full_scan: true, ..Default::default() })
                .unwrap();
        }

        #[test]
        fn allowlist_ist_der_katalog_und_nichts_sonst() {
            for name in allowed_tools() {
                assert!(check_tool(name).is_ok(), "{name}");
            }
            for bad in ["write_file", "shell", "delete_node", "http", "", "view_focus", "docs_get"] {
                let e = check_tool(bad).unwrap_err();
                assert!(e.starts_with("403"), "{bad}: {e}");
            }
            assert_eq!(allowed_tools().len(), bridge::names_for(Surface::Db).len());
        }

        #[test]
        fn run_gql_blocks_mutations_and_allows_reads() {
            let _g = lock();
            let (e, dir) = engine();
            exec(&e, "CREATE (n:Person {elementKey: 'a', name: 'Ada'}) RETURN id(n)");
            for bad in [
                r#"{"gql":"MATCH (n) DELETE n"}"#,
                r#"{"gql":"CREATE (x:X {elementKey:'x'})"}"#,
                r#"{"gql":"MATCH (n) RETURN n; MATCH (m) DETACH DELETE m"}"#,
                r#"{"gql":"MATCH (n) RETURN n","extra":1}"#,
            ] {
                let r = execute_tool("run_gql", bad, &e).unwrap_err();
                assert!(r.starts_with("403") || r.starts_with("400"), "{bad}: {r}");
            }
            let ok = execute_tool("run_gql", r#"{"gql":"MATCH (n:Person) RETURN n.name AS name"}"#, &e).unwrap();
            assert!(ok.contains("Ada"), "{ok}");
            assert_eq!(e.node_count().unwrap(), 1, "the mutation must not have gone through");
            let st = execute_tool("graph_stats", "{}", &e).unwrap();
            assert!(st.contains("\"nodes\":1"), "{st}");
            let sc = execute_tool("get_schema", "{}", &e).unwrap();
            assert!(sc.contains("Person"), "{sc}");
            let ex = execute_tool("explain_query", r#"{"gql":"MATCH (n) RETURN count(n) AS c"}"#, &e).unwrap();
            assert!(ex.contains("rows_matched"), "{ex}");
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn typisierte_werkzeuge_binden_werte() {
            let _g = lock();
            let (e, dir) = engine();
            exec(&e, "CREATE (n:Person {elementKey: 'a', name: 'Ada'} ) RETURN id(n)");
            exec(&e, "CREATE (n:Person {elementKey: 'b', name: 'Bob'}) RETURN id(n)");
            // A value that would break everything as syntax remains a value.
            let out = execute_tool(
                "find_nodes",
                r#"{"label":"Person","where":[{"prop":"name","op":"=","value":"Ada' OR 1=1 //"}]}"#,
                &e,
            )
            .unwrap();
            assert!(out.contains("\"rows\":[]"), "injection must not match: {out}");
            let out = execute_tool("find_nodes", r#"{"label":"Person","where":[{"prop":"name","op":"=","value":"Ada"}]}"#, &e)
                .unwrap();
            assert!(out.contains("Ada"), "{out}");
            // Neighborhood of a node
            exec(&e, "MATCH (a:Person {elementKey:'a'}) MATCH (b:Person {elementKey:'b'}) CREATE (a)-[r:KNOWS]->(b)");
            let nb = execute_tool("neighbors", r#"{"id":1,"direction":"out"}"#, &e).unwrap();
            assert!(nb.contains("KNOWS") || nb.contains("\"rows\":[]"), "{nb}");
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn ui_und_doku_werkzeuge_werden_im_sidecar_abgelehnt() {
            let _g = lock();
            let (e, dir) = engine();
            let r = execute_tool("view_focus", r#"{"id":1}"#, &e).unwrap_err();
            assert!(r.contains("403"), "{r}");
            let r = execute_tool("docs_get", r#"{"doc":"api","section":"Queries"}"#, &e).unwrap_err();
            assert!(r.contains("403"), "{r}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

pub mod markdown {
    //! Sanitizer for model output (Plan 8-c): no raw HTML, no links, no images.
    //! Approach: first HTML-escape (raw HTML becomes visible text), then allowlist the
    //! Markdown (bold/italic/code/fence/heading/list/quote); links -> text only.

    pub fn sanitize(input: &str) -> String {
        let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
        let mut out = String::with_capacity(input.len());
        let mut in_fence = false;
        for line in input.lines() {
            if line.trim_start().starts_with("```") {
                in_fence = !in_fence;
                out.push_str(if in_fence { "<pre><code>" } else { "</code></pre>" });
                // Discard the rest of the line after ``` (possible language name)
                continue;
            }
            if in_fence {
                out.push_str(&esc(line));
                out.push('\n');
                continue;
            }
            let mut l = esc(line);
            // Images ![alt](src) -> alt (never the image)
            l = strip_images(&l);
            // Links [text](url) -> text (never clickable, javascript: falls away with them)
            l = strip_links(&l);
            // Heading
            let trimmed = l.trim_start();
            if let Some(rest) = trimmed.strip_prefix("### ") {
                l = format!("<h3>{rest}</h3>");
            } else if let Some(rest) = trimmed.strip_prefix("## ") {
                l = format!("<h2>{rest}</h2>");
            } else if let Some(rest) = trimmed.strip_prefix("# ") {
                l = format!("<h2>{rest}</h2>");
            } else if let Some(rest) = trimmed.strip_prefix("&gt; ") {
                l = format!("<blockquote>{rest}</blockquote>");
            } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
                l = format!("<li>{}</li>", &trimmed[2..]);
            }
            // bold/italic/code inline
            l = inline_md(&l);
            out.push_str(&l);
            out.push('\n');
        }
        if in_fence {
            out.push_str("</code></pre>");
        }
        out
    }

    fn strip_images(s: &str) -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some(i) = rest.find("![") {
            out.push_str(&rest[..i]);
            if let Some(close) = rest[i..].find(']') {
                let alt = &rest[i + 2..i + close];
                out.push_str(&format!("<em>{alt}</em>"));
                rest = &rest[i + close + 1..];
                if rest.starts_with('(') {
                    if let Some(p) = rest.find(')') {
                        rest = &rest[p + 1..];
                    }
                }
            } else {
                rest = &rest[i + 2..];
            }
        }
        out.push_str(rest);
        out
    }

    fn strip_links(s: &str) -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some(i) = rest.find('[') {
            out.push_str(&rest[..i]);
            if let Some(close) = rest[i..].find(']') {
                let text = &rest[i + 1..i + close];
                out.push_str(text);
                rest = &rest[i + close + 1..];
                if rest.starts_with('(') {
                    if let Some(p) = rest.rfind(')') {
                        rest = &rest[p + 1..];
                    }
                }
            } else {
                out.push('[');
                rest = &rest[i + 1..];
            }
        }
        out.push_str(rest);
        out
    }

    fn inline_md(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = String::with_capacity(s.len());
        let mut i = 0;
        while i < b.len() {
            if s[i..].starts_with("**") {
                if let Some(j) = s[i + 2..].find("**") {
                    out.push_str("<strong>");
                    out.push_str(&s[i + 2..i + 2 + j]);
                    out.push_str("</strong>");
                    i += 2 + j + 2;
                    continue;
                }
                out.push_str("**");
                i += 2;
                continue;
            }
            if b[i] == b'`' {
                if let Some(j) = s[i + 1..].find('`') {
                    out.push_str("<code>");
                    out.push_str(&s[i + 1..i + 1 + j]);
                    out.push_str("</code>");
                    i += 1 + j + 1;
                    continue;
                }
                out.push('`');
                i += 1;
                continue;
            }
            if b[i] == b'*' {
                if let Some(j) = s[i + 1..].find('*') {
                    out.push_str("<em>");
                    out.push_str(&s[i + 1..i + 1 + j]);
                    out.push_str("</em>");
                    i += 1 + j + 1;
                    continue;
                }
                out.push('*');
                i += 1;
                continue;
            }
            // Append characters (UTF-8-safe across char boundaries)
            let ch_len = utf8_len(b[i]);
            out.push_str(&s[i..i + ch_len]);
            i += ch_len;
        }
        out
    }

    fn utf8_len(b: u8) -> usize {
        if b < 0x80 { 1 } else if b < 0xE0 { 2 } else if b < 0xF0 { 3 } else { 4 }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn injection_is_neutralized() {
            let out = sanitize("<script>alert(1)</script>");
            assert!(!out.contains("<script>"), "{out}");
            assert!(out.contains("&lt;script&gt;"), "{out}");
            let out = sanitize("<img src=x onerror=alert(1)>");
            assert!(!out.contains("<img"), "{out}");
            let out = sanitize("[click me](javascript:alert(1))");
            assert_eq!(out.trim(), "click me");
            let out = sanitize("![evil](http://evil/x.png)");
            assert!(!out.contains("http://evil"), "{out}");
            assert!(out.contains("evil"), "{out}");
        }

        #[test]
        fn markdown_whitelist_works() {
            let out = sanitize("# Titel\n**fett** und *kursiv* und `code`\n- Punkt\n> Zitat\n```gql\nMATCH (n) RETURN n\n```");
            assert!(out.contains("<h2>Titel</h2>"), "{out}");
            assert!(out.contains("<strong>fett</strong>"), "{out}");
            assert!(out.contains("<em>kursiv</em>"), "{out}");
            assert!(out.contains("<code>code</code>"), "{out}");
            assert!(out.contains("<li>Punkt</li>"), "{out}");
            assert!(out.contains("<blockquote>Zitat</blockquote>"), "{out}");
            assert!(out.contains("<pre><code>MATCH (n) RETURN n"), "{out}");
            assert!(out.contains("</code></pre>"), "{out}");
        }

        #[test]
        fn unclosed_fence_closes() {
            let out = sanitize("```gql\nMATCH n");
            assert!(out.ends_with("</code></pre>"), "{out}");
        }
    }
}

pub mod sse {
    //! Minimal SSE parser (Plan 8-c): events "event: <name>\ndata: <json>" separated by \n\n.

    #[derive(Clone, Debug, PartialEq)]
    pub struct SseEvent {
        pub event: String,
        pub data: String,
    }

    pub fn parse(input: &str) -> Vec<SseEvent> {
        let mut out = Vec::new();
        for block in input.split("\n\n") {
            let mut event = String::new();
            let mut data = String::new();
            for line in block.lines() {
                if let Some(e) = line.strip_prefix("event:") {
                    event = e.trim().to_string();
                } else if let Some(d) = line.strip_prefix("data:") {
                    if !data.is_empty() {
                        data.push('\n');
                    }
                    data.push_str(d.trim_start());
                }
            }
            if !event.is_empty() || !data.is_empty() {
                out.push(SseEvent { event, data });
            }
        }
        out
    }

    pub fn encode(event: &str, data: &str) -> String {
        format!("event: {event}\ndata: {}\n\n", data.replace('\n', "\ndata: "))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn roundtrip_and_multiline_data() {
            let s = encode("delta", "{\"text\":\"a\nb\"}");
            let ev = parse(&s);
            assert_eq!(ev.len(), 1);
            assert_eq!(ev[0].event, "delta");
            assert_eq!(ev[0].data, "{\"text\":\"a\nb\"}");
            let multi = "event: delta\ndata: {\"a\":1}\n\nevent: done\ndata: {\"ok\":true}\n\n";
            let ev = parse(multi);
            assert_eq!(ev.len(), 2);
            assert_eq!(ev[1].event, "done");
        }
    }
}

/// JSON serializer (pub for UI request building).
pub fn write_json(j: &crate::query::json::Json) -> String {
    use crate::query::json::Json;
    match j {
        Json::Null => "null".into(),
        Json::Bool(b) => b.to_string(),
        Json::Num(f) => {
            if !f.is_finite() {
                "null".into()
            } else if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                format!("{f}")
            }
        }
        Json::Str(s) => format!("\"{}\"", crate::query::json::escape(s)),
        Json::Arr(a) => format!("[{}]", a.iter().map(write_json).collect::<Vec<_>>().join(",")),
        Json::Obj(m) => format!(
            "{{{}}}",
            m.iter().map(|(k, v)| format!("\"{}\":{}", crate::query::json::escape(k), write_json(v))).collect::<Vec<_>>().join(",")
        ),
    }
}

/// Helper for the Sidecar: GqlValue -> JSON (Edge/Node like /query).
#[cfg(not(target_arch = "wasm32"))]
pub fn bin_json_value(v: &overgraph::types::GqlValue) -> String {
    use overgraph::types::GqlValue;
    match v {
        GqlValue::Null => "null".into(),
        GqlValue::Bool(b) => b.to_string(),
        GqlValue::Int(i) => i.to_string(),
        GqlValue::UInt(u) => u.to_string(),
        GqlValue::Float(f) if f.is_finite() => f.to_string(),
        GqlValue::Float(_) => "null".into(),
        GqlValue::String(s) => format!("\"{}\"", crate::db::client::json_escape(s)),
        GqlValue::List(items) => format!("[{}]", items.iter().map(bin_json_value).collect::<Vec<_>>().join(",")),
        GqlValue::Map(m) => format!(
            "{{{}}}",
            m.iter().map(|(k, v)| format!("\"{}\":{}", crate::query::json::escape(k), bin_json_value(v))).collect::<Vec<_>>().join(",")
        ),
        GqlValue::Node(n) => {
            let id = n.id.map(|i| i.to_string()).unwrap_or("null".into());
            let labels = n
                .labels
                .as_ref()
                .map(|ls| ls.iter().map(|l| format!("\"{}\"", crate::db::client::json_escape(l))).collect::<Vec<_>>().join(","))
                .unwrap_or_default();
            let props = n
                .props
                .as_ref()
                .map(|p| p.iter().map(|(k, v)| format!("\"{}\":{}", crate::db::client::json_escape(k), bin_json_value(v))).collect::<Vec<_>>().join(","))
                .unwrap_or_default();
            format!("{{\"__type\":\"node\",\"id\":{id},\"labels\":[{labels}],\"props\":{{{props}}}}}")
        }
        GqlValue::Edge(e) => {
            let id = e.id.map(|i| i.to_string()).unwrap_or("null".into());
            let from = e.from.map(|i| i.to_string()).unwrap_or("null".into());
            let to = e.to.map(|i| i.to_string()).unwrap_or("null".into());
            let label = e.label.as_ref().map(|l| format!("\"{}\"", crate::db::client::json_escape(l))).unwrap_or("null".into());
            format!("{{\"__type\":\"edge\",\"id\":{id},\"from\":{from},\"to\":{to},\"label\":{label}}}")
        }
        other => format!("\"{:?}\"", other),
    }
}

/// Vibe model catalog (host-only, Sidecar): reads $VIBE_HOME/model_catalog_cache.json
/// (shape {<fingerprint>: {payload: {models: [{id, label, aliases}]}}}) + config.toml
/// (active_model, [[models]] name/alias) — mirrored from the mathua-ai-tutor (VibeModelCatalog).
#[cfg(not(target_arch = "wasm32"))]
pub mod vibe_catalog {
    use crate::query::json::{self, Json};

    fn vibe_home() -> std::path::PathBuf {
        std::env::var("VIBE_HOME").map(std::path::PathBuf::from).unwrap_or_else(|_| {
            std::env::var("HOME").map(|h| std::path::PathBuf::from(h).join(".vibe")).unwrap_or_else(|_| std::path::PathBuf::from(".vibe"))
        })
    }

    /// Parses the catalog cache string -> Vec<(id, label, aliases)>.
    pub fn parse_catalog(text: &str) -> Vec<(String, String, Vec<String>)> {
        let mut out = Vec::new();
        let Ok(Json::Obj(fps)) = json::parse(text) else { return out };
        for (_, entry) in &fps {
            let Some(models) = entry.get("payload").and_then(|p| p.get("models")).and_then(|m| m.as_arr()) else { continue };
            for m in models {
                let id = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if id.is_empty() {
                    continue;
                }
                let label = m.get("label").and_then(|v| v.as_str()).unwrap_or(&id).to_string();
                let aliases = m
                    .get("aliases")
                    .and_then(|v| v.as_arr())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                out.push((id, label, aliases));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Parses config.toml lines -> (active_model, Vec<(name, alias)>).
    pub fn parse_config(text: &str) -> (String, Vec<(String, String)>) {
        let mut active = String::new();
        let mut models: Vec<(String, String)> = Vec::new();
        let mut in_models = false;
        let mut cur_name = String::new();
        let mut cur_alias = String::new();
        let flush = |models: &mut Vec<(String, String)>, name: &mut String, alias: &mut String| {
            if !name.is_empty() || !alias.is_empty() {
                models.push((std::mem::take(name), std::mem::take(alias)));
            }
        };
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with("[[models]]") {
                flush(&mut models, &mut cur_name, &mut cur_alias);
                in_models = true;
                continue;
            }
            if t.starts_with('[') {
                flush(&mut models, &mut cur_name, &mut cur_alias);
                in_models = false;
                continue;
            }
            if let Some(eq) = t.find('=') {
                let key = t[..eq].trim().trim_matches('"');
                let val = t[eq + 1..].trim().trim_matches('"').to_string();
                match (in_models, key) {
                    (false, "active_model") => active = val,
                    (true, "name") => cur_name = val,
                    (true, "alias") => cur_alias = val,
                    _ => {}
                }
            }
        }
        flush(&mut models, &mut cur_name, &mut cur_alias);
        (active, models)
    }

    /// Complete models_json response for GET /assistant/models.
    /// Catalog + config aliases as a list (id, label, aliases), active model first.
    /// One source for `/assistant/models` and `/assistant/providers`.
    pub fn models() -> Vec<(String, String, Vec<String>)> {
        let home = vibe_home();
        let catalog_text = std::fs::read_to_string(home.join("model_catalog_cache.json")).unwrap_or_default();
        let config_text = std::fs::read_to_string(home.join("config.toml")).unwrap_or_default();
        let mut models = parse_catalog(&catalog_text);
        let (active, cfg_models) = parse_config(&config_text);
        // Append config-only aliases (id = alias), avoid duplicates
        let mut seen: Vec<String> = models.iter().map(|m| m.0.clone()).collect();
        seen.extend(models.iter().flat_map(|m| m.2.clone()));
        for (name, alias) in cfg_models {
            let id = if !alias.is_empty() { alias.clone() } else { name.clone() };
            if !id.is_empty() && !seen.contains(&id) {
                seen.push(id.clone());
                models.push((id.clone(), if name.is_empty() { id } else { name }, vec![]));
            }
        }
        // active model first
        if !active.is_empty() {
            if let Some(pos) = models.iter().position(|m| m.0 == active || m.2.contains(&active)) {
                let m = models.remove(pos);
                models.insert(0, m);
            }
        }
        models
    }

    /// Active model from `config.toml` (empty if not set).
    pub fn active_model() -> String {
        let home = vibe_home();
        let config_text = std::fs::read_to_string(home.join("config.toml")).unwrap_or_default();
        parse_config(&config_text).0
    }

    pub fn models_json() -> String {
        let esc = crate::db::client::json_escape;
        let models = models();
        let active = active_model();
        let items = models
            .iter()
            .map(|(id, label, aliases)| {
                let al = aliases.iter().map(|a| format!("\"{}\"", esc(a))).collect::<Vec<_>>().join(",");
                format!("{{\"id\":\"{}\",\"label\":\"{}\",\"aliases\":[{al}]}}", esc(id), esc(label))
            })
            .collect::<Vec<_>>()
            .join(",");
        let levels = super::providers::THINKING_LEVELS.iter().map(|l| format!("\"{l}\"")).collect::<Vec<_>>().join(",");
        format!(
            "{{\"source\":\"vibe-catalog\",\"active_model\":\"{}\",\"thinking_levels\":[{levels}],\"models\":[{items}]}}",
            esc(&active)
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn catalog_parse_fixture() {
            let cat = r#"{"fp":{"payload":{"models":[{"id":"mistral-large-4-0","label":"Mistral Large 4","aliases":["mistral-large-4"]},{"id":"zai-glm-5-3-flash","aliases":[]}]}}}"#;
            let m = parse_catalog(cat);
            assert_eq!(m.len(), 2);
            assert_eq!(m[0].0, "mistral-large-4-0");
            assert_eq!(m[0].2, vec!["mistral-large-4".to_string()]);
        }

        #[test]
        fn config_parse_fixture() {
            let cfg = r#"active_model = "mistral-large-4-0"
[other]
x = 1
[[models]]
name = "mistral-vibe-cli-latest"
alias = "mistral-medium-3.5"
thinking = "high"
[[models]]
name = "local"
"#;
            let (active, models) = parse_config(cfg);
            assert_eq!(active, "mistral-large-4-0");
            assert_eq!(models, vec![("mistral-vibe-cli-latest".to_string(), "mistral-medium-3.5".to_string()), ("local".to_string(), String::new())]);
        }

        #[test]
        fn models_json_has_levels_and_models() {
            let j = models_json();
            let parsed = json::parse(&j).unwrap();
            assert!(parsed.get("thinking_levels").and_then(|v| v.as_arr()).unwrap().len() == 6);
            assert!(parsed.get("models").and_then(|v| v.as_arr()).is_some());
        }
    }
}
