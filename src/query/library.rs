//! Query library (Plan 4-c): run history + collections (name -> Query).
//! Persistence: localStorage (wasm) or in-memory + JSON string (natively testable).

use super::json::{self, Json};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library {
    pub history: Vec<String>,
    pub collections: Vec<(String, String)>,
}

impl Library {
    pub fn record_history(&mut self, query: &str) {
        self.history.retain(|q| q != query);
        self.history.insert(0, query.to_string());
        self.history.truncate(100);
    }

    pub fn save_collection(&mut self, name: &str, query: &str) {
        self.collections.retain(|(n, _)| n != name);
        self.collections.push((name.to_string(), query.to_string()));
    }

    pub fn to_json(&self) -> String {
        let hist = self
            .history
            .iter()
            .map(|q| Json::Str(q.clone()))
            .collect::<Vec<_>>();
        let cols = self
            .collections
            .iter()
            .map(|(n, q)| {
                Json::Arr(vec![Json::Str(n.clone()), Json::Str(q.clone())])
            })
            .collect::<Vec<_>>();
        format!(
            "{{\"history\":{},\"collections\":{}}}",
            json_arr(&hist),
            json_arr(&cols)
        )
    }

    pub fn from_json(s: &str) -> Library {
        let mut lib = Library::default();
        if let Ok(Json::Obj(_)) = json::parse(s) {
            let j = json::parse(s).unwrap();
            if let Some(h) = j.get("history").and_then(|h| h.as_arr()) {
                lib.history = h.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect();
            }
            if let Some(c) = j.get("collections").and_then(|c| c.as_arr()) {
                lib.collections = c
                    .iter()
                    .filter_map(|v| v.as_arr())
                    .filter_map(|pair| {
                        let n = pair.first()?.as_str()?;
                        let q = pair.get(1)?.as_str()?;
                        Some((n.to_string(), q.to_string()))
                    })
                    .collect();
            }
        }
        lib
    }
}

fn json_write(v: &Json) -> String {
    match v {
        Json::Str(s) => format!("\"{}\"", json::escape(s)),
        Json::Arr(a) => format!("[{}]", a.iter().map(json_write).collect::<Vec<_>>().join(",")),
        Json::Num(f) => format!("{f}"),
        Json::Bool(b) => b.to_string(),
        Json::Null => "null".to_string(),
        Json::Obj(m) => format!(
            "{{{}}}",
            m.iter().map(|(k, v)| format!("\"{}\":{}", json::escape(k), json_write(v))).collect::<Vec<_>>().join(",")
        ),
    }
}

fn json_arr(items: &[Json]) -> String {
    format!("[{}]", items.iter().map(json_write).collect::<Vec<_>>().join(","))
}

#[cfg(target_arch = "wasm32")]
pub fn persist(lib: &Library) {
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = storage.set_item("ogui.library", &lib.to_json());
    }
}

#[cfg(target_arch = "wasm32")]
pub fn load() -> Library {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item("ogui.library").ok().flatten())
        .map(|s| Library::from_json(&s))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_dedup_and_cap() {
        let mut lib = Library::default();
        lib.record_history("MATCH (n) RETURN n");
        lib.record_history("MATCH (m) RETURN m");
        lib.record_history("MATCH (n) RETURN n");
        assert_eq!(lib.history.len(), 2);
        assert_eq!(lib.history[0], "MATCH (n) RETURN n");
    }

    #[test]
    fn json_roundtrip() {
        let mut lib = Library::default();
        lib.record_history("MATCH (n:Person) RETURN n");
        lib.save_collection("demo", "MATCH (n:Person) RETURN n");
        let s = lib.to_json();
        let back = Library::from_json(&s);
        assert_eq!(lib, back);
    }
}
