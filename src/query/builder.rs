//! Visual Query builder (Plan 4-c): from a label + property filter a
//! MATCH template is generated and placed into the editor.

/// Builds a read Query from a label and an optional property filter.
pub fn build_match(label: &str, prop: &str, value: &str, limit: usize) -> String {
    let label = label.trim();
    let prop = prop.trim();
    let value = value.trim();
    let limit = if limit == 0 { 100 } else { limit };
    if label.is_empty() {
        return format!("MATCH (n) RETURN n LIMIT {limit}");
    }
    if prop.is_empty() || value.is_empty() {
        return format!("MATCH (n:{label}) RETURN n LIMIT {limit}");
    }
    let v = if value.parse::<f64>().is_ok() {
        value.to_string()
    } else {
        format!("\"{}\"", super::json::escape(value))
    };
    format!("MATCH (n:{label} {{{prop}: {v}}}) RETURN n LIMIT {limit}")
}

/// Known auto-complete suggestions from the live schema.
pub fn autocomplete_words(schema_json: &str) -> Vec<String> {
    let mut words: Vec<String> = super::highlight::KEYWORDS
        .iter()
        .map(|k| k.to_string())
        .collect();
    if let Ok(j) = super::json::parse(schema_json) {
        if let Some(labels) = j.get("node_labels").and_then(|l| l.as_arr()) {
            for l in labels.iter().filter_map(|v| v.as_str()) {
                words.push(format!(":{l}"));
            }
        }
        if let Some(edges) = j.get("edge_labels").and_then(|l| l.as_arr()) {
            for e in edges.iter().filter_map(|v| v.as_str()) {
                words.push(format!("[:{e}]"));
            }
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_labeled_query() {
        assert_eq!(
            build_match("Person", "name", "Alice", 10),
            "MATCH (n:Person {name: \"Alice\"}) RETURN n LIMIT 10"
        );
        assert_eq!(
            build_match("Person", "", "", 0),
            "MATCH (n:Person) RETURN n LIMIT 100"
        );
        assert_eq!(build_match("", "", "", 5), "MATCH (n) RETURN n LIMIT 5");
        assert_eq!(
            build_match("Person", "age", "30", 10),
            "MATCH (n:Person {age: 30}) RETURN n LIMIT 10"
        );
    }

    #[test]
    fn autocomplete_from_schema() {
        let words = autocomplete_words(r#"{"node_labels":["Person"],"edge_labels":["KNOWS"]}"#);
        assert!(words.contains(&":Person".to_string()));
        assert!(words.contains(&"[:KNOWS]".to_string()));
        assert!(words.contains(&"MATCH".to_string()));
    }
}
