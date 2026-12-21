//! overgraphd — local Sidecar: OverGraph engine (native) + minimal HTTP/JSON server.
//!
//! Runs on the host, not in the browser (Spike 3-a: the engine does compile for
//! wasm32-unknown-unknown, but std::fs is a runtime stub there — persistence
//! needs a WASI/OPFS layer; hence the Sidecar architecture as in the mathua reference project).
//!
//! Endpoints:
//!   GET  /stats          -> {"nodes":N,"edges":M,"segments":S,...}
//!   GET  /schema         -> {"node_labels":[...],"edge_labels":[...],"node_labels_detail":[{label,label_id,count,props}],"indexes":{...},"vector":{...}}
//!   GET  /export?format=json|csv|gexf|graphml -> complete graph as text
//!   POST /import {"format":"json"|"csv","data":"..."} -> upsert via elementKey (dev write access, Origin-Gate F1)
//!   POST /query  {"gql":"..."} -> GqlExecutionResult as JSON (stats extended: rows_after_filter, db_hits, elapsed_us, warnings)
//!   POST /analysis {"algo":"ppr"|"components"|"shortest"|"topk", ...} -> JSON
//!   POST /vector   {"mode":"dense"|"sparse"|"hybrid", ...} -> {"hits":[...]} or an index hint
//!   POST /temporal {"label":..,"from_ms":..,"to_ms":..} -> {"nodes":[...]}
//!   GET  /projects     -> {"root":..,"default":"projekt/db","open":[..],
//!                          "nodes":[{key,name,group,kind:"group"|"db",databases,nodes,edges,linked}]}
//!   POST /db/open      {"key":"projekt/db"} -> {"opened":true,"stats":{..}}   (never creates)
//!   POST /db/close     {"key":"projekt/db"} -> {"closed":true|false}
//!   GET  /fs/list?path=/abs/dir -> {"path":..,"parent":..,"entries":[{name,path,database}]}
//!   POST /db/attach    {"from":"/abs/pfad","group":"Test Group 1","name":"mathua"}
//!                      -> symlink into <root>/<group>/<name> (data stays where it is)
//!   X-OG-Db: projekt/db on every data request picks the database; without it `--db` answers.
//!   POST /assistant/tool  {"name":..,"args":..,"project":..,"db":..} -> catalog Allowlist (403 otherwise), ro against the engine
//!   POST /assistant/chat  {"provider":"vibe-cli"|"claude-cli",...} -> SSE events (CLI subprocess)
//!
//! Start: overgraphd --db ./my-graph --port 8091

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use overgraph::engine::DatabaseEngine;
    use overgraph::types::{
        ComponentOptions, DbOptions, DegreeOptions, Direction, FusionMode, GqlExecutionOptions, GqlParams, GqlValue,
        LabelMatchMode, NodeLabelFilter, PprAlgorithm, PprOptions, ShortestPathOptions, VectorSearchMode,
        VectorSearchRequest, VectorSearchScope,
    };
    use overgraph_ui::query::json::{self, Json};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    /// Sanitizer for one path segment (group or database name). Spaces and dots are allowed —
    /// "Test Group 1" is a legitimate name and was rejected before; what must stay out is
    /// anything that could leave the root or break the folder name: path separators, "..",
    /// control characters, an empty name, over-long names.
    fn sanitize_name(n: &str) -> Result<(), String> {
        let tr = |s: &str| overgraph_ui::i18n::t(s);
        let n = n.trim();
        if n.is_empty() || n.chars().count() > 64 || n == "." || n == ".." {
            return Err(format!("{}: {n:?}", tr("invalid name")));
        }
        if n.contains('/') || n.contains('\\') || n.chars().any(|c| c.is_control()) {
            return Err(format!("{}: {n:?}", tr("invalid name (no path separators or control characters)")));
        }
        Ok(())
    }

    /// `X-OG-Db` travels as a header value, so the client percent-encodes it: spaces, umlauts
    /// and everything else non-ASCII stay ASCII on the wire. This is the matching decoder.
    fn decode_key(raw: &str) -> String {
        let b = raw.as_bytes();
        let mut out: Vec<u8> = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("");
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).to_string()
    }

    /// At most this many engines stay open at once; the least recently used one is closed.
    /// Four is enough for the tab count a person actually works with and keeps memory bounded
    /// on a root with dozens of databases.
    const MAX_OPEN: usize = 4;

    /// Databases currently held open, in use order (last = most recently used).
    #[derive(Default)]
    struct OpenEngines {
        /// Logical keys (`Test Group 1/mathua`), least recently used first.
        order: Vec<String>,
        /// Key → (engine, canonical path). The canonical path is what the alias guard compares:
        /// two keys can point at the same directory (a symlink), and one directory must never
        /// be open twice — the engine has no file lock and writes one WAL.
        map: std::collections::HashMap<String, (Arc<DatabaseEngine>, String)>,
    }

    /// Multi-DB host: a root directory whose sub-directories (at any depth) are databases.
    /// Every request names its database (`X-OG-Db: projekt/db`); several stay open at the same
    /// time. Before, a single `current` engine was switched process-wide by `POST /db/select`,
    /// so the selection of one tab silently changed the database of every other tab.
    pub struct EngineHost {
        root: std::path::PathBuf,
        /// `--db` — the database a request gets when it names none.
        default_db: std::path::PathBuf,
        open: std::sync::Mutex<OpenEngines>,
    }

    impl EngineHost {
        fn open_db_creating(path: &Path) -> Result<Arc<DatabaseEngine>, String> {
            DatabaseEngine::open(path, &DbOptions { create_if_missing: true, ..Default::default() })
                .map(Arc::new)
                .map_err(|e| e.to_string())
        }

        /// Opening an existing database must not create one: a typo in a key would leave an
        /// empty database behind, and a listing would touch manifests it never selected.
        fn open_db_existing(path: &Path) -> Result<Arc<DatabaseEngine>, String> {
            DatabaseEngine::open(path, &DbOptions { create_if_missing: false, ..Default::default() })
                .map(Arc::new)
                .map_err(|e| e.to_string())
        }

        /// The key a path has below the root (`projekt/db`, deeper allowed). Outside the root
        /// the bare directory name is used — only `--db` can point there.
        fn key_of(&self, path: &Path) -> String {
            let root = self.root.canonicalize().unwrap_or_else(|_| self.root.clone());
            let p = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            p.strip_prefix(&root)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| {
                    path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
                })
        }

        /// Resolve a key to a path: every segment is a plain name, the result stays under root.
        /// A leading `/` is refused rather than silently reinterpreted below the root.
        fn db_path(&self, key: &str) -> Result<std::path::PathBuf, String> {
            let key = key.trim();
            if key.starts_with('/') || key.starts_with('\\') {
                return Err(overgraph_ui::i18n::t("path is not under --root"));
            }
            let key = key.trim_matches('/');
            if key.is_empty() {
                return Err(overgraph_ui::i18n::t("no database given"));
            }
            let root = self.root.canonicalize().unwrap_or_else(|_| self.root.clone());
            let mut p = root.clone();
            for seg in key.split('/') {
                sanitize_name(seg)?;
                p.push(seg);
            }
            if !p.starts_with(&root) {
                return Err(overgraph_ui::i18n::t("path is not under --root"));
            }
            Ok(p)
        }

        /// Engine for a key — opened on first use, reused afterwards, LRU-closed at MAX_OPEN.
        fn engine_for(&self, key: &str) -> Result<Arc<DatabaseEngine>, String> {
            let key = key.trim().trim_matches('/');
            let path = self.db_path(key)?;
            self.engine_at(&path, key)
        }

        /// Engine for `--db` (requests without `X-OG-Db`).
        fn engine_default(&self) -> Result<Arc<DatabaseEngine>, String> {
            let key = self.key_of(&self.default_db);
            self.engine_at(&self.default_db, &key)
        }

        fn engine_at(&self, path: &Path, key: &str) -> Result<Arc<DatabaseEngine>, String> {
            let canon = path
                .canonicalize()
                .unwrap_or_else(|_| path.to_path_buf())
                .to_string_lossy()
                .to_string();
            let mut o = self.open.lock().map_err(|_| "engine lock poisoned".to_string())?;
            if let Some((e, _)) = o.map.get(key).cloned() {
                o.order.retain(|k| k != key);
                o.order.push(key.to_string());
                return Ok(e);
            }
            // Alias guard: a symlinked folder must not be opened a second time under another
            // key. The engine keeps no OS lock — two engines on one WAL destroy it.
            if let Some((other, _)) = o.map.iter().find(|(k, (_, c))| c == &canon && k.as_str() != key) {
                return Err(format!(
                    "{}: {key} ({})",
                    overgraph_ui::i18n::t("this folder is already open under another name"),
                    other
                ));
            }
            if !path.join("manifest.current").exists() {
                return Err(format!("{}: {key}", overgraph_ui::i18n::t("no database there — manifest.current missing")));
            }
            let engine = Self::open_db_existing(path)?;
            Self::remember(&mut o, key.to_string(), canon, engine.clone());
            Ok(engine)
        }

        /// Puts an engine into the LRU and closes the least recently used one when full.
        fn remember(o: &mut OpenEngines, key: String, canon: String, engine: Arc<DatabaseEngine>) {
            o.order.retain(|k| k != &key);
            while o.order.len() >= MAX_OPEN {
                let oldest = o.order.remove(0);
                o.map.remove(&oldest);
            }
            o.order.push(key.clone());
            o.map.insert(key, (engine, canon));
        }

        fn close_key(&self, key: &str) -> bool {
            let key = key.trim().trim_matches('/');
            let Ok(mut o) = self.open.lock() else { return false };
            o.order.retain(|k| k != key);
            o.map.remove(key).is_some()
        }

        /// Keys of the open engines, most recently used last.
        fn open_keys(&self) -> Vec<String> {
            let Ok(o) = self.open.lock() else { return Vec::new() };
            o.order.clone()
        }

        fn stats_of(engine: &DatabaseEngine) -> String {
            engine
                .node_count()
                .and_then(|n| engine.edge_count().map(|e| (n, e)))
                .map(|(n, e)| format!("{{\"nodes\":{n},\"edges\":{e}}}"))
                .unwrap_or_else(|_| "{}".into())
        }

        /// Open a database for the UI: create it when `create` is set, otherwise it must exist.
        fn open(&self, key: &str, create: bool) -> Result<String, String> {
            let path = self.db_path(key)?;
            if create {
                std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
                let engine = Self::open_db_creating(&path)?;
                let stats = Self::stats_of(&engine);
                let canon = path
                    .canonicalize()
                    .unwrap_or_else(|_| path.clone())
                    .to_string_lossy()
                    .to_string();
                let key = key.trim().trim_matches('/').to_string();
                let mut o = self.open.lock().map_err(|_| "engine lock poisoned".to_string())?;
                Self::remember(&mut o, key, canon, engine);
                return Ok(stats);
            }
            let engine = self.engine_for(key)?;
            Ok(Self::stats_of(&engine))
        }

        /// Lists the databases under the root — every directory holding a `manifest.current`,
        /// at any depth below the root. Nothing is opened here: opening a database touches its
        /// manifest and WAL, so a listing used to rotate files of databases the user never
        /// selected. Counts are reported for the databases that are open already.
        /// The tree below the root: **groups** are plain folders, **databases** are folders
        /// holding a `manifest.current`. Groups appear even when empty — a group that is not
        /// shown is a group the user cannot put anything into. Nothing is opened here: opening
        /// a database touches its manifest and WAL. Counts come from already open engines.
        fn list_tree(&self) -> String {
            let esc = |s: &str| overgraph_ui::db::client::json_escape(s);
            let root = self.root.canonicalize().unwrap_or_else(|_| self.root.clone());
            let mut nodes: Vec<walk::Node> = Vec::new();
            walk::tree(&root, "", &mut nodes);
            nodes.sort_by(|a, b| a.key.cmp(&b.key));
            let known: Vec<(String, String)> = {
                let Ok(o) = self.open.lock() else {
                    return "{\"root\":\"\",\"nodes\":[]}".into();
                };
                o.order
                    .iter()
                    .map(|k| (k.clone(), o.map.get(k).map(|(e, _)| Self::stats_of(e)).unwrap_or_default()))
                    .collect()
            };
            let body = nodes
                .iter()
                .map(|n| {
                    let group = n.key.rsplit_once('/').map(|(g, _)| g).unwrap_or("");
                    let mut extra = format!(
                        ",\"group\":\"{}\",\"kind\":\"{}\",\"databases\":{}",
                        esc(group),
                        if n.is_db { "db" } else { "group" },
                        n.databases
                    );
                    if n.linked {
                        extra.push_str(",\"linked\":true");
                    }
                    if n.is_db {
                        let stats = known
                            .iter()
                            .find(|(k, _)| k == &n.key)
                            .map(|(_, s)| s.trim_matches(['{', '}']).to_string())
                            .unwrap_or_default();
                        if !stats.is_empty() {
                            extra.push(',');
                            extra.push_str(&stats);
                        }
                    }
                    format!(
                        "{{\"key\":\"{}\",\"name\":\"{}\"{extra}}}",
                        esc(&n.key),
                        esc(&n.name)
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            let open = known
                .iter()
                .map(|(k, _)| format!("\"{}\"", esc(k)))
                .collect::<Vec<_>>()
                .join(",");
            let default_key = self.key_of(&self.default_db);
            format!(
                "{{\"root\":\"{}\",\"default\":\"{}\",\"open\":[{open}],\"nodes\":[{body}]}}",
                esc(&root.to_string_lossy()),
                esc(&default_key)
            )
        }

        /// Attach an existing database folder as a **symlink** into a group.
        /// Symlinks keep the data where it is, so the folder must not be open in another
        /// program at the same time — the engine holds no file lock. The alias guard in
        /// `engine_at` covers the case inside this Sidecar; the other program is the user's
        /// responsibility, which is why the tree marks linked databases and the UI says so.
        fn attach(&self, from: &str, group: &str, name: &str) -> Result<String, String> {
            let tr = |s: &str| overgraph_ui::i18n::t(s);
            let root = self.root.canonicalize().unwrap_or_else(|_| self.root.clone());
            let src = Path::new(from.trim());
            if !src.is_absolute() {
                return Err(tr("the source must be an absolute path"));
            }
            let src = src.canonicalize().map_err(|e| format!("{}: {e}", tr("source not readable")))?;
            if !src.is_dir() {
                return Err(tr("the source is not a folder"));
            }
            if !src.join("manifest.current").exists() {
                return Err(tr("the source holds no Overgraph database (manifest.current missing)"));
            }
            // Beide Sichten prüfen: der angegebene Pfad (ein Symlink im Root zeigt nach außen)
            // und der aufgelöste. Sonst käme ein Link im Root als "außerhalb" durch.
            let given = Path::new(from.trim().trim_end_matches('/'));
            if given.starts_with(&root) || src.starts_with(&root) {
                return Err(tr("the source already lies under the sidecar root"));
            }
            let group = group.trim().trim_matches('/');
            let mut target = root.clone();
            for seg in group.split('/').filter(|s| !s.is_empty()) {
                sanitize_name(seg)?;
                target.push(seg);
            }
            sanitize_name(name)?;
            let name = name.trim();
            target.push(name);
            if target.symlink_metadata().is_ok() {
                return Err(format!("{}: {}", tr("the target already exists"), target.display()));
            }
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(&src, &target).map_err(|e| format!("{}: {e}", tr("link failed")))?;
            }
            #[cfg(not(unix))]
            {
                return Err(tr("attaching a folder is only supported on unix"));
            }
            let key = if group.is_empty() { name.to_string() } else { format!("{group}/{name}") };
            Ok(format!(
                "{{\"attached\":true,\"key\":\"{}\",\"from\":\"{}\"}}",
                overgraph_ui::db::client::json_escape(&key),
                overgraph_ui::db::client::json_escape(&src.to_string_lossy())
            ))
        }
    }

    /// One node of the root tree.
    mod walk {
        use std::path::Path;

        pub struct Node {
            pub key: String,
            pub name: String,
            pub is_db: bool,
            pub linked: bool,
            /// For a group: how many databases it holds below it.
            pub databases: usize,
        }

        /// Walks the root. A directory holding `manifest.current` is a database and is not
        /// descended into (its `segments/` child belongs to it); every other directory is a
        /// group and is walked further. Hidden entries are skipped (`.overgraphd-port`).
        pub fn tree(dir: &Path, prefix: &str, out: &mut Vec<Node>) {
            let Ok(rd) = std::fs::read_dir(dir) else { return };
            let mut entries: Vec<std::path::PathBuf> = rd.flatten().map(|e| e.path()).collect();
            entries.sort();
            for p in entries {
                let Some(name) = p.file_name().map(|s| s.to_string_lossy().to_string()) else { continue };
                if name.starts_with('.') {
                    continue;
                }
                // symlink_metadata: a link to a directory is *not* descended into blindly
                let Ok(meta) = p.symlink_metadata() else { continue };
                let linked = meta.file_type().is_symlink();
                if !p.is_dir() {
                    continue;
                }
                let key = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
                if p.join("manifest.current").exists() {
                    out.push(Node { key, name, is_db: true, linked, databases: 0 });
                } else if linked {
                    // A link to a folder without a database is not a group we may walk:
                    // it could leave the root entirely.
                    continue;
                } else {
                    out.push(Node { key: key.clone(), name, is_db: false, linked: false, databases: 0 });
                    tree(&p, &key, out);
                }
            }
            // Zähle die Datenbanken je Gruppe (rekursiv, nach dem Sammeln)
            let dbs: Vec<String> = out.iter().filter(|n| n.is_db).map(|n| n.key.clone()).collect();
            for n in out.iter_mut().filter(|n| !n.is_db) {
                let prefix = format!("{}/", n.key);
                n.databases = dbs.iter().filter(|k| k.starts_with(&prefix)).count();
            }
        }
    }

    pub fn run() {
        let mut db_path = String::from("./overgraph-db");
        let mut root_path: Option<String> = None;
        let mut port = 8091u16;
        let mut bind = String::from("127.0.0.1");
        let mut extra_origins: Vec<String> = Vec::new();
        let args: Vec<String> = std::env::args().collect();
        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--db" => {
                    let Some(v) = args.get(i + 1) else {
                        eprintln!("Error: --db needs a path");
                        std::process::exit(2);
                    };
                    db_path = v.clone();
                    i += 2;
                }
                "--root" => {
                    let Some(v) = args.get(i + 1) else {
                        eprintln!("Error: --root needs a path");
                        std::process::exit(2);
                    };
                    root_path = Some(v.clone());
                    i += 2;
                }
                // 0 = the OS picks a free port; the chosen address is written to
                // <root>/.overgraphd-port and printed, so nothing has to guess it.
                "--port" => {
                    let Some(v) = args.get(i + 1) else {
                        eprintln!("Error: --port needs a number");
                        std::process::exit(2);
                    };
                    match v.parse() {
                        Ok(p) => port = p,
                        Err(_) => {
                            eprintln!("Error: --port \"{v}\" is not a number");
                            std::process::exit(2);
                        }
                    }
                    i += 2;
                }
                // Bind address: 127.0.0.1 stays the default; another address (e.g. the LAN
                // address of this machine) makes the Sidecar reachable from another host and
                // is accepted by the Host/Origin gate automatically.
                "--bind" => {
                    let Some(v) = args.get(i + 1) else {
                        eprintln!("Error: --bind needs an address");
                        std::process::exit(2);
                    };
                    bind = v.clone();
                    i += 2;
                }
                // Further origins that may talk to this Sidecar (the UI on another port/host).
                "--allow-origin" => {
                    let Some(v) = args.get(i + 1) else {
                        eprintln!("Error: --allow-origin needs an origin, e.g. http://192.168.1.5:8090");
                        std::process::exit(2);
                    };
                    extra_origins.push(v.clone());
                    i += 2;
                }
                _ => i += 1,
            }
        }
        // UX round 2: multi-DB — root = --root or the parent of --db (default ./overgraph-data)
        let root = match root_path {
            Some(r) => PathBuf::from(r),
            None => {
                let p = Path::new(&db_path);
                p.parent().map(|x| x.to_path_buf()).unwrap_or_else(|| PathBuf::from("./overgraph-data"))
            }
        };
        std::fs::create_dir_all(&root).expect("root anlegen");
        let db_abs = std::fs::canonicalize(&db_path).unwrap_or_else(|_| PathBuf::from(&db_path));
        // No engine is opened at startup any more: the database comes with the request
        // (`X-OG-Db`). Opening `--db` here created an empty database as a side effect and
        // rotated its manifest even when nobody selected it.
        let host = Arc::new(EngineHost {
            root,
            default_db: db_abs,
            open: std::sync::Mutex::new(OpenEngines::default()),
        });
        let listener = TcpListener::bind((bind.as_str(), port)).expect("bind");
        let bound = listener.local_addr().map(|a| a.port()).unwrap_or(port);
        let url = format!("http://{bind}:{bound}");
        ALLOWED.set((bind.clone(), extra_origins.clone())).ok();
        // Rendezvous file: with --port 0 nobody can know the port in advance, so the Sidecar
        // writes its address where a human (or a script) can read it.
        let rendezvous = host.root.join(".overgraphd-port");
        let _ = std::fs::write(&rendezvous, format!("{url}\n"));
        eprintln!(
            "overgraphd listening on {url} (default db: {db_path}, root: {}, address file: {})",
            host.root.display(),
            rendezvous.display()
        );
        for mut stream in listener.incoming().flatten() {
            let host = Arc::clone(&host);
            std::thread::spawn(move || handle(&mut stream, &host));
        }
    }

    /// Host name of a `Host:` value or an `Origin:` URL, without port, without brackets and
    /// without a trailing dot. `localhost.` is the absolute (FQDN) spelling of `localhost`;
    /// before, that legal form was rejected with 403 — and because the 403 carries no CORS
    /// headers, the browser reported it as `TypeError: Failed to fetch`.
    fn host_name(value: &str) -> String {
        let v = value.trim();
        let v = v.strip_prefix("http://").or_else(|| v.strip_prefix("https://")).unwrap_or(v);
        let v = v.split('/').next().unwrap_or("");
        let host = if let Some(rest) = v.strip_prefix('[') {
            // IPv6 literal: [::1]:8091
            rest.split(']').next().unwrap_or("").to_string()
        } else {
            v.split(':').next().unwrap_or("").to_string()
        };
        host.trim_end_matches('.').to_ascii_lowercase()
    }

    /// Bind address and the origins the operator allowed explicitly (`--allow-origin`).
    /// Set once in `run()`; in unit tests it stays empty and only loopback counts.
    static ALLOWED: std::sync::OnceLock<(String, Vec<String>)> = std::sync::OnceLock::new();

    /// Is this host name the local machine? (127.0.0.1, localhost, [::1]) — plus the address
    /// the Sidecar was bound to, so `--bind` does not lock the UI out of its own Sidecar.
    fn is_local_host(name: &str) -> bool {
        if matches!(name, "127.0.0.1" | "localhost" | "::1") {
            return true;
        }
        match ALLOWED.get() {
            Some((bind, origins)) => {
                name == bind || origins.iter().any(|o| host_name(o) == name)
            }
            None => false,
        }
    }

    /// F1: only localhost origins (the UI) may access — otherwise 403.
    /// Blocks cross-site access from arbitrary web pages to the Sidecar (reads, mutations, CLI spawn).
    fn origin_allowed(head: &str) -> Option<String> {
        let origin = head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if k.trim().eq_ignore_ascii_case("origin") {
                Some(v.trim().to_string())
            } else {
                None
            }
        })?;
        if !origin.starts_with("http://") && !origin.starts_with("https://") {
            return None;
        }
        // An explicitly allowed origin wins over the host-name test (it may name a host that
        // is not resolvable from the Sidecar's point of view).
        if let Some((_, origins)) = ALLOWED.get() {
            if origins.iter().any(|o| o.trim_end_matches('/').eq_ignore_ascii_case(origin.trim_end_matches('/'))) {
                return Some(origin);
            }
        }
        if is_local_host(&host_name(&origin)) { Some(origin) } else { None }
    }

    /// Host must match the local Sidecar (DNS-rebinding protection).
    fn host_allowed(head: &str) -> bool {
        head.lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                if k.trim().eq_ignore_ascii_case("host") {
                    Some(v.trim().to_string())
                } else {
                    None
                }
            })
            .map(|h| is_local_host(&host_name(&h)))
            .unwrap_or(false)
    }

    const MAX_BODY: usize = 1 << 20; // F6: 1 MiB Cap
    const MAX_IMPORT_BODY: usize = 64 << 20; // dev import: up to 64 MiB

    fn handle(stream: &mut std::net::TcpStream, host: &EngineHost) {
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30))); // F6
        let mut buf = Vec::new();
        let mut tmp = [0u8; 8192];
        // Read header + body (until Content-Length is satisfied).
        // M6: the cap is checked as soon as the header is there — a huge Content-Length
        // is immediately rejected with 413 instead of reading everything into the buffer.
        let (head, body_start) = loop {
            match stream.read(&mut tmp) {
                Ok(0) => return,
                Ok(n) => buf.extend_from_slice(&tmp[..n]),
                Err(_) => return,
            }
            if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..pos]).to_string();
                let cl = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                // L5: exact path (without query string) for the cap routing — parse method and path separately
                let mut rl = head.lines().next().unwrap_or("").split_whitespace();
                let req_method = rl.next().unwrap_or("");
                let req_path = rl.next().unwrap_or("");
                let path_only = req_path.split('?').next().unwrap_or("");
                let c = if req_method == "POST" && path_only == "/import" { MAX_IMPORT_BODY } else { MAX_BODY };
                if cl > c {
                    let resp = "HTTP/1.1 413 Payload Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                    return;
                }
                if buf.len() > pos + 4 + c {
                    let resp = "HTTP/1.1 413 Payload Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                    return;
                }
                if buf.len() >= pos + 4 + cl {
                    break (head, pos + 4);
                }
            }
        };
        let mut lines = head.lines();
        let request_line = lines.next().unwrap_or("");
        let mut parts = request_line.split_whitespace();
        // F1: host and origin check for everything except OPTIONS
        let allowed_origin = if head.lines().next().map(|l| l.contains("OPTIONS")).unwrap_or(false) {
            origin_allowed(&head)
        } else if !host_allowed(&head) {
            let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(resp.as_bytes());
            return;
        } else {
            match origin_allowed(&head) {
                Some(o) => Some(o),
                None => {
                    let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                    return;
                }
            }
        };
        let method = parts.next().unwrap_or("");
        let path = parts.next().unwrap_or("");
        // Which database this request is about (`X-OG-Db: projekt/db`); none = `--db`.
        let db_key = head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if k.trim().eq_ignore_ascii_case("x-og-db") {
                let v = v.trim();
                // Percent-encoded: a key may contain spaces ("Test Group 1/mathua") and
                // non-ASCII, and a header value must stay a byte string.
                if v.is_empty() { None } else { Some(decode_key(v)) }
            } else {
                None
            }
        });
        let (status, ctype, body) = route(method, path, &buf[body_start..], host, db_key.as_deref());
        // CORS: ACAO mirrors only the allowed localhost origin (never *) — F1
        let acao = match &allowed_origin {
            Some(o) => format!("Access-Control-Allow-Origin: {o}\r\n"),
            None => String::new(),
        };
        let resp = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\n{acao}Access-Control-Allow-Headers: Content-Type, X-OG-Db\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Max-Age: 600\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(resp.as_bytes());
    }

    /// Directory listing for the folder browser in the UI. The browser has no filesystem
    /// access, so the Sidecar is the only side that can say what lies on this machine.
    /// Directories only — no file contents, no write access.
    fn list_dirs(path: &str) -> String {
        let esc = overgraph_ui::db::client::json_escape;
        let start = match path.trim() {
            "" => std::env::var("HOME").unwrap_or_else(|_| "/".to_string()),
            p => p.to_string(),
        };
        let dir = Path::new(&start);
        let dir = dir.canonicalize().unwrap_or_else(|_| PathBuf::from(&start));
        if !dir.is_dir() {
            return format!("{{\"error\":\"{}\"}}", esc(&overgraph_ui::i18n::t("not a folder")));
        }
        let mut entries: Vec<(String, String, bool)> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                let Some(name) = p.file_name().map(|s| s.to_string_lossy().to_string()) else { continue };
                if name.starts_with('.') || !p.is_dir() {
                    continue;
                }
                entries.push((name, p.to_string_lossy().to_string(), p.join("manifest.current").exists()));
            }
        }
        entries.sort_by_key(|a| a.0.to_lowercase());
        let body = entries
            .iter()
            .map(|(name, path, db)| {
                format!(
                    "{{\"name\":\"{}\",\"path\":\"{}\"{}}}",
                    esc(name),
                    esc(path),
                    if *db { ",\"database\":true" } else { "" }
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let parent = dir.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        format!(
            "{{\"path\":\"{}\",\"parent\":\"{}\",\"entries\":[{body}]}}",
            esc(&dir.to_string_lossy()),
            esc(&parent)
        )
    }

    /// One query parameter from a path (`?path=/a/b`, percent-decoded).
    fn query_param(path: &str, name: &str) -> Option<String> {
        let q = path.split('?').nth(1)?;
        for pair in q.split('&') {
            if let Some(v) = pair.strip_prefix(&format!("{name}=")) {
                let decoded = decode_key(&v.replace('+', " "));
                return Some(decoded);
            }
        }
        None
    }

    /// `?base_url=...` from the path (percent-decoded, sufficient for URLs).
    fn engine_base_param(path: &str) -> Option<String> {
        let q = path.split('?').nth(1)?;
        for pair in q.split('&') {
            if let Some(v) = pair.strip_prefix("base_url=") {
                let b = v.as_bytes();
                let mut out = Vec::with_capacity(b.len());
                let mut i = 0;
                while i < b.len() {
                    if b[i] == b'%' && i + 2 < b.len() {
                        if let Ok(byte) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16) {
                            out.push(byte);
                            i += 3;
                            continue;
                        }
                    }
                    if b[i] == b'+' {
                        out.push(b' ');
                    } else {
                        out.push(b[i]);
                    }
                    i += 1;
                }
                return Some(String::from_utf8_lossy(&out).to_string());
            }
        }
        None
    }

    fn err_json(e: &impl std::fmt::Display) -> String {
        format!("{{\"error\":\"{}\"}}", overgraph_ui::db::client::json_escape(&e.to_string()))
    }

    /// F3: finite floats as a JSON number, NaN/inf as null
    fn num_json(f: f64) -> String {
        if f.is_finite() { f.to_string() } else { "null".into() }
    }

    /// (label_id, count, prop-key -> types) per label — schema detail
    type LabelMeta = std::collections::BTreeMap<String, (u32, u64, std::collections::BTreeMap<String, std::collections::BTreeSet<String>>)>;

    fn prop_type_name(v: &overgraph::types::PropValue) -> String {
        match v {
            overgraph::types::PropValue::Null => "null",
            overgraph::types::PropValue::Bool(_) => "bool",
            overgraph::types::PropValue::Int(_) => "int",
            overgraph::types::PropValue::UInt(_) => "uint",
            overgraph::types::PropValue::Float(_) => "float",
            overgraph::types::PropValue::String(_) => "string",
            overgraph::types::PropValue::Bytes(_) => "bytes",
            overgraph::types::PropValue::Array(_) => "array",
            overgraph::types::PropValue::Map(_) => "map",
        }
        .to_string()
    }



    /// Read a CLI's `--help` once per process (the choice lists are only there).
    fn cli_help(prog: &str) -> String {
        use std::sync::OnceLock;
        static CLAUDE: OnceLock<String> = OnceLock::new();
        static VIBE: OnceLock<String> = OnceLock::new();
        let cell = match prog {
            "claude" => &CLAUDE,
            _ => &VIBE,
        };
        cell.get_or_init(|| {
            std::process::Command::new(prog)
                .arg("--help")
                .env_clear()
                .env("PATH", std::env::var("PATH").unwrap_or_else(|_| "/usr/local/bin:/usr/bin:/bin".into()))
                .env("HOME", std::env::var("HOME").unwrap_or_default())
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .unwrap_or_default()
        })
        .clone()
    }

    /// Version of a CLI (`claude --version`), empty if not installed.
    fn cli_version(prog: &str) -> String {
        std::process::Command::new(prog)
            .arg("--version")
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_else(|_| "/usr/local/bin:/usr/bin:/bin".into()))
            .env("HOME", std::env::var("HOME").unwrap_or_default())
            .output()
            .map(|o| overgraph_ui::assistant::profiles::parse_version(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default()
    }

    /// Model list of an OpenAI-compatible endpoint (`GET {base}/models`), loopback only.
    /// The path of the default is preserved: llama.cpp and Ollama serve their API under `/v1`,
    /// there it is `/v1/models` — `/models` at the host returns 404.
    fn openai_models(base: &str) -> Vec<(String, String)> {
        use std::io::{Read as _, Write as _};
        let base = base.trim().trim_end_matches('/');
        let without_scheme = base.trim_start_matches("http://").trim_start_matches("https://");
        let (authority, tail) = match without_scheme.split_once('/') {
            Some((h, p)) => (h, format!("/{p}")),
            None => (without_scheme, String::new()),
        };
        let host = authority.to_string();
        // Query only loopback: no foreign host, no key sent to third parties.
        if !(host.starts_with("127.0.0.1") || host.starts_with("localhost") || host.starts_with("[::1]")) {
            return Vec::new();
        }
        let path = format!("{tail}/models");
        let req = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
        let Ok(mut stream) = std::net::TcpStream::connect(&host) else { return Vec::new() };
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
        let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(3)));
        if stream.write_all(req.as_bytes()).is_err() {
            return Vec::new();
        }
        let mut buf = Vec::new();
        let _ = stream.read_to_end(&mut buf);
        let text = String::from_utf8_lossy(&buf).to_string();
        let Some(body) = text.split("\r\n\r\n").nth(1) else { return Vec::new() };
        let Ok(j) = json::parse(body) else { return Vec::new() };
        let Some(arr) = j.get("data").and_then(|d| d.as_arr()) else { return Vec::new() };
        arr.iter()
            .filter_map(|m| m.get("id").and_then(|v| v.as_str()))
            .filter(|id| !id.is_empty())
            .take(50)
            .map(|id| (id.to_string(), id.to_string()))
            .collect()
    }

    /// All providers with their catalogs — one answer so the Dock does not make four requests.
    fn providers_json(base_url: &str) -> String {
        let tr = |s: &str| overgraph_ui::i18n::t(s);
        use overgraph_ui::assistant::profiles::{Field, ModelSource, PROFILES};
        let esc = overgraph_ui::db::client::json_escape;
        let field = |f: Field| match f {
            Field::Required => "\"required\"",
            Field::Optional => "\"optional\"",
            Field::Hidden => "\"hidden\"",
        };
        let vibe_models: Vec<(String, String)> = overgraph_ui::assistant::vibe_catalog::models()
            .into_iter()
            .map(|(id, label, _aliases)| (id, label))
            .collect();
        let mut items: Vec<String> = Vec::new();
        for p in PROFILES.iter() {
            let static_models: Vec<(String, String)> =
                p.models.iter().map(|m| (m.id.to_string(), m.label.to_string())).collect();
            let (models, source, note) = match p.models_src {
                ModelSource::Static => (static_models, "static", String::new()),
                ModelSource::VibeCatalog => (
                    vibe_models.clone(),
                    "vibe-catalog",
                    if vibe_models.is_empty() { tr("VIBE_HOME/model_catalog_cache.json not readable") } else { String::new() },
                ),
                ModelSource::OpenAiModels => {
                    let found = openai_models(base_url);
                    let where_ = if base_url.is_empty() { tr("the default") } else { base_url.to_string() };
                    let note = if found.is_empty() {
                        if p.id == "llama-cpp" {
                            format!(
                                "{} {where_} — llama-server -m model.gguf --port 8080",
                                tr("no llama.cpp server on")
                            )
                        } else {
                            format!("{} {where_} — {}", tr("no /models reachable on"), tr("enter a model freely"))
                        }
                    } else {
                        String::new()
                    };
                    (found, "openai-models", note)
                }
            };
            let model_json: Vec<String> = models
                .iter()
                .map(|(id, label)| format!("{{\"id\":\"{}\",\"label\":\"{}\"}}", esc(id), esc(label)))
                .collect();
            let approvals: Vec<String> = p
                .approvals
                .iter()
                .map(|a| format!("{{\"id\":\"{}\",\"label\":\"{}\",\"gate\":\"{}\"}}", esc(a.id), esc(a.label), a.gate.id()))
                .collect();
            let thinking: Vec<String> = p.thinking.iter().map(|t| format!("\"{t}\"")).collect();
            // Live query of the installed CLI so the lists are not guessed.
            let (version, cli_choices) = match p.id {
                "claude-cli" => (
                    cli_version("claude"),
                    overgraph_ui::assistant::profiles::parse_choices(&cli_help("claude"), "--permission-mode"),
                ),
                "vibe-cli" => (
                    cli_version("vibe"),
                    overgraph_ui::assistant::profiles::parse_choices(&cli_help("vibe"), "--approval-policy"),
                ),
                _ => (String::new(), Vec::new()),
            };
            let choices: Vec<String> = cli_choices.iter().map(|c| format!("\"{}\"", esc(c))).collect();
            items.push(format!(
                "{{\"id\":\"{}\",\"label\":\"{}\",\"cli\":{},\"models\":[{}],\"models_source\":\"{}\",\"note\":\"{}\",\"thinking\":[{}],\"approvals\":[{}],\"base_url\":{},\"api_key\":{},\"cli_version\":\"{}\",\"cli_choices\":[{}]}}",
                esc(p.id),
                esc(&tr(p.label)),
                p.cli,
                model_json.join(","),
                source,
                esc(&note),
                thinking.join(","),
                approvals.join(","),
                field(p.base_url),
                field(p.api_key),
                esc(&version),
                choices.join(",")
            ));
        }
        format!("{{\"providers\":[{}]}}", items.join(","))
    }

    /// Result of a CLI run.
    struct CliRun {
        stdout: String,
        stderr: String,
        exit: Option<i32>,
        timed_out: bool,
    }

    /// Starts a child process without trust: emptied environment (only what the CLI needs to
    /// work), empty working directory, output to files instead of pipes (otherwise a full
    /// pipe buffer blocks the process), hard time limit, capped output.
    fn run_cli(prog: &str, args: &[String], timeout: std::time::Duration, cap: usize) -> Result<CliRun, String> {
        use std::io::Write as _;
        use std::process::{Command, Stdio};
        let dir = std::env::temp_dir().join(format!("ogui-cli-{}-{}", std::process::id(), args.len()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("temp dir: {e}"))?;
        let out_path = dir.join("stdout.txt");
        let err_path = dir.join("stderr.txt");
        let out_file = std::fs::File::create(&out_path).map_err(|e| format!("stdout file: {e}"))?;
        let err_file = std::fs::File::create(&err_path).map_err(|e| format!("stderr file: {e}"))?;

        let mut cmd = Command::new(prog);
        cmd.args(args)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::from(out_file))
            .stderr(Stdio::from(err_file))
            .current_dir(&dir);
        // Minimal allowlist: the CLI needs its path, its home (configuration) and the
        // credentials from the environment. Everything else is not inherited.
        for key in ["PATH", "HOME", "VIBE_HOME", "MISTRAL_API_KEY", "LANG", "TERM"] {
            if let Ok(v) = std::env::var(key) {
                cmd.env(key, v);
            }
        }
        if std::env::var("PATH").is_err() {
            cmd.env("PATH", "/usr/local/bin:/usr/bin:/bin");
        }

        let mut child = cmd.spawn().map_err(|e| format!("{} ({prog}): {e}", overgraph_ui::i18n::t("CLI not installed/not executable")))?;
        let start = std::time::Instant::now();
        let mut timed_out = false;
        let exit = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status.code().unwrap_or(-1)),
                Ok(None) => {}
                Err(e) => return Err(format!("wait: {e}")),
            }
            if start.elapsed() > timeout {
                timed_out = true;
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };

        let read_capped = |p: &Path| -> String {
            match std::fs::read(p) {
                Ok(bytes) => {
                    let cut = bytes.len().min(cap);
                    let mut text = String::from_utf8_lossy(&bytes[..cut]).to_string();
                    if bytes.len() > cap {
                        text.push_str("\n[output truncated]");
                    }
                    text
                }
                Err(_) => String::new(),
            }
        };
        let run = CliRun {
            stdout: read_capped(&out_path),
            stderr: read_capped(&err_path),
            exit,
            timed_out,
        };
        // Cleanup; an error while doing so must not prevent the response.
        let _ = std::fs::remove_file(&out_path);
        let _ = std::fs::remove_file(&err_path);
        let _ = std::fs::remove_dir(&dir);
        let _ = std::io::stdout().flush();
        Ok(run)
    }

    /// Routes that address the host instead of one database: what exists under the root, which
    /// databases are open, and the assistant's provider/model lists. Everything else goes to
    /// `route_db` together with the engine this request names.
    fn route(
        method: &str,
        path: &str,
        body: &[u8],
        host: &EngineHost,
        db: Option<&str>,
    ) -> (&'static str, &'static str, String) {
        // L5: matching on the path without query string
        let path_only = path.split('?').next().unwrap_or(path);
        if method == "OPTIONS" {
            return ("204 No Content", "text/plain", String::new());
        }
        let esc = overgraph_ui::db::client::json_escape;
        let json_body = || json::parse(&String::from_utf8_lossy(body));
        /// `key`, or `project/db` from the older body shape.
        fn key_from(j: &Json) -> String {
            if let Some(k) = j.get("key").and_then(|v| v.as_str()) {
                return k.trim_matches('/').to_string();
            }
            let project = j.get("project").and_then(|v| v.as_str()).unwrap_or("").trim_matches('/');
            let db = j.get("db").and_then(|v| v.as_str()).unwrap_or("").trim_matches('/');
            match (project.is_empty(), db.is_empty()) {
                (true, true) => String::new(),
                (true, false) => db.to_string(),
                (false, true) => project.to_string(),
                (false, false) => format!("{project}/{db}"),
            }
        }
        let host_route = match (method, path_only) {
            ("GET", "/projects") => Some(("200 OK", "application/json", host.list_tree())),
            // A group is a plain directory and may hold databases deeper down.
            ("POST", "/projects") => Some({
                match json_body() {
                    Err(e) => ("400 Bad Request", "application/json", err_json(&format!("bad json: {e}"))),
                    Ok(j) => {
                        let name = j.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        match host.db_path(&name).and_then(|p| std::fs::create_dir_all(&p).map_err(|e| e.to_string())) {
                            Ok(()) => ("200 OK", "application/json", format!("{{\"created\":true,\"group\":\"{}\"}}", esc(&name))),
                            Err(e) => ("400 Bad Request", "application/json", err_json(&e)),
                        }
                    }
                }
            }),
            // Creating a database is explicit — an open request never creates one.
            ("POST", "/dbs") => Some({
                match json_body() {
                    Err(e) => ("400 Bad Request", "application/json", err_json(&format!("bad json: {e}"))),
                    Ok(j) => {
                        let key = key_from(&j);
                        match host.open(&key, true) {
                            Ok(stats) => (
                                "200 OK",
                                "application/json",
                                format!("{{\"created\":true,\"key\":\"{}\",\"stats\":{stats}}}", esc(&key)),
                            ),
                            Err(e) => ("400 Bad Request", "application/json", err_json(&e)),
                        }
                    }
                }
            }),
            // Open a database for this consumer. No global selection changes any more: the
            // database travels with every request as `X-OG-Db`.
            ("POST", "/db/open") | ("POST", "/db/select") => Some({
                match json_body() {
                    Err(e) => ("400 Bad Request", "application/json", err_json(&format!("bad json: {e}"))),
                    Ok(j) => {
                        let key = key_from(&j);
                        match host.open(&key, false) {
                            Ok(stats) => (
                                "200 OK",
                                "application/json",
                                format!("{{\"opened\":true,\"key\":\"{}\",\"stats\":{stats}}}", esc(&key)),
                            ),
                            Err(e) => ("404 Not Found", "application/json", err_json(&e)),
                        }
                    }
                }
            }),
            // Ein vorhandener Datenbank-Ordner wird als Symlink in eine Gruppe geholt.
            ("POST", "/db/attach") => Some({
                match json_body() {
                    Err(e) => ("400 Bad Request", "application/json", err_json(&format!("bad json: {e}"))),
                    Ok(j) => {
                        let from = j.get("from").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let group = j.get("group").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let name = j.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        match host.attach(&from, &group, &name) {
                            Ok(body) => ("200 OK", "application/json", body),
                            Err(e) => ("400 Bad Request", "application/json", err_json(&e)),
                        }
                    }
                }
            }),
            ("POST", "/db/close") => Some({
                match json_body() {
                    Ok(j) => {
                        let key = key_from(&j);
                        ("200 OK", "application/json", format!("{{\"closed\":{}}}", host.close_key(&key)))
                    }
                    Err(e) => ("400 Bad Request", "application/json", err_json(&format!("bad json: {e}"))),
                }
            }),
            ("GET", "/db/open") => Some((
                "200 OK",
                "application/json",
                format!(
                    "{{\"open\":[{}]}}",
                    host.open_keys().iter().map(|k| format!("\"{}\"", esc(k))).collect::<Vec<_>>().join(",")
                ),
            )),
            // Ordner-Browser für "Ordner übernehmen" / "Sidecar-Root wählen"
            ("GET", "/fs/list") => {
                let p = query_param(path, "path").unwrap_or_default();
                Some(("200 OK", "application/json", list_dirs(&p)))
            }
            ("GET", "/assistant/providers") => {
                let base = engine_base_param(path).unwrap_or_default();
                Some(("200 OK", "application/json", providers_json(&base)))
            }
            // Vibe model catalog from $VIBE_HOME (UX round 2, item 2)
            ("GET", "/assistant/models") => Some((
                "200 OK",
                "application/json",
                overgraph_ui::assistant::vibe_catalog::models_json(),
            )),
            _ => None,
        };
        if let Some(r) = host_route {
            return r;
        }
        // Everything else is about one database: the one the request names, else `--db`.
        let key = match db {
            Some(k) => k.trim().trim_matches('/').to_string(),
            None => host.key_of(&host.default_db),
        };
        let engine = if db.is_some() { host.engine_for(&key) } else { host.engine_default() };
        match engine {
            Ok(e) => route_db(method, path, path_only, body, host, &e, &key),
            Err(e) => ("404 Not Found", "application/json", err_json(&e)),
        }
    }

    /// Routes that need a database: everything that reads or writes graph data. The engine is
    /// resolved per request, so two tabs can talk to two databases through the same port.
    fn route_db(
        method: &str,
        path: &str,
        path_only: &str,
        body: &[u8],
        host: &EngineHost,
        engine: &Arc<DatabaseEngine>,
        db_key: &str,
    ) -> (&'static str, &'static str, String) {
        match (method, path_only) {
            ("GET", "/stats") => {
                let nodes = engine.node_count().unwrap_or(0);
                let edges = engine.edge_count().unwrap_or(0);
                let (segments, wal) = match engine.stats() {
                    Ok(s) => (s.segment_count, s.wal_sync_mode),
                    Err(_) => (0, "?".to_string()),
                };
                let body = format!(
                    "{{\"nodes\":{nodes},\"edges\":{edges},\"segments\":{segments},\"wal_sync_mode\":\"{wal}\"}}"
                );
                ("200 OK", "application/json", body)
            }
            ("GET", "/schema") => {
                let esc = |s: &str| overgraph_ui::db::client::json_escape(s);
                let nl = engine
                    .list_node_labels()
                    .map(|v| {
                        v.iter()
                            .map(|i| format!("\"{}\"", esc(&i.label)))
                            .collect::<Vec<_>>()
                            .join(",")
                    })
                    .unwrap_or_default();
                let el = engine
                    .list_edge_labels()
                    .map(|v| {
                        v.iter()
                            .map(|i| format!("\"{}\"", esc(&i.label)))
                            .collect::<Vec<_>>()
                            .join(",")
                    })
                    .unwrap_or_default();
                // Detail: one pass over all Nodes/Edges — counts + property keys/types per label
                let mut node_meta: LabelMeta = Default::default();
                let mut edge_meta: LabelMeta = Default::default();
                if let Ok(nn) = engine.next_node_id() {
                    for id in 1..nn {
                        if let Ok(Some(n)) = engine.get_node(id) {
                            for l in &n.labels {
                                let e = node_meta.entry(l.clone()).or_insert_with(|| {
                                    let lid = engine.get_node_label_id(l).ok().flatten().unwrap_or(0);
                                    (lid, 0, Default::default())
                                });
                                e.1 += 1;
                                for (k, v) in &n.props {
                                    e.2.entry(k.clone()).or_default().insert(prop_type_name(v));
                                }
                            }
                        }
                    }
                }
                if let Ok(ne) = engine.next_edge_id() {
                    for id in 1..ne {
                        if let Ok(Some(ev)) = engine.get_edge(id) {
                            let e = edge_meta.entry(ev.label.clone()).or_insert_with(|| {
                                let lid = engine.get_edge_label_id(&ev.label).ok().flatten().unwrap_or(0);
                                (lid, 0, Default::default())
                            });
                            e.1 += 1;
                            for (k, v) in &ev.props {
                                e.2.entry(k.clone()).or_default().insert(prop_type_name(v));
                            }
                        }
                    }
                }
                let detail = |meta: &LabelMeta| -> String {
                    meta.iter()
                        .map(|(label, (lid, count, props))| {
                            let plist = props
                                .iter()
                                .map(|(k, types)| format!("{{\"key\":\"{}\",\"types\":[{}]}}", esc(k), types.iter().map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(",")))
                                .collect::<Vec<_>>()
                                .join(",");
                            format!("{{\"label\":\"{}\",\"label_id\":{lid},\"count\":{count},\"props\":[{plist}]}}", esc(label))
                        })
                        .collect::<Vec<_>>()
                        .join(",")
                };
                // Indexes (secondary + vector)
                let nidx = engine.list_node_property_indexes().unwrap_or_default();
                let eidx = engine.list_edge_property_indexes().unwrap_or_default();
                let idx_json = |v: &Vec<overgraph::types::NodePropertyIndexInfo>| -> String {
                    v.iter()
                        .map(|i| {
                            let fields = i.fields.iter().map(|f| format!("\"{}\"", esc(&format!("{f:?}")))).collect::<Vec<_>>().join(",");
                            format!(
                                "{{\"index_id\":{},\"label\":\"{}\",\"fields\":[{}],\"kind\":\"{:?}\",\"state\":\"{:?}\",\"compound\":{}}}",
                                i.index_id, esc(&i.label), fields, i.kind, i.state, i.compound
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(",")
                };
                let eidx_json = |v: &Vec<overgraph::types::EdgePropertyIndexInfo>| -> String {
                    v.iter()
                        .map(|i| {
                            let fields = i.fields.iter().map(|f| format!("\"{}\"", esc(&format!("{f:?}")))).collect::<Vec<_>>().join(",");
                            format!(
                                "{{\"index_id\":{},\"label\":\"{}\",\"fields\":[{}],\"kind\":\"{:?}\",\"state\":\"{:?}\",\"compound\":{}}}",
                                i.index_id, esc(&i.label), fields, i.kind, i.state, i.compound
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(",")
                };
                let vector = match engine.manifest() {
                    Ok(m) => match &m.dense_vector {
                        Some(dv) => format!("{{\"dimension\":{},\"metric\":\"{:?}\"}}", dv.dimension, dv.metric),
                        None => "null".to_string(),
                    },
                    Err(_) => "null".to_string(),
                };
                (
                    "200 OK",
                    "application/json",
                    format!(
                        "{{\"node_labels\":[{nl}],\"edge_labels\":[{el}],\"node_labels_detail\":[{}],\"edge_labels_detail\":[{}],\"indexes\":{{\"node\":[{}],\"edge\":[{}]}},\"vector\":{vector}}}",
                        detail(&node_meta),
                        detail(&edge_meta),
                        idx_json(&nidx),
                        eidx_json(&eidx)
                    ),
                )
            }
            ("GET", "/export") => {
                // GET /export?format=json|csv|gexf|graphml — complete graph as text (L4: own Content-Type)
                let format = path.split("format=").nth(1).unwrap_or("json").split('&').next().unwrap_or("json");
                match overgraph_ui::io::engine_io::graph_from_engine(engine) {
                    Ok(g) => {
                        let (ctype, body) = match format {
                            "csv" => ("text/csv", overgraph_ui::io::graph_to_csv(&g)),
                            "gexf" => ("application/xml", overgraph_ui::io::graph_to_gexf(&g)),
                            "graphml" => ("application/xml", overgraph_ui::io::graph_to_graphml(&g)),
                            "json" => ("application/json", overgraph_ui::io::graph_to_json(&g)),
                            other => return ("400 Bad Request", "application/json", err_json(&format!("{}: {other}", overgraph_ui::i18n::t("unknown format")))),
                        };
                        ("200 OK", ctype, body)
                    }
                    Err(e) => ("400 Bad Request", "application/json", err_json(&e)),
                }
            }
            ("POST", "/import") => {
                // POST /import {"format":"json"|"csv","data":"..."} — upsert via elementKey (idempotent).
                // Dev sidecar like /query: write access, but reachable only through the F1 origin gate.
                let j = match json::parse(&String::from_utf8_lossy(body)) {
                    Ok(j) => j,
                    Err(e) => return ("400 Bad Request", "application/json", err_json(&format!("bad json: {e}"))),
                };
                let format = j.get("format").and_then(|v| v.as_str()).unwrap_or("json").to_string();
                let data = j.get("data").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if data.is_empty() {
                    return ("400 Bad Request", "application/json", err_json(&overgraph_ui::i18n::t("data missing")));
                }
                let parsed = match format.as_str() {
                    "json" => overgraph_ui::io::graph_from_json(&data),
                    "csv" => overgraph_ui::io::graph_from_csv(&data),
                    other => Err(format!("{}: {other}", overgraph_ui::i18n::t("unknown format"))),
                };
                match parsed {
                    Ok(g) => match overgraph_ui::io::engine_io::import_to_engine(engine, &g) {
                        Ok((nn, ne, _)) => ("200 OK", "application/json", format!("{{\"imported\":true,\"nodes\":{nn},\"edges\":{ne}}}")),
                        Err(e) => ("400 Bad Request", "application/json", err_json(&e)),
                    },
                    Err(e) => ("400 Bad Request", "application/json", err_json(&format!("parse: {e}"))),
                }
            }
            ("POST", "/query") => {
                let text = String::from_utf8_lossy(body);
                let Some(gql) = extract_json_string(&text, "gql") else {
                    return ("400 Bad Request", "application/json", "{\"error\":\"missing gql\"}".to_string());
                };
                // local dev tool: full scans allowed
                let opts = GqlExecutionOptions {
                    allow_full_scan: true,
                    ..Default::default()
                };
                match engine.execute_gql(&gql, &GqlParams::new(), &opts) {
                    Ok(result) => {
                        let mut rows = String::from("[");
                        for (i, row) in result.rows.iter().enumerate() {
                            if i > 0 {
                                rows.push(',');
                            }
                            rows.push('[');
                            for (j, v) in row.values.iter().enumerate() {
                                if j > 0 {
                                    rows.push(',');
                                }
                                rows.push_str(&gql_value_json(v));
                            }
                            rows.push(']');
                        }
                        rows.push(']');
                        let cols = result
                            .columns
                            .iter()
                            .map(|c| format!("\"{}\"", overgraph_ui::db::client::json_escape(c)))
                            .collect::<Vec<_>>()
                            .join(",");
                        let warnings = result
                            .stats
                            .warnings
                            .iter()
                            .map(|w| format!("\"{}\"", overgraph_ui::db::client::json_escape(w)))
                            .collect::<Vec<_>>()
                            .join(",");
                        let elapsed = result.stats.elapsed_us.map(|u| u.to_string()).unwrap_or("null".into());
                        let body = format!(
                            "{{\"columns\":[{cols}],\"rows\":{rows},\"stats\":{{\"rows_returned\":{},\"rows_matched\":{},\"rows_after_filter\":{},\"db_hits\":{},\"elapsed_us\":{},\"warnings\":[{warnings}]}}}}",
                            result.stats.rows_returned,
                            result.stats.rows_matched,
                            result.stats.rows_after_filter,
                            result.stats.db_hits,
                            elapsed
                        );
                        ("200 OK", "application/json", body)
                    }
                    Err(e) => ("400 Bad Request", "application/json", format!("{{\"error\":\"{}\"}}", overgraph_ui::db::client::json_escape(&e.to_string()))),
                }
            }
            ("POST", "/analysis") => {
                let j = match json::parse(&String::from_utf8_lossy(body)) {
                    Ok(j) => j,
                    Err(e) => return ("400 Bad Request", "application/json", format!("{{\"error\":\"bad json: {e}\"}}")),
                };
                let get_str = |k: &str| j.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
                let get_num = |k: &str| -> Option<f64> { match j.get(k) { Some(Json::Num(f)) => Some(*f), _ => None } };
                let get_arr_num = |k: &str| -> Vec<u64> {
                    j.get(k).and_then(|v| v.as_arr()).map(|a| a.iter().filter_map(|x| match x { Json::Num(f) if *f >= 0.0 => Some(*f as u64), _ => None }).collect()).unwrap_or_default()
                };
                match get_str("algo").as_str() {
                    "ppr" => {
                        let seeds = get_arr_num("seeds");
                        let opts = PprOptions {
                            algorithm: PprAlgorithm::ExactPowerIteration,
                            damping_factor: get_num("damping").unwrap_or(0.85),
                            max_iterations: get_num("max_iterations").unwrap_or(20.0) as u32,
                            ..Default::default()
                        };
                        match engine.personalized_pagerank(&seeds, &opts) {
                            Ok(r) => {
                                let scores = r.scores.iter().map(|(id, sc)| format!("[{id},{}]", num_json(*sc))).collect::<Vec<_>>().join(",");
                                ("200 OK", "application/json", format!("{{\"algo\":\"ppr\",\"converged\":{},\"iterations\":{},\"scores\":[{scores}]}}", r.converged, r.iterations))
                            }
                            Err(e) => ("400 Bad Request", "application/json", err_json(&e)),
                        }
                    }
                    "components" => {
                        let at = get_num("at_epoch").map(|v| v as i64);
                        let opts = ComponentOptions { at_epoch: at, ..Default::default() };
                        match engine.connected_components(&opts) {
                            Ok(m) => {
                                let mut items: Vec<String> = m.iter().map(|(id, c)| format!("[{id},{c}]")).collect();
                                items.sort();
                                ("200 OK", "application/json", format!("{{\"algo\":\"components\",\"components\":[{}]}}", items.join(",")))
                            }
                            Err(e) => ("400 Bad Request", "application/json", err_json(&e)),
                        }
                    }
                    "shortest" => {
                        let (Some(from), Some(to)) = (get_num("from"), get_num("to")) else {
                            return ("400 Bad Request", "application/json", err_json(&overgraph_ui::i18n::t("from/to missing")));
                        };
                        let dir = match get_str("direction").as_str() {
                            "Incoming" => Direction::Incoming,
                            "Both" => Direction::Both,
                            _ => Direction::Outgoing,
                        };
                        let opts = ShortestPathOptions {
                            direction: dir,
                            weight_field: {
                                let w = get_str("weight_field");
                                if w.is_empty() { None } else { Some(w) }
                            },
                            max_depth: get_num("max_depth").map(|v| v as u32),
                            ..Default::default()
                        };
                        match engine.shortest_path(from as u64, to as u64, &opts) {
                            Ok(Some(p)) => {
                                let nodes = p.nodes.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(",");
                                let edges = p.edges.iter().map(|e| e.to_string()).collect::<Vec<_>>().join(",");
                                ("200 OK", "application/json", format!("{{\"algo\":\"shortest\",\"nodes\":[{nodes}],\"edges\":[{edges}],\"cost\":{}}}", num_json(p.total_cost)))
                            }
                            Ok(None) => ("200 OK", "application/json", "{\"algo\":\"shortest\",\"nodes\":[],\"edges\":[],\"cost\":null}".to_string()),
                            Err(e) => ("400 Bad Request", "application/json", err_json(&e)),
                        }
                    }
                    "topk" => {
                        let k = get_num("k").unwrap_or(10.0) as usize;
                        let dir = match get_str("direction").as_str() {
                            "Incoming" => Direction::Incoming,
                            "Both" => Direction::Both,
                            _ => Direction::Outgoing,
                        };
                        // fetch all node IDs, then degrees()
                        // F1: ids are monotonic from 1 and never reused — next_node_id is the true upper bound
                        let ids: Vec<u64> = (1..engine.next_node_id().unwrap_or(1)).collect();
                        let degs = match engine.degrees(&ids, &DegreeOptions { direction: dir, ..Default::default() }) {
                            Ok(d) => d,
                            Err(e) => return ("400 Bad Request", "application/json", err_json(&e)),
                        };
                        let mut v: Vec<(u64, u64)> = degs.iter().map(|(id, d)| (*id, *d)).collect();
                        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                        v.truncate(k);
                        let items = v.iter().map(|(id, d)| format!("[{id},{d}]")).collect::<Vec<_>>().join(",");
                        ("200 OK", "application/json", format!("{{\"algo\":\"topk\",\"scores\":[{items}]}}"))
                    }
                    other => ("400 Bad Request", "application/json", err_json(&format!("{}: {other}", overgraph_ui::i18n::t("unknown algo")))),
                }
            }
            ("POST", "/vector") => {
                let j = match json::parse(&String::from_utf8_lossy(body)) {
                    Ok(j) => j,
                    Err(e) => return ("400 Bad Request", "application/json", format!("{{\"error\":\"bad json: {e}\"}}")),
                };
                // Plan 7 failure mode: without a dense vector index -> clear hint instead of an empty list
                let manifest = match engine.manifest() {
                    Ok(m) => m,
                    Err(e) => return ("400 Bad Request", "application/json", err_json(&e)),
                };
                let get_str = |k: &str| j.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
                let mode = match get_str("mode").as_str() {
                    "sparse" => VectorSearchMode::Sparse,
                    "hybrid" => VectorSearchMode::Hybrid,
                    _ => VectorSearchMode::Dense,
                };
                // F5: only dense (or hybrid WITH a dense part) needs the index; pure sparse runs by brute force
                let dense: Vec<f32> = j.get("dense").and_then(|v| v.as_arr()).map(|a| a.iter().filter_map(|x| match x { Json::Num(f) => Some(*f as f32), _ => None }).collect()).unwrap_or_default();
                let needs_dense_index = mode == VectorSearchMode::Dense || (mode == VectorSearchMode::Hybrid && !dense.is_empty());
                if needs_dense_index && manifest.dense_vector.is_none() {
                    return (
                        "200 OK",
                        "application/json",
                        format!(
                            "{{\"error\":\"{}\",\"hint\":\"{}\"}}",
                            overgraph_ui::db::client::json_escape(&overgraph_ui::i18n::t("no dense vector index")),
                            overgraph_ui::db::client::json_escape(&overgraph_ui::i18n::t(
                                "Build an index (CREATE VECTOR INDEX …) — without an index no dense/hybrid search"
                            )),
                        ),
                    );
                }
                let sparse: Vec<(u32, f32)> = j.get("sparse").and_then(|v| v.as_arr()).map(|a| {
                    a.iter().filter_map(|e| {
                        let p = e.as_arr()?;
                        match (p.first(), p.get(1)) {
                            (Some(Json::Num(i)), Some(Json::Num(w))) => Some((*i as u32, *w as f32)),
                            _ => None,
                        }
                    }).collect()
                }).unwrap_or_default();
                let labels = j.get("labels").and_then(|v| v.as_arr()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect::<Vec<_>>()).unwrap_or_default();
                let scope_start = match j.get("scope_start") { Some(Json::Num(f)) if *f >= 0.0 => Some(*f as u64), _ => None };
                let req = VectorSearchRequest {
                    mode,
                    dense_query: if dense.is_empty() { None } else { Some(dense) },
                    sparse_query: if sparse.is_empty() { None } else { Some(sparse) },
                    k: j.get("k").and_then(|v| match v { Json::Num(f) => Some(*f as usize), _ => None }).unwrap_or(10),
                    label_filter: if labels.is_empty() { None } else { Some(NodeLabelFilter { labels, mode: LabelMatchMode::Any }) },
                    ef_search: None,
                    scope: scope_start.map(|s| VectorSearchScope {
                        start_node_id: s,
                        max_depth: j.get("scope_depth").and_then(|v| match v { Json::Num(f) => Some(*f as u32), _ => None }).unwrap_or(3),
                        direction: Direction::Both,
                        edge_label_filter: None,
                        at_epoch: None,
                    }),
                    dense_weight: j.get("dense_weight").and_then(|v| match v { Json::Num(f) => Some(*f as f32), _ => None }),
                    sparse_weight: j.get("sparse_weight").and_then(|v| match v { Json::Num(f) => Some(*f as f32), _ => None }),
                    fusion_mode: Some(FusionMode::WeightedScoreFusion),
                };
                match engine.vector_search(&req) {
                    Ok(hits) => {
                        let items = hits.iter().map(|h| format!("[{},{}]", h.node_id, num_json(h.score as f64))).collect::<Vec<_>>().join(",");
                        ("200 OK", "application/json", format!("{{\"mode\":\"{}\",\"hits\":[{items}]}}", get_str("mode")))
                    }
                    Err(e) => ("400 Bad Request", "application/json", err_json(&e)),
                }
            }
            ("POST", "/temporal") => {
                let j = match json::parse(&String::from_utf8_lossy(body)) {
                    Ok(j) => j,
                    Err(e) => return ("400 Bad Request", "application/json", format!("{{\"error\":\"bad json: {e}\"}}")),
                };
                let esc = |s: &str| overgraph_ui::db::client::json_escape(s);
                let label = j.get("label").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let num = |k: &str| -> i64 { match j.get(k) { Some(Json::Num(f)) => *f as i64, _ => 0 } };
                if label.is_empty() {
                    return ("400 Bad Request", "application/json", err_json(&overgraph_ui::i18n::t("label missing")));
                }
                match engine.find_nodes_by_time_range(&label, num("from_ms"), num("to_ms")) {
                    Ok(ids) => {
                        let items = ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
                        ("200 OK", "application/json", format!("{{\"label\":\"{}\",\"count\":{},\"nodes\":[{}]}}", esc(&label), ids.len(), items))
                    }
                    Err(e) => ("400 Bad Request", "application/json", err_json(&e)),
                }
            }
            ("POST", "/assistant/tool") => {
                // Two gates: (1) allowlist from the catalog — only DB tools, everything else 403.
                // (2) The request must name the DB and it must match the currently held one;
                //     this way the Assistant no longer implicitly reads "any" open DB.
                let j = match json::parse(&String::from_utf8_lossy(body)) {
                    Ok(j) => j,
                    Err(e) => return ("400 Bad Request", "application/json", err_json(&format!("bad json: {e}"))),
                };
                let name = j.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let args = match j.get("args") {
                    Some(Json::Str(s)) => s.clone(),
                    Some(other) => overgraph_ui::assistant::write_json(other),
                    None => "{}".to_string(),
                };
                if overgraph_ui::assistant::tools::check_tool(&name).is_err() {
                    return (
                        "403 Forbidden",
                        "application/json",
                        err_json(&format!("403 tool not allowed: {name}")),
                    );
                }
                let want = (
                    j.get("project").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    j.get("db").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                );
                // `key` is the full database key (`projekt/db`, deeper allowed); the separate
                // project/db fields stay for older callers and for the grant bookkeeping.
                let want_key = match j.get("key").and_then(|v| v.as_str()) {
                    Some(k) if !k.trim_matches('/').is_empty() => k.trim_matches('/').to_string(),
                    _ => {
                        if want.0.is_empty() || want.1.is_empty() {
                            return (
                                "400 Bad Request",
                                "application/json",
                                err_json(&"400 request must name project and db".to_string()),
                            );
                        }
                        format!("{}/{}", want.0, want.1)
                    }
                };
                let tool_engine = if want_key == db_key {
                    Arc::clone(engine)
                } else {
                    match host.engine_for(&want_key) {
                        Ok(e) => e,
                        Err(e) => return ("404 Not Found", "application/json", err_json(&e)),
                    }
                };
                match overgraph_ui::assistant::tools::execute_tool(&name, &args, &tool_engine) {
                    Ok(out) => ("200 OK", "application/json", out),
                    Err(e) => {
                        let status = if e.starts_with("403") {
                            "403 Forbidden"
                        } else {
                            "400 Bad Request"
                        };
                        (status, "application/json", err_json(&e))
                    }
                }
            }
            ("POST", "/assistant/chat") => {
                // CLI providers (vibe -p / claude -p) as a child process. The answer arrives as
                // SSE events (buffered, v1). The process runs with a time limit, without --trust,
                // with an emptied environment and an empty working directory.
                let j = match json::parse(&String::from_utf8_lossy(body)) {
                    Ok(j) => j,
                    Err(e) => return ("400 Bad Request", "application/json", err_json(&format!("bad json: {e}"))),
                };
                let get_str = |k: &str| j.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
                let provider_name = get_str("provider");
                let base_url = get_str("base_url");
                let model = get_str("model");
                let thinking = get_str("thinking");
                let provider = match overgraph_ui::assistant::providers::parse_provider(
                    &provider_name,
                    if base_url.is_empty() { None } else { Some(base_url.as_str()) },
                    if model.is_empty() { None } else { Some(model.as_str()) },
                ) {
                    Ok(p) => p,
                    Err(e) => return ("400 Bad Request", "application/json", err_json(&e)),
                };
                if !provider.is_cli() {
                    return (
                        "400 Bad Request",
                        "application/json",
                        err_json(&overgraph_ui::i18n::t("only CLI providers (/assistant/chat); API providers go directly from the browser")),
                    );
                }

                // Prompt from the same builder as in the browser — one owner for the Prompt.
                let project = get_str("project");
                let db = get_str("db");
                let granted = j.get("granted").and_then(|v| match v {
                    Json::Bool(b) => Some(*b),
                    _ => None,
                })
                .unwrap_or(false);
                let write = j.get("write").and_then(|v| match v {
                    Json::Bool(b) => Some(*b),
                    _ => None,
                })
                .unwrap_or(false);
                let approval_str = get_str("approval");
                let ctx = overgraph_ui::assistant::prompt::Ctx {
                    db: if project.is_empty() || db.is_empty() { None } else { Some((project.as_str(), db.as_str())) },
                    granted,
                    write,
                    mode: overgraph_ui::assistant::profiles::gate_for(&provider_name, &approval_str),
                    approval: &approval_str,
                    provider: &provider_name,
                    tool_capable: false,
                    max_rounds: 1,
                };
                let mut prompt = overgraph_ui::assistant::prompt::build(&ctx);
                prompt.push_str("\n# Conversation\n\n");
                if let Some(msgs) = j.get("messages").and_then(|m| m.as_arr()) {
                    for m in msgs {
                        let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("user");
                        if role == "system" {
                            continue; // the system Prompt is already above
                        }
                        let content = m.get("content").and_then(|v| v.as_str()).unwrap_or("");
                        // F9: roles are marked and user text is indented — a message
                        // cannot thereby append a new instruction to the process.
                        prompt.push_str(&format!("[{role}]\n{content}\n\n"));
                    }
                }
                let thinking_ref = if thinking.is_empty() { None } else { Some(thinking.as_str()) };
                let approval = get_str("approval");
                let approval_ref = if approval.is_empty() { None } else { Some(approval.as_str()) };
                let (prog, args) =
                    match overgraph_ui::assistant::providers::cli_command(&provider, &prompt, thinking_ref, approval_ref) {
                    Ok(c) => c,
                    Err(e) => return ("400 Bad Request", "application/json", err_json(&e)),
                };
                let mut body_out = String::new();
                body_out.push_str(&overgraph_ui::assistant::sse::encode(
                    "provider",
                    &format!("{{\"id\":\"{}\"}}", provider.id()),
                ));
                match run_cli(&prog, &args, std::time::Duration::from_secs(120), 256 * 1024) {
                    Ok(out) => {
                        if !out.stdout.is_empty() {
                            let data = format!(
                                "{{\"text\":\"{}\"}}",
                                overgraph_ui::db::client::json_escape(&out.stdout)
                            );
                            body_out.push_str(&overgraph_ui::assistant::sse::encode("delta", &data));
                        }
                        if let Some(code) = out.exit {
                            if code != 0 {
                                let data = format!(
                                    "{{\"message\":\"{}\",\"status\":\"exit {code}\"}}",
                                    overgraph_ui::db::client::json_escape(out.stderr.trim())
                                );
                                body_out.push_str(&overgraph_ui::assistant::sse::encode("error", &data));
                            }
                        }
                        if out.timed_out {
                            let data = "{\"message\":\"CLI-Zeitgrenze erreicht (120 s) — Prozess beendet\"}";
                            body_out.push_str(&overgraph_ui::assistant::sse::encode("error", data));
                        }
                        body_out.push_str(&overgraph_ui::assistant::sse::encode("done", "{}"));
                        ("200 OK", "application/json", body_out)
                    }
                    Err(e) => ("400 Bad Request", "application/json", err_json(&e)),
                }
            }
            _ => ("404 Not Found", "application/json", "{\"error\":\"not found\"}".to_string()),
        }
    }

    fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    /// Extracts the string value of a JSON field (v1: flat {"gql":"..."}).
    fn extract_json_string(text: &str, key: &str) -> Option<String> {
        let pat = format!("\"{key}\"");
        let start = text.find(&pat)? + pat.len();
        let rest = text[start..].trim_start();
        let rest = rest.strip_prefix(':')?.trim_start();
        let rest = rest.strip_prefix('"')?;
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => return Some(out),
                '\\' => match chars.next()? {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    other => out.push(other),
                },
                c => out.push(c),
            }
        }
        None
    }

    fn gql_value_json(v: &GqlValue) -> String {
        match v {
            GqlValue::Null => "null".to_string(),
            GqlValue::Bool(b) => b.to_string(),
            GqlValue::Int(i) => i.to_string(),
            GqlValue::UInt(u) => u.to_string(),
            GqlValue::Float(f) if f.is_finite() => f.to_string(),
            GqlValue::Float(_) => "null".to_string(), // NaN/inf are not valid JSON
            GqlValue::String(s) => format!("\"{}\"", overgraph_ui::db::client::json_escape(s)),
            GqlValue::Bytes(b) => format!("\"0x{}\"", hex(b)),
            GqlValue::List(items) => {
                let inner = items.iter().map(gql_value_json).collect::<Vec<_>>().join(",");
                format!("[{inner}]")
            }
            GqlValue::Map(m) => {
                let inner = m
                    .iter()
                    .map(|(k, v)| format!("\"{}\":{}", overgraph_ui::db::client::json_escape(k), gql_value_json(v)))
                    .collect::<Vec<_>>()
                    .join(",");
                format!("{{{inner}}}")
            }
            GqlValue::Node(n) => {
                let id = n.id.map(|i| i.to_string()).unwrap_or("null".into());
                let labels = n
                    .labels
                    .as_ref()
                    .map(|ls| {
                        ls.iter()
                            .map(|l| format!("\"{}\"", overgraph_ui::db::client::json_escape(l)))
                            .collect::<Vec<_>>()
                            .join(",")
                    })
                    .unwrap_or_default();
                let props = n
                    .props
                    .as_ref()
                    .map(|p| {
                        p.iter()
                            .map(|(k, v)| {
                                format!("\"{}\":{}", overgraph_ui::db::client::json_escape(k), gql_value_json(v))
                            })
                            .collect::<Vec<_>>()
                            .join(",")
                    })
                    .unwrap_or_default();
                format!("{{\"__type\":\"node\",\"id\":{id},\"labels\":[{labels}],\"props\":{{{props}}}}}")
            }
            GqlValue::Edge(e) => {
                let id = e.id.map(|i| i.to_string()).unwrap_or("null".into());
                let from = e.from.map(|i| i.to_string()).unwrap_or("null".into());
                let to = e.to.map(|i| i.to_string()).unwrap_or("null".into());
                let label = e
                    .label
                    .as_ref()
                    .map(|l| format!("\"{}\"", overgraph_ui::db::client::json_escape(l)))
                    .unwrap_or("null".into());
                let props = e
                    .props
                    .as_ref()
                    .map(|p| {
                        p.iter()
                            .map(|(k, v)| format!("\"{}\":{}", overgraph_ui::db::client::json_escape(k), gql_value_json(v)))
                            .collect::<Vec<_>>()
                            .join(",")
                    })
                    .unwrap_or_default();
                format!("{{\"__type\":\"edge\",\"id\":{id},\"from\":{from},\"to\":{to},\"label\":{label},\"props\":{{{props}}}}}")
            }
            other => format!("\"{:?}\"", other), // Path et al. as a debug string in v1
        }
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// A host rooted in a fresh directory; cleaned up by the caller.
        fn host_mit_root(root: &Path) -> EngineHost {
            EngineHost {
                root: root.to_path_buf(),
                default_db: root.join("def"),
                open: std::sync::Mutex::new(OpenEngines::default()),
            }
        }

        /// Engines reserve process-wide participants; tests that open engines must not run
        /// concurrently, or they trip the engine's participant limit (256).
        static ENGINE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

        fn temp_root(name: &str) -> PathBuf {
            let p = std::env::temp_dir().join(format!("ogui-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            p
        }

        #[test]
        fn pfade_duerfen_tiefer_als_projekt_db_sein() {
            let root = temp_root("pfade");
            let host = host_mit_root(&root);
            assert!(host.db_path("default/mathua").is_ok());
            assert!(host.db_path("fach/sub/mathua").is_ok());
            // Nichts darf aus dem Root heraus: absolute Pfade, "..", Sonderzeichen
            assert!(host.db_path("../etc").is_err());
            assert!(host.db_path("a/../../x").is_err());
            assert!(host.db_path("/etc/passwd").is_err());
            // Leerzeichen sind erlaubt ("Test Group 1"), Pfadtrenner nicht
            assert!(host.db_path("a/b c").is_ok());
            assert!(host.db_path("a/b\\c").is_err());
            assert!(host.db_path("").is_err());
            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn listing_findet_datenbanken_in_jeder_tiefe_und_steigt_nicht_in_sie_ab() {
            let root = temp_root("listing");
            // a/db1 ist eine DB, a/b/db2 eine tiefere, a/b ist nur eine Gruppe.
            for (db, marker) in [("a/db1", true), ("a/b/db2", true), ("a/b", false)] {
                let p = root.join(db);
                std::fs::create_dir_all(&p).unwrap();
                if marker {
                    std::fs::write(p.join("manifest.current"), b"x").unwrap();
                    // segments/ ist Teil der DB und darf nicht als DB gelten
                    std::fs::create_dir_all(p.join("segments")).unwrap();
                    std::fs::write(p.join("segments/segment_manifest.dat"), b"x").unwrap();
                }
            }
            let host = host_mit_root(&root);
            let out = host.list_tree();
            assert!(out.contains("\"key\":\"a/db1\""), "{out}");
            assert!(out.contains("\"key\":\"a/b/db2\""), "{out}");
            assert!(out.contains("\"group\":\"a/b\""), "{out}");
            assert!(!out.contains("segments"), "{out}");
            // a/b ist eine Gruppe (kein manifest) und erscheint als eigener Knoten
            assert!(out.contains("\"key\":\"a/b\",\"name\":\"b\",\"group\":\"a\",\"kind\":\"group\""), "{out}");
            // a hat zwei Datenbanken unter sich, a/b eine
            assert!(out.contains("\"databases\":2"), "{out}");
            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn engine_lru_haelt_hoechstens_max_open_datenbanken() {
            let _guard = ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let root = temp_root("lru");
            let host = host_mit_root(&root);
            for i in 0..(MAX_OPEN + 1) {
                host.open(&format!("p/db{i}"), true).unwrap();
            }
            let keys = host.open_keys();
            assert_eq!(keys.len(), MAX_OPEN, "{keys:?}");
            assert!(!keys.iter().any(|k| k == "p/db0"), "die aelteste wurde nicht geschlossen: {keys:?}");
            assert!(keys.iter().any(|k| k == &format!("p/db{MAX_OPEN}")));
            // Schliessen per Key
            assert!(host.close_key(&format!("p/db{MAX_OPEN}")));
            assert_eq!(host.open_keys().len(), MAX_OPEN - 1);
            let _ = std::fs::remove_dir_all(&root);
        }


        #[test]
        fn leerzeichen_und_umlaute_im_namen_bleiben_zulaessig() {
            assert!(sanitize_name("Test Group 1").is_ok());
            assert!(sanitize_name("Übungen 2026").is_ok());
            assert!(sanitize_name("a.b").is_ok());
            assert!(sanitize_name("  ").is_err());
            assert!(sanitize_name("..").is_err());
            assert!(sanitize_name("a/b").is_err());
            assert!(sanitize_name("a\nb").is_err());
        }

        #[test]
        fn header_schluessel_wird_percent_dekodiert() {
            assert_eq!(decode_key("Test%20Group%201/mathua"), "Test Group 1/mathua");
            assert_eq!(decode_key("%C3%9Cbungen/db"), "Übungen/db");
            assert_eq!(decode_key("plain/key"), "plain/key");
            // ein einzelnes Prozentzeichen bleibt stehen, statt zu verschwinden
            assert_eq!(decode_key("100%/db"), "100%/db");
        }

        #[test]
        fn ordner_uebernehmen_legt_einen_symlink_in_die_gruppe() {
            let root = temp_root("attach");
            let host = host_mit_root(&root);
            // Quelle außerhalb des Roots: eine echte (leere) Overgraph-DB
            let src = std::env::temp_dir().join(format!("ogui-src-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&src);
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(src.join("manifest.current"), b"x").unwrap();
            let out = host.attach(&src.to_string_lossy(), "Test Group 1", "quelle").unwrap();
            assert!(out.contains("\"attached\":true"), "{out}");
            let link = root.join("Test Group 1").join("quelle");
            let meta = link.symlink_metadata().unwrap();
            assert!(meta.file_type().is_symlink(), "kein Symlink angelegt");
            assert_eq!(link.canonicalize().unwrap(), src.canonicalize().unwrap());
            // Die Quelle liegt nicht im Root: das wird abgelehnt, ebenso ein belegtes Ziel
            let im_root = root.join("Test Group 1").join("quelle");
            assert!(host.attach(&im_root.to_string_lossy(), "g", "x").is_err());
            assert!(host.attach(&src.to_string_lossy(), "Test Group 1", "quelle").is_err());
            let _ = std::fs::remove_dir_all(&root);
            let _ = std::fs::remove_dir_all(&src);
        }

        #[test]
        fn derselbe_ordner_wird_nicht_zweimal_geoeffnet() {
            let _guard = ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let root = temp_root("alias");
            let host = host_mit_root(&root);
            host.open("g/db", true).unwrap();
            // Ein zweiter Name auf dasselbe Verzeichnis (Symlink) muss abgelehnt werden —
            // zwei Engines auf einem WAL zerstören die Daten.
            let link = root.join("g").join("db2");
            std::os::unix::fs::symlink(root.join("g").join("db"), &link).unwrap();
            let err = host.open("g/db2", false).unwrap_err();
            assert!(err.contains("g/db"), "{err}");
            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn unbekannte_datenbank_wird_nicht_angelegt() {
            let root = temp_root("nicht-anlegen");
            let host = host_mit_root(&root);
            assert!(host.open("p/fehlt", false).is_err());
            assert!(!root.join("p/fehlt").exists(), "ein Lesewunsch hat eine DB angelegt");
            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn host_name_normalisiert_port_brackets_und_punkt() {
            assert_eq!(host_name("127.0.0.1:8091"), "127.0.0.1");
            assert_eq!(host_name("localhost:8090"), "localhost");
            // Absoluter (FQDN) Name — rechtmäßig derselbe Host
            assert_eq!(host_name("localhost.:8091"), "localhost");
            assert_eq!(host_name("[::1]:8091"), "::1");
            assert_eq!(host_name("http://localhost.:8090"), "localhost");
            assert_eq!(host_name("http://127.0.0.1:8090/schema"), "127.0.0.1");
            assert_eq!(host_name("LOCALHOST"), "localhost");
        }

        #[test]
        fn nur_lokale_hosts_und_origins_erlaubt() {
            assert!(is_local_host("127.0.0.1") && is_local_host("localhost") && is_local_host("::1"));
            assert!(!is_local_host("evil.example") && !is_local_host("localhost.evil.example"));

            assert!(host_allowed("GET / HTTP/1.1\r\nHost: 127.0.0.1:8091\r\n"));
            assert!(host_allowed("GET / HTTP/1.1\r\nHost: localhost.:8091\r\n"));
            assert!(!host_allowed("GET / HTTP/1.1\r\nHost: evil.example\r\n"));
            assert!(!host_allowed("GET / HTTP/1.1\r\n"));
        }

        #[test]
        fn origin_mit_punkt_und_ohne_port_wird_akzeptiert() {
            let mit = |o: &str| origin_allowed(&format!("GET / HTTP/1.1\r\nOrigin: {o}\r\n"));
            assert_eq!(mit("http://localhost:8090").as_deref(), Some("http://localhost:8090"));
            assert_eq!(mit("http://localhost.:8090").as_deref(), Some("http://localhost.:8090"));
            assert_eq!(mit("http://127.0.0.1:8090").as_deref(), Some("http://127.0.0.1:8090"));
            assert!(mit("http://evil.example").is_none());
            assert!(mit("http://localhost.evil.example").is_none());
            assert!(mit("file://x").is_none());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    imp::run();
}

#[cfg(target_arch = "wasm32")]
fn main() {
    // The Sidecar runs natively on the host, not in the browser.
}

