//! Query parameters: `$name` is replaced UI-side by a literal value
//! (strings JSON-escaped + quoted, numbers raw). Engine params (GqlParams) remain
//! unused on the Sidecar side in v1.

use super::json;

pub fn substitute_params(sql: &str, params: &[(String, String)]) -> String {
    let mut out = String::with_capacity(sql.len());
    let b: Vec<char> = sql.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '$' {
            let start = i + 1;
            let mut end = start;
            while end < b.len() && (b[end].is_alphanumeric() || b[end] == '_') {
                end += 1;
            }
            if end > start {
                let key: String = b[start..end].iter().collect();
                if let Some((_, v)) = params.iter().find(|(k, _)| *k == key) {
                    if v.parse::<f64>().is_ok() {
                        out.push_str(v);
                    } else {
                        out.push('"');
                        out.push_str(&json::escape(v));
                        out.push('"');
                    }
                    i = end;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitutes_string_and_number() {
        let params = vec![
            ("name".to_string(), "Alice".to_string()),
            ("limit".to_string(), "10".to_string()),
        ];
        let out = substitute_params("MATCH (n:Person {name: $name}) RETURN n LIMIT $limit", &params);
        assert_eq!(out, "MATCH (n:Person {name: \"Alice\"}) RETURN n LIMIT 10");
    }

    #[test]
    fn escapes_quotes_in_strings() {
        let params = vec![("q".to_string(), "a\"b".to_string())];
        let out = substitute_params("RETURN $q", &params);
        assert_eq!(out, "RETURN \"a\\\"b\"");
    }

    #[test]
    fn unknown_param_stays() {
        let out = substitute_params("RETURN $x", &[]);
        assert_eq!(out, "RETURN $x");
    }
}
