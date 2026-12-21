//! Result comparison (Plan 5.1): pin + diff of two result sets (multiset diff over rows).

#[derive(Clone, Debug, PartialEq)]
pub struct Diff {
    pub only_a: Vec<Vec<String>>,
    pub only_b: Vec<Vec<String>>,
    pub common: usize,
}

/// Multiset diff: row in a but not in b (and vice versa). Order irrelevant, duplicates count.
/// The key is the row itself (Vec<String>: Hash+Eq) — no join, no collisions (F-06).
pub fn diff_rows(a: &[Vec<String>], b: &[Vec<String>]) -> Diff {
    let count = |rows: &[Vec<String>]| -> std::collections::HashMap<Vec<String>, usize> {
        let mut m = std::collections::HashMap::new();
        for row in rows {
            *m.entry(row.to_vec()).or_insert(0) += 1;
        }
        m
    };
    let cb = count(b);
    let ca = count(a);
    let mut used_a: std::collections::HashMap<Vec<String>, usize> = std::collections::HashMap::new();
    let mut only_a = Vec::new();
    let mut common = 0usize;
    for row in a {
        let used = used_a.get(row).copied().unwrap_or(0);
        let avail_b = cb.get(row).copied().unwrap_or(0);
        if used < avail_b {
            common += 1;
            *used_a.entry(row.to_vec()).or_insert(0) += 1;
        } else {
            only_a.push(row.clone());
        }
    }
    let mut used_b: std::collections::HashMap<Vec<String>, usize> = std::collections::HashMap::new();
    let mut only_b = Vec::new();
    for row in b {
        let used = used_b.get(row).copied().unwrap_or(0);
        let avail_a = ca.get(row).copied().unwrap_or(0);
        if used < avail_a {
            *used_b.entry(row.to_vec()).or_insert(0) += 1;
        } else {
            only_b.push(row.clone());
        }
    }
    Diff { only_a, only_b, common }
}

/// Quote a single CSV cell (F-05/F-07: headers and cells treated alike, incl. '\r').
fn csv_cell(c: &str) -> String {
    if c.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", c.replace('"', "\"\""))
    } else {
        c.to_string()
    }
}

/// CSV export (Plan 5.1: download). Ragged rows are padded/trimmed to the column count (F-08).
pub fn to_csv(columns: &[String], rows: &[Vec<String>]) -> String {
    let mut out = String::new();
    let header: Vec<String> = columns.iter().map(|c| csv_cell(c)).collect();
    out.push_str(&header.join(","));
    out.push('\n');
    for row in rows {
        let mut cells: Vec<String> = Vec::with_capacity(columns.len());
        for i in 0..columns.len() {
            cells.push(csv_cell(row.get(i).map(String::as_str).unwrap_or("")));
        }
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_multiset() {
        let a = vec![vec!["1".into()], vec!["2".into()], vec!["2".into()]];
        let b = vec![vec!["2".into()], vec!["3".into()]];
        let d = diff_rows(&a, &b);
        assert_eq!(d.common, 1);
        assert_eq!(d.only_a, vec![vec!["1".to_string()], vec!["2".to_string()]]);
        assert_eq!(d.only_b, vec![vec!["3".to_string()]]);
    }

    #[test]
    fn diff_no_join_collision() {
        // F-06: ["a\u{1f}b"] vs ["a","b"] must not collide
        let a = vec![vec!["a\u{1f}b".into()]];
        let b = vec![vec!["a".into(), "b".into()]];
        let d = diff_rows(&a, &b);
        assert_eq!(d.common, 0);
        assert_eq!(d.only_a.len(), 1);
        assert_eq!(d.only_b.len(), 1);
    }

    #[test]
    fn csv_escaping() {
        let csv = to_csv(&["a".into(), "b".into()], &[vec!["x,y".into(), "he said \"hi\"".into()]]);
        assert_eq!(csv, "a,b\n\"x,y\",\"he said \"\"hi\"\"\"\n");
    }

    #[test]
    fn csv_header_quoted_and_cr() {
        // F-05/F-07: header with comma, cell with \r
        let csv = to_csv(&["a,b".into(), "c\rd".into()], &[vec!["1".into(), "2".into()]]);
        assert_eq!(csv, "\"a,b\",\"c\rd\"\n1,2\n");
    }

    #[test]
    fn csv_ragged_rows_padded() {
        // F-08: equalize rows that are too short/too long
        let csv = to_csv(&["a".into(), "b".into(), "c".into()], &[vec!["1".into()], vec!["1".into(), "2".into(), "3".into(), "4".into()]]);
        assert_eq!(csv, "a,b,c\n1,,\n1,2,3\n");
    }
}
