//! Graph views (Plan Step 5): 2D canvas + Force-Layout (5.1: 3D/table follows).

#[cfg(target_arch = "wasm32")]
pub mod canvas;
#[cfg(target_arch = "wasm32")]
pub mod canvas3d;
pub mod diff;
pub mod gexf;
pub mod graph2d;
pub mod graph3d;
pub mod grid;
pub mod legend;
pub mod semantic;
pub mod style;
