//! GQL gate: enforces read-only for the Assistant (Plan 3-b, Crux CCT3/CCT6).
//!
//! Heuristic v1: every token outside string literals that matches a
//! mutation keyword (case-insensitive) makes the Query a mutation —
//! thereby also catching `MATCH ... SET ...`. Properties named exactly `set`/`delete`
//! would be false positives; for those, the engine-side read-only mode is the
//! second layer (Sidecar). Pure read Queries pass.

/// GQL clause keywords that trigger a mutation.
const MUTATION_KEYWORDS: [&str; 8] = [
    "CREATE", "MERGE", "SET", "REMOVE", "DELETE", "DETACH", "ALTER", "DROP",
];

thread_local! {
    /// Gate state: read-only blocks mutations in the editor (Round 18).
    static READONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

#[cfg(target_arch = "wasm32")]
const GATE_KEY: &str = "ogui-gate";

#[cfg(target_arch = "wasm32")]
pub fn readonly() -> bool {
    READONLY.with(|r| r.get())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn readonly() -> bool {
    true
}

/// Set the gate and (in the browser) persist it.
#[cfg(target_arch = "wasm32")]
pub fn set_readonly(on: bool) {
    READONLY.with(|r| r.set(on));
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = storage.set_item(GATE_KEY, if on { "1" } else { "0" });
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn set_readonly(_on: bool) {}

/// Load the saved gate state (at startup).
#[cfg(target_arch = "wasm32")]
pub fn load_readonly() {
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        if let Ok(Some(v)) = storage.get_item(GATE_KEY) {
            READONLY.with(|r| r.set(v != "0"));
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_readonly() {}

/// Checks a Query against the gate: Ok(()) = it may run.
pub fn check_readonly(sql: &str) -> Result<(), String> {
    if readonly() && is_mutation_gql(sql) {
        let tr = |s: &str| crate::i18n::t(s);
        return Err(tr("Gate: read-only — mutation blocked (switch off the gate in the toolbar)"));
    }
    Ok(())
}

pub fn is_mutation_gql(sql: &str) -> bool {
    scan_keywords(sql, &MUTATION_KEYWORDS)
}

/// Token scan over `keywords` — mirrors the engine lexer: `//` and `/* */` comments
/// are skipped, in strings backslash escaping applies (otherwise a quote inside a
/// comment desyncs the state).
fn scan_keywords(sql: &str, keywords: &[&str]) -> bool {
    let b = sql.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    let mut quote = b' ';
    let mut cur = String::new();
    let mut result = false;
    fn flush(cur: &mut String, result: &mut bool, keywords: &[&str]) {
        if cur.is_empty() {
            return;
        }
        let up = cur.to_uppercase();
        cur.clear();
        if keywords.contains(&up.as_str()) {
            *result = true;
        }
    }
    while i < b.len() {
        let c = b[i];
        if in_str {
            if c == b'\\' {
                i += 2; // skip the escape
                continue;
            }
            if c == quote {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(b.len());
            continue;
        }
        match c {
            b'\'' | b'"' | b'`' => {
                flush(&mut cur, &mut result, keywords);
                in_str = true;
                quote = c;
                i += 1;
            }
            _ if c.is_ascii_alphanumeric() || c == b'_' => {
                cur.push(c as char);
                i += 1;
            }
            _ => {
                flush(&mut cur, &mut result, keywords);
                i += 1;
            }
        }
    }
    flush(&mut cur, &mut result, keywords);
    result
}

/// Keywords that **remove** data (not just add/modify) — for those there is a
/// separate, more explicit confirmation (Round 30, audit point N11).
const DESTRUCTIVE_KEYWORDS: [&str; 4] = ["DELETE", "DETACH", "DROP", "REMOVE"];

/// Does the Query contain a destructive keyword (DELETE/DETACH/DROP/REMOVE) outside of
/// strings and comments? Pure function, host-tested.
pub fn is_destructive_gql(sql: &str) -> bool {
    scan_keywords(sql, &DESTRUCTIVE_KEYWORDS)
}

/// Exactly one statement: a semicolon is only allowed as the terminator of the Query, not as a separator.
/// Comments and string literals are skipped as in the keyword scan — otherwise a
/// `';'` in the text would trigger the check.
pub fn check_single_statement(sql: &str) -> Result<(), String> {
    let b = sql.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    let mut quote = b' ';
    while i < b.len() {
        let c = b[i];
        if in_str {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == quote {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(b.len());
            continue;
        }
        match c {
            b'\'' | b'"' | b'`' => {
                in_str = true;
                quote = c;
                i += 1;
            }
            b';' => {
                let rest = &sql[i + 1..];
                if !rest.trim().is_empty() {
                    return Err("400 exactly one statement allowed (found ';' with more text after it)".into());
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    Ok(())
}

/// Read-only check: Err with a reason if the Query contains a mutation.
pub fn ensure_read_only(sql: &str) -> Result<(), String> {
    if is_mutation_gql(sql) {
        let tr = |s: &str| crate::i18n::t(s);
        Err(format!("{}: {sql}", tr("read-only handle: mutation keyword blocked")))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ro_blocks_mutations() {
        for q in [
            "CREATE (n:Person {name: 'x'}) RETURN n",
            "MERGE (n:Person) RETURN n",
            "MATCH (n) SET n.x = 1 RETURN n",
            "MATCH (n) DELETE n",
            "MATCH (n) DETACH DELETE n",
            "MATCH (n) REMOVE n.x RETURN n",
            "ALTER DATABASE",
            "DROP INDEX idx",
            "create (n) return n",
        ] {
            assert!(is_mutation_gql(q), "should be a mutation: {q}");
            assert!(ensure_read_only(q).is_err(), "ro must reject: {q}");
        }
    }

    #[test]
    fn ro_allows_reads() {
        for q in [
            "MATCH (c:concept) RETURN count(c) AS n",
            "MATCH (a)-[e]->(b) RETURN a, e, b LIMIT 10",
            "WITH 1 AS x RETURN x",
        ] {
            assert!(!is_mutation_gql(q), "should be a read: {q}");
            assert!(ensure_read_only(q).is_ok(), "ro must allow: {q}");
        }
    }

    #[test]
    fn comments_and_escapes_do_not_desync() {
        // F2: a quote in a comment must not desync the string state (verified live against the engine)
        assert!(is_mutation_gql("/* ' */ CREATE (x:X {elementKey:'x'})"));
        assert!(is_mutation_gql("// don't\nDELETE n"));
        assert!(is_mutation_gql("MATCH (n) /* SET */ DELETE n"));
        assert!(!is_mutation_gql("MATCH (n) WHERE n.note = 'it\\'s DELETE' RETURN n"));
        assert!(!is_mutation_gql("MATCH (n) WHERE n.a = 'x' RETURN n /* CREATE */"));
    }

    #[test]
    fn string_literals_are_not_keywords() {
        assert!(!is_mutation_gql("MATCH (n) WHERE n.note = 'DELETE me' RETURN n"));
        assert!(!is_mutation_gql("MATCH (n) WHERE n.note = \"SET x\" RETURN n"));
    }

    #[test]
    fn exactly_one_statement() {
        assert!(check_single_statement("MATCH (n) RETURN n").is_ok());
        assert!(check_single_statement("MATCH (n) RETURN n;").is_ok(), "abschliessendes Semikolon");
        assert!(check_single_statement("MATCH (n) RETURN n;   \n").is_ok());
        assert!(check_single_statement("MATCH (n) RETURN n; MATCH (m) RETURN m").is_err());
        assert!(check_single_statement("MATCH (n) RETURN n; DROP INDEX i").is_err());
        // semicolon in a string and comment does not count
        assert!(check_single_statement("MATCH (n) WHERE n.a = ';' RETURN n").is_ok());
        assert!(check_single_statement("MATCH (n) RETURN n // ; egal").is_ok());
        assert!(check_single_statement("MATCH (n) RETURN n /* ; */").is_ok());
        assert!(check_single_statement("MATCH (n) WHERE n.a = 'it\\'s; x' RETURN n").is_ok());
    }

    #[test]
    fn destructive_detection() {
        assert!(is_destructive_gql("MATCH (n:X) DETACH DELETE n"));
        assert!(is_destructive_gql("MATCH (n:X) DELETE n"));
        assert!(is_destructive_gql("match (n) remove n.x"));
        assert!(is_destructive_gql("DROP INDEX foo"));
        // additive / reading
        assert!(!is_destructive_gql("CREATE (n:X {a:1})"));
        assert!(!is_destructive_gql("MATCH (n:X) SET n.a = 1"));
        assert!(!is_destructive_gql("MATCH (n:X) RETURN n"));
        // in strings and comments it does not count
        assert!(!is_destructive_gql("MATCH (n:X) WHERE n.key = 'DELETE' RETURN n"));
        assert!(!is_destructive_gql("// DELETE alles\nMATCH (n) RETURN n"));
        assert!(!is_destructive_gql("/* DROP */ MATCH (n) RETURN n"));
        // a mutation stays a mutation
        assert!(is_mutation_gql("MATCH (n:X) DELETE n"));
        assert!(!is_mutation_gql("MATCH (n:X) RETURN n"));
    }

}

