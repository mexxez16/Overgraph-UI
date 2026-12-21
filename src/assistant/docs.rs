//! Local reference for the Assistant: embedded documentation + index.
//!
//! The full texts live in `docs/` (copies from the upstream clone, see `docs/README.md`) and
//! are compiled in via `include_str!`. Only the index goes into the Prompt — each section
//! is delivered on demand (`docs_get`) or searched (`docs_search`). 350 KB of full text would be
//! wasted in every context window; a 6 KB section is not.
//!
//! Pure logic, host-testable.

/// An embedded document.
pub struct Doc {
    /// Short ID, as the model sees it in the Prompt (`api`, `overgraph`, `ui`).
    pub id: &'static str,
    /// Title for the index and the response header.
    pub title: &'static str,
    /// What is inside — one line, so the model picks the right document.
    pub summary: &'static str,
    /// Full text (embedded).
    pub text: &'static str,
}

/// All documents in display order.
pub const DOCS: [Doc; 4] = [
    Doc {
        id: "api",
        title: "Overgraph API Reference",
        summary: "GQL dialect, node/edge model, engine and client APIs, error handling",
        text: include_str!("../../docs/api-reference.md"),
    },
    Doc {
        id: "gql",
        title: "Overgraph GQL Syntax",
        summary: "Compact dialect card: read/mutation clauses, metadata functions, params, limits",
        text: include_str!("../../docs/gql.md"),
    },
    Doc {
        id: "overgraph",
        title: "Overgraph Readme",
        summary: "Project overview, features, quick start, architecture links",
        text: include_str!("../../docs/overgraph-readme.md"),
    },
    Doc {
        id: "ui",
        title: "Overgraph UI Readme",
        summary: "This application: features, design tokens, tech stack, quick start, layout",
        text: include_str!("../../README.md"),
    },
];

/// Maximum length of a delivered section (characters). Larger sections are truncated at a
/// line boundary and closed with a note — otherwise a single call would
/// tear the context budget apart.
pub const SECTION_MAX_CHARS: usize = 7000;

/// A section in the index.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub doc: &'static str,
    pub level: u8,
    pub title: String,
    /// 0-based line index of the heading.
    pub start: usize,
    /// 0-based line index of the last line of the section (exclusive).
    pub end: usize,
}

/// Finds a document by ID (case-insensitive, also by title prefix).
pub fn doc(id: &str) -> Option<&'static Doc> {
    let want = id.trim().to_ascii_lowercase();
    if want.is_empty() {
        return None;
    }
    DOCS.iter()
        .find(|d| d.id == want)
        .or_else(|| DOCS.iter().find(|d| d.title.to_ascii_lowercase().contains(&want)))
}

fn lines(text: &str) -> Vec<&str> {
    text.lines().collect()
}

/// Index of a document: all `#`/`##`/`###` headings with their line ranges.
/// HTML comments (the provenance header) are ignored as headings.
pub fn index_doc(d: &Doc) -> Vec<Section> {
    let ls = lines(d.text);
    let mut out: Vec<Section> = Vec::new();
    let mut in_comment = false;
    let mut in_fence = false;
    for (i, line) in ls.iter().enumerate() {
        let t = line.trim_start();
        if in_comment {
            if t.contains("-->") {
                in_comment = false;
            }
            continue;
        }
        if t.starts_with("<!--") {
            in_comment = !t.contains("-->");
            continue;
        }
        // ``` blocks: `#` lines inside them are comments in the example, not headings.
        if t.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if hashes == 0 || hashes > 3 || t.len() <= hashes || !t[hashes..].starts_with(' ') {
            continue;
        }
        out.push(Section {
            doc: d.id,
            level: hashes as u8,
            title: t[hashes..].trim().to_string(),
            start: i,
            end: ls.len(),
        });
    }
    // Section ends: up to the next heading of the same or higher level.
    for i in 0..out.len() {
        let level = out[i].level;
        let next = out[i + 1..].iter().position(|s| s.level <= level);
        if let Some(off) = next {
            out[i].end = out[i + 1 + off].start;
        }
    }
    out
}

/// Index of all documents.
pub fn index() -> Vec<Section> {
    DOCS.iter().flat_map(index_doc).collect()
}

/// Index as Prompt text: per document the level-2 chapters (not the method level 3 —
/// it appears thousands of times in the API reference). The return value is sorted stably.
pub fn index_lines() -> Vec<String> {
    let mut out = Vec::new();
    for d in DOCS.iter() {
        out.push(format!("- `{}` — {}: {}", d.id, d.title, d.summary));
        let chapters: Vec<String> = index_doc(d)
            .into_iter()
            .filter(|s| s.level == 2)
            .map(|s| s.title)
            .filter(|t| t != "Table of Contents")
            .collect();
        if !chapters.is_empty() {
            out.push(format!("  chapters: {}", chapters.join(" · ")));
        }
    }
    out
}

fn find_section(d: &Doc, want: &str) -> Option<Section> {
    let want_l = want.trim().to_ascii_lowercase();
    if want_l.is_empty() {
        return None;
    }
    let all = index_doc(d);
    // 1. exact title, 2. prefix, 3. substring (each case-insensitive)
    all.iter()
        .find(|s| s.title.to_ascii_lowercase() == want_l)
        .or_else(|| all.iter().find(|s| s.title.to_ascii_lowercase().starts_with(&want_l)))
        .or_else(|| all.iter().find(|s| s.title.to_ascii_lowercase().contains(&want_l)))
        .cloned()
}

/// Returns a section as text (with the source line as header), truncated to
/// [`SECTION_MAX_CHARS`]. `doc_id` may be empty; then all documents are searched.
pub fn get(doc_id: &str, section: &str) -> Result<String, String> {
    let candidates: Vec<&Doc> = if doc_id.trim().is_empty() {
        DOCS.iter().collect()
    } else {
        vec![doc(doc_id).ok_or_else(|| format!("unknown doc: {doc_id}"))?]
    };
    for d in candidates {
        if let Some(s) = find_section(d, section) {
            let ls = lines(d.text);
            let body: String = ls[s.start..s.end.min(ls.len())].join("\n");
            let head = format!("# {} · {} (lines {}-{})\n\n", d.title, s.title, s.start + 1, s.end);
            let mut text = format!("{head}{}", body.trim_end());
            if text.chars().count() > SECTION_MAX_CHARS {
                let cut: String = text.chars().take(SECTION_MAX_CHARS).collect();
                let cut = match cut.rfind('\n') {
                    Some(i) => cut[..i].to_string(),
                    None => cut,
                };
                text = format!("{cut}\n\n[truncated at {SECTION_MAX_CHARS} chars — request a narrower heading]");
            }
            return Ok(text);
        }
    }
    Err(format!("no section matching '{section}' — call docs_index for the list"))
}

/// Hits of a full-text search.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub doc: &'static str,
    pub section: String,
    pub line: usize,
    pub text: String,
}

/// Full-text search over all documents (case-insensitive), one hit per line.
pub fn search(query: &str, limit: usize) -> Vec<Hit> {
    let q = query.trim().to_ascii_lowercase();
    let limit = limit.clamp(1, 50);
    if q.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for d in DOCS.iter() {
        let idx = index_doc(d);
        for (i, line) in d.text.lines().enumerate() {
            if out.len() >= limit {
                return out;
            }
            if !line.to_ascii_lowercase().contains(&q) {
                continue;
            }
            // determine the responsible section (last heading before the line)
            let section = idx
                .iter()
                .rfind(|s| s.start <= i)
                .map(|s| s.title.clone())
                .unwrap_or_default();
            let t = line.trim();
            out.push(Hit {
                doc: d.id,
                section,
                line: i + 1,
                text: if t.chars().count() > 200 {
                    let s: String = t.chars().take(200).collect();
                    format!("{s}…")
                } else {
                    t.to_string()
                },
            });
        }
    }
    out
}

/// Hits as text for the model context.
pub fn search_text(query: &str, limit: usize) -> String {
    let hits = search(query, limit);
    if hits.is_empty() {
        return format!("no matches for '{query}'");
    }
    let mut out = String::new();
    for h in hits {
        out.push_str(&format!("- [{}] {} (line {}): {}\n", h.doc, h.section, h.line, h.text));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alle_dokumente_sind_eingebettet() {
        for d in DOCS.iter() {
            assert!(d.text.len() > 1000, "{} is empty", d.id);
            assert!(index_doc(d).len() >= 5, "{} has almost no headings", d.id);
        }
    }

    #[test]
    fn herkunftskopf_wird_nicht_als_heading_gelesen() {
        // The copies carry an HTML comment at the top; it contains no `#` line, but must also
        // not appear as content of the first section.
        let api = doc("api").unwrap();
        let first = &index_doc(api)[0];
        assert_eq!(first.level, 1);
        assert!(first.title.contains("API Reference"), "{}", first.title);
        assert!(!api.text.lines().next().unwrap_or("").starts_with("# "));
    }

    #[test]
    fn abschnitt_wird_gefunden_und_gekuerzt() {
        let s = get("api", "Queries").unwrap();
        assert!(s.contains("Queries"), "{s}");
        assert!(s.chars().count() <= SECTION_MAX_CHARS + 200, "{} Zeichen", s.chars().count());
        assert!(get("api", "gibt-es-nicht").is_err());
        assert!(get("nix", "Queries").is_err());
        // without a doc ID all documents are searched
        assert!(get("", "Tech stack").unwrap().contains("Rust"));
    }

    #[test]
    fn index_nennt_kapitel_und_ids() {
        let l = index_lines();
        assert!(l.iter().any(|x| x.contains("`api`")));
        assert!(l.iter().any(|x| x.contains("`ui`")));
        assert!(l.iter().any(|x| x.contains("Traversal")), "Kapitel fehlen");
    }

    #[test]
    fn suche_findet_zeilen_mit_abschnitt() {
        let hits = search("detach delete", 5);
        assert!(!hits.is_empty(), "no hits");
        assert!(hits.len() <= 5);
        assert!(!hits[0].section.is_empty(), "section not assigned");
        assert!(search_text("detach delete", 5).contains("[api]"));
        assert_eq!(search("   ", 5).len(), 0);
        assert!(search_text("xyzzy-nicht-vorhanden", 5).starts_with("no matches"));
    }
}
