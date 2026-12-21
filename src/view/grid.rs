//! Uniform spatial grid for overlap and hit queries (audit A2, round 31).
//!
//! Replaces the linear scans that became quadratic on large graphs: label overlap
//! (each label against all already placed ones), the node hit test on click (every node,
//! plus one style lookup per node) and the edge candidate search.
//!
//! Boxes are entered into every cell they touch; a query collects the indices of all cells
//! the query rectangle touches and returns them deduplicated.
//! The check for actual overlap stays with the caller — the grid only filters candidates.

/// Cell key (column, row).
pub type Cell = (i64, i64);

#[derive(Clone, Debug)]
pub struct Grid {
    cell: f64,
    cells: std::collections::HashMap<Cell, Vec<usize>>,
    len: usize,
}

impl Grid {
    /// `cell` is the edge length of a cell in world coordinates. Too small = many cells,
    /// too large = many candidates; 32–128 units are a good fit for this graph.
    pub fn new(cell: f64) -> Self {
        Self { cell: cell.max(1e-6), cells: std::collections::HashMap::new(), len: 0 }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn span(&self, a: f64, b: f64) -> (i64, i64) {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        ((lo / self.cell).floor() as i64, (hi / self.cell).floor() as i64)
    }

    /// Register box (x0, y0, x1, y1) under `idx`. Degenerate boxes (points) are allowed.
    pub fn insert(&mut self, idx: usize, x0: f64, y0: f64, x1: f64, y1: f64) {
        if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
            return;
        }
        let (cx0, cx1) = self.span(x0, x1);
        let (cy0, cy1) = self.span(y0, y1);
        for cx in cx0..=cx1 {
            for cy in cy0..=cy1 {
                self.cells.entry((cx, cy)).or_default().push(idx);
            }
        }
        self.len += 1;
    }

    /// All indices whose box touches the query rectangle — ascending, without duplicates.
    pub fn query(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<usize> {
        if self.cells.is_empty() {
            return Vec::new();
        }
        let (cx0, cx1) = self.span(x0, x1);
        let (cy0, cy1) = self.span(y0, y1);
        let mut out: Vec<usize> = Vec::new();
        for cx in cx0..=cx1 {
            for cy in cy0..=cy1 {
                if let Some(v) = self.cells.get(&(cx, cy)) {
                    out.extend_from_slice(v);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Two boxes (x, y, width, height) actually overlap.
pub fn boxes_overlap(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> bool {
    !(a.0 + a.2 <= b.0 || b.0 + b.2 <= a.0 || a.1 + a.3 <= b.1 || b.1 + b.3 <= a.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_overlapping_boxes() {
        let mut g = Grid::new(10.0);
        g.insert(0, 0.0, 0.0, 4.0, 4.0);
        g.insert(1, 100.0, 100.0, 104.0, 104.0);
        assert_eq!(g.query(1.0, 1.0, 2.0, 2.0), vec![0]);
        assert_eq!(g.query(101.0, 101.0, 102.0, 102.0), vec![1]);
        assert!(g.query(50.0, 50.0, 51.0, 51.0).is_empty());
        assert_eq!(g.len(), 2);
    }

    #[test]
    fn box_across_cells_is_found_from_every_cell() {
        let mut g = Grid::new(10.0);
        // box from x=5..x=35 spans four columns
        g.insert(7, 5.0, 5.0, 35.0, 8.0);
        for x in [6.0, 15.0, 25.0, 34.0] {
            assert_eq!(g.query(x, 6.0, x + 0.5, 6.5), vec![7], "x={x}");
        }
    }

    #[test]
    fn query_deduplicates_multi_cell_hits() {
        let mut g = Grid::new(10.0);
        g.insert(3, 0.0, 0.0, 50.0, 50.0);
        // query covers many cells containing the same box
        assert_eq!(g.query(0.0, 0.0, 50.0, 50.0), vec![3]);
    }

    #[test]
    fn ignores_non_finite_input() {
        let mut g = Grid::new(10.0);
        g.insert(0, f64::NAN, 0.0, 1.0, 1.0);
        assert!(g.is_empty());
    }

    #[test]
    fn overlap_test_is_strict() {
        assert!(boxes_overlap((0.0, 0.0, 10.0, 10.0), (5.0, 5.0, 10.0, 10.0)));
        // touching is not overlapping
        assert!(!boxes_overlap((0.0, 0.0, 10.0, 10.0), (10.0, 0.0, 10.0, 10.0)));
        assert!(!boxes_overlap((0.0, 0.0, 10.0, 10.0), (0.0, 10.0, 10.0, 10.0)));
    }
}
