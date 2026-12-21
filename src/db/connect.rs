//! The pure decisions of the connect flow: which Sidecar address the UI acts on, and which
//! database a successful `/projects` answer opens.
//!
//! They live here, not in `ui`, because `ui` is wasm32-only (`lib.rs`) and unit tests there
//! would never run. Everything in this file is free of `web_sys`, so the host test target
//! covers it.

use crate::query::json::Json;

/// What a successful `/projects` answer means for the connection.
pub enum Target {
    /// Open this database in its own tab.
    Db(String),
    /// The Sidecar answered, but its root holds no database (`root` = where it looked).
    Empty { root: String },
}

/// The database a fresh connection should start on: the Sidecar's `--db` when it exists,
/// otherwise the first database it reports.
pub fn default_key(j: &Json) -> String {
    let default = j.get("default").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let list = j.get("nodes").and_then(|v| v.as_arr());
    let is_db = |n: &&Json| n.get("kind").and_then(|v| v.as_str()) == Some("db");
    let key_of = |n: &Json| n.get("key").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let dbs: Vec<String> = list
        .map(|l| l.iter().filter(is_db).map(key_of).filter(|k| !k.is_empty()).collect())
        .unwrap_or_default();
    if !default.is_empty() && dbs.iter().any(|k| k == &default) {
        return default;
    }
    dbs.first().cloned().unwrap_or_default()
}

/// The decision the Connect button makes. `pending` wins: a database the user picked
/// explicitly (tab activation, dialog) must not be replaced by the Sidecar's default.
pub fn target(j: &Json, pending: Option<String>) -> Target {
    if let Some(p) = pending {
        return Target::Db(p);
    }
    let key = default_key(j);
    if key.is_empty() {
        Target::Empty {
            root: j.get("root").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
        }
    } else {
        Target::Db(key)
    }
}

/// The address the Databases page works against: the one in its address field, otherwise the
/// saved setting. The session's own address is **not** used — a connection without a database
/// has no session, and a session for another address would make the page create databases on
/// the wrong Sidecar.
pub fn base_from(field: Option<String>, saved: &str) -> String {
    match field {
        Some(base) if !base.trim().is_empty() => base.trim().to_string(),
        _ => saved.trim().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{base_from, default_key, target, Target};

    fn projects(json: &str) -> crate::query::json::Json {
        crate::query::json::parse(json).expect("test json")
    }

    /// An empty root is a state, not a failure: the decision says "Empty" and keeps the path,
    /// so the UI can name where it looked instead of calling the connection broken.
    #[test]
    fn empty_root_is_reported_with_its_path() {
        let j = projects(r#"{"root":"/tmp/og-root","default":"overgraph-db","open":[],"nodes":[]}"#);
        match target(&j, None) {
            Target::Empty { root } => assert_eq!(root, "/tmp/og-root"),
            Target::Db(k) => panic!("expected Empty, got Db({k})"),
        }
    }

    /// `--db` wins when it is actually present; otherwise the first database is used.
    #[test]
    fn default_wins_only_when_present() {
        let j = projects(
            r#"{"root":"/r","default":"default/mathua","open":[],
                "nodes":[{"key":"a/one","kind":"db"},{"key":"default/mathua","kind":"db"}]}"#,
        );
        assert_eq!(default_key(&j), "default/mathua");

        let j = projects(
            r#"{"root":"/r","default":"overgraph-db","open":[],
                "nodes":[{"key":"a/one","kind":"db"},{"key":"b/two","kind":"db"}]}"#,
        );
        assert_eq!(default_key(&j), "a/one");
    }

    /// A group is a folder, not a database — it must never be opened as one.
    #[test]
    fn groups_are_not_databases() {
        let j = projects(
            r#"{"root":"/r","default":"","open":[],
                "nodes":[{"key":"Test Group 1","kind":"group","databases":0},{"key":"Test Group 1/Test Group 1","kind":"db"}]}"#,
        );
        assert_eq!(default_key(&j), "Test Group 1/Test Group 1");
    }

    /// An explicitly picked database must not be replaced by the Sidecar's default.
    #[test]
    fn pending_selection_wins() {
        let j = projects(r#"{"root":"/r","default":"","open":[],"nodes":[]}"#);
        match target(&j, Some("picked/db".to_string())) {
            Target::Db(k) => assert_eq!(k, "picked/db"),
            Target::Empty { root } => panic!("expected Db, got Empty({root})"),
        }
    }

    /// A live session wins; without one the saved address is used — that is what makes an
    /// empty Sidecar fillable from the Databases page.
    #[test]
    fn the_address_field_wins_and_the_setting_is_the_fallback() {
        assert_eq!(
            base_from(Some("http://127.0.0.1:8092".to_string()), "http://127.0.0.1:8091"),
            "http://127.0.0.1:8092"
        );
        assert_eq!(base_from(None, "http://127.0.0.1:8091"), "http://127.0.0.1:8091");
        assert_eq!(base_from(Some("  ".to_string()), " http://127.0.0.1:8092 "), "http://127.0.0.1:8092");
    }
}
