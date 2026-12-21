//! Analysis & search (Plan 7): pure request/response types + score coloring.
//! Host tests run against the real engine (PPR, Components, ShortestPath, Degree,
//! Temporal, Vector-without-index). Transport: Sidecar endpoints /analysis, /vector, /temporal.

use crate::query::json::{self, Json};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum AlgoRequest {
    /// Personalized PageRank around seed nodes (selection).
    Ppr { seeds: Vec<u64>, damping: f64, max_iterations: u32, label_filter: Vec<String> },
    /// Connected Components (whole graph or filtered by label).
    Components { label_filter: Vec<String>, at_epoch: Option<i64> },
    /// Shortest path (BFS or Dijkstra via weight_field).
    Shortest { from: u64, to: u64, direction: String, weight_field: Option<String>, max_depth: u32 },
    /// Top-K nodes by degree.
    DegreeTopK { k: usize, direction: String },
    /// Temporal: nodes of a label whose time window intersects [from_ms, to_ms].
    Temporal { label: String, from_ms: i64, to_ms: i64 },
    /// Vector search (dense/sparse/hybrid, optionally graph-scoped).
    Vector {
        mode: String,
        dense: Vec<f32>,
        sparse: Vec<(u32, f32)>,
        k: usize,
        labels: Vec<String>,
        scope_start: Option<u64>,
        scope_depth: u32,
        dense_weight: f32,
        sparse_weight: f32,
    },
}

impl AlgoRequest {
    pub fn endpoint(&self) -> &'static str {
        match self {
            AlgoRequest::Vector { .. } => "/vector",
            AlgoRequest::Temporal { .. } => "/temporal",
            _ => "/analysis",
        }
    }

    /// Sidecar-Request-JSON.
    pub fn to_json(&self) -> String {
        let j = match self {
            AlgoRequest::Ppr { seeds, damping, max_iterations, label_filter } => Json::Obj(vec![
                ("algo".into(), Json::Str("ppr".into())),
                ("seeds".into(), Json::Arr(seeds.iter().map(|s| Json::Num(*s as f64)).collect())),
                ("damping".into(), Json::Num(*damping)),
                ("max_iterations".into(), Json::Num(*max_iterations as f64)),
                ("label_filter".into(), Json::Arr(label_filter.iter().map(|l| Json::Str(l.clone())).collect())),
            ]),
            AlgoRequest::Components { label_filter, at_epoch } => Json::Obj(vec![
                ("algo".into(), Json::Str("components".into())),
                ("label_filter".into(), Json::Arr(label_filter.iter().map(|l| Json::Str(l.clone())).collect())),
                (
                    "at_epoch".into(),
                    match at_epoch {
                        Some(e) => Json::Num(*e as f64),
                        None => Json::Null,
                    },
                ),
            ]),
            AlgoRequest::Shortest { from, to, direction, weight_field, max_depth } => Json::Obj(vec![
                ("algo".into(), Json::Str("shortest".into())),
                ("from".into(), Json::Num(*from as f64)),
                ("to".into(), Json::Num(*to as f64)),
                ("direction".into(), Json::Str(direction.clone())),
                (
                    "weight_field".into(),
                    match weight_field {
                        Some(w) => Json::Str(w.clone()),
                        None => Json::Null,
                    },
                ),
                ("max_depth".into(), Json::Num(*max_depth as f64)),
            ]),
            AlgoRequest::DegreeTopK { k, direction } => Json::Obj(vec![
                ("algo".into(), Json::Str("topk".into())),
                ("k".into(), Json::Num(*k as f64)),
                ("direction".into(), Json::Str(direction.clone())),
            ]),
            AlgoRequest::Temporal { label, from_ms, to_ms } => Json::Obj(vec![
                ("label".into(), Json::Str(label.clone())),
                ("from_ms".into(), Json::Num(*from_ms as f64)),
                ("to_ms".into(), Json::Num(*to_ms as f64)),
            ]),
            AlgoRequest::Vector { mode, dense, sparse, k, labels, scope_start, scope_depth, dense_weight, sparse_weight } => Json::Obj(vec![
                ("mode".into(), Json::Str(mode.clone())),
                ("dense".into(), Json::Arr(dense.iter().map(|d| Json::Num(*d as f64)).collect())),
                (
                    "sparse".into(),
                    Json::Arr(sparse.iter().map(|(i, w)| Json::Arr(vec![Json::Num(*i as f64), Json::Num(*w as f64)])).collect()),
                ),
                ("k".into(), Json::Num(*k as f64)),
                ("labels".into(), Json::Arr(labels.iter().map(|l| Json::Str(l.clone())).collect())),
                (
                    "scope_start".into(),
                    match scope_start {
                        Some(s) => Json::Num(*s as f64),
                        None => Json::Null,
                    },
                ),
                ("scope_depth".into(), Json::Num(*scope_depth as f64)),
                ("dense_weight".into(), Json::Num(*dense_weight as f64)),
                ("sparse_weight".into(), Json::Num(*sparse_weight as f64)),
            ]),
        };
        write_json(&j)
    }
}

fn write_json(j: &Json) -> String {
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
        Json::Str(s) => format!("\"{}\"", json::escape(s)),
        Json::Arr(a) => format!("[{}]", a.iter().map(write_json).collect::<Vec<_>>().join(",")),
        Json::Obj(m) => format!(
            "{{{}}}",
            m.iter().map(|(k, v)| format!("\"{}\":{}", json::escape(k), write_json(v))).collect::<Vec<_>>().join(",")
        ),
    }
}

/// Score color: gradient yuzu (#fdfd96) -> guava (#fa8072) by t in [0,1].
pub fn score_color(t: f64) -> String {
    let t = t.clamp(0.0, 1.0);
    let lerp = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * t).round() as u8;
    let (r1, g1, b1) = (0xfd, 0xfd, 0x96);
    let (r2, g2, b2) = (0xfa, 0x80, 0x72);
    format!("#{:02x}{:02x}{:02x}", lerp(r1, r2), lerp(g1, g2), lerp(b1, b2))
}

/// Min-max normalization onto [0,1] as a map node_id -> t.
pub fn normalize_scores(scores: &[(u64, f64)]) -> HashMap<u64, f64> {
    let mut out = HashMap::new();
    if scores.is_empty() {
        return out;
    }
    let min = scores.iter().map(|(_, s)| *s).fold(f64::INFINITY, f64::min);
    let max = scores.iter().map(|(_, s)| *s).fold(f64::NEG_INFINITY, f64::max);
    let span = (max - min).max(1e-12);
    for (id, s) in scores {
        out.insert(*id, (s - min) / span);
    }
    out
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use overgraph::{
        ComponentOptions, DatabaseEngine, DbOptions, Direction, GqlExecutionOptions, GqlParams, NodeLabelFilter,
        LabelMatchMode, PprAlgorithm, PprOptions, ShortestPathOptions, VectorSearchMode, VectorSearchRequest,
    };

    fn open_tmp(tag: &str) -> (DatabaseEngine, std::path::PathBuf) {
        let _g = crate::ENGINE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("ogui-analysis-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let engine = DatabaseEngine::open(&dir, &DbOptions { create_if_missing: true, ..Default::default() }).unwrap();
        (engine, dir)
    }

    fn exec(engine: &DatabaseEngine, sql: &str) {
        engine
            .execute_gql(sql, &GqlParams::new(), &GqlExecutionOptions { allow_full_scan: true, ..Default::default() })
            .unwrap_or_else(|e| panic!("gql failed: {sql} -> {e}"));
    }

    fn node_id(engine: &DatabaseEngine, key: &str) -> u64 {
        let r = engine
            .execute_gql(
                &format!("MATCH (n) WHERE elementKey(n) = '{key}' RETURN id(n) AS i"),
                &GqlParams::new(),
                &GqlExecutionOptions { allow_full_scan: true, ..Default::default() },
            )
            .unwrap();
        match &r.rows[0].values[0] {
            overgraph::GqlValue::Int(i) => *i as u64,
            overgraph::GqlValue::UInt(u) => *u,
            other => panic!("{other:?}"),
        }
    }

    fn demo_graph(engine: &DatabaseEngine) {
        exec(engine, "CREATE (a:P {elementKey: 'a', name: 'A'}) RETURN id(a)");
        exec(engine, "CREATE (b:P {elementKey: 'b', name: 'B'}) RETURN id(b)");
        exec(engine, "CREATE (c:P {elementKey: 'c', name: 'C'}) RETURN id(c)");
        exec(engine, "CREATE (d:Q {elementKey: 'd', name: 'D'}) RETURN id(d)");
        let (a, b, c, d) = (node_id(engine, "a"), node_id(engine, "b"), node_id(engine, "c"), node_id(engine, "d"));
        exec(engine, &format!("MATCH (x) WHERE id(x)={a} MATCH (y) WHERE id(y)={b} CREATE (x)-[:E {{weight: 1.0}}]->(y) RETURN id(x)"));
        exec(engine, &format!("MATCH (x) WHERE id(x)={b} MATCH (y) WHERE id(y)={c} CREATE (x)-[:E {{weight: 2.0}}]->(y) RETURN id(x)"));
        exec(engine, &format!("MATCH (x) WHERE id(x)={a} MATCH (y) WHERE id(y)={c} CREATE (x)-[:E {{weight: 5.0}}]->(y) RETURN id(x)"));
        let _ = d; // d stays isolated -> its own component
    }

    #[test]
    fn ppr_components_shortest_degree_against_real_engine() {
        let (engine, dir) = open_tmp("algo");
        demo_graph(&engine);
        let (a, b, c) = (node_id(&engine, "a"), node_id(&engine, "b"), node_id(&engine, "c"));

        // PPR around a: b and c get a score, a too (seed)
        let ppr = engine
            .personalized_pagerank(&[a], &PprOptions { algorithm: PprAlgorithm::ExactPowerIteration, ..Default::default() })
            .unwrap();
        assert!(ppr.scores.len() >= 2);
        let map: HashMap<u64, f64> = ppr.scores.iter().cloned().collect();
        assert!(map.contains_key(&b) && map.contains_key(&c));
        let norm = normalize_scores(&ppr.scores);
        assert!(norm.values().all(|t| (0.0..=1.0).contains(t)));

        // Components: {a,b,c} one, {d} another
        let comps = engine.connected_components(&ComponentOptions::default()).unwrap();
        assert_eq!(comps.len(), 4);
        let ca = comps[&a];
        assert_eq!(comps[&b], ca);
        assert_eq!(comps[&c], ca);
        assert_ne!(comps[&node_id(&engine, "d")], ca);

        // Shortest a->c: direct Edge (cost 1 hop) or via b (2 hops) — BFS: direct
        let sp = engine
            .shortest_path(a, c, &ShortestPathOptions { direction: Direction::Outgoing, ..Default::default() })
            .unwrap()
            .expect("path exists");
        assert_eq!(sp.nodes, vec![a, c]);
        assert_eq!(sp.total_cost, 1.0);
        // Dijkstra with weight: a->c directly = 5.0, a->b->c = 3.0 -> via b
        let spw = engine
            .shortest_path(
                a,
                c,
                &ShortestPathOptions { direction: Direction::Outgoing, weight_field: Some("weight".into()), ..Default::default() },
            )
            .unwrap()
            .unwrap();
        assert_eq!(spw.nodes, vec![a, b, c]);
        assert_eq!(spw.total_cost, 3.0);

        // Degree top-k
        let degs = engine.degrees(&[a, b, c], &overgraph::DegreeOptions { direction: Direction::Outgoing, ..Default::default() }).unwrap();
        assert_eq!(degs[&a], 2); // a->b, a->c
        assert_eq!(degs[&b], 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn temporal_and_vector_without_index_against_real_engine() {
        let (engine, dir) = open_tmp("tv");
        demo_graph(&engine);
        // Temporal: empty result for a nonsensical window, hits for a wide window
        let all = engine.find_nodes_by_time_range("P", 0, i64::MAX).unwrap();
        assert_eq!(all.len(), 3);
        let none = engine.find_nodes_by_time_range("P", i64::MAX - 1, i64::MAX).unwrap();
        assert!(none.is_empty());
        // Vector without index: manifest has no dense_vector config -> search fails
        let manifest = engine.manifest().unwrap();
        assert!(manifest.dense_vector.is_none());
        let req = VectorSearchRequest {
            mode: VectorSearchMode::Dense,
            dense_query: Some(vec![0.1, 0.2]),
            sparse_query: None,
            k: 5,
            label_filter: Some(NodeLabelFilter { labels: vec!["P".into()], mode: LabelMatchMode::Any }),
            ef_search: None,
            scope: None,
            dense_weight: None,
            sparse_weight: None,
            fusion_mode: None,
        };
        assert!(engine.vector_search(&req).is_err(), "without an index vector_search must return an error");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn request_json_and_score_color() {
        let r = AlgoRequest::Ppr { seeds: vec![1, 2], damping: 0.85, max_iterations: 20, label_filter: vec!["P".into()] };
        assert_eq!(r.endpoint(), "/analysis");
        let j = json::parse(&r.to_json()).unwrap();
        assert_eq!(j.get("algo").and_then(|v| v.as_str()), Some("ppr"));
        let v = AlgoRequest::Vector {
            mode: "hybrid".into(),
            dense: vec![0.5],
            sparse: vec![(3, 0.7)],
            k: 10,
            labels: vec![],
            scope_start: Some(1),
            scope_depth: 2,
            dense_weight: 0.6,
            sparse_weight: 0.4,
        };
        assert_eq!(v.endpoint(), "/vector");
        assert_eq!(score_color(0.0), "#fdfd96");
        assert_eq!(score_color(1.0), "#fa8072");
        assert_eq!(score_color(0.5), "#fcbf84");
        let n = normalize_scores(&[(1, 10.0), (2, 20.0), (3, 30.0)]);
        assert_eq!(n[&1], 0.0);
        assert_eq!(n[&3], 1.0);
    }
}
