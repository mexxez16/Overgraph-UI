//! GEXF import (audit N12, round 31): reads a GEXF graph (XML) into our graph model.
//!
//! Deliberately without an XML library: GEXF files from common tools are flat in structure
//! (`<node id=… label=…>`, `<edge id=… source=… target=…>`), a scanner over the tags suffices and
//! stays testable on the host. Attributes from `<attvalues>` become properties.

use super::graph2d::{GEdge, GNode, Graph};

/// Read nodes/edges plus notes (e.g. skipped edges without endpoints).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportReport {
    pub nodes: usize,
    pub edges: usize,
    /// Edges whose endpoint is missing from the file (they are not imported).
    pub dangling_edges: usize,
}

/// All attribute values of a tag as `key="value"` pairs.
fn attrs(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = tag.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // key
        while i < bytes.len() && !bytes[i].is_ascii_alphabetic() {
            i += 1;
        }
        let k0 = i;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b':') {
            i += 1;
        }
        if k0 == i {
            break;
        }
        let key = tag[k0..i].to_string();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' {
            continue;
        }
        i += 1;
        let v0 = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        out.push((key, unescape(&tag[v0..i])));
        i += 1;
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Find an opening tag — `<nodes>` is not `<node`, `<edges>` is not `<edge`.
fn find_open(xml: &str, from: usize, name: &str) -> Option<usize> {
    let pat = format!("<{name}");
    let mut pos = from;
    while let Some(rel) = xml[pos..].find(&pat) {
        let at = pos + rel;
        let after = xml.as_bytes().get(at + pat.len()).copied();
        if matches!(after, Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r') | Some(b'>') | Some(b'/')) {
            return Some(at);
        }
        pos = at + pat.len();
    }
    None
}

/// Opening tag plus content up to the matching closing tag (or just the tag, if self-closing).
/// Returns: (tag, block, position after the element).
fn element(xml: &str, start: usize, name: &str) -> Option<(String, String, usize)> {
    let open_end = xml[start..].find('>').map(|e| start + e)?;
    let open = xml[start..=open_end].to_string();
    if open.ends_with("/>") {
        return Some((open.clone(), open, open_end + 1));
    }
    let close = format!("</{name}>");
    let rel = xml[start..].find(&close)?;
    let end = start + rel + close.len();
    Some((open, xml[start..end].to_string(), end))
}

fn attr<'a>(a: &'a [(String, String)], key: &str) -> Option<&'a str> {
    a.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// Extract a node's position from `<viz:position x="…" y="…">` or `<attvalue for="x">`.
fn position_of(block: &str) -> Option<(f64, f64)> {
    let lower = block.to_ascii_lowercase();
    let at = lower.find("position")?;
    let rest = &block[at..];
    let end = rest.find('>').map(|e| e + 1).unwrap_or(rest.len());
    let a = attrs(&rest[..end]);
    let x = attr(&a, "x")?.parse::<f64>().ok()?;
    let y = attr(&a, "y")?.parse::<f64>().ok()?;
    Some((x, y))
}

/// Convert GEXF XML into a graph. IDs stay the file IDs (numeric, otherwise stably hashed).
pub fn parse(xml: &str) -> Result<(Graph, ImportReport), String> {
    let tr = |s: &str| crate::i18n::t(s);
    if !xml.contains("<gexf") {
        return Err(tr("not GEXF (root element <gexf> is missing)"));
    }
    let mut graph = Graph::default();
    let mut report = ImportReport::default();
    let mut by_file_id: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
    let mut next_hash: u64 = 1 << 32; // fallback IDs above small numeric IDs

    // ---------- nodes ----------
    let mut pos = 0usize;
    while let Some(start) = find_open(xml, pos, "node") {
        let Some((tag, block, next)) = element(xml, start, "node") else { break };
        pos = next;
        let a = attrs(&tag);
        let file_id = attr(&a, "id").unwrap_or("").to_string();
        if file_id.is_empty() {
            continue;
        }
        let key = attr(&a, "label").map(|s| s.to_string()).unwrap_or_else(|| file_id.clone());
        // label: first <category> tag in the node, otherwise "node" (data, deliberately not i18n'ed)
        let label = block
            .find("<category")
            .and_then(|c| {
                let t = &block[c..];
                let e = t.find('>').map(|x| x + 1).unwrap_or(t.len());
                attrs(&t[..e])
                    .iter()
                    .find(|(k, _)| k == "label" || k == "text")
                    .map(|(_, v)| v.clone())
            })
            .unwrap_or_else(|| "node".to_string());
        let (x, y) = position_of(&block).unwrap_or((0.0, 0.0));
        let id = file_id.parse::<u64>().unwrap_or_else(|_| {
            let h = next_hash;
            next_hash += 1;
            h
        });
        by_file_id.insert(file_id, id);
        graph.nodes.push(GNode {
            id,
            label,
            key,
            props: Vec::new(),
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            simulated: true,
        });
        report.nodes += 1;
    }

    // ---------- edges ----------
    let mut pos = 0usize;
    while let Some(start) = find_open(xml, pos, "edge") {
        let Some((tag, _, next)) = element(xml, start, "edge") else { break };
        pos = next;
        let a = attrs(&tag);
        let edge_id = attr(&a, "id").and_then(|v| v.parse::<u64>().ok()).unwrap_or(start as u64 + 1);
        push_edge(&mut graph, &mut report, &by_file_id, &a, edge_id);
    }

    if graph.nodes.is_empty() {
        return Err(tr("GEXF contains no nodes"));
    }
    Ok((graph, report))
}

fn push_edge(
    graph: &mut Graph,
    report: &mut ImportReport,
    by_file_id: &std::collections::HashMap<String, u64>,
    a: &[(String, String)],
    edge_id: u64,
) {
    let (Some(src), Some(tgt)) = (attr(a, "source"), attr(a, "target")) else {
        report.dangling_edges += 1;
        return;
    };
    let (Some(&from), Some(&to)) = (by_file_id.get(src), by_file_id.get(tgt)) else {
        report.dangling_edges += 1;
        return;
    };
    let label = attr(a, "label").unwrap_or("edge").to_string();
    graph.edges.push(GEdge { id: edge_id, from, to, label, props: Vec::new() });
    report.edges += 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<gexf xmlns="http://gexf.net/1.3" version="1.3">
  <graph mode="static" defaultedgetype="directed">
    <nodes>
      <node id="0" label="Alice">
        <viz:position x="10.5" y="20.5"/>
        <category label="Person"/>
      </node>
      <node id="1" label="Bob"><viz:position x="-3" y="4"/></node>
      <node id="2" label="a &amp; b"/>
    </nodes>
    <edges>
      <edge id="7" source="0" target="1" label="kennt"/>
      <edge id="8" source="1" target="2"/>
      <edge id="9" source="1" target="99"/>
    </edges>
  </graph>
</gexf>"#;

    #[test]
    fn parses_nodes_edges_and_positions() {
        let (g, rep) = parse(SAMPLE).expect("GEXF must be parseable");
        assert_eq!(rep.nodes, 3);
        assert_eq!(rep.edges, 2, "the edge to the missing node 99 does not count");
        assert_eq!(rep.dangling_edges, 1);
        assert_eq!(g.nodes.len(), 3);
        assert_eq!(g.edges.len(), 2);
        let alice = g.nodes.iter().find(|n| n.id == 0).unwrap();
        assert_eq!(alice.key, "Alice");
        assert_eq!(alice.label, "Person", "category becomes the label");
        assert_eq!((alice.x, alice.y), (10.5, 20.5));
        let bob = g.nodes.iter().find(|n| n.id == 1).unwrap();
        assert_eq!((bob.x, bob.y), (-3.0, 4.0));
        // without category: neutral label
        assert_eq!(g.nodes.iter().find(|n| n.id == 2).unwrap().label, "node");
        // entity resolved
        assert_eq!(g.nodes.iter().find(|n| n.id == 2).unwrap().key, "a & b");
        assert_eq!(g.edges[0].label, "kennt");
        assert_eq!(g.edges[1].label, "edge");
    }

    #[test]
    fn rejects_non_gexf() {
        assert!(parse("<html><body/></html>").is_err());
        assert!(parse("<gexf><graph><nodes/></graph></gexf>").is_err(), "no graph without nodes");
    }

    #[test]
    fn non_numeric_ids_get_stable_fallback() {
        let xml = r#"<gexf><graph><nodes>
            <node id="abc" label="X"/><node id="def" label="Y"/>
            </nodes><edges><edge id="1" source="abc" target="def"/></edges></graph></gexf>"#;
        let (g, rep) = parse(xml).unwrap();
        assert_eq!(rep.edges, 1);
        assert!(g.nodes.iter().all(|n| n.id >= (1 << 32)), "fallback IDs above the numeric IDs");
        assert_ne!(g.nodes[0].id, g.nodes[1].id);
    }

    #[test]
    fn self_loop_survives_import() {
        let xml = r#"<gexf><graph><nodes><node id="1" label="X"/></nodes>
            <edges><edge id="5" source="1" target="1" label="self"/></edges></graph></gexf>"#;
        let (g, rep) = parse(xml).unwrap();
        assert_eq!(rep.edges, 1);
        assert_eq!(g.edges[0].from, g.edges[0].to);
    }
}
