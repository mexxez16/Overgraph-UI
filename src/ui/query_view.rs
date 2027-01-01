//! Query panel (Plan Step 4): editor with syntax highlighting + tabs, Run/Share,
//! result tabs (Data results / Summary), Cmd+K palette, Library, visual builder.

use crate::db::facade::DbHandle;
use crate::view::legend::legend_html;
use crate::query::{builder, highlight, library, params, runner};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

pub fn render(panel: &web_sys::Element) {
    let tr = |s: &str| crate::i18n::t(s);
    panel.set_inner_html(&format!(
        r#"<div id="query-panel" class="query-panel">
             <div id="graph-area" class="graph-area">
               <div class="graph-canvas-wrap">
                 <canvas id="graph-canvas" width="1200" height="700" class="graph-canvas"></canvas>
                 <canvas id="graph3d-canvas" width="1200" height="700" class="graph-canvas" hidden></canvas>
                 <canvas id="graph3d-labels" class="graph3d-labels" hidden></canvas>
                 <canvas id="graph-minimap" class="graph-minimap" width="180" height="120" title="{t_minimap}"></canvas>
                 <div id="graph-legend" class="graph-legend" hidden></div>
                 <div id="search-hits" class="search-hits" hidden></div>
                 <div id="edge-search-hits" class="search-hits" hidden></div>
                 <div id="node-popup" class="node-popup" hidden></div>
                 <div id="node-menu" class="node-popup node-menu" hidden></div>
                 <div id="graph-resize-b" class="graph-resize graph-resize-b" title="{t_drag_h}"></div>
                 <div id="graph-resize-r" class="graph-resize graph-resize-r" title="{t_drag_w}"></div>
                 <div id="graph-resize-c" class="graph-resize graph-resize-c" title="{t_drag_wh}"></div>
                 <button id="toolbar-show" class="btn graph-toolbar-show" title="{t_show_tb_title}">{t_show_tb}</button>
               </div>
               <div id="chain-list" class="chain-list" hidden></div>
               <div class="graph-toolbar" id="graph-toolbar">
                 <div class="tb-groups" id="tb-groups" title="{t_groups_title}">
                   <span class="tb-groups-label">{t_groups}</span>
                   <button class="btn tb-group-chip active" data-tb-group="view">{t_g_view}</button>
                   <button class="btn tb-group-chip active" data-tb-group="show">{t_g_show}</button>
                   <button class="btn tb-group-chip active" data-tb-group="chain">{t_g_chain}</button>
                   <button class="btn tb-group-chip active" data-tb-group="analysis">{t_g_analysis}</button>
                   <button class="btn tb-group-chip active" data-tb-group="edit">{t_g_edit}</button>
                   <!-- Increment 2.5: second toolbar switch in the groups row (more discoverable);
                        stays in sync with the VIEW row switch (set_toolbar_hidden). -->
                   <button id="toolbar-toggle-groups" class="btn tb-all" title="{t_tb_toggle_title}">{t_tb_off}</button>
                   <!-- Mode + Fullscreen: one unit on the right of the group row, no group of its own (F6) -->
                   <div class="tb-core" id="tb-core">
                     <button id="dim-toggle" class="btn btn-mode" title="{t_dim_title}">3D</button>
                     <button id="fs-toggle" class="btn btn-fs" title="{t_fs_title}">{t_fs}</button>
                   </div>
                 </div>
                 <div class="tb-group" data-group="view" data-label="{t_g_view}" title="{t_g_view}">
                   <button id="zoom-out-btn" data-tb="view" class="btn tb-all" title="{t_zoom_out}">−</button>
                   <span id="zoom-label" data-tb="view" class="conn-status tb-all">100%</span>
                   <button id="zoom-in-btn" data-tb="view" class="btn tb-all" title="{t_zoom_in}">+</button>
                   <button id="zoom-reset-btn" data-tb="view" class="btn tb-all" title="{t_zoom_reset}">1:1</button>
                   <button id="fit-btn" data-tb="view" class="btn tb-all" title="{t_fit_title}">{t_fit}</button>
                   <select id="layout-select" data-tb="view" class="db-url tb-all" title="{t_layout_title}">
                     <option value="0">{t_lay_spiral}</option>
                     <option value="1">{t_lay_force}</option>
                     <option value="2">{t_lay_hier}</option>
                   </select>
                   <button id="axes-toggle" data-tb="view" class="btn tb-all" title="{t_axes_title}">{t_axes_off}</button>
                   <button id="autorot-toggle" data-tb="view" class="btn tb-3d-only" title="{t_autorot_title}">{t_autorot_off}</button>
                   <button id="rot-reset" data-tb="view" class="btn tb-3d-only" title="{t_rot_reset_title}">{t_rot_reset}</button>
                   <button id="physics-toggle" data-tb="view" class="btn tb-all">{t_physics_off}</button>
                   <button id="edge-mode" data-tb="view" class="btn tb-all" title="{t_edge_mode_title}">{t_edges_only}</button>
                   <button id="toolbar-toggle" data-tb="view" class="btn tb-all" title="{t_tb_toggle_title}">{t_tb_off}</button>
                 </div>
                 <div class="tb-group" data-group="show" data-label="{t_g_show}" title="{t_g_show}">
                   <input id="graph-search" data-tb="show" class="db-url tb-all" placeholder="{t_search_ph}" title="{t_search_title}" />
                   <button id="legend-toggle" data-tb="show" class="btn tb-all" title="{t_legend_title}">{t_legend}</button>
                   <button id="edges-toggle" data-tb="show" class="btn tb-all" title="{t_edges_title}">{t_edges_on}</button>
                   <button id="node-labels-toggle" data-tb="show" class="btn tb-all" title="{t_node_labels_title}">{t_labels_on}</button>
                   <button id="edge-labels-toggle" data-tb="show" class="btn tb-all" title="{t_edge_labels_title}">{t_edge_labels_on}</button>
                   <button id="nodes-toggle" data-tb="show" class="btn tb-all" title="{t_nodes_title}">{t_nodes_on}</button>
                   <input id="max-nodes" data-tb="show" class="db-url tb-all" type="number" min="0" step="50" placeholder="{t_max_nodes_ph}" title="{t_max_nodes_title}" />
                   <select id="label-filter" data-tb="show" class="db-url tb-all" title="{t_label_filter_title}"></select>
                   <button id="label-filter-toggle" data-tb="show" class="btn tb-all" title="{t_label_filter_toggle_title}">{t_label_hide}</button>
                   <input id="edge-search" data-tb="show" class="db-url tb-all" placeholder="{t_edge_search_ph}" title="{t_edge_search_title}" />
                 </div>
                 <div class="tb-group" data-group="chain" data-label="{t_g_chain}" title="{t_g_chain}">
                   <select id="chain-dir" data-tb="chain" class="db-url tb-all" title="{t_chain_dir_title}">
                     <option value="out">{t_dir_out}</option>
                     <option value="in">{t_dir_in}</option>
                     <option value="both">{t_dir_both}</option>
                   </select>
                   <input id="chain-pattern" data-tb="chain" class="db-url tb-all" placeholder="{t_chain_ph}" title="{t_chain_pat_title}" />
                   <button id="chain-search" data-tb="chain" class="btn tb-all" title="{t_chain_search_title}">{t_chain_search}</button>
                   <select id="chain-hits" data-tb="chain" class="db-url tb-all" title="{t_chain_hits_title}" hidden></select>
                   <button id="chain-toggle" data-tb="chain" class="btn tb-all" title="{t_chain_mode_title}">{t_chain_off}</button>
                 </div>
                 <div class="tb-group" data-group="analysis" data-label="{t_g_analysis}" title="{t_g_analysis}">
                   <button id="isolate-toggle" data-tb="analysis" class="btn tb-all" title="{t_isolate_title}">{t_isolate_off}</button>
                   <button id="agg-toggle" data-tb="analysis" class="btn tb-all" title="{t_agg_title}">{t_agg_off}</button>
                   <button id="merge-toggle" data-tb="analysis" class="btn tb-all" title="{t_merge_title}">{t_merge_off}</button>
                   <select id="expand-hops" data-tb="analysis" class="db-url tb-all" title="{t_expand_title}">
                     <option value="1">{t_expand_1}</option>
                     <option value="2">{t_expand_2}</option>
                     <option value="3">{t_expand_3}</option>
                   </select>
                   <button id="expand-btn" data-tb="analysis" class="btn tb-all" title="{t_expand_btn_title}">{t_expand_btn}</button>
                   <select id="algo-quick" data-tb="analysis" class="db-url tb-all" title="{t_algo_quick_title}">
                     <option value="ppr">PPR</option>
                     <option value="components">{t_opt_components}</option>
                     <option value="shortest">{t_opt_shortest}</option>
                     <option value="topk">Top-K</option>
                   </select>
                   <button id="algo-quick-run" data-tb="analysis" class="btn tb-all" title="{t_algo_quick_run_title}">{t_algo_quick_run}</button>
                 </div>
                 <div class="tb-group" data-group="edit" data-label="{t_g_edit}" title="{t_g_edit}">
                   <button id="edit-mode-btn" data-tb="edit" class="btn tb-all">{t_edit_mode}</button>
                   <input id="edit-node-label" data-tb="edit" class="db-url tb-all" placeholder="{t_node_label_ph}" />
                   <input id="edit-node-key" data-tb="edit" class="db-url tb-all" placeholder="{t_node_key_ph}" />
                   <button id="add-node-btn" data-tb="edit" class="btn tb-all">{t_add_node}</button>
                   <input id="edit-edge-label" data-tb="edit" class="db-url tb-all" placeholder="{t_edge_type_ph}" />
                   <button id="add-edge-btn" data-tb="edit" class="btn tb-all">{t_add_edge}</button>
                   <button id="edge-src-btn" data-tb="edit" class="btn tb-2d-only" hidden>{t_pick_src}</button>
                   <button id="edge-dst-btn" data-tb="edit" class="btn tb-2d-only" hidden>{t_pick_dst}</button>
                   <button id="undo-btn" data-tb="edit" class="btn tb-all">{t_undo}</button>
                   <button id="redo-btn" data-tb="edit" class="btn tb-all" title="{t_redo_title}">{t_redo}</button>
                   <button id="del-btn" data-tb="edit" class="btn tb-all" title="{t_del_title}">{t_del}</button>
                   <span id="edit-status" data-tb="edit" class="conn-status tb-all"></span>
                   <button id="gate-toggle" data-tb="edit" class="btn tb-all" title="{t_gate_title}">{t_gate_ro}</button>
                 </div>
                 <div class="tb-status">
                   <span id="graph-hint" class="conn-status tb-all">{t_hint}</span>
                   <span id="fps-badge" class="conn-status tb-2d-only"></span>
                   <span id="graph-counts" class="conn-status tb-all"></span>
                   <span id="badge-visible" class="badge tb-all" title="{t_badge_visible}"></span>
                   <span id="badge-lod" class="badge tb-all" title="{t_badge_lod}"></span>
                   <span id="badge-layout" class="badge tb-2d-only" title="{t_badge_layout}"></span>
                   <span id="badge-sel" class="badge tb-all" title="{t_badge_sel}"></span>
                   <span id="badge-focus" class="badge tb-all" title="{t_badge_focus}"></span>
                   <span id="badge-path" class="badge tb-all" title="{t_badge_path}"></span>
                   <span id="badge-view" class="badge tb-all" title="{t_badge_view}"></span>
                   <span id="badge-gate" class="badge tb-all" title="{t_badge_gate}"></span>
                   <span id="badge-frame" class="badge tb-2d-only" title="{t_badge_frame}"></span>
                 </div>
               </div>
               </div>
             </div>
             <div id="editor-area">
             <div class="editor-tabs">
               <button class="tab active" data-tab="query">{t_tab_query}</button>
               <button class="tab" data-tab="params">{t_tab_params}</button>
               <button class="tab" data-tab="style">{t_tab_style}</button>
               <button class="tab" data-tab="library" id="tab-library" title="{t_tab_lib}">{t_tab_library}</button>
               <span class="editor-db-row"><label for="query-db-select">DB:</label>
                 <select id="query-db-select" class="db-url" title="{t_db_select}"></select>
               </span>
               <button class="tab tab-toggle" id="editor-collapse" aria-expanded="true" title="{t_collapse}">{t_tab_editor}</button>
             </div>
             <div id="pane-query" class="pane">
               <div class="editor-wrap">
                 <pre id="editor-hl" class="editor-hl" aria-hidden="true"></pre>
                 <textarea id="editor" class="editor" spellcheck="false"
                   placeholder="{t_editor_ph}"></textarea>
                 <div id="slash-picker" class="slash-picker" hidden></div>
               </div>
             </div>
             <div id="pane-params" class="pane" hidden>
               <div id="param-rows"></div>
               <button id="param-add" class="btn">+ Parameter</button>
             </div>
             <div id="pane-style" class="pane" hidden>
               <div id="style-editor"></div>
             </div>
             <div id="pane-library" class="pane" hidden>
               <div id="lib-pane-content"></div>
             </div>
             <div class="editor-actions">
               <button id="run-btn" class="btn btn-primary">{t_btn_run}</button>
               <button id="run-cancel" class="btn" title="{t_cancel_title}">{t_cancel}</button>
               <button id="share-btn" class="btn">{t_btn_share}</button>
               <input id="col-name" class="db-url" placeholder="{t_col_ph}" />
               <button id="save-btn" class="btn">{t_btn_save}</button>
               <span id="run-status" class="conn-status"></span>
             </div>
             </div>
             <div id="editor-resize" title="{t_editor_resize}"></div>
             <div id="split-divider" hidden title="{t_split}"></div>
             <div id="result-area">
             <div class="result-head">
               <div class="result-tabs">
                 <button class="tab active" data-rtab="data">{t_rtab_data}</button>
                 <button class="tab" data-rtab="selection">{t_sel_tab}</button>
                 <button class="tab" data-rtab="summary">{t_rtab_summary}</button>
                 <button class="tab" data-rtab="analysis" title="{t_analysis_title}">{t_g_analysis}</button>
               </div>
               <button id="results-toggle" class="btn" title="{t_results_toggle}">{t_results_open}</button>
             </div>
             <div id="results-body" hidden>
             <div id="results" class="results"></div>
             <div id="results-selection" class="results" hidden></div>
             <div id="summary" class="results" hidden></div>
             <div id="results-analysis" class="results" hidden></div>
             <div class="editor-actions">
               <button id="copy-btn" class="btn">{t_btn_copy}</button>
               <button id="download-btn" class="btn">{t_btn_download}</button>
               <button id="pin-btn" class="btn">{t_btn_pin}</button>
               <button id="compare-btn" class="btn">{t_btn_compare}</button>
               <span id="pin-status" class="conn-status"></span>
             </div>
             <details class="builder">
               <summary>{t_builder}</summary>
               <input id="b-label" class="db-url" placeholder="{t_b_label}" />
               <input id="b-prop" class="db-url" placeholder="{t_b_prop}" />
               <input id="b-value" class="db-url" placeholder="{t_b_value}" />
               <input id="b-limit" class="db-url" placeholder="{t_ph_limit}" value="100" />
               <button id="b-go" class="btn">{t_b_go}</button>
             </details>
             <details class="library">
               <summary>{t_lib_summary}</summary>
               <div id="lib-list"></div>
             </details>
             <details class="library">
               <summary>{t_gexf}</summary>
               <p class="hint">{t_gexf_hint}</p>
               <input id="gexf-file" type="file" accept=".gexf,.xml" />
               <span id="gexf-status" class="conn-status"></span>
             </details>
             </div>
             </div>
           </div>
           <div id="edit-dialog" class="edit-dialog" hidden></div>
           <div id="palette" class="palette" hidden>
             <input id="palette-input" class="db-url" placeholder="{t_palette_ph}" />
             <div id="palette-list"></div>
           </div>"#,
        t_minimap = tr("Overview: click centers the view"),
        t_drag_h = tr("Drag height"),
        t_drag_w = tr("Drag width"),
        t_drag_wh = tr("Drag width+height"),
        t_show_tb_title = tr("Show the Toolbar again"),
        t_show_tb = tr("Toolbar on"),
        t_groups_title = tr("Show/hide groups: fewer buttons, same function"),
        t_groups = tr("Groups:"),
        t_g_view = tr("View"),
        t_g_show = tr("Show"),
        t_g_chain = tr("Chain"),
        t_g_analysis = tr("Analysis"),
        t_g_edit = tr("Edit"),
        t_dim_title = tr("Switch between 2D and 3D"),
        t_zoom_reset = tr("Reset view (2D: zoom/pan; 3D: zoom/rotation)"),
        t_fit_title = tr("Fit: zoom the Layout so everything fits into view"),
        t_fit = tr("Fit"),
        t_layout_title = tr("Layout: spiral (static), force (simulation) or hierarchical (for DAGs)"),
        t_lay_spiral = tr("Layout: Spiral"),
        t_lay_force = tr("Layout: Force"),
        t_lay_hier = tr("Layout: Hierarchical"),
        t_search_ph = tr("Search nodes (Enter jumps) …"),
        t_search_title = tr("Search in key and label; Enter jumps to the next hit"),
        t_legend_title = tr("Legend: colors per label/edge type, click hides"),
        t_legend = tr("Legend"),
        t_edges_title = tr("Show/hide Edges (2D: draw layer; 3D: GL lines)"),
        t_edges_on = tr("Edges: on"),
        t_chain_ph = tr("Chain: type1 > type2"),
        t_chain_pat_title = tr("Pattern search: Edge types separated with > (case-insensitive)"),
        t_chain_search_title = tr("Search chains with this edge-type sequence in the loaded graph (max. 20 hits)"),
        t_chain_search = tr("Search chains"),
        t_chain_hits_title = tr("Found chains"),
        t_chain_mode_title = tr("Chain mode: highlight the path between two nodes (rest dimmed, hop numbers, hop list)"),
        t_chain_off = tr("Chain: off"),
        t_node_labels_title = tr("Show/hide node labels (2D; independent of the per-type filter in the Legend)"),
        t_labels_on = tr("Labels: on"),
        t_edge_labels_title = tr("Show/hide edge labels (2D; appear from 180% zoom)"),
        t_edge_labels_on = tr("Edge labels: on"),
        t_nodes_title = tr("Show/hide all nodes (edges between hidden nodes disappear too)"),
        t_nodes_on = tr("Nodes: on"),
        t_max_nodes_ph = tr("Max. Nodes"),
        t_max_nodes_title = tr("Draw at most this many nodes of the loaded graph (first N in load order, 0/empty = all)"),
        t_label_filter_title = tr("Label filter: pick a node label of the loaded graph"),
        t_label_filter_toggle_title = tr("Hide/show the picked label (same filter as the Legend)"),
        t_label_hide = tr("Label: hide"),
        t_edge_search_ph = tr("Search edges (type)"),
        t_edge_search_title = tr("Search edge types in the loaded graph — click a hit to jump to the edge"),
        t_expand_btn = tr("Expand"),
        t_expand_btn_title = tr("Expand the selected node by the chosen hops (same as double-click on the node)"),
        t_algo_quick_title = tr("Analysis quick-access: pick an algorithm (runs on the Analysis page)"),
        t_algo_quick_run = tr("Analyse →"),
        t_algo_quick_run_title = tr("Open the Analysis page and run the chosen algorithm"),
        t_redo = tr("Redo"),
        t_redo_title = tr("Re-apply the last undone edit"),
        t_del = tr("Delete"),
        t_del_title = tr("Delete the selected node or edge (with undo)"),
        t_chain_dir_title = tr("Chain direction for the pattern search"),
        t_dir_out = tr("Direction: out"),
        t_dir_in = tr("Direction: in"),
        t_dir_both = tr("Direction: both"),
        t_axes_title = tr("Show/hide axes (2D: x/y at the origin; 3D: x/y/z axes)"),
        t_axes_off = tr("Axes: off"),
        t_isolate_title = tr("Isolate: draw only the neighbourhood of the selected node (instead of dimming the rest)"),
        t_isolate_off = tr("Isolate: off"),
        t_autorot_title = tr("Auto-rotation of the 3D view on/off (Default: off)"),
        t_autorot_off = tr("Auto-Rot: off"),
        t_rot_reset_title = tr("Reset the 3D view rotation"),
        t_rot_reset = tr("Reset rot."),
        t_agg_title = tr("Aggregate by label: one meta-node per label, edges combined"),
        t_agg_off = tr("Aggregate: off"),
        t_merge_title = tr("Merge: union new query results with the existing graph via the IDs (positions are kept)"),
        t_merge_off = tr("Merge: off"),
        t_expand_title = tr("Double-click on a node loads this many hop levels of the neighbourhood from the DB"),
        t_expand_1 = tr("Expand: 1 Hop"),
        t_expand_2 = tr("Expand: 2 Hops"),
        t_expand_3 = tr("Expand: 3 Hops"),
        t_fs_title = tr("Graph fullscreen"),
        t_fs = tr("Fullscreen"),
        t_tb_toggle_title = tr("Show/hide the Toolbar"),
        t_tb_off = tr("Toolbar off"),
        t_physics_off = tr("Physics: off"),
        t_edge_mode_title = tr("Select Edges only (click hits only Edges, 2D and 3D)"),
        t_edges_only = tr("Edges only"),
        t_edit_mode = tr("Edit"),
        t_node_label_ph = tr("Label"),
        t_node_key_ph = tr("elementKey (auto)"),
        t_add_node = tr("+ Node"),
        t_undo = tr("Undo"),
        t_gate_ro = tr("Gate: read-only"),
        t_edge_type_ph = tr("Edge type"),
        t_add_edge = tr("+ Edge"),
        t_pick_src = tr("Choose source"),
        t_pick_dst = tr("Choose target"),
        t_hint = tr("Zoom: mouse wheel or +/− · Pan: Ctrl+drag · Click: Node/Edge"),
        t_badge_visible = tr("visible / total nodes in the viewport"),
        t_badge_lod = tr("LOD level by node count"),
        t_badge_layout = tr("active Layout"),
        t_badge_sel = tr("current selection"),
        t_badge_focus = tr("Focus: only the neighbourhood of a node is fully visible"),
        t_badge_path = tr("highlighted shortest path between two nodes"),
        t_badge_view = tr("view state: pinned nodes and label aggregation"),
        t_badge_gate = tr("Gate: read-only blocks mutations"),
        t_badge_frame = tr("smoothed render time"),
        t_gate_title = tr("Toggle the Gate: read-only blocks mutations, off allows writing (with confirmation)"),
        t_editor_resize = tr("Drag editor height"),
        t_tab_lib = tr("Query Library in the tab (quick access)"),
        t_collapse = tr("Expand/collapse the editor"),
        t_db_select = tr("Choose project/database (Sidecar root)"),
        t_editor_ph = tr("MATCH (n:Person) RETURN n LIMIT 100 — or / for the Query Library"),
        t_cancel_title = tr("Discard the running query: the result will no longer be shown"),
        t_cancel = tr("Cancel"),
        t_zoom_out = tr("Zoom out"),
        t_zoom_in = tr("Zoom in"),
        t_opt_components = tr("Components"),
        t_opt_shortest = tr("Shortest"),
        t_tab_query = tr("Query"),
        t_tab_params = tr("Parameters"),
        t_tab_style = tr("Style"),
        t_tab_library = tr("Query Library"),
        t_tab_editor = tr("Editor ▾"),
        t_btn_run = tr("Run query"),
        t_btn_share = tr("Share query"),
        t_btn_save = tr("Save"),
        t_rtab_data = tr("Standard"),
        t_rtab_summary = tr("Summary"),
        t_results_open = tr("Results ▸"),
        t_btn_copy = tr("Copy all"),
        t_btn_download = tr("Download CSV"),
        t_btn_pin = tr("Pin result"),
        t_btn_compare = tr("Compare"),
        t_ph_limit = tr("Limit"),
        t_col_ph = tr("Collection name"),
        t_split = tr("Drag to split"),
        t_sel_tab = tr("Selection"),
        t_analysis_title = tr("Query metrics and graph statistics"),
        t_results_toggle = tr("Show/hide results"),
        t_builder = tr("Visual query builder"),
        t_b_label = tr("Label, e.g. Person"),
        t_b_prop = tr("Property, e.g. name"),
        t_b_value = tr("Value"),
        t_b_go = tr("Build query"),
        t_lib_summary = tr("Library / History"),
        t_gexf = tr("Import GEXF"),
        t_gexf_hint = tr("Load a GEXF file (e.g. from Gephi) — nodes, edges, positions and categories are imported."),
        t_palette_ph = tr("Command or auto-complete …"),
    ));
    wire();
}


fn each_node(list: web_sys::NodeList, mut f: impl FnMut(web_sys::Element)) {
    for i in 0..list.length() {
        if let Some(item) = list.item(i) {
            f(item.unchecked_into::<web_sys::Element>());
        }
    }
}

fn el(id: &str) -> Option<web_sys::HtmlElement> {
    document().get_element_by_id(id).map(|e| e.unchecked_into::<web_sys::HtmlElement>())
}

type PinnedTable = (Vec<String>, Vec<Vec<String>>);
const CSV_FILENAME: &str = "results.csv";

thread_local! {
    static LAST_RESULT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static LAST_RUN: std::cell::RefCell<Option<runner::RunResult>> = const { std::cell::RefCell::new(None) };
    static PINNED: std::cell::RefCell<Option<PinnedTable>> = const { std::cell::RefCell::new(None) };
    static WANT_3D: std::cell::RefCell<bool> = const { std::cell::RefCell::new(false) };
}

fn document() -> web_sys::Document {
    web_sys::window().expect("no window").document().expect("no document")
}

fn active_handle() -> Option<DbHandle> {
    crate::ui::SESSION.with(|s| s.borrow().active().cloned())
}

fn read_params() -> Vec<(String, String)> {
    let doc = document();
    let mut out = Vec::new();
    if let Some(rows) = doc.get_element_by_id("param-rows") {
        if let Ok(inputs) = rows.query_selector_all("input") {
            let mut vals: Vec<String> = Vec::new();
            for i in 0..inputs.length() {
                if let Some(inp) = inputs.item(i) {
                    vals.push(
                        inp.unchecked_into::<web_sys::HtmlInputElement>().value(),
                    );
                }
            }
            for pair in vals.chunks(2) {
                if !pair[0].is_empty() {
                    out.push((pair[0].clone(), pair.get(1).cloned().unwrap_or_default()));
                }
            }
        }
    }
    out
}

fn current_query() -> String {
    document()
        .get_element_by_id("editor")
        .map(|e| e.unchecked_into::<web_sys::HtmlTextAreaElement>().value())
        .unwrap_or_default()
}

fn set_editor_value(v: &str) {
    let doc = document();
    if let Some(ta) = doc
        .get_element_by_id("editor")
        .and_then(|e| e.dyn_into::<web_sys::HtmlTextAreaElement>().ok())
    {
        ta.set_value(v);
        sync_highlight();
    }
}

/// Current editor content (public: the language switch carries it across the re-render).
pub fn editor_text() -> String {
    current_query()
}

/// Replace the editor content (public wrapper for the language-switch re-render).
pub fn set_editor_text_pub(v: &str) {
    set_editor_value(v);
}

/// Read key safely via Reflect — Synthetic Events from browser extensions can deliver
/// key=undefined; web_sys KeyboardEvent::key() then crashes in passStringToWasm0 (Uncaught TypeError).
fn key_of(e: &web_sys::KeyboardEvent) -> String {
    js_sys::Reflect::get(e.as_ref(), &JsValue::from_str("key"))
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default()
}

fn sel_value(id: &str) -> String {
    document()
        .get_element_by_id(id)
        .map(|e| js_sys::Reflect::get(&e, &JsValue::from_str("value")).ok().and_then(|v| v.as_string()).unwrap_or_default())
        .unwrap_or_default()
}

/// "/"-Picker (UX round 2, point 10): Editor text starts with "/" -> show Library hits.
fn update_slash_picker() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(p) = el("slash-picker") else { return };
    let cur = current_query();
    if !cur.starts_with('/') {
        p.set_hidden(true);
        return;
    }
    let filter = cur[1..].to_lowercase();
    let items = crate::ui::library_view::items_for_picker();
    let hits: Vec<(String, String)> = items
        .into_iter()
        .filter(|(name, gql)| {
            filter.is_empty()
                || name.to_lowercase().contains(&filter)
                || gql.to_lowercase().contains(&filter)
        })
        .take(12)
        .collect();
    if hits.is_empty() {
        p.set_inner_html(&format!("<div class=\"hint\">{}</div>", tr("no hits — create it in the Query Library")));
    } else {
        let mut html = String::new();
        for (i, (name, gql)) in hits.iter().enumerate() {
            let g = html_escape(gql).replace('"', "&quot;");
            html.push_str(&format!(
                "<div class=\"slash-item{}\" data-idx=\"{i}\" data-gql=\"{g}\"><strong>{}</strong> <span class=\"hint\">{}</span></div>",
                if i == 0 { " active" } else { "" },
                html_escape(name),
                if gql.len() > 80 { format!("{}…", &gql[..80]) } else { gql.clone() }
            ));
        }
        p.set_inner_html(&html);
    }
    p.set_hidden(false);
}

// The database whose graph is on the canvas. A tab switch or a newly opened database changes
// the active database — without this marker the canvas kept the picture of the previous one
// (or none at all, when the editor was not empty), which read as "the tab does not work".
thread_local! {
    static VIEWED_DB: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Shows the data of the active database: runs the query from the editor, or a relationship
/// query when the editor is empty. Runs only when the canvas does not already show this
/// database — an expensive query is not re-fired on every tab click.
pub fn show_active_db() {
    let Some(handle) = active_handle() else { return };
    let id = format!("{}|{}", handle.base_url, handle.db_key);
    let seen = VIEWED_DB.with(|v| v.borrow().clone());
    if seen == id && crate::view::canvas::graph_counts().0 > 0 {
        return;
    }
    VIEWED_DB.with(|v| *v.borrow_mut() = id);
    if current_query().trim().is_empty() {
        // Relationship query as Default — otherwise you only see Nodes, no Edges (Round 4)
        set_editor_value("MATCH (n)-[e]->(m) RETURN n, e, m LIMIT 200");
    }
    do_run();
}

/// Refill the DB select in the query area (GET /projects): the databases of this Sidecar,
/// with the one of the active tab selected. Picking another one opens it in a new tab.
pub fn refresh_db_select() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(sel) = document().get_element_by_id("query-db-select") else { return };
    let Some(h) = active_handle() else {
        sel.set_inner_html(&format!("<option value=\"\">({})</option>", tr("not connected")));
        return;
    };
    let base = h.base_url.clone();
    let current = h.db_key.clone();
    spawn_local(async move {
        match crate::db::client::get_projects(&base).await {
            Ok(body) => {
                let Ok(j) = crate::query::json::parse(&body) else { return };
                let mut opts = String::new();
                let nodes: Vec<crate::query::json::Json> = j
                    .get("nodes")
                    .and_then(|v| v.as_arr())
                    .map(|l| l.iter().filter(|n| n.get("kind").and_then(|v| v.as_str()) == Some("db")).cloned().collect())
                    .unwrap_or_default();
                {
                    for d in &nodes {
                        let key = d.get("key").and_then(|v| v.as_str()).unwrap_or("");
                        if key.is_empty() {
                            continue;
                        }
                        let selected = if key == current { " selected" } else { "" };
                        opts.push_str(&format!(
                            "<option value=\"{}\"{selected}>{}</option>",
                            crate::db::client::json_escape(key).replace('"', "&quot;"),
                            crate::view::style::esc_html(key)
                        ));
                    }
                }
                if opts.is_empty() {
                    opts = format!("<option value=\"\">({})</option>", tr("no DBs"));
                }
                sel.set_inner_html(&opts);
            }
            Err(_) => {
                sel.set_inner_html(&format!("<option value=\"\">({})</option>", tr("Error")));
            }
        }
    });
}

fn sync_highlight() {
    let doc = document();
    let ta = doc.get_element_by_id("editor").unwrap().unchecked_into::<web_sys::HtmlTextAreaElement>();
    if let Some(hl) = doc.get_element_by_id("editor-hl") {
        hl.set_inner_html(&format!("{}<br>", highlight::highlight_html(&ta.value())));
        hl.set_scroll_top(ta.scroll_top());
        hl.set_scroll_left(ta.scroll_left());
    }
}

thread_local! {
    /// Active tab in the Library pane (N13): 0 = History, 1 = Collections.
    static LIB_TAB: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Status of the GEXF import (N12).
fn set_gexf_status(text: &str) {
    if let Some(el) = document().get_element_by_id("gexf-status") {
        el.set_text_content(Some(text));
    }
    set_status(text);
}

/// Set the status line from outside (e.g. frame selection in the Canvas).
pub fn set_status_pub(text: &str) {
    set_status(text);
}

fn set_status(text: &str) {
    if let Some(el) = document().get_element_by_id("run-status") {
        el.set_text_content(Some(text));
    }
}

/// Show the correct result pane (UX round 2, point 5.4).
fn show_rtab(name: &str) {
    // Open the results area when a tab is chosen
    if let Some(b) = el("results-body") {
        if b.hidden() {
            b.set_hidden(false);
            if let Some(t) = el("results-toggle") {
                t.set_text_content(Some(crate::i18n::t("Results ▾").as_str()));
            }
        }
    }
    if let Some(e) = el("results") { e.set_hidden(name != "data"); }
    if let Some(e) = el("results-selection") { e.set_hidden(name != "selection"); }
    if let Some(e) = el("summary") { e.set_hidden(name != "summary"); }
    if let Some(e) = el("results-analysis") { e.set_hidden(name != "analysis"); }
    if name == "analysis" {
        render_analysis();
    }
    // Round 31 (A18): re-render when opening the selection tab — the multi-selection may
    // have changed while the tab was hidden (then it was not rendered).
    if name == "selection" {
        render_selection_pub();
    }
}

/// Analyse tab (Round 15): metrics of the last run + graph statistics.
/// The full algorithms (PageRank, communities, vector search …) live on their own
/// "Analyse" page in the sidebar — here only what the query delivered is shown.
fn render_analysis() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(box_el) = el("results-analysis") else { return };
    let (nodes, edges) = crate::view::canvas::graph_counts();
    let mut html = String::new();
    match last_run() {
        None => {
            html.push_str(&format!("<p class=\"hint\">{}</p>", tr("No query run yet — press \"Run query\".")));
        }
        Some(r) => {
            let st = r.stats.clone();
            html.push_str(&format!("<table class=\"result-table\"><thead><tr><th>{}</th><th>{}</th></tr></thead><tbody>", tr("Metric"), tr("Value")));
            let row = |k: &str, v: String| format!("<tr><td>{}</td><td>{v}</td></tr>", html_escape(k));
            html.push_str(&row(&tr("Status"), if r.ok { "ok".into() } else { tr("Error") }));
            html.push_str(&row(&tr("Runtime (UI)"), format!("{:.1} ms", r.ms)));
            if let Some(t) = &st {
                if let Some(us) = t.elapsed_us {
                    html.push_str(&row(&tr("Runtime (Engine)"), format!("{:.2} ms", us as f64 / 1000.0)));
                }
                html.push_str(&row(&tr("Hits (matched)"), t.rows_matched.to_string()));
                html.push_str(&row(&tr("after filter"), t.rows_after_filter.to_string()));
                html.push_str(&row("DB-Hits", t.db_hits.to_string()));
            }
            html.push_str(&row(&tr("rows returned"), r.rows_returned.to_string()));
            html.push_str(&row(&tr("Columns"), r.columns.len().to_string()));
            html.push_str("</tbody></table>");
            if let Some(t) = &st {
                if !t.warnings.is_empty() {
                    html.push_str(&format!("<div class=\"hint\"><strong>{}</strong><ul>", tr("Warnings")));
                    for w in &t.warnings {
                        html.push_str(&format!("<li>{}</li>", html_escape(w)));
                    }
                    html.push_str("</ul></div>");
                }
            }
        }
    }
    html.push_str(&format!(
        "<table class=\"result-table\"><thead><tr><th>{graph}</th><th>{value}</th></tr></thead><tbody>\
         <tr><td>{n_label}</td><td>{nodes}</td></tr><tr><td>{e_label}</td><td>{edges}</td></tr></tbody></table>",
        graph = tr("Graph"),
        value = tr("Value"),
        n_label = tr("Nodes"),
        e_label = tr("Edges"),
    ));
    html.push_str(&format!("<div class=\"editor-actions\"><button id=\"analysis-goto\" class=\"btn\">{}</button></div>", tr("Open algorithms")));
    box_el.set_inner_html(&html);
    if let Some(b) = el("analysis-goto") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::MouseEvent| {
            crate::ui::pages::show_page("analysis");
        }) as Box<dyn FnMut(_)>);
        b.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
}

/// Apply the Physics Default from the Settings (point 5.3: OFF by default) + button label.
fn apply_physics_default() {
    let tr = |s: &str| crate::i18n::t(s);
    let s = crate::appearance::web::load();
    crate::view::canvas::set_running(s.physics_default);
    if let Some(b) = el("physics-toggle") {
        b.set_text_content(Some(&if s.physics_default { tr("Physics: on") } else { tr("Physics: off") }));
    }
}

/// Mirror the Edge/axis labels from the active mode (Round 8: independent buttons per mode).
/// Adjust the toggle texts to the current state (also called from the context menu).
pub fn sync_mode_toggles() {
    let tr = |s: &str| crate::i18n::t(s);
    let d = DIM.with(|d| d.get());
    if let Some(b) = el("edges-toggle") {
        let on = if d == 3 { crate::view::canvas3d::edges3d_visible() } else { crate::view::canvas::edges_visible() };
        // Round 31 (A14): counter in the toggle — without the Legend you can see how many Edges are attached
        let total = crate::view::canvas::edge_total();
        b.set_text_content(Some(&format!("{}: {} · {total}", tr("Edges"), if on { tr("on") } else { tr("off") })));
    }
    if let Some(b) = el("nodes-toggle") {
        // Toolbar review: Nodes on/off in SHOW (global draw filter)
        let on = crate::view::canvas::nodes_visible();
        b.set_text_content(Some(&format!("{}: {}", tr("Nodes"), if on { tr("on") } else { tr("off") })));
    }
    if let Some(b) = el("chain-toggle") {
        let on = crate::view::canvas::chain_on();
        b.set_text_content(Some(&if on { tr("Chain: on") } else { tr("Chain: off") }));
    }
    if let Some(b) = el("node-labels-toggle") {
        let on = crate::view::canvas::node_labels_visible();
        b.set_text_content(Some(&if on { tr("Labels: on") } else { tr("Labels: off") }));
    }
    if let Some(b) = el("edge-labels-toggle") {
        let on = crate::view::canvas::edge_labels_visible();
        b.set_text_content(Some(&if on { tr("Edge labels: on") } else { tr("Edge labels: off") }));
    }
    if let Some(b) = el("axes-toggle") {
        let on = if d == 3 { crate::view::canvas3d::axes3d_visible() } else { crate::view::canvas::axes_visible() };
        b.set_text_content(Some(&if on { tr("Axes: on") } else { tr("Axes: off") }));
    }
    if let Some(b) = el("isolate-toggle") {
        let on = crate::view::canvas::isolate_on();
        b.set_text_content(Some(&if on { tr("Isolate: on") } else { tr("Isolate: off") }));
    }
    if let Some(b) = el("merge-toggle") {
        let on = crate::view::canvas::merge_on();
        b.set_text_content(Some(&if on { tr("Merge: on") } else { tr("Merge: off") }));
    }
}

fn update_zoom_label() {
    if let Some(l) = el("zoom-label") {
        // Label shows the zoom of the active mode (2D or 3D)
        let z = if DIM.with(|d| d.get()) == 3 {
            crate::view::canvas3d::zoom3d_level()
        } else {
            crate::view::canvas::zoom_level()
        };
        l.set_text_content(Some(&format!("{:.0}%", z * 100.0)));
    }
}

/// Zoom affects the currently visible Canvas (2D or 3D).
fn zoom_active(f: f64) {
    if DIM.with(|d| d.get()) == 3 {
        crate::view::canvas3d::zoom3d_by(f);
    } else {
        crate::view::canvas::zoom_by(f);
    }
}

fn reset_active() {
    if DIM.with(|d| d.get()) == 3 {
        crate::view::canvas3d::reset3d();
    } else {
        crate::view::canvas::reset_view();
    }
}

/// "Fit": set zoom/pan of the active mode so the whole graph is visible (Round 12).
fn fit_active() {
    if DIM.with(|d| d.get()) == 3 {
        crate::view::canvas3d::fit3d();
    } else {
        crate::view::canvas::fit_view();
    }
}

thread_local! {
    static DIM: std::cell::Cell<u8> = const { std::cell::Cell::new(2) };
}

/// 2D/3D switcher in the Graph Canvas (point 5: 3D directly in the Canvas via a toggle).
/// Also switches the Toolbar class (mode-2d/mode-3d on #graph-area) — clear 2D/3D separation.
pub fn set_dim(dim: u8) {
    let tr = |s: &str| crate::i18n::t(s);
    DIM.with(|d| d.set(dim));
    let canvas2d = el("graph-canvas");
    let canvas3d = el("graph3d-canvas");
    if let (Some(c2), Some(c3)) = (canvas2d, canvas3d) {
        c2.set_hidden(dim == 3);
        c3.set_hidden(dim == 2);
    }
    // F4: the label overlay belongs to the 3D view — it appears and disappears with it
    if let Some(labels) = el("graph3d-labels") {
        labels.set_hidden(dim == 2);
    }
    if let Some(b) = el("dim-toggle") {
        b.set_text_content(Some(if dim == 3 { "2D" } else { "3D" }));
    }
    // Toolbar mode: class on #graph-area (mode-2d/3d) AND on the toolbar (graph-toolbar-2d/3d)
    if let Some(area) = el("graph-area") {
        let cl = area.class_list();
        if dim == 3 {
            cl.add_1("mode-3d").ok();
            cl.remove_1("mode-2d").ok();
        } else {
            cl.add_1("mode-2d").ok();
            cl.remove_1("mode-3d").ok();
        }
    }
    if let Some(tb) = el("graph-toolbar") {
        let cl = tb.class_list();
        if dim == 3 {
            cl.add_1("graph-toolbar-3d").ok();
            cl.remove_1("graph-toolbar-2d").ok();
        } else {
            cl.add_1("graph-toolbar-2d").ok();
            cl.remove_1("graph-toolbar-3d").ok();
        }
    }
    // Toolbar hint per mode (Round 4: the 3D Canvas has its own hint)
    if let Some(h) = el("graph-hint") {
        h.set_text_content(Some(&if dim == 3 {
            tr("3D = 2D in three-dimensional space (frontal like 2D) · Drag rotates · Wheel zooms · Auto-Rot via button · \"2D\" switches back")
        } else {
            tr("Zoom: mouse wheel or +/− · Pan: Ctrl+drag · Click: Node/Edge")
        }));
    }
    // Round 8: Edges/axes have per-mode flags (Default 3D: Edges on) — mirror the label
    sync_mode_toggles();
    if dim == 3 {
        let body = LAST_RESULT.with(|l| l.borrow().clone()).unwrap_or_default();
        if !body.is_empty() {
            // Round 7: 3D builds on the 2D view — without 2D positions, mount 2D first
            if crate::view::canvas::graph_snapshot().is_none() {
                let _ = crate::view::canvas::mount("graph-canvas", &body);
            }
            if let Err(e) = crate::view::canvas3d::mount("graph3d-canvas", &body) {
                set_status(&format!("{}: {e}", tr("3D error")));
            }
        }
    }
    // update after the mount — the 3D Default zoom (1.6) only becomes visible then (Round 7)
    update_zoom_label();
}

/// Shows how many Nodes/Edges ACTUALLY lie in the drawn graph (Round 11).
/// The status bar at the top instead shows the total DB numbers from `/stats` — those were
/// the only number so far and thus misleading ("edges: 11861" with a query without Edges).
fn update_graph_counts() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(badge) = el("graph-counts") else { return };
    let (n, e) = crate::view::canvas::graph_counts();
    if n == 0 && e == 0 {
        badge.set_text_content(Some(""));
        return;
    }
    let text = if e == 0 {
        format!(
            "{}: {n} {} · 0 {} — {} (MATCH (n)-[e]->(m) RETURN n, e, m)",
            tr("Graph"),
            tr("nodes"),
            tr("edges"),
            tr("this query returns no edges")
        )
    } else {
        format!("{}: {n} {} · {e} {}", tr("Graph"), tr("nodes"), tr("edges"))
    };
    badge.set_text_content(Some(&text));
}

/// "Selection" subtab (point 5.4b): selected Nodes/Edges/Triplets from the Graph Canvas — pub for canvas.rs.
pub fn render_selection_pub() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(box_el) = el("results-selection") else { return };
    if box_el.hidden() {
        return; // only render when the tab is visible
    }
    let sel = crate::view::canvas::selection();
    let multi = crate::view::canvas::multi_count();
    let mut html = format!("<h3>{}</h3>", tr("Selection in graph"));
    // Round 31 (A18/A19): multi-selection with group actions
    html.push_str(&format!(
        "<p class=\"hint\">{} <strong>{multi}</strong> {}</p>",
        tr("Multi-selection:"),
        tr("nodes · Shift+click extends the selection, Shift+drag draws a frame.")
    ));
    if multi > 0 {
        html.push_str(&format!(
            "<div class=\"popup-actions\">\
               <button class=\"btn\" data-group-action=\"isolate\" title=\"{t1}\">{t1b}</button>\
               <button class=\"btn\" data-group-action=\"hide\" title=\"{t2}\">{t2b}</button>\
               <button class=\"btn\" data-group-action=\"pin\" title=\"{t3}\">{t3b}</button>\
               <button class=\"btn\" data-group-action=\"clear\" title=\"{t4}\">{t4b}</button>\
             </div>",
            t1 = tr("Make only these nodes visible"),
            t1b = tr("Isolate selection"),
            t2 = tr("Hide these nodes' labels via the Legend"),
            t2b = tr("Hide selection"),
            t3 = tr("Pin all these nodes in the Force-Layout"),
            t3b = tr("Pin selection"),
            t4 = tr("Clear the multi-selection"),
            t4b = tr("Clear selection"),
        ));
    }
    if sel.node.is_none() && sel.edge.is_none() {
        html.push_str(&format!(
            "<p class=\"hint\">{}</p>",
            tr("Nothing selected yet — click a Node or an Edge in the Graph Canvas (pan with Ctrl+drag).")
        ));
    }
    // Round 14: same info tables as in the popup (all properties) + Edit
    if let Some((id, label, key)) = &sel.node {
        let rows = crate::view::canvas::node_info_table(*id).unwrap_or_else(|| {
            format!(
                "<tr><th>id</th><td>{id}</td></tr><tr><th>labels</th><td>{}</td></tr><tr><th>elementKey</th><td>{}</td></tr>",
                html_escape(label),
                html_escape(key)
            )
        });
        let t_node = crate::i18n::t("Node");
        html.push_str(&format!(
            "<h4>{t_node}</h4><table class=\"result-table\"><tbody>{rows}</tbody></table>\
             <div class=\"popup-actions\">\
               <button class=\"btn\" data-popup-action=\"edit-node\" data-id=\"{id}\">{t_edit}</button>\
               <button class=\"btn\" data-popup-action=\"focus-node\" data-id=\"{id}\" data-hops=\"1\" title=\"{t_nb1_t}\">{t_nb1}</button>\
               <button class=\"btn\" data-popup-action=\"focus-node\" data-id=\"{id}\" data-hops=\"2\" title=\"{t_nb2_t}\">{t_nb2}</button>\
               <button class=\"btn\" data-popup-action=\"path-from\" data-id=\"{id}\" title=\"{t_pf_t}\">{t_pf}</button>\
               <button class=\"btn\" data-popup-action=\"path-to\" data-id=\"{id}\" title=\"{t_pt_t}\">{t_pt}</button>\
               <button class=\"btn\" data-popup-action=\"clear-view\" title=\"{t_cv_t}\">{t_cv}</button>
               <button class=\"btn\" data-popup-action=\"pin-node\" data-id=\"{id}\" title=\"{t_pin_t}\">{t_pin}</button>
               <button class=\"btn\" data-popup-action=\"unpin-node\" data-id=\"{id}\" title=\"{t_unpin_t}\">{t_unpin}</button>
               <button class=\"btn\" data-popup-action=\"unpin-all\" title=\"{t_unpin_all}\">{t_unpin_all}</button>
             </div>
             <div class=\"popup-actions\">
               <button class=\"btn\" data-popup-action=\"export-png\" title=\"{t_png_t}\">{t_png}</button>
               <button class=\"btn\" data-popup-action=\"export-json\" title=\"{t_json_t}\">{t_json}</button>\
             </div>",
            t_edit = tr("Edit"),
            t_nb1_t = tr("Highlight only the direct neighbourhood"),
            t_nb1 = tr("Neighbourhood 1 hop"),
            t_nb2_t = tr("Highlight the neighbourhood up to 2 hops"),
            t_nb2 = tr("2 Hops"),
            t_pf_t = tr("This node is the start of the path"),
            t_pf = tr("Path from here"),
            t_pt_t = tr("Show the shortest path from the start to this node"),
            t_pt = tr("Path to here"),
            t_cv_t = tr("Clear focus and path"),
            t_cv = tr("Focus/path off"),
            t_pin_t = tr("Pin node: stays in place in the Force-Layout"),
            t_pin = tr("Pin"),
            t_unpin_t = tr("Release this node's pin"),
            t_unpin = tr("Unpin"),
            t_unpin_all = tr("Release all pins"),
            t_png_t = tr("Download the current view as PNG"),
            t_png = tr("View as PNG"),
            t_json_t = tr("Download the current view's nodes/edges as JSON"),
            t_json = tr("View as JSON"),
        ));
    }
    if let Some((idx, label, from, to)) = &sel.edge {
        let detail = crate::view::canvas::edge_info_table(*idx, false).unwrap_or_default();
        let triplet = crate::view::canvas::edge_info_table(*idx, true).unwrap_or_else(|| {
            format!("<tr><th>{}</th><td>{from}</td></tr><tr><th>edge</th><td>{}</td></tr><tr><th>{}</th><td>{to}</td></tr>", tr("from"), html_escape(label), tr("to"))
        });
        html.push_str(&format!(
            "<h4>{}</h4><table class=\"result-table\"><tbody>{detail}</tbody></table>\
             <h4>{}</h4><table class=\"result-table\"><tbody>{triplet}</tbody></table>\
             <div class=\"popup-actions\"><button class=\"btn\" data-popup-action=\"edit-edge\" data-idx=\"{idx}\">{}</button></div>",
            tr("Edge"),
            tr("Triplet (Node – Edge – Node)"),
            tr("Edit"),
        ));
    }
    box_el.set_inner_html(&html);
    wire_selection_actions();
}

thread_local! {
    /// Wire click delegation in the "Selection" tab only once (Round 14)
    static SEL_WIRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn wire_selection_actions() {
    let tr = |s: &str| crate::i18n::t(s);
    if SEL_WIRED.with(|w| w.replace(true)) {
        return;
    }
    let Some(box_el) = el("results-selection") else { return };
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let Some(t) = e.target() else { return };
        let Ok(b) = t.dyn_into::<web_sys::HtmlElement>() else { return };
        // Round 31 (A19): group actions on the multi-selection
        if let Some(group) = b.get_attribute("data-group-action") {
            match group.as_str() {
                "isolate" => {
                    let ids = crate::view::canvas::multi_nodes();
                    let n = crate::view::canvas::set_focus_group(&ids);
                    set_status(&format!("{}: {n} {} — {}", tr("Selection isolated"), tr("nodes"), tr("the \"Isolate\" toggle hides the rest")));
                }
                "hide" => {
                    let n = crate::view::canvas::hide_multi();
                    crate::view::canvas::clear_multi();
                    set_status(&format!("{n} {}", tr("label(s) of the selection hidden — the Legend shows the filter")));
                }
                "pin" => {
                    let n = crate::view::canvas::pin_multi();
                    set_status(&format!("{n} {} ({} {})", tr("nodes pinned"), crate::view::canvas::pinned_count(), tr("total")));
                }
                "clear" => {
                    crate::view::canvas::clear_multi();
                    crate::view::canvas::clear_focus();
                    set_status(&tr("Multi-selection and focus cleared"));
                }
                _ => {}
            }
            crate::view::canvas::request_redraw();
            refresh_badges();
            render_selection_pub();
            return;
        }
        let Some(action) = b.get_attribute("data-popup-action") else { return };
        match action.as_str() {
            "edit-node" => {
                if let Some(id) = b.get_attribute("data-id").and_then(|v| v.parse::<u64>().ok()) {
                    crate::ui::edit_view::open_dialog_for_id(id);
                }
            }
            "edit-edge" => {
                if let Some(i) = b.get_attribute("data-idx").and_then(|v| v.parse::<usize>().ok()) {
                    crate::view::canvas::open_edge_editor(i);
                }
            }
            // Round 24: focus (neighbourhood) and path
            "focus-node" => {
                let id = b.get_attribute("data-id").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                let hops = b.get_attribute("data-hops").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1);
                if id != 0 {
                    let size = crate::view::canvas::set_focus(id, hops);
                    set_status(&format!("{}: {size} {} {} {hops} {} {id}", tr("Focus"), tr("nodes"), tr("in"), tr("hop(s) around Node")));
                }
                refresh_badges();
                render_selection_pub();
            }
            "path-from" => {
                let id = b.get_attribute("data-id").and_then(|v| v.parse::<u64>().ok());
                // Round 35: start and target are independent — if a target is already set, the chain comes.
                match crate::view::canvas::set_path_start(id) {
                    Some((n, e)) => set_status(&format!("{}: {n} {} · {e} {}", tr("Chain"), tr("nodes"), tr("edges computed"))),
                    None if id.is_some() => {
                        set_status(&tr("Chain: start set — now choose \"Path to here\" at the target node"))
                    }
                    None => set_status(&tr("Chain: start cleared")),
                }
                refresh_badges();
                render_chain_list();
                render_selection_pub();
            }
            "path-to" => {
                let id = b.get_attribute("data-id").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                if id == 0 {
                    set_status(&tr("Chain: clearing target — no node passed"));
                } else {
                    match crate::view::canvas::set_path_to(Some(id)) {
                        Some((n, e)) => set_status(&format!(
                            "{}: {n} {} · {e} {} (Node {} → {id})",
                            tr("Chain"),
                            tr("nodes"),
                            tr("edges"),
                            crate::view::canvas::path_from().unwrap_or(0)
                        )),
                        None => match crate::view::canvas::path_from() {
                            Some(from) => set_status(&format!("{}: {} Node {from} {} {id}", tr("Chain"), tr("no connection between"), tr("and"))),
                            None => set_status(&tr("Chain: target set — now choose \"Path from here\" at the start node")),
                        },
                    }
                }
                // Round 34: if chain mode is on, immediately follow with the list and highlighting.
                if crate::view::canvas::chain_active() {
                    crate::view::canvas::set_chain(true);
                }
                render_chain_list();
                refresh_badges();
                render_selection_pub();
            }
            "clear-view" => {
                crate::view::canvas::clear_focus();
                crate::view::canvas::clear_path();
                set_status(&tr("Focus and path cleared"));
                render_chain_list();
                refresh_badges();
                render_selection_pub();
            }
            "pin-node" => {
                let id = b.get_attribute("data-id").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                if id != 0 {
                    crate::view::canvas::pin_node(id);
                    set_status(&format!("{}: Node {id} ({} {})", tr("Pin set"), crate::view::canvas::pinned_count(), tr("pinned")));
                }
                refresh_badges();
            }
            "unpin-node" => {
                let id = b.get_attribute("data-id").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                if id != 0 {
                    crate::view::canvas::unpin_node(id);
                    set_status(&format!("{}: Node {id} ({} {})", tr("Pin released"), crate::view::canvas::pinned_count(), tr("pinned")));
                }
                refresh_badges();
            }
            "unpin-all" => {
                crate::view::canvas::unpin_all();
                set_status(&tr("All pins released"));
                refresh_badges();
            }
            "export-png" => match crate::view::canvas::export_png() {
                Ok(name) => set_status(&format!("{}: {name}", tr("View exported"))),
                Err(e) => set_status(&format!("{}: {e}", tr("PNG export failed"))),
            },
            "export-json" => match crate::view::canvas::export_json() {
                Ok(name) => set_status(&format!("{}: {name}", tr("View exported"))),
                Err(e) => set_status(&format!("{}: {e}", tr("JSON export failed"))),
            },
            _ => {}
        }
    }) as Box<dyn FnMut(_)>);
    box_el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
}

/// Rectangle of .query-panel (bounds for resizing — point 5: class .query-panel, not id).
fn panel_rect() -> Option<web_sys::DomRect> {
    document().query_selector(".query-panel").ok().flatten().map(|e| e.get_bounding_client_rect())
}

/// Drag handle for heights in px (avoids rem/16 errors at UI zoom), clamped to the .query-panel bounds.
fn wire_height_drag(handle_id: &str, target_id: &str, css_var: &str, min_px: f64, max_px: f64) {
    let Some(handle) = document().get_element_by_id(handle_id) else { return };
    let handle = handle.unchecked_into::<web_sys::HtmlElement>();
    // Round 15: dragging is delta-based. Previously the height was set to the absolute
    // cursor position — the editor jumped on the first mouse move.
    let drag = std::rc::Rc::new(std::cell::Cell::new((false, 0.0f64, 0.0f64)));
    let d2 = drag.clone();
    let target0 = target_id.to_string();
    let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
        let start_h = document()
            .get_element_by_id(&target0)
            .map(|t| t.get_bounding_client_rect().height())
            .unwrap_or(0.0);
        d2.set((true, e.client_y() as f64, start_h));
        // Dragging while collapsed would work against an invisible height: expand first.
        if let Some(t) = document().get_element_by_id(&target0) {
            t.class_list().remove_1("editor-collapsed").ok();
        }
        e.prevent_default();
        e.stop_propagation();
    }) as Box<dyn FnMut(_)>);
    handle.add_event_listener_with_callback("mousedown", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
    let win = web_sys::window().unwrap();
    let d2 = drag.clone();
    let target = target_id.to_string();
    let var = css_var.to_string();
    let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
        let (active, y0, h0) = d2.get();
        if !active {
            return;
        }
        e.prevent_default();
        let mut h = (h0 + (e.client_y() as f64 - y0)).clamp(min_px, max_px);
        // Clamp against the panel's own height, not against the editor's current screen
        // position: the editor sits at the bottom of a scrolled panel, so the old
        // "panel bottom - editor top - 64" turned negative and every drag snapped to the
        // minimum (reported twice as "the resize bar does not work").
        if let Some(p) = panel_rect() {
            h = h.min(max_px.min(p.height() - 64.0).max(min_px));
        }
        if let Some(t) = document().get_element_by_id(&target) {
            t.unchecked_into::<web_sys::HtmlElement>()
                .style()
                .set_property(&var, &format!("{h:.0}px"))
                .ok();
        }
    }) as Box<dyn FnMut(_)>);
    win.add_event_listener_with_callback("mousemove", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
    let d2 = drag.clone();
    let cb = Closure::wrap(Box::new(move |_: web_sys::MouseEvent| d2.set((false, 0.0, 0.0))) as Box<dyn FnMut(_)>);
    win.add_event_listener_with_callback("mouseup", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
}

/// How much height is left for the drawing area? Space from the Canvas top edge to the bottom
/// edge of the visible window, minus 8 px of margin. The Toolbar does not count: it sits below the
/// Canvas in the scrolling `#main-col` and remains reachable via scrolling.
///
/// Until Round 24 CSS capped the Canvas statically with `calc(100vh - 26rem)`; at 813 px
/// window height that is 397 px, no matter how much space above is actually free. Measured (Round 25):
/// `--graph-h: 1200px` yielded 397 px of Canvas height. The cap is therefore computed at runtime.
///
/// The top edge is determined **scroll-invariantly** (`rect.top + scrollTop`). `#main-col` has
/// `overflow-y: auto`; with the pure viewport top edge the Canvas would grow by that amount
/// with every scroll step (feedback loop: larger → more scrolling room → even larger).
fn graph_height_budget() -> f64 {
    let win_h = web_sys::window()
        .and_then(|w| w.inner_height().ok())
        .and_then(|v| v.as_f64())
        .unwrap_or(800.0);
    let Some(wrap) = document().query_selector(".graph-canvas-wrap").ok().flatten() else {
        return (win_h - 8.0).max(120.0);
    };
    let rect_top = wrap.get_bounding_client_rect().top();
    // Fullscreen uses `position: fixed` and does not hang on the container's scroll offset
    let fullscreen = document()
        .get_element_by_id("graph-area")
        .map(|a| a.class_list().contains("graph-fullscreen"))
        .unwrap_or(false);
    let top = if fullscreen {
        rect_top
    } else {
        let scrolled = document()
            .get_element_by_id("main-col")
            .map(|m| m.unchecked_into::<web_sys::Element>().scroll_top() as f64)
            .unwrap_or(0.0);
        rect_top + scrolled
    };
    (win_h - top - 8.0).max(120.0)
}

/// Writes `--graph-max-h` to #graph-area; the Canvas' `max-height` reads the value.
/// Called at start, window resize, Toolbar switch, fullscreen switch and while dragging.
fn apply_graph_height_limit() {
    if let Some(area) = el("graph-area") {
        area.style()
            .set_property("--graph-max-h", &format!("{:.0}px", graph_height_budget()))
            .ok();
    }
}

thread_local! {
    /// Counter + last written cap for `sync_graph_height_limit`.
    static LIMIT_STATE: std::cell::Cell<(u32, f64)> = const { std::cell::Cell::new((0, -1.0)) };
}

/// Keep re-applying the cap regularly: the Canvas top edge shifts as soon as results
/// arrive or badges wrap (measured: 144 px before, 192 px after the query run). Scrolling
/// deliberately does not change it. Without re-applying, the cap stood 48 px too high (smoke check
/// Round 25). Measuring forces layout — therefore only every 15 frames, not in each one.
pub fn sync_graph_height_limit() {
    let (n, last) = LIMIT_STATE.with(|s| s.get());
    if n % 15 != 0 {
        LIMIT_STATE.with(|s| s.set((n.wrapping_add(1), last)));
        return;
    }
    let budget = graph_height_budget();
    if (budget - last).abs() >= 1.0 {
        LIMIT_STATE.with(|s| s.set((n.wrapping_add(1), budget)));
        apply_graph_height_limit();
    } else {
        LIMIT_STATE.with(|s| s.set((n.wrapping_add(1), last)));
    }
}

/// Resize handles of the Graph Canvas: bottom (#graph-resize-b: height), right (#graph-resize-r: width),
/// corner (#graph-resize-c: both) — at the Canvas edge, not under the Toolbar (point 5).
/// Writes --graph-h/--graph-w in px to #graph-area, clamped to .query-panel.
fn wire_graph_resize() {
    let win = web_sys::window().unwrap();
    for (id, mode) in [("graph-resize-b", 0u8), ("graph-resize-r", 1), ("graph-resize-c", 2)] {
        let Some(handle) = document().get_element_by_id(id) else { continue };
        let handle = handle.unchecked_into::<web_sys::HtmlElement>();
        let dragging = std::rc::Rc::new(std::cell::Cell::new(false));
        let d2 = dragging.clone();
        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            d2.set(true);
            e.prevent_default();
            e.stop_propagation();
        }) as Box<dyn FnMut(_)>);
        handle.add_event_listener_with_callback("mousedown", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
        let d2 = dragging.clone();
        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            if !d2.get() {
                return;
            }
            let Some(area) = document().get_element_by_id("graph-area") else { return };
            let rect = area.get_bounding_client_rect();
            let style = area.unchecked_into::<web_sys::HtmlElement>().style();
            // Bounds: screen (window), not just .query-panel — Round 4: up to the edges
            let win_w = web_sys::window().unwrap().inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1200.0);
            let _ = panel_rect();
            if mode != 1 {
                // Height: since Round 20 --graph-h is the height of the drawing area (not of the
                // whole area) — the Toolbar height stays out of it, otherwise the Canvas
                // grows past the pointer by exactly that amount while dragging. Upper bound is
                // the free space down to the window bottom edge (Round 25/26, dynamic instead of 45vh).
                let top = rect.top();
                let max_h = graph_height_budget();
                let h = (e.client_y() as f64 - top).clamp(120.0, max_h);
                style.set_property("--graph-h", &format!("{h:.0}px")).ok();
                apply_graph_height_limit();
            }
            if mode != 0 {
                // Width: up to the right screen edge. left already contains Sidebar+padding — do not subtract twice.
                let left = rect.left();
                let max_w = (win_w - left - 8.0).max(240.0);
                let w = (e.client_x() as f64 - left).clamp(240.0, max_w);
                style.set_property("--graph-w", &format!("{w:.0}px")).ok();
            }
            // Sync the Canvas buffer immediately (even without an rAF frame) — no distortion (point 5)
            crate::view::canvas::sync_canvas_size_pub();
        }) as Box<dyn FnMut(_)>);
        win.add_event_listener_with_callback("mousemove", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
        let cb = Closure::wrap(Box::new(move |_: web_sys::MouseEvent| dragging.set(false)) as Box<dyn FnMut(_)>);
        win.add_event_listener_with_callback("mouseup", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Initial value + window resize: the cap depends on the window height, not a fixed rem number
    apply_graph_height_limit();
    let cb = Closure::wrap(Box::new(move |_: web_sys::Event| apply_graph_height_limit()) as Box<dyn FnMut(_)>);
    win.add_event_listener_with_callback("resize", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
}


thread_local! {
    /// Hits of the pattern search (Round 34) — the select shows 1..n, `change` sets the chain.
    static CHAIN_HITS: std::cell::RefCell<Vec<(Vec<u64>, Vec<usize>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Pattern search (Round 34): Edge types separated with `>` or `,`, max. 20 chains.
fn search_chains() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(inp) = el("chain-pattern").and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok()) else { return };
    let muster = inp.value();
    let types: Vec<String> = muster
        .split(['>', ',', ';'])
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    if types.is_empty() {
        set_status(&tr("Chains: pattern missing (e.g. PREREQUISITE > MENTIONS)"));
        return;
    }
    // Toolbar review: direction filter for the pattern search (out/in/both).
    let direction = doc_select_value("chain-dir");
    let chain_hits = crate::view::canvas::search_chains(&types, 20, &direction);
    let count = chain_hits.len();
    if let Some(sel) = el("chain-hits").and_then(|e| e.dyn_into::<web_sys::HtmlSelectElement>().ok()) {
        let mut html = String::new();
        for (i, (ns, _)) in chain_hits.iter().enumerate() {
            html.push_str(&format!(
                "<option value=\"{i}\">{} {} · {} {} ({} Node {})</option>",
                tr("Chain"),
                i + 1,
                ns.len(),
                tr("nodes"),
                tr("from"),
                ns.first().copied().unwrap_or(0)
            ));
        }
        sel.set_inner_html(&html);
        sel.unchecked_into::<web_sys::HtmlElement>().set_hidden(chain_hits.is_empty());
    }
    if let Some((ns, es)) = chain_hits.first().cloned() {
        crate::view::canvas::set_chain_path(ns, es);
        set_status(&format!(
            "{}: {count} {} \"{}\" — {} 1 {}",
            tr("Chains"),
            tr("hits for"),
            types.join(" > "),
            tr("Chain"),
            tr("highlighted")
        ));
    } else {
        crate::view::canvas::set_chain(false);
        set_status(&format!(
            "{}: {} \"{}\" {}",
            tr("Chains"),
            tr("no chain for"),
            types.join(" > "),
            tr("in the loaded graph")
        ));
    }
    CHAIN_HITS.with(|c| *c.borrow_mut() = chain_hits);
    sync_mode_toggles();
    render_chain_list();
    refresh_badges();
}

/// Chain bar (Round 34): hops as clickable rows; visible only in chain mode.
pub fn render_chain_list() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(box_el) = document().get_element_by_id("chain-list") else { return };
    let hidden = box_el.clone().unchecked_into::<web_sys::HtmlElement>();
    if !crate::view::canvas::chain_active() {
        box_el.set_inner_html("");
        hidden.set_hidden(true);
        return;
    }
    let rows = crate::view::canvas::chain_rows();
    let (n, e) = crate::view::canvas::chain_hops().unwrap_or((rows.len(), rows.len().saturating_sub(1)));
    let step = crate::view::canvas::chain_step();
    let visible = if step == 0 { n } else { step.min(n) };
    let mut html = format!(
        "<div class=\"chain-head\">{}: {n} {} · {e} {} · {} {visible}/{n} \
         <button class=\"btn chain-step\" data-chain-step=\"prev\" title=\"{t_back}\">◀</button>\
         <button class=\"btn chain-step\" data-chain-step=\"next\" title=\"{t_fwd}\">▶</button>\
         <button class=\"btn chain-step\" data-chain-step=\"all\" title=\"{t_all_t}\">{t_all}</button>\
         <span class=\"chain-hint\">{t_focus_hint}</span></div><ol class=\"chain-hops\">",
        tr("Chain"),
        tr("nodes"),
        tr("edges"),
        tr("Step"),
        t_back = tr("one hop back"),
        t_fwd = tr("one hop forward"),
        t_all_t = tr("show the whole chain"),
        t_all = tr("all"),
        t_focus_hint = tr("(click a hop to focus it)")
    );
    for (hop, id, name, edge_label) in rows {
        html.push_str(&format!(
            "<li><button class=\"btn chain-hop\" data-chain-id=\"{id}\">{hop}. {}</button>",
            crate::view::style::esc_html(&name)
        ));
        if !edge_label.is_empty() {
            html.push_str(&format!("<span class=\"chain-edge\">—[{}]→</span>", crate::view::style::esc_html(&edge_label)));
        }
        html.push_str("</li>");
    }
    html.push_str("</ol>");
    box_el.set_inner_html(&html);
    hidden.set_hidden(false);
}

/// Click on a hop in the chain bar (delegation, installed once).
fn wire_chain_list(doc: &web_sys::Document) {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(box_el) = doc.get_element_by_id("chain-list") else { return };
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
        // Step-Through: one hop back/forward or show the whole chain (Round 34)
        if let Some(step) = t.get_attribute("data-chain-step") {
            let n = crate::view::canvas::chain_len();
            let now = crate::view::canvas::chain_step();
            let visible = if now == 0 { n } else { now.min(n) };
            let new_step = match step.as_str() {
                "prev" => visible.saturating_sub(1).max(1),
                "next" => (visible + 1).min(n.max(1)),
                _ => 0,
            };
            crate::view::canvas::set_chain_step(new_step);
            render_chain_list();
            set_status(&format!(
                "{}: {} {}/{}",
                tr("Chain"),
                tr("Step"),
                if new_step == 0 { n } else { new_step },
                n
            ));
            refresh_badges();
            return;
        }
        let Some(id) = t.get_attribute("data-chain-id").and_then(|v| v.parse::<u64>().ok()) else { return };
        let size = crate::view::canvas::set_focus(id, 1);
        set_status(&format!("{}: {} Node {id} {} ({} {} {size} 1 {})", tr("Chain"), tr("Hop"), tr("focused"), tr("nodes"), tr("in"), tr("hop")));
        refresh_badges();
    }) as Box<dyn FnMut(_)>);
    box_el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
}

// ---------- Toolbar groups (Round 36) ----------
//
// The Graph Toolbar has ~30 controls. The chips at the top switch whole groups off without
// changing the position of the buttons — existing selectors and checks thus stay valid.

pub const TB_OFF_KEY: &str = "ogui-toolbar-off";

thread_local! {
    /// Wire the group chips only once (otherwise listeners stack up and one click
    /// toggles multiple times — exactly what happened on the first run).
    static TB_WIRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn tb_set_off(group: &str, off: bool) {
    let Some(tb) = document().get_element_by_id("graph-toolbar") else { return };
    let cls = format!("tb-off-{group}");
    if off {
        tb.class_list().add_1(&cls).ok();
    } else {
        tb.class_list().remove_1(&cls).ok();
    }
}

fn tb_save_off() {
    let doc = document();
    let Ok(chips) = doc.query_selector_all("#tb-groups [data-tb-group]") else { return };
    let mut off: Vec<String> = Vec::new();
    for i in 0..chips.length() {
        let Some(c) = chips.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) else { continue };
        if !c.class_list().contains("active") {
            if let Some(g) = c.get_attribute("data-tb-group") {
                off.push(g);
            }
        }
    }
    if let Some(w) = web_sys::window() {
        if let Ok(Some(store)) = w.local_storage() {
            let _ = store.set_item(TB_OFF_KEY, &off.join(","));
        }
    }
}

fn wire_toolbar_groups() {
    if TB_WIRED.with(|w| w.replace(true)) {
        return;
    }
    let doc = document();
    // Initial state from storage (missing entry = all groups visible)
    let stored = web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|st| st.get_item(TB_OFF_KEY).ok().flatten())
        .unwrap_or_default();
    let off: Vec<String> = stored
        .split(',')
        .filter(|x| !x.is_empty())
        .map(|x| x.to_string())
        .collect();
    if let Ok(chips) = doc.query_selector_all("#tb-groups [data-tb-group]") {
        for i in 0..chips.length() {
            let Some(c) = chips.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) else { continue };
            let g = c.get_attribute("data-tb-group").unwrap_or_default();
            let is_off = off.contains(&g);
            c.class_list().toggle_with_force("active", !is_off).ok();
            tb_set_off(&g, is_off);
        }
    }
    let Some(box_el) = doc.get_element_by_id("tb-groups") else { return };
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
        let Some(g) = t.get_attribute("data-tb-group") else { return };
        let now_on = !t.class_list().contains("active");
        t.class_list().toggle_with_force("active", now_on).ok();
        tb_set_off(&g, !now_on);
        tb_save_off();
    }) as Box<dyn FnMut(_)>);
    box_el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
}

/// Clears the "wire once" flags of this module.
///
/// `crate::app::rerender` rebuilds the whole DOM (language switch): the group chips, the legend,
/// the selection actions and the results buttons then sit on fresh elements and would stay dead
/// without this reset.
pub fn reset_wiring() {
    SEL_WIRED.with(|w| w.set(false));
    TB_WIRED.with(|w| w.set(false));
    LEGEND_WIRED.with(|w| w.set(false));
    RES_WIRED.with(|w| w.set(false));
}

/// Mount the Graph Canvas again from the last result.
///
/// A rebuilt DOM contains a fresh, empty Canvas; the renderer would keep drawing into the old,
/// detached element, so the graph disappeared on a language switch. Also remounts 3D when it was
/// the active mode.
pub fn remount_last_result() {
    let body = LAST_RESULT.with(|l| l.borrow().clone()).unwrap_or_default();
    if body.is_empty() {
        return;
    }
    if let Err(e) = crate::view::canvas::mount("graph-canvas", &body) {
        set_status(&format!("{}: {e}", crate::i18n::t("2D error")));
        return;
    }
    apply_physics_default();
    crate::ui::style_view::render_editor();
    update_graph_counts();
    update_zoom_label();
    if DIM.with(|d| d.get()) == 3 {
        set_dim(3);
    }
    sync_mode_toggles();
}

/// Update all Toolbar badges (Round 18).
pub fn refresh_badges() {
    let tr = |s: &str| crate::i18n::t(s);
    refresh_label_filter();
    // Toolbar review: Isolate needs a selection — disable the button without one.
    // An active isolate stays clickable so it can always be switched off.
    // (Here, not in sync_mode_toggles: selection changes reach this via the frame
    // signature → badges_stale → post-borrow refresh.)
    if let Some(b) = el("isolate-toggle") {
        let has_sel = crate::view::canvas::selected_node().is_some() || crate::view::canvas::focus_active();
        let active = crate::view::canvas::isolate_on();
        if !has_sel && !active {
            let _ = b.set_attribute("disabled", "");
        } else {
            let _ = b.remove_attribute("disabled");
        }
    }
    let (visible, total) = crate::view::canvas::visible_counts();
    if let Some(b) = el("badge-visible") {
        b.set_text_content(Some(&format!("{} {visible}/{total}", tr("visible"))));
    }
    if let Some(b) = el("badge-lod") {
        b.set_text_content(Some(&format!("LOD {}", crate::view::graph2d::lod_level(total))));
    }
    if let Some(b) = el("badge-layout") {
        let name = match crate::view::canvas::layout_kind() {
            2 => tr("Hierarchical"),
            1 => tr("Force"),
            _ => tr("Spiral"),
        };
        b.set_text_content(Some(&format!("{}: {name}", tr("Layout"))));
    }
    if let Some(b) = el("badge-sel") {
        let sel = crate::view::canvas::selection();
        let text = match (&sel.node, &sel.edge) {
            (Some((id, label, _)), _) => format!("{}: Node {id} ({label})", tr("Selection")),
            (_, Some((_, label, from, to))) => format!("{}: {} {from} -[{label}]-> {to}", tr("Selection"), tr("Triplet")),
            _ => tr("Selection: none"),
        };
        b.set_text_content(Some(&text));
    }
    if let Some(b) = el("badge-focus") {
        let text = match crate::view::canvas::focus_info() {
            Some((id, hops, size)) => format!("{}: {size} {} · {hops} Hop(s) · {} Node {id}", tr("Focus"), tr("nodes"), tr("from")),
            None if crate::view::canvas::group_focus_size() > 0 => {
                format!("{} {} {} ({})", tr("Focus: Group"), crate::view::canvas::group_focus_size(), tr("nodes"), tr("Shift+drag selects"))
            }
            None => String::new(),
        };
        b.set_text_content(Some(&text));
    }
    if let Some(b) = el("badge-view") {
        let pins = crate::view::canvas::pinned_count();
        let text = match crate::view::canvas::aggregate_info() {
            Some((labels, edges)) => format!("{}: {labels} {} · {edges} {} · {} {pins}", tr("Aggregated"), tr("labels"), tr("edges"), tr("Pin")),
            None if pins > 0 => format!("{} {pins}", tr("Pin")),
            None => String::new(),
        };
        b.set_text_content(Some(&text));
    }
    if let Some(b) = el("badge-path") {
        let text = match (crate::view::canvas::path_info(), crate::view::canvas::path_from()) {
            (Some((n, e)), _) => format!("{}: {n} {} · {e} {}", tr("Path"), tr("nodes"), tr("edges")),
            (None, Some(id)) => format!("{}: {} Node {id} — {}", tr("Path"), tr("start"), tr("click \"Path to here\" in the Selection tab")),
            (None, None) => String::new(),
        };
        b.set_text_content(Some(&text));
    }
    if let Some(b) = el("badge-gate") {
        b.set_text_content(Some(&if crate::db::gql_gate::readonly() {
            "Gate: read-only".to_string()
        } else {
            tr("Gate: writable")
        }));
    }
    if let Some(b) = el("badge-frame") {
        b.set_text_content(Some(&format!("{:.1} ms/Frame", crate::view::canvas::frame_ms())));
    }
    if let Some(btn) = el("gate-toggle") {
        btn.set_text_content(Some(&if crate::db::gql_gate::readonly() {
            "Gate: read-only".to_string()
        } else {
            tr("Gate: writable")
        }));
    }
}

/// Value of a field (input/select) — Round 17.
fn doc_select_value(id: &str) -> String {
    let Some(e) = document().get_element_by_id(id) else { return String::new() };
    js_sys::Reflect::get(&e, &JsValue::from_str("value"))
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default()
}

thread_local! {
    /// Attach the Legend listener only once (Round 30, N4): `set_inner_html` replaces the
    /// children, but the listener sits on the container — previously one was added per `render_legend()`.
    static LEGEND_WIRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Fill the Legend: labels and Edge types with counts, click hides/shows — Round 17.
fn render_legend() {
    let Some(box_el) = el("graph-legend") else { return };
    let labels = crate::view::canvas::label_stats();
    let edges = crate::view::canvas::edge_type_stats();
    box_el.set_inner_html(&legend_html(&labels, &edges));
    if LEGEND_WIRED.with(|w| w.replace(true)) {
        return;
    }
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let Some(t) = e.target() else { return };
        let Ok(inp) = t.dyn_into::<web_sys::HtmlInputElement>() else { return };
        let hidden = !inp.checked();
        if let Some(label) = inp.get_attribute("data-legend-label") {
            crate::view::canvas::set_label_hidden(&label, hidden);
        } else if let Some(label) = inp.get_attribute("data-legend-edge") {
            crate::view::canvas::set_edge_type_hidden(&label, hidden);
        }
    }) as Box<dyn FnMut(_)>);
    box_el.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
    // N9 (Round 31): master switches. Buttons fire `click`, not `change` — the change-
    // listener casts to an input field and ignores them, hence a separate listener.
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let Some(t) = e.target() else { return };
        let Ok(btn) = t.dyn_into::<web_sys::HtmlElement>() else { return };
        let Some(mode) = btn.get_attribute("data-legend-all") else { return };
        let on = mode == "on";
        crate::view::canvas::set_all_labels_hidden(!on);
        crate::view::canvas::set_all_edge_types_hidden(!on);
        render_legend();
    }) as Box<dyn FnMut(_)>);
    box_el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
}

/// Hit list for the search (Round 31, A13): lists the hits below the search field, click jumps
/// there. Previously there was only "Enter jumps to the next hit" — without visible hits.
fn render_search_hits(q: &str) {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(box_el) = el("search-hits") else { return };
    let q = q.trim();
    if q.chars().count() < 2 {
        box_el.set_hidden(true);
        box_el.set_inner_html("");
        return;
    }
    let hits = crate::view::canvas::search_nodes(q, 12);
    let total = crate::view::canvas::search_hit_count(q);
    if hits.is_empty() {
        box_el.set_inner_html(&format!("<div class=\"hits-empty\">{}</div>", tr("no hit")));
        box_el.set_hidden(false);
        return;
    }
    let mut html = format!("<div class=\"hits-head\">{total} {}</div>", tr("hits"));
    for (id, label, key) in hits {
        html.push_str(&format!(
            "<button class=\"hit\" data-search-id=\"{id}\"><span class=\"hit-key\">{}</span><em>{}</em></button>",
            html_escape(&key),
            html_escape(&label)
        ));
    }
    box_el.set_inner_html(&html);
    box_el.set_hidden(false);
}

/// Edge search hit list (toolbar review) — mirrors render_search_hits for edge types.
fn render_edge_hits(q: &str) {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(box_el) = el("edge-search-hits") else { return };
    let q = q.trim();
    if q.chars().count() < 2 {
        box_el.set_hidden(true);
        box_el.set_inner_html("");
        return;
    }
    let hits = crate::view::canvas::search_edges(q, 12);
    let total = crate::view::canvas::search_edge_count(q);
    if hits.is_empty() {
        box_el.set_inner_html(&format!("<div class=\"hits-empty\">{}</div>", tr("no hit")));
        box_el.set_hidden(false);
        return;
    }
    let mut html = format!("<div class=\"hits-head\">{total} {}</div>", tr("hits"));
    for (i, label, from, to) in hits {
        html.push_str(&format!(
            "<button class=\"hit\" data-search-edge=\"{i}\"><span class=\"hit-key\">{}</span> <em>{from} → {to}</em></button>",
            html_escape(&label)
        ));
    }
    box_el.set_inner_html(&html);
    box_el.set_hidden(false);
}

thread_local! {
    /// Signature of the label-filter options — rebuilt only when labels/hidden state change.
    static LABEL_FILTER_SIG: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Signature of the label-filter options: labels + hidden flags + current choice.
fn label_filter_sig() -> String {
    let (labels, _) = crate::view::canvas::current_labels();
    let current = doc_select_value("label-filter");
    let hidden: Vec<bool> = labels.iter().map(|l| crate::view::canvas::label_hidden(l)).collect();
    format!("{:?}|{:?}|{:?}", labels, hidden, current)
}

/// Rebuild the label-filter select from the graph's node labels (toolbar review).
/// Hidden labels (legend or this control) are marked; the current choice is preserved.
fn render_label_filter_options() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(sel) = el("label-filter") else { return };
    let (labels, _) = crate::view::canvas::current_labels();
    let current = doc_select_value("label-filter");
    let mut html = format!("<option value=\"\">{}</option>", tr("Label filter: –"));
    for l in &labels {
        let hidden = crate::view::canvas::label_hidden(l);
        let text = if hidden {
            format!("{} ({})", html_escape(l), tr("hidden"))
        } else {
            html_escape(l)
        };
        let selected = if *l == current { " selected" } else { "" };
        html.push_str(&format!("<option value=\"{}\"{selected}>{text}</option>", html_escape(l)));
    }
    sel.set_inner_html(&html);
    LABEL_FILTER_SIG.with(|s| {
        *s.borrow_mut() = label_filter_sig();
    });
}

/// Button text of the label-filter toggle follows the picked label's hidden state.
fn render_label_filter_toggle_text() {
    let tr = |s: &str| crate::i18n::t(s);
    let label = doc_select_value("label-filter");
    if let Some(b) = el("label-filter-toggle") {
        let hidden = !label.is_empty() && crate::view::canvas::label_hidden(&label);
        b.set_text_content(Some(&if hidden { tr("Label: show") } else { tr("Label: hide") }));
    }
}

/// Refresh the label-filter options when the graph's labels or hidden state changed.
fn refresh_label_filter() {
    // tick() calls refresh_badges every 2s from INSIDE the CURRENT borrow — reading
    // current_labels() there silently returns empty and would destroy the options.
    if crate::view::canvas::current_borrowed() {
        return;
    }
    let changed = LABEL_FILTER_SIG.with(|s| *s.borrow() != label_filter_sig());
    if changed {
        render_label_filter_options();
        render_label_filter_toggle_text();
    }
}

/// Re-render the result list with the current chunk size (N6).
fn render_results_again() {
    let last = LAST_RUN.with(|l| l.borrow().clone());
    if let Some(r) = last {
        render_results(&r);
    }
}

fn render_results(r: &runner::RunResult) {
    let tr = |s: &str| crate::i18n::t(s);
    let doc = document();
    let results = doc.get_element_by_id("results").expect("no results");
    let summary = doc.get_element_by_id("summary").expect("no summary");
    if !r.ok {
        let mut html = format!("<div class=\"error\">{}: {}</div>", tr("Error"), html_escape(&r.error.clone().unwrap_or_default()));
        if let Some(h) = &r.hint {
            html.push_str(&format!("<div class=\"hint\">{}</div>", html_escape(h)));
        }
        results.set_inner_html(&html);
        summary.set_inner_html(&format!("<p>{:.1} ms · {}</p>", r.ms, tr("Error")));
        return;
    }
    // Round 14: actions column — edit the Nodes/Edges of a row directly
    let actions = row_actions(&r.raw, r.rows.len());
    let mut html = String::from("<table class=\"result-table\"><thead><tr>");
    for c in &r.columns {
        html.push_str(&format!("<th>{}</th>", html_escape(c)));
    }
    html.push_str(&format!("<th>{}</th></tr></thead><tbody>", tr("Actions")));
    // Round 31 (N6): render results in blocks — 4000 rows at once block the UI
    let total = r.rows.len();
    let shown = ROWS_SHOWN.with(|c| c.get()).clamp(1, total.max(1)).min(total);
    for (i, row) in r.rows.iter().take(shown).enumerate() {
        html.push_str("<tr>");
        for cell in row {
            html.push_str(&format!("<td>{}</td>", html_escape(cell)));
        }
        html.push_str(&format!("<td class=\"row-actions\">{}</td>", actions.get(i).cloned().unwrap_or_default()));
        html.push_str("</tr>");
    }
    html.push_str("</tbody></table>");
    if shown < total {
        let chunk = (total - shown).min(ROWS_CHUNK);
        html.push_str(&format!(
            "<div class=\"results-more\"><button class=\"btn\" data-more=\"1\">{chunk} {} ({} {} {})</button></div>",
            tr("more rows"),
            shown,
            tr("of"),
            total
        ));
    } else if total > ROWS_CHUNK {
        html.push_str(&format!(
            "<div class=\"results-more\"><span class=\"conn-status\">{} {total} {}</span></div>",
            tr("all"),
            tr("rows shown")
        ));
    }
    results.set_inner_html(&html);
    wire_results_actions();
    summary.set_inner_html(&format!(
        "<p><strong>{}</strong> · {:.1} ms · {} {} · {} {}</p>",
        crate::i18n::t("Query successful"),
        r.ms,
        crate::i18n::t("Rows"),
        r.rows_returned,
        crate::i18n::t("Columns"),
        r.columns.len()
    ));
    render_analysis();
}

/// Build the buttons for contained Nodes/Edges per result row (Round 14).
/// The row values in the RunResult are already strings — the IDs come from the raw JSON.
fn row_actions(raw: &str, rows: usize) -> Vec<String> {
    let tr = |s: &str| crate::i18n::t(s);
    let mut out: Vec<String> = vec![String::new(); rows];
    let Ok(j) = crate::query::json::parse(raw) else { return out };
    let Some(json_rows) = j.get("rows").and_then(|v| v.as_arr()) else { return out };
    for (i, row) in json_rows.iter().enumerate() {
        let Some(cells) = row.as_arr() else { continue };
        if i >= out.len() {
            break;
        }
        let mut html = String::new();
        for cell in cells {
            match cell.get("__type").and_then(|t| t.as_str()) {
                Some("node") => {
                    if let Some(id) = cell.get("id").and_then(json_u64) {
                        html.push_str(&format!(
                            "<button class=\"btn\" data-popup-action=\"edit-node\" data-id=\"{id}\" title=\"{}\">Node {id}</button> ",
                            tr("Edit node")
                        ));
                    }
                }
                Some("edge") => {
                    let id = cell.get("id").and_then(json_u64);
                    let from = cell.get("from").and_then(json_u64);
                    let to = cell.get("to").and_then(json_u64);
                    let label = cell.get("label").and_then(|l| l.as_str()).unwrap_or("").to_string();
                    if let (Some(id), Some(from), Some(to)) = (id, from, to) {
                        html.push_str(&format!(
                            "<button class=\"btn\" data-popup-action=\"edit-edge-id\" data-id=\"{id}\" data-from=\"{from}\" data-to=\"{to}\" data-label=\"{}\" title=\"{}\">{} {id}</button> ",
                            html_escape(&label),
                            tr("Edit edge"),
                            tr("Edge")
                        ));
                    }
                }
                _ => {}
            }
        }
        out[i] = html;
    }
    out
}

fn json_u64(v: &crate::query::json::Json) -> Option<u64> {
    match v {
        crate::query::json::Json::Num(f) if *f >= 0.0 => Some(*f as u64),
        _ => None,
    }
}

thread_local! {
    /// Wire click delegation in the results table only once (Round 14)
    static RES_WIRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn wire_results_actions() {
    if RES_WIRED.with(|w| w.replace(true)) {
        return;
    }
    let Some(box_el) = el("results") else { return };
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let Some(t) = e.target() else { return };
        let Ok(b) = t.dyn_into::<web_sys::HtmlElement>() else { return };
        let Some(action) = b.get_attribute("data-popup-action") else { return };
        match action.as_str() {
            "edit-node" => {
                if let Some(id) = b.get_attribute("data-id").and_then(|v| v.parse::<u64>().ok()) {
                    crate::ui::edit_view::open_dialog_for_id(id);
                }
            }
            "edit-edge-id" => {
                let id = b.get_attribute("data-id").and_then(|v| v.parse::<u64>().ok());
                let from = b.get_attribute("data-from").and_then(|v| v.parse::<u64>().ok());
                let to = b.get_attribute("data-to").and_then(|v| v.parse::<u64>().ok());
                let label = b.get_attribute("data-label").unwrap_or_default();
                if let (Some(id), Some(from), Some(to)) = (id, from, to) {
                    crate::ui::edit_view::open_edge_dialog(id, &label, from, to, &[]);
                }
            }
            _ => {}
        }
    }) as Box<dyn FnMut(_)>);
    box_el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
    cb.forget();
}

/// Re-run the last query (after edits) — pub for edit_view.
pub fn rerun() {
    do_run();
}

/// Last RunResult — pub for the Explain panel (Step 7).
pub fn last_run() -> Option<runner::RunResult> {
    LAST_RUN.with(|l| l.borrow().clone())
}

/// Set the editor content — pub for the Assistant ("take over query").
pub fn set_editor_pub(v: &str) {
    set_editor_value(v);
}

thread_local! {
    /// Running query number (Round 31, A26): cancel increments it; results arriving
    /// under an old number are discarded.
    static RUN_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Timeout for a query in milliseconds (A26).
    static RUN_TIMEOUT_MS: std::cell::Cell<i32> = const { std::cell::Cell::new(20_000) };
    /// How many result rows are currently rendered (N6).
    static ROWS_SHOWN: std::cell::Cell<usize> = const { std::cell::Cell::new(200) };
}

/// Rows per chunk in the result table (N6).
pub const ROWS_CHUNK: usize = 200;

/// Query with timeout (A26): aborts the wait after `RUN_TIMEOUT_MS` instead of leaving the UI
/// hanging. The Sidecar request keeps running in the background — the UI no longer waits for it.
async fn run_with_timeout(handle: &DbHandle, sql: &str) -> runner::RunResult {
    let tr = |s: &str| crate::i18n::t(s);
    use std::rc::Rc;
    let slot: Rc<std::cell::RefCell<Option<runner::RunResult>>> = Rc::new(std::cell::RefCell::new(None));
    let settle: Rc<std::cell::RefCell<Option<js_sys::Function>>> = Rc::new(std::cell::RefCell::new(None));
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        *settle.borrow_mut() = Some(resolve);
    });
    let timeout_ms = RUN_TIMEOUT_MS.with(|t| t.get());
    // Timer: sets the result if the query takes too long
    {
        let slot = slot.clone();
        let settle = settle.clone();
        let cb = Closure::once_into_js(move || {
            let mut s = slot.borrow_mut();
            if s.is_none() {
                *s = Some(runner::RunResult {
                    ok: false,
                    ms: timeout_ms as f64,
                    raw: String::new(),
                    columns: Vec::new(),
                    rows: Vec::new(),
                    rows_returned: 0,
                    error: Some(format!("{} {} ms", tr("Timeout of"), timeout_ms)),
                    hint: Some(tr("Narrow the query down (label/property filter, smaller LIMIT) or increase the timeout")),
                    stats: None,
                });
                if let Some(f) = settle.borrow().as_ref() {
                    let _ = f.call1(&JsValue::UNDEFINED, &JsValue::UNDEFINED);
                }
            }
        });
        if let Some(w) = web_sys::window() {
            let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), timeout_ms);
        }
    }
    {
        let slot = slot.clone();
        let settle = settle.clone();
        let handle = handle.clone();
        let sql = sql.to_string();
        spawn_local(async move {
            let r = runner::run(&handle, &sql).await;
            let mut s = slot.borrow_mut();
            if s.is_none() {
                *s = Some(r);
                if let Some(f) = settle.borrow().as_ref() {
                    let _ = f.call1(&JsValue::UNDEFINED, &JsValue::UNDEFINED);
                }
            }
        });
    }
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
    let out = slot.borrow_mut().take();
    out.unwrap_or_else(|| runner::RunResult {
        ok: false,
        ms: 0.0,
        raw: String::new(),
        columns: Vec::new(),
        rows: Vec::new(),
        rows_returned: 0,
        error: Some(tr("no result")),
        hint: None,
        stats: None,
    })
}

/// Set the timeout for queries (A26) — also usable from the Smoke-Test.
pub fn set_run_timeout_pub(ms: i32) {
    RUN_TIMEOUT_MS.with(|t| t.set(ms.clamp(1, 600_000)));
}

pub fn run_timeout_pub() -> i32 {
    RUN_TIMEOUT_MS.with(|t| t.get())
}

/// Cancel a running query (A26): the result is discarded, the status is set.
pub fn cancel_run_pub() {
    let tr = |s: &str| crate::i18n::t(s);
    let gen = RUN_GEN.with(|g| {
        let n = g.get() + 1;
        g.set(n);
        n
    });
    set_status(&format!(
        "{} ({} {gen}) — {}",
        tr("Query cancelled"),
        tr("run"),
        tr("a still-running Sidecar request is no longer used")
    ));
}

/// Double-click expand (Round 31, A8/A9/A11): loads the neighbourhood of a node from the DB
/// and merges it into the existing graph. N hops run as a BFS over the frontier nodes,
/// limited to 12 nodes per step — otherwise a double-click on a hub pulls half the DB.
pub fn expand_node_pub(id: u64) {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(handle) = active_handle() else {
        set_status(&tr("Expand: no DB connection"));
        return;
    };
    let hops = doc_select_value("expand-hops").parse::<u32>().unwrap_or(1).clamp(1, 3);
    // H3: limit per neighbour query and frontier cap come from the Settings (were literals)
    let settings = crate::appearance::web::load();
    let limit = settings.expand_limit.max(1);
    let frontier_cap = settings.expand_frontier.max(1);
    set_status(&format!("{}: {} {hops} {} {id} …", tr("Expand"), tr("fetching"), tr("hop(s) around Node")));
    spawn_local(async move {
        let mut frontier: Vec<u64> = vec![id];
        let (mut nodes, mut edges) = (0usize, 0usize);
        for _hop in 0..hops {
            let mut next: Vec<u64> = Vec::new();
            for nid in frontier.iter().take(frontier_cap) {
                for sql in [
                    format!("MATCH (a)-[e]->(b) WHERE id(a) = {nid} RETURN a, e, b LIMIT {limit}"),
                    format!("MATCH (a)-[e]->(b) WHERE id(b) = {nid} RETURN a, e, b LIMIT {limit}"),
                ] {
                    let r = runner::run(&handle, &sql).await;
                    if !r.ok {
                        continue;
                    }
                    let g = crate::view::graph2d::build_from_json(&r.raw);
                    next.extend(g.nodes.iter().map(|n| n.id));
                    let st = crate::view::canvas::merge_graph(&g);
                    nodes += st.added_nodes;
                    edges += st.added_edges;
                }
            }
            next.sort_unstable();
            next.dedup();
            next.retain(|n| *n != id);
            frontier = next;
            if frontier.is_empty() {
                break;
            }
        }
        update_graph_counts();
        update_zoom_label();
        crate::ui::style_view::render_editor();
        set_status(&format!(
            "{label}: {nodes} {nw} {and} {edges} {ew} {added} ({hops} {hopw} {nodew} {id})",
            label = tr("Expand"),
            nw = tr("nodes"),
            and = tr("and"),
            ew = tr("edges"),
            added = tr("added"),
            hopw = tr("hop(s) around"),
            nodew = tr("Node")
        ));
    });
}

fn do_run() {
    let tr = |s: &str| crate::i18n::t(s);
    let Some(handle) = active_handle() else {
        set_status(&tr("connect to a DB first (above)"));
        return;
    };
    let raw = current_query();
    // Round 18: Gate blocks mutations in read-only mode, otherwise a confirmation prompt
    if let Err(msg) = crate::db::gql_gate::check_readonly(&raw) {
        set_status(&msg);
        return;
    }
    if crate::db::gql_gate::is_mutation_gql(&raw) {
        // Round 30 (N11): destructive queries (DELETE/DETACH/DROP/REMOVE) get their own,
        // unambiguous confirmation — previously "deletes everything" and "creates" looked the same.
        let destructiv = crate::db::gql_gate::is_destructive_gql(&raw);
        let preview = raw.chars().take(300).collect::<String>();
        let msg = if destructiv {
            format!(
                "{}\n\n{}\n\n{}",
                tr("DESTRUCTIVE: This query deletes or removes data and cannot be undone."),
                preview,
                tr("Really execute?")
            )
        } else {
            format!("{}\n\n{}\n\n{}", tr("This query modifies data:"), preview, tr("Execute?"))
        };
        let ok = web_sys::window()
            .and_then(|w| w.confirm_with_message(&msg).ok())
            .unwrap_or(false);
        if !ok {
            set_status(&(if destructiv { tr("cancelled (destructive query)") } else { tr("cancelled") }));
            return;
        }
    }
    let sql = params::substitute_params(&raw, &read_params());
    set_status(&tr("running …"));
    let gen = RUN_GEN.with(|g| {
        let n = g.get() + 1;
        g.set(n);
        n
    });
    spawn_local(async move {
        let r = run_with_timeout(&handle, &sql).await;
        // A26: cancelled in the meantime — discard the result
        if RUN_GEN.with(|g| g.get()) != gen {
            return;
        }
        let mut merge_note = String::new();
        let want_3d = WANT_3D.with(|w| *w.borrow());
        if r.ok {
            LAST_RESULT.with(|l| *l.borrow_mut() = Some(r.raw.clone()));
            LAST_RUN.with(|l| *l.borrow_mut() = Some(r.clone()));
            let body = LAST_RESULT.with(|l| l.borrow().clone()).unwrap_or_default();
            // UX round 2, point 5.1: the Graph Canvas is always at the top — remount after every run
            if !body.is_empty() {
                if crate::view::canvas::merge_on() && crate::view::canvas::graph_counts().0 > 0 {
                    // Round 31 (A12): merge instead of replace — existing positions are kept
                    let st = crate::view::canvas::merge_body(&body);
                    // Round 31: append the merge numbers to the final status — an own
                    // set_status would be overwritten by the success message below.
                    merge_note = format!(
                        "{}: +{} {}, +{} {}, {} {} · {} {} {} · ",
                        tr("Merge"),
                        st.added_nodes,
                        tr("nodes"),
                        st.added_edges,
                        tr("edges"),
                        st.updated_nodes,
                        tr("updated"),
                        tr("Graph"),
                        crate::view::canvas::graph_counts().0,
                        tr("nodes")
                    );
                } else if let Err(e) = crate::view::canvas::mount("graph-canvas", &body) {
                    set_status(&format!("{}: {e}", tr("2D error")));
                }
                apply_physics_default();
                // Re-render the Style editor with the labels of the new graph
                crate::ui::style_view::render_editor();
                // Round 11: show the Nodes/Edges of the drawn graph
                update_graph_counts();
                // Round 12: the mount auto-fits (canvas::mount/fit3d), only update the label
                update_zoom_label();
            }
            if want_3d {
                set_dim(3);
                update_zoom_label();
            }
        }
        let status = if r.ok {
            format!("{merge_note}Query successful · {:.1} ms · Rows {}", r.ms, r.rows_returned)
        } else if r.error.as_deref().unwrap_or("").starts_with(&tr("Timeout of")) {
            format!(
                "{} · {} {} ms",
                tr("Error"),
                tr("Timeout of"),
                RUN_TIMEOUT_MS.with(|t| t.get())
            )
        } else {
            format!("{} · {:.1} ms", tr("Error"), r.ms)
        };
        set_status(&status);
        ROWS_SHOWN.with(|c| c.set(ROWS_CHUNK));
        render_results(&r);
        if r.ok {
            let mut lib = library::load();
            lib.record_history(&raw);
            library::persist(&lib);
            render_library();
            crate::ui::analysis_view::render_explain_pub();
        }
    });
}

/// Activate an editor tab (Query/Parameters/Style/Library) — Round 14: the Library is now
/// a pane inside the editor instead of a page switch.
pub fn activate_editor_tab(name: &str) {
    for (id, pane) in [("pane-query", "query"), ("pane-params", "params"), ("pane-style", "style"), ("pane-library", "library")] {
        if let Some(e) = el(id) {
            e.set_hidden(pane != name);
        }
    }
    set_active_etab(name);
    if name == "library" {
        crate::ui::library_view::render_library_tab();
    }
}

fn set_active_etab(name: &str) {
    let doc = document();
    let Ok(tl) = doc.query_selector_all(".editor-tabs .tab") else { return };
    let mut tv: Vec<web_sys::Element> = Vec::new();
    each_node(tl, |t| tv.push(t));
    for t in tv {
        let e = t.unchecked_into::<web_sys::HtmlElement>();
        let on = e.get_attribute("data-tab").unwrap_or_default() == name;
        e.set_class_name(if on { "tab active" } else { "tab" });
    }
}

fn set_active_rtab(name: &str) {
    let doc = document();
    let Ok(tl) = doc.query_selector_all(".result-tabs .tab") else { return };
    let mut tv: Vec<web_sys::Element> = Vec::new();
    each_node(tl, |t| tv.push(t));
    for t in tv {
        let e = t.unchecked_into::<web_sys::HtmlElement>();
        let on = e.get_attribute("data-rtab").unwrap_or_default() == name;
        e.set_class_name(if on { "tab active" } else { "tab" });
    }
}

fn diff_table(cols: &[String], rows: &[Vec<String>]) -> String {
    let mut h = String::from("<table class=\"result-table\"><thead><tr>");
    for c in cols {
        h.push_str(&format!("<th>{}</th>", html_escape(c)));
    }
    h.push_str("</tr></thead><tbody>");
    for r in rows {
        h.push_str("<tr>");
        for c in r {
            h.push_str(&format!("<td>{}</td>", html_escape(c)));
        }
        h.push_str("</tr>");
    }
    h.push_str("</tbody></table>");
    h
}

fn html_escape(s: &str) -> String {
    // Round 30 (N5): delegates to the canonical escaper in canvas::esc_html
    crate::view::style::esc_html(s)
}

fn render_library() {
    let tr = |s: &str| crate::i18n::t(s);
    let doc = document();
    let Some(el) = doc.get_element_by_id("lib-list") else { return };
    let lib = library::load();
    let tab = LIB_TAB.with(|t| t.get());
    // Round 31 (N13): two tabs instead of one mixed list — history and collections
    // were previously shown one below the other, and the history was truncated to 10 entries.
    let mut html = format!(
        "<div class=\"lib-tabs\">\
           <button class=\"lib-tab{}\" data-libt=\"0\">{} ({})</button>\
           <button class=\"lib-tab{}\" data-libt=\"1\">{} ({})</button>\
         </div>",
        if tab == 0 { " active" } else { "" },
        tr("History"),
        lib.history.len(),
        if tab == 1 { " active" } else { "" },
        tr("Collections"),
        lib.collections.len()
    );
    if tab == 0 {
        if lib.history.is_empty() {
            html.push_str(&format!("<p class=\"hint\">{}</p>", tr("No queries have run yet.")));
        } else {
            html.push_str(&format!("<button class=\"btn lib-clear\" data-libclear=\"1\">{}</button>", tr("Clear history")));
        }
        for (i, q) in lib.history.iter().enumerate() {
            html.push_str(&format!(
                "<div class=\"lib-item\" data-q=\"{}\"><em class=\"lib-idx\">{}</em>{}</div>",
                crate::db::client::json_escape(q).replace('"', "&quot;"),
                i + 1,
                html_escape(q)
            ));
        }
    } else {
        if lib.collections.is_empty() {
            html.push_str(&format!("<p class=\"hint\">{}</p>", tr("No collection saved yet (enter a name, then save).")));
        }
        for (n, q) in &lib.collections {
            html.push_str(&format!(
                "<div class=\"lib-item\" data-q=\"{}\"><strong>{}</strong>: {}</div>",
                crate::db::client::json_escape(q).replace('"', "&quot;"),
                html_escape(n),
                html_escape(q)
            ));
        }
    }
    el.set_inner_html(&html);
}

fn open_palette(filter: &str) {
    let doc = document();
    if let Some(p) = el("palette") {
        p.set_hidden(false);
    }
    if let Some(input) = doc.get_element_by_id("palette-input") {
        input.unchecked_into::<web_sys::HtmlInputElement>().set_value(filter);
    }
    render_palette(filter);
}

fn render_palette(filter: &str) {
    let tr = |s: &str| crate::i18n::t(s);
    let doc = document();
    let Some(list) = doc.get_element_by_id("palette-list") else { return };
    // The items double as data-cmd keys (compared in wire()); only the display text is translated.
    let mut items: Vec<String> = vec![
        "Run query".into(),
        "Share query".into(),
        "Save to collection".into(),
        "Toggle theme".into(),
        "Focus query builder".into(),
    ];
    // Auto-complete from the live schema (best effort)
    if let Some(h) = active_handle() {
        let url = format!("{}/schema", h.base_url);
        let items_ref = &mut items;
        spawn_local(async move {
            if let Ok(body) = crate::db::client::get(&url, "").await {
                let _ = body;
            }
        });
        let _ = items_ref;
        // Schema synchronously via cache: the Topbar stores it — here simply keywords + labels from the last fetch
    }
    let f = filter.to_lowercase();
    let html = items
        .iter()
        .filter(|i| f.is_empty() || i.to_lowercase().contains(&f))
        .map(|i| format!("<div class=\"palette-item\" data-cmd=\"{i}\">{}</div>", tr(i)))
        .collect::<Vec<_>>()
        .join("");
    list.set_inner_html(&html);
}

pub fn wire() {
    let tr = |s: &str| crate::i18n::t(s);
    let doc = document();

    // Editor: highlighting + "/"-picker + Ctrl+Enter + Ctrl+Space
    let ta = doc.get_element_by_id("editor").expect("no editor").unchecked_into::<web_sys::HtmlTextAreaElement>();
    {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            sync_highlight();
            update_slash_picker();
        }) as Box<dyn FnMut(_)>);
        ta.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    {
        let cb = Closure::wrap(Box::new(move |e: web_sys::KeyboardEvent| {
            if e.ctrl_key() && key_of(&e) == "Enter" {
                e.prevent_default();
                do_run();
            }
            if e.ctrl_key() && key_of(&e) == " " {
                e.prevent_default();
                open_palette("");
            }
            // "/"-picker: Escape closes, Enter takes the first hit, arrows navigate
            if let Some(p) = el("slash-picker") {
                if !p.hidden() {
                    if key_of(&e) == "Escape" {
                        e.prevent_default();
                        p.set_hidden(true);
                    } else if key_of(&e) == "Enter" {
                        e.prevent_default();
                        if let Some(first) = p.query_selector(".slash-item").ok().flatten() {
                            first.unchecked_into::<web_sys::HtmlElement>().click();
                        }
                    } else if key_of(&e) == "ArrowDown" || key_of(&e) == "ArrowUp" {
                        e.prevent_default();
                        let items = p.query_selector_all(".slash-item").ok();
                        let n = items.map(|l| l.length()).unwrap_or(0);
                        if n > 0 {
                            let cur = p.query_selector(".slash-item.active").ok().flatten().and_then(|e2| e2.get_attribute("data-idx")).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
                            let next = if key_of(&e) == "ArrowDown" { (cur + 1) % n } else { (cur + n - 1) % n };
                            if let Ok(list) = p.query_selector_all(".slash-item") {
                                for i in 0..list.length() {
                                    if let Some(it) = list.item(i) {
                                        let on = i == next;
                                        it.unchecked_into::<web_sys::HtmlElement>().set_class_name(if on { "slash-item active" } else { "slash-item" });
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }) as Box<dyn FnMut(_)>);
        ta.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    sync_highlight();

    // Tabs Query/Parameters/Style (+ Query Library as quick access)
    let tab_list = doc.query_selector_all(".editor-tabs .tab").unwrap();
    let mut tabs: Vec<web_sys::Element> = Vec::new();
    each_node(tab_list, |t| tabs.push(t));
    for tab in tabs {
        let tab = tab.unchecked_into::<web_sys::HtmlElement>();
        let name = tab.get_attribute("data-tab").unwrap_or_default();
        if name.is_empty() {
            continue; // #editor-collapse has its own handler
        }
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            activate_editor_tab(&name);
        }) as Box<dyn FnMut(_)>);
        tab.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // DB select (choose project/DB from the Sidecar root — UX round 2, point 5.5)
    refresh_db_select();
    if let Some(sel) = doc.get_element_by_id("query-db-select") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let key = sel_value("query-db-select");
            if key.is_empty() {
                return;
            }
            let Some(h) = active_handle() else { return };
            let base = h.base_url.clone();
            // Another database gets its own tab: switching here would silently change the
            // database of every other tab (the Sidecar used to hold a single one).
            set_status(&format!("{} {key} …", tr("Opening DB in a new tab")));
            crate::ui::topbar::open_db_tab(&base, &key);
        }) as Box<dyn FnMut(_)>);
        sel.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // "/"-picker: click inserts the query into the editor
    if let Some(p) = doc.get_element_by_id("slash-picker") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) else { return };
            if !t.class_name().contains("slash-item") {
                return;
            }
            let Some(gql) = t.get_attribute("data-gql") else { return };
            let gql = gql.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
            let doc = document();
            if let Some(ta) = doc.get_element_by_id("editor").and_then(|e| e.dyn_into::<web_sys::HtmlTextAreaElement>().ok()) {
                let cur = ta.value();
                // replace "/token" at the start of the text
                let replaced = if let Some(rest) = cur.strip_prefix('/') {
                    let _ = rest;
                    gql
                } else {
                    format!("{cur}{gql}")
                };
                ta.set_value(&replaced);
                sync_highlight();
            }
            if let Some(p) = el("slash-picker") {
                p.set_hidden(true);
            }
            set_status(&tr("Query inserted from the Library — press Run"));
        }) as Box<dyn FnMut(_)>);
        p.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Library entries in the query tab clickable (Watchlist class H: the entries were rendered with
    // data-q but no listener was ever set — clicking did nothing)
    // Round 31 (N6): "load more rows"
    if let Some(box_el) = doc.get_element_by_id("results") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target() else { return };
            let Ok(b) = t.dyn_into::<web_sys::HtmlElement>() else { return };
            if b.get_attribute("data-more").is_none() {
                return;
            }
            ROWS_SHOWN.with(|c| c.set(c.get() + ROWS_CHUNK));
            render_results_again();
        }) as Box<dyn FnMut(_)>);
        box_el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(list) = doc.get_element_by_id("lib-list") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) else { return };
            if let Some(tab) = t.get_attribute("data-libt") {
                LIB_TAB.with(|x| x.set(tab.parse::<u8>().unwrap_or(0)));
                render_library();
                return;
            }
            if t.get_attribute("data-libclear").is_some() {
                let mut lib = library::load();
                lib.history.clear();
                library::persist(&lib);
                render_library();
                set_status(&tr("History cleared"));
                return;
            }
            if !t.class_name().contains("lib-item") {
                return;
            }
            let Some(q) = t.get_attribute("data-q") else { return };
            let q = q.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
            set_editor_pub(&q);
            set_status(&tr("Query inserted from the Library — press Run"));
        }) as Box<dyn FnMut(_)>);
        list.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Add a parameter row
    if let Some(add) = doc.get_element_by_id("param-add") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let d = document();
            if let Some(rows) = d.get_element_by_id("param-rows") {
                let row = d.create_element("div").unwrap();
                row.set_class_name("param-row");
                row.set_inner_html(&format!(
                    "<input class=\"db-url\" placeholder=\"{}\"><input class=\"db-url\" placeholder=\"{}\">",
                    crate::i18n::t("name"),
                    crate::i18n::t("value")
                ));
                rows.append_child(&row).ok();
            }
        }) as Box<dyn FnMut(_)>);
        add.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Run / Share / Save
    for (id, action) in [("run-btn", 0u8), ("share-btn", 1), ("save-btn", 2)] {
        if let Some(btn) = doc.get_element_by_id(id) {
            let cb = Closure::wrap(Box::new(move |_: web_sys::Event| match action {
                0 => do_run(),
                1 => {
                    let q = current_query();
                    let enc = js_sys::encode_uri_component(&q);
                    let base = web_sys::window().unwrap().location().href().unwrap_or_default();
                    let url = format!("{}#q={}", base.split('#').next().unwrap_or(&base), enc);
                    let _ = web_sys::window().unwrap().location().set_hash(&format!("q={enc}"));
                    set_status(&format!("Share-Link: {url}"));
                }
                _ => {
                    let name = document()
                        .get_element_by_id("col-name")
                        .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
                        .map(|e| e.value())
                        .unwrap_or_default();
                    if name.is_empty() {
                        set_status(&tr("Collection name is missing"));
                        return;
                    }
                    let mut lib = library::load();
                    lib.save_collection(&name, &current_query());
                    library::persist(&lib);
                
    render_library();
                    set_status(&format!("{} {name}", tr("saved in")));
                }
            }) as Box<dyn FnMut(_)>);
            btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
            cb.forget();
        }
    }

    // Result tabs (UX round 2: Standard/Selection/3D/Summary; Graph Canvas is permanently visible at the top)
    let rtab_list = doc.query_selector_all(".result-tabs .tab").unwrap();
    let mut rtabs: Vec<web_sys::Element> = Vec::new();
    each_node(rtab_list, |t| rtabs.push(t));
    for tab in rtabs {
        let tab = tab.unchecked_into::<web_sys::HtmlElement>();
        let name = tab.get_attribute("data-rtab").unwrap_or_default();
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            show_rtab(&name);
            if name == "selection" {
                render_selection_pub();
            }
            set_active_rtab(&name);
        }) as Box<dyn FnMut(_)>);
        tab.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Expand/collapse results (UX round 2, point 5.4: hidden by default)
    if let Some(btn) = doc.get_element_by_id("results-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            if let Some(b) = el("results-body") {
                let now_hidden = !b.hidden();
                b.set_hidden(now_hidden);
                if let Some(t) = el("results-toggle") {
                    t.set_text_content(Some((if now_hidden { crate::i18n::t("Results ▸") } else { crate::i18n::t("Results ▾") }).as_str()));
                }
            }
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Zoom buttons — act on the 2D OR 3D Canvas depending on the active mode (Round 4)
    // Round 18: load the Gate + toggle
    crate::db::gql_gate::load_readonly();
    if let Some(btn) = doc.get_element_by_id("gate-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let next = !crate::db::gql_gate::readonly();
            crate::db::gql_gate::set_readonly(next);
            refresh_badges();
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    refresh_badges();
    // Round 17: Layout switcher
    if let Some(sel) = doc.get_element_by_id("layout-select") {
        js_sys::Reflect::set(&sel, &JsValue::from_str("value"), &JsValue::from_str(&crate::view::canvas::layout_kind().to_string())).ok();
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let kind = doc_select_value("layout-select").parse::<u8>().unwrap_or(1);
            crate::view::canvas::set_layout(kind);
            apply_physics_default();
            update_zoom_label();
            refresh_badges();
        }) as Box<dyn FnMut(_)>);
        sel.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Expand hops: persist the toolbar select like the Settings page does (set-expand-hops),
    // otherwise the choice is lost on reload and diverges from the Settings value.
    if let Some(sel) = doc.get_element_by_id("expand-hops") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let mut s = crate::appearance::web::load();
            s.expand_hops = doc_select_value("expand-hops").parse::<u32>().unwrap_or(1).clamp(1, 3);
            crate::appearance::web::save(&s);
        }) as Box<dyn FnMut(_)>);
        sel.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Round 17: search with jump to the next hit — Enter only: keydown fires before the
    // input value updates, so reacting to every key searched stale text (first keystroke
    // searched "") and made the canvas jump on each keystroke. Typing is covered by the
    // live hit list (input event below).
    if let Some(inp) = doc.get_element_by_id("graph-search") {
        let idx = std::rc::Rc::new(std::cell::Cell::new(usize::MAX));
        let idx2 = idx.clone();
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let key = e
                .dyn_ref::<web_sys::KeyboardEvent>()
                .map(|k| k.key())
                .unwrap_or_default();
            if key != "Enter" {
                return;
            }
            let q = doc_select_value("graph-search");
            if q.trim().is_empty() {
                set_status(&tr("no hit"));
                return;
            }
            let hits = crate::view::canvas::search_nodes(&q, 200);
            if hits.is_empty() {
                set_status(&tr("no hit"));
                return;
            }
            let i = idx.get().wrapping_add(1) % hits.len();
            idx.set(i);
            let (id, label, node_key) = hits[i].clone();
            if crate::view::canvas::focus_node(id) {
                set_status(&format!("{} {}/{}: {} · {}", tr("Hit"), i + 1, hits.len(), label, node_key));
                // Round 24: the search sets the selection — follow up on the selection tab (focus/path buttons)
                render_selection_pub();
                refresh_badges();
            }
        }) as Box<dyn FnMut(_)>);
        inp.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
        // Round 31 (A13): hit list live while typing; a new query restarts the Enter cycle
        // (usize::MAX — wrapping_add(1) makes the first Enter land on hit 1).
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            idx2.set(usize::MAX);
            let q = doc_select_value("graph-search");
            render_search_hits(&q);
            if let Some(b) = el("edge-search-hits") {
                b.set_hidden(true);
            }
        }) as Box<dyn FnMut(_)>);
        inp.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Round 31 (A13): clicking a hit jumps there
    if let Some(list) = doc.get_element_by_id("search-hits") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target() else { return };
            let Ok(hit) = t.dyn_into::<web_sys::HtmlElement>() else { return };
            let Some(id) = hit.get_attribute("data-search-id").and_then(|v| v.parse::<u64>().ok()) else { return };
            if crate::view::canvas::focus_node(id) {
                set_status(&format!("{}: Node {id}", tr("Jumped to hit")));
                render_selection_pub();
                refresh_badges();
            }
            if let Some(b) = el("search-hits") {
                b.set_hidden(true);
            }
        }) as Box<dyn FnMut(_)>);
        list.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Round 31 (A26): cancel the running query
    if let Some(btn) = doc.get_element_by_id("run-cancel") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            cancel_run_pub();
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Round 31 (N12): import a GEXF file
    if let Some(input) = doc.get_element_by_id("gexf-file") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(target) = e.target() else { return };
            let Ok(input) = target.dyn_into::<web_sys::HtmlInputElement>() else { return };
            let Some(files) = input.files() else { return };
            let Some(file) = files.get(0) else { return };
            let name = file.name();
            let reader = web_sys::FileReader::new().expect("FileReader");
            let r2 = reader.clone();
            let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
                let text = r2.result().ok().and_then(|v| v.as_string()).unwrap_or_default();
                match crate::view::gexf::parse(&text) {
                    Ok((graph, rep)) => {
                        if let Err(err) = crate::view::canvas::mount_graph("graph-canvas", graph) {
                            set_gexf_status(&format!("{}: {err}", tr("Import failed")));
                            return;
                        }
                        update_graph_counts();
                        update_zoom_label();
                        crate::ui::style_view::render_editor();
                        set_gexf_status(&format!(
                            "{}: {} {}, {} {}{}",
                            name,
                            rep.nodes,
                            tr("nodes"),
                            rep.edges,
                            tr("edges imported"),
                            if rep.dangling_edges > 0 {
                                format!(" ({} {})", rep.dangling_edges, tr("edge(s) without end nodes skipped"))
                            } else {
                                String::new()
                            }
                        ));
                    }
                    Err(err) => set_gexf_status(&format!("{}: {err}", tr("GEXF error"))),
                }
            }) as Box<dyn FnMut(_)>);
            reader.set_onload(Some(cb.as_ref().unchecked_ref()));
            cb.forget();
            let _ = reader.read_as_text(&file);
        }) as Box<dyn FnMut(_)>);
        input.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Round 31 (A12): merge on/off
    if let Some(btn) = doc.get_element_by_id("merge-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let on = !crate::view::canvas::merge_on();
            crate::view::canvas::set_merge(on);
            sync_mode_toggles();
            set_status(&(if on {
                tr("Merge on: new results are unioned via the IDs, positions are kept")
            } else {
                tr("Merge off: new results replace the graph")
            }));
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Round 31 (A16): isolate — draw only the neighbourhood
    if let Some(btn) = doc.get_element_by_id("isolate-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let on = !crate::view::canvas::isolate_on();
            // Toolbar review: isolate works on the focus neighborhood — with a selection
            // but no focus set it was a silent no-op. Derive the 1-hop focus from the
            // selection so the button delivers what its label promises. focus_active()
            // (not focus_info()) — a group focus leaves FOCUS at (0,0) and must not be
            // overwritten (smoke A19).
            if on && !crate::view::canvas::focus_active() {
                if let Some((id, _, _)) = crate::view::canvas::selected_node() {
                    crate::view::canvas::set_focus(id, 1);
                }
            }
            crate::view::canvas::set_isolate(on);
            crate::view::canvas::request_redraw();
            sync_mode_toggles();
            refresh_badges();
            set_status(&(if on {
                if crate::view::canvas::focus_active() {
                    tr("Isolate on: only the neighbourhood of the selected node is visible")
                } else {
                    tr("Isolate on: select a Node — its neighbourhood stays visible")
                }
            } else {
                tr("Isolate off: the whole graph is visible again")
            }));
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Round 17: show/hide the Legend + fill it
    if let Some(btn) = doc.get_element_by_id("legend-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let Some(box_el) = el("graph-legend") else { return };
            let show = box_el.hidden();
            box_el.set_hidden(!show);
            if show {
                render_legend();
            }
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Round 17: Minimap click centers the view
    if let Some(mm) = doc.get_element_by_id("graph-minimap") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::MouseEvent| {
            let target = e.current_target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok());
            let Some(target) = target else { return };
            let w = target.client_width().max(1) as f64;
            let h = target.client_height().max(1) as f64;
            crate::view::canvas::minimap_goto(
                (e.offset_x() as f64 / w).clamp(0.0, 1.0),
                (e.offset_y() as f64 / h).clamp(0.0, 1.0),
            );
        }) as Box<dyn FnMut(_)>);
        mm.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(btn) = doc.get_element_by_id("fit-btn") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            fit_active();
            update_zoom_label();
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    for (id, f) in [("zoom-in-btn", 0u8), ("zoom-out-btn", 1), ("zoom-reset-btn", 2)] {
        if let Some(btn) = doc.get_element_by_id(id) {
            let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
                match f {
                    0 => zoom_active(1.2),
                    1 => zoom_active(1.0 / 1.2),
                    _ => reset_active(),
                }
                update_zoom_label();
            }) as Box<dyn FnMut(_)>);
            btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
            cb.forget();
        }
    }

    // 3D auto-rotation on/off (Round 4, 3D toolbar)
    if let Some(btn) = doc.get_element_by_id("autorot-toggle") {
        let btn2 = btn.clone();
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let on = crate::view::canvas3d::toggle_auto3d();
            btn2.set_text_content(Some(&crate::i18n::t(if on { "Auto-Rot: on" } else { "Auto-Rot: off" })));
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // 3D rotation reset (Round 4, 3D toolbar)
    if let Some(btn) = doc.get_element_by_id("rot-reset") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            crate::view::canvas3d::reset3d();
            update_zoom_label();
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Edges on/off — Round 8: independent flag per mode (2D: draw layer; 3D: GL lines)
    if let Some(btn) = doc.get_element_by_id("edges-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            if DIM.with(|d| d.get()) == 3 {
                crate::view::canvas3d::toggle_edges3d();
            } else {
                crate::view::canvas::toggle_edges();
            }
            sync_mode_toggles();
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Toolbar review: Nodes on/off (global draw filter) + Max-Nodes cap, both persisted
    // under their own localStorage keys (same pattern as the gate, ogui-gate).
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        if let Ok(Some(v)) = storage.get_item("ogui-nodes-visible") {
            crate::view::canvas::set_nodes_visible(v != "0");
        }
        if let Ok(Some(v)) = storage.get_item("ogui-max-nodes") {
            if let Ok(n) = v.parse::<usize>() {
                crate::view::canvas::set_max_nodes(n);
                if let Some(inp) = doc.get_element_by_id("max-nodes") {
                    let _ = js_sys::Reflect::set(&inp, &JsValue::from_str("value"), &JsValue::from_str(&n.to_string()));
                }
            }
        }
    }
    if let Some(btn) = doc.get_element_by_id("nodes-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let on = crate::view::canvas::toggle_nodes();
            if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
                let _ = storage.set_item("ogui-nodes-visible", if on { "1" } else { "0" });
            }
            sync_mode_toggles();
            refresh_badges();
            set_status(&if on {
                tr("Nodes: on")
            } else {
                tr("Nodes: off — edges between hidden nodes disappear too")
            });
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(inp) = doc.get_element_by_id("max-nodes") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let n = doc_select_value("max-nodes").trim().parse::<usize>().unwrap_or(0);
            crate::view::canvas::set_max_nodes(n);
            if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
                let _ = storage.set_item("ogui-max-nodes", &n.to_string());
            }
            refresh_badges();
            set_status(&format!(
                "{}: {}",
                tr("Max. Nodes"),
                if n == 0 { tr("all") } else { n.to_string() }
            ));
        }) as Box<dyn FnMut(_)>);
        inp.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Toolbar review: label filter control — shares the legend's HIDDEN_LABELS state.
    if let Some(sel) = doc.get_element_by_id("label-filter") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            render_label_filter_toggle_text();
        }) as Box<dyn FnMut(_)>);
        sel.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(btn) = doc.get_element_by_id("label-filter-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let label = doc_select_value("label-filter");
            if label.is_empty() {
                return;
            }
            let was_hidden = crate::view::canvas::label_hidden(&label);
            crate::view::canvas::set_label_hidden(&label, !was_hidden);
            render_label_filter_options();
            render_label_filter_toggle_text();
            if let Some(box_el) = el("graph-legend") {
                if !box_el.hidden() {
                    render_legend();
                }
            }
            refresh_badges();
            set_status(&format!(
                "{}: {label}",
                if was_hidden { tr("Label shown") } else { tr("Label hidden") }
            ));
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Toolbar review: edge search (types) with hit list and jump to the edge.
    if let Some(inp) = doc.get_element_by_id("edge-search") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let q = doc_select_value("edge-search");
            render_edge_hits(&q);
            if let Some(b) = el("search-hits") {
                b.set_hidden(true);
            }
        }) as Box<dyn FnMut(_)>);
        inp.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(list) = doc.get_element_by_id("edge-search-hits") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target() else { return };
            let Ok(hit) = t.dyn_into::<web_sys::HtmlElement>() else { return };
            let Some(idx) = hit.get_attribute("data-search-edge").and_then(|v| v.parse::<usize>().ok()) else { return };
            if crate::view::canvas::focus_edge(idx) {
                let desc = hit.text_content().unwrap_or_default();
                set_status(&format!("{}: {}", tr("Jumped to edge"), desc.trim()));
                if let Some(b) = el("edge-search-hits") {
                    b.set_hidden(true);
                }
                render_selection_pub();
                refresh_badges();
            }
        }) as Box<dyn FnMut(_)>);
        list.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Toolbar review: explicit Expand button for the selected node (double-click equivalent,
    // uses the expand-hops select) — makes the ANALYSIS group usable without knowing the
    // double-click gesture.
    if let Some(btn) = doc.get_element_by_id("expand-btn") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            if let Some((id, _, _)) = crate::view::canvas::selected_node() {
                expand_node_pub(id);
            } else {
                set_status(&tr("first click a Node in the graph"));
            }
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Toolbar review: analysis quick-access — opens the Analysis page, preselects the
    // algorithm and runs it (reuses the page's own wiring via analysis_view::run_quick).
    if let Some(btn) = doc.get_element_by_id("algo-quick-run") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let kind = doc_select_value("algo-quick");
            crate::ui::analysis_view::run_quick(&kind);
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Chain mode (Round 34): highlight the path instead of just drawing a line
    if let Some(btn) = doc.get_element_by_id("chain-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let on = crate::view::canvas::toggle_chain();
            if on {
                match crate::view::canvas::chain_hops() {
                    Some((n, e)) => set_status(&format!("{}: {n} {} · {e} {}", tr("Chain"), tr("nodes"), tr("edges highlighted"))),
                    None => set_status(&tr("Chain: on — no path set yet (node → \"Path from here\", then \"Path to here\")")),
                }
            } else {
                set_status(&tr("Chain: off"));
            }
            sync_mode_toggles();
            render_chain_list();
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Node labels on/off (Round 33) — independent of the Edge labels
    if let Some(btn) = doc.get_element_by_id("node-labels-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            crate::view::canvas::toggle_node_labels();
            sync_mode_toggles();
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Edge labels on/off (Round 33)
    if let Some(btn) = doc.get_element_by_id("edge-labels-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            crate::view::canvas::toggle_edge_labels();
            sync_mode_toggles();
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Axes on/off — Round 8: independent flag per mode (2D: cross at the origin; 3D: x/y/z lines)
    if let Some(btn) = doc.get_element_by_id("axes-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            if DIM.with(|d| d.get()) == 3 {
                crate::view::canvas3d::toggle_axes3d();
            } else {
                crate::view::canvas::toggle_axes();
            }
            sync_mode_toggles();
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Edges-only selection mode (Round 4)
    if let Some(btn) = doc.get_element_by_id("edge-mode") {
        let btn2 = btn.clone();
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let on = !crate::view::canvas::edge_mode();
            crate::view::canvas::set_edge_mode(on);
            btn2.set_class_name(if on { "btn active" } else { "btn" });
            btn2.set_text_content(Some(&crate::i18n::t(if on { "Edges only: on" } else { "Edges only" })));
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // 2D/3D switcher in the Canvas (point 5) — Round 7: track WANT_3D so new runs stay in the mode
    if let Some(btn) = doc.get_element_by_id("dim-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let d = DIM.with(|d| d.get());
            let nd = if d == 2 { 3 } else { 2 };
            WANT_3D.with(|w| *w.borrow_mut() = nd == 3);
            set_dim(nd);
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Graph fullscreen (point 5)
    if let Some(btn) = doc.get_element_by_id("fs-toggle") {
        let btn2 = btn.clone();
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            if let Some(area) = el("graph-area") {
                let cl = area.class_list();
                let on = !cl.contains("graph-fullscreen");
                if on { cl.add_1("graph-fullscreen").ok(); } else { cl.remove_1("graph-fullscreen").ok(); }
                btn2.set_text_content(Some(&(if on { tr("Exit fullscreen") } else { tr("Fullscreen") })));
                // Fullscreen changes the Canvas top edge — recompute the height budget
                apply_graph_height_limit();
            }
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Label aggregation on/off (Round 29)
    if let Some(btn) = doc.get_element_by_id("agg-toggle") {
        let btn2 = btn.clone();
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let on = crate::view::canvas::toggle_aggregate();
            btn2.set_text_content(Some(&if on { tr("Aggregate: on") } else { tr("Aggregate: off") }));
            btn2.set_class_name(if on { "btn active tb-all" } else { "btn tb-all" });
            let n = crate::view::canvas::aggregate_info().map(|(l, e)| format!("{l} {} · {e} {}", tr("labels"), tr("edges"))).unwrap_or_else(|| tr("off"));
            set_status(&format!("{}: {n}", tr("Aggregation")));
            refresh_badges();
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Show/hide the Graph Canvas toolbar (point 5; increment 2.5: second toggle in the
    // Groups row, both buttons stay in sync; toolbar-show remains the rescue when hidden).
    for id in ["toolbar-toggle", "toolbar-toggle-groups"] {
        if let Some(btn) = doc.get_element_by_id(id) {
            let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
                let hidden = el("graph-area")
                    .map(|a| !a.class_list().contains("toolbar-hidden"))
                    .unwrap_or(false);
                set_toolbar_hidden(hidden);
            }) as Box<dyn FnMut(_)>);
            btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
            cb.forget();
        }
    }
    // Show the Toolbar again: the toggles sit IN the Toolbar and are no longer
    // reachable with the Toolbar hidden (especially in fullscreen) (Round 25).
    if let Some(btn) = doc.get_element_by_id("toolbar-show") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            set_toolbar_hidden(false);
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Expand/collapse the editor (point 6.1)
    if let Some(btn) = doc.get_element_by_id("editor-collapse") {
        let btn2 = btn.clone();
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            if let Some(a) = el("editor-area") {
                let cl = a.class_list();
                let collapsed = !cl.contains("editor-collapsed");
                let _ = if collapsed { cl.add_1("editor-collapsed") } else { cl.remove_1("editor-collapsed") };
                btn2.set_text_content(Some(if collapsed { "Editor ▸" } else { "Editor ▾" }));
                btn2.set_attribute("aria-expanded", if collapsed { "false" } else { "true" }).ok();
            }
        }) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Toolbar groups (Round 36): chips switch groups of elements off
    wire_toolbar_groups();

    // Right-click menu on the node (Round 35)
    crate::view::canvas::install_node_menu();

    // Pattern search for chains (Round 34)
    if let Some(btn) = doc.get_element_by_id("chain-search") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| search_chains()) as Box<dyn FnMut(_)>);
        btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(sel) = doc.get_element_by_id("chain-hits") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::HtmlSelectElement>().ok()) else { return };
            let Ok(idx) = t.value().parse::<usize>() else { return };
            let chain = CHAIN_HITS.with(|c| c.borrow().get(idx).cloned());
            if let Some((ns, es)) = chain {
                crate::view::canvas::set_chain_path(ns, es);
                set_status(&format!("{}: {} {} {}", tr("Chains"), tr("Chain"), idx + 1, tr("highlighted")));
                sync_mode_toggles();
                render_chain_list();
                refresh_badges();
            }
        }) as Box<dyn FnMut(_)>);
        sel.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Chain bar: clicking a hop focuses it (Round 34) + initial state
    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
        wire_chain_list(&doc);
    }
    render_chain_list();

    // Resize handles: graph bottom/right/corner (point 5) + editor height (point 6.1)
    wire_graph_resize();
    wire_height_drag("editor-resize", "editor-area", "--editor-h", 64.0, 640.0);

    // Builder
    if let Some(go) = doc.get_element_by_id("b-go") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let d = document();
            let get = |id: &str| {
                d.get_element_by_id(id)
                    .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
                    .map(|e| e.value())
                    .unwrap_or_default()
            };
            let limit: usize = get("b-limit").parse().unwrap_or(100);
            let q = builder::build_match(&get("b-label"), &get("b-prop"), &get("b-value"), limit);
            set_editor_value(&q);
            set_status(&tr("Query built — press Run"));
        }) as Box<dyn FnMut(_)>);
        go.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    // Palette: Cmd+K global, Esc closes, click on item
    {
        let cb = Closure::wrap(Box::new(move |e: web_sys::KeyboardEvent| {
            if e.ctrl_key() && key_of(&e).to_lowercase() == "k" {
                e.prevent_default();
                open_palette("");
            }
            if key_of(&e) == "Escape" {
                if let Some(p) = el("palette") {
                    p.set_hidden(true);
                }
            }
        }) as Box<dyn FnMut(_)>);
        doc.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(input) = doc.get_element_by_id("palette-input") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            let v = document()
                .get_element_by_id("palette-input")
                .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
                .map(|e| e.value())
                .unwrap_or_default();
            render_palette(&v);
        }) as Box<dyn FnMut(_)>);
        input.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    if let Some(list) = doc.get_element_by_id("palette-list") {
        let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
            if let Some(t) = e.target() {
                if let Ok(target) = t.dyn_into::<web_sys::HtmlElement>() {
                    if target.class_name().contains("palette-item") {
                        let cmd = target.get_attribute("data-cmd").unwrap_or_default();
                        if let Some(p) = el("palette") {
                            p.set_hidden(true);
                        }
                        match cmd.as_str() {
                            "Run query" => do_run(),
                            "Toggle theme" => {
                                if let Some(b) = document().get_element_by_id("theme-toggle") {
                                    b.unchecked_into::<web_sys::HtmlElement>().click();
                                }
                            }
                            "Share query" => {
                                if let Some(b) = document().get_element_by_id("share-btn") {
                                    b.unchecked_into::<web_sys::HtmlElement>().click();
                                }
                            }
                            "Save to collection" => {
                                if let Some(b) = document().get_element_by_id("save-btn") {
                                    b.unchecked_into::<web_sys::HtmlElement>().click();
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }) as Box<dyn FnMut(_)>);
        list.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }

    if let Some(pt) = doc.get_element_by_id("physics-toggle") {
        let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
            crate::view::canvas::toggle_physics();
            if let Some(b) = el("physics-toggle") {
                let on = crate::view::canvas::is_running();
                b.set_text_content(Some(&if on { tr("Physics: on") } else { tr("Physics: off") }));
            }
        }) as Box<dyn FnMut(_)>);
        pt.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
        cb.forget();
    }
    // Physics Default (Settings) + initial zoom label + initial Toolbar mode (mode-2d)
    apply_physics_default();
    set_dim(2);
    update_zoom_label();
    // Round 6: couple the Toolbar labels to the real Default states (Auto-Rot off, Edges on, axes off)
    if let Some(b) = el("autorot-toggle") {
        let on = crate::view::canvas3d::auto3d();
        b.set_text_content(Some(&crate::i18n::t(if on { "Auto-Rot: on" } else { "Auto-Rot: off" })));
    }
    sync_mode_toggles();
    update_graph_counts();

    // Copy all / Download CSV / Pin / Compare
    for (id, action) in [("copy-btn", 0u8), ("download-btn", 1), ("pin-btn", 2), ("compare-btn", 3)] {
        if let Some(btn) = doc.get_element_by_id(id) {
            let cb = Closure::wrap(Box::new(move |_: web_sys::Event| {
                let run = LAST_RUN.with(|l| l.borrow().clone());
                let Some(r) = run else { set_status(&tr("no result to copy")); return };
                match action {
                    0 => {
                        let csv = crate::view::diff::to_csv(&r.columns, &r.rows);
                        let nav = web_sys::window().unwrap().navigator();
                        let cb = nav.clipboard();
                        let p = cb.write_text(&csv);
                        spawn_local(async move {
                            match wasm_bindgen_futures::JsFuture::from(p).await {
                                Ok(_) => set_status(&tr("copied to clipboard")),
                                Err(_) => set_status(&tr("clipboard denied (permission/context)")),
                            }
                        });
                    }
                    1 => {
                        let csv = crate::view::diff::to_csv(&r.columns, &r.rows);
                        let parts = js_sys::Array::new();
                        parts.push(&JsValue::from_str(&csv));
                        let Ok(blob) = web_sys::Blob::new_with_str_sequence(&parts) else {
                            set_status(&tr("blob error during CSV export"));
                            return;
                        };
                        let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
                            set_status(&tr("URL error during CSV export"));
                            return;
                        };
                        let doc = document();
                        let Ok(a) = doc.create_element("a") else { return };
                        let a = a.unchecked_into::<web_sys::HtmlElement>();
                        a.set_attribute("href", &url).ok();
                        a.set_attribute("download", CSV_FILENAME).ok();
                        let _ = doc.body().map(|b| b.append_child(&a));
                        a.click();
                        a.remove();
                        let _ = web_sys::Url::revoke_object_url(&url);
                        set_status(&tr("CSV downloaded"));
                    }
                    2 => {
                        PINNED.with(|p| *p.borrow_mut() = Some((r.columns.clone(), r.rows.clone())));
                        if let Some(el) = el("pin-status") {
                            el.set_text_content(Some(&format!("{}: {} {}", tr("pinned"), r.rows.len(), tr("rows"))));
                        }
                    }
                    _ => {
                        let pinned = PINNED.with(|p| p.borrow().clone());
                        let Some((pcols, prows)) = pinned else {
                            set_status(&tr("pin a result first"));
                            return;
                        };
                        let d = crate::view::diff::diff_rows(&r.rows, &prows);
                        let results = document().get_element_by_id("results").unwrap();
                        let mut html = format!(
                            "<p><strong>{}</strong> {} ({} {}): {}: {}, {}: {}, {}: {}</p>",
                            crate::i18n::t("Diff"),
                            tr("vs. pinned result"),
                            pcols.len(),
                            tr("columns"),
                            tr("only in current"),
                            d.only_a.len(),
                            tr("only in pinned"),
                            d.only_b.len(),
                            tr("common"),
                            d.common
                        );
                        if !d.only_a.is_empty() {
                            html.push_str(&format!("<h3>{}</h3>", tr("only in the current result")));
                            html.push_str(&diff_table(&r.columns, &d.only_a));
                        }
                        if !d.only_b.is_empty() {
                            html.push_str(&format!("<h3>{}</h3>", tr("only in the pinned result")));
                            html.push_str(&diff_table(&pcols, &d.only_b));
                        }
                        results.set_inner_html(&html);
                        set_status(&tr("Diff shown"));
                    }
                }
            }) as Box<dyn FnMut(_)>);
            btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref()).ok();
            cb.forget();
        }
    }

    render_library();

    // Wire the Style editor (loads the persisted stylesheet)
    crate::ui::style_view::wire();
    // Wire the Edit dialog (Node/Edge)
    crate::ui::edit_view::wire();
    // Wire the Assistant dock (Step 8)
    crate::ui::assistant_view::wire();

    // ?tab=<name> — initial active editor tab (screenshots/tests/deep links)
    let qstr = web_sys::window().unwrap().location().search().unwrap_or_default();
    if let Some(tab_param) = web_sys::UrlSearchParams::new_with_str(&qstr).ok().and_then(|p| p.get("tab")) {
        // F7: apply only known editor tabs; analysis/schema are separate pages (?page=)
        if ["query", "params", "style"].contains(&tab_param.as_str()) {
            for pane in ["query", "params", "style"] {
                if let Some(e) = el(&format!("pane-{pane}")) {
                    e.set_hidden(pane != tab_param);
                }
            }
            set_active_etab(&tab_param);
        }
    }
    // ?style=<json> — stylesheet from the URL (share feature; not persisted)
    if let Some(sj) = web_sys::UrlSearchParams::new_with_str(&qstr).ok().and_then(|p| p.get("style")) {
        let sheet = crate::view::style::StyleSheet::from_json_str(&sj);
        crate::view::style::set(sheet);
        crate::ui::style_view::render_editor();
    }

    // Auto-run via ?q= (screenshots/tests): fill the editor and run
    let search = web_sys::window().unwrap().location().search().unwrap_or_default();
    let hash_q = web_sys::window().unwrap().location().hash().unwrap_or_default();
    let hash_q = hash_q
        .strip_prefix('#')
        .and_then(|h| h.strip_prefix("q="))
        .and_then(|v| js_sys::decode_uri_component(v).ok())
        .and_then(|v| v.as_string());
    let q_param = web_sys::UrlSearchParams::new_with_str(&search).ok().and_then(|p| p.get("q")).or(hash_q);
    if let Some(enode) = web_sys::UrlSearchParams::new_with_str(&qstr).ok().and_then(|p| p.get("editnode")) {
        if let Ok(id) = enode.parse::<u64>() {
            // Deep link: open the Edit dialog for a node (after connect, independent of the run)
            crate::ui::edit_view::open_dialog_for_id(id);
        }
    }
    if let Some(q) = q_param {
        set_editor_value(&q);
        // ?graph=1 is compatible (the Canvas is at the top anyway); ?graph3d=1 switches to the 3D tab
        let want_3d = web_sys::UrlSearchParams::new_with_str(&search).ok().and_then(|p| p.get("graph3d")) == Some("1".into());
        WANT_3D.with(|w| *w.borrow_mut() = want_3d);
        do_run();
    }
    // ?results=1 expands the results area (Default: closed — UX round 2, point 5.4)
    if web_sys::UrlSearchParams::new_with_str(&search).ok().and_then(|p| p.get("results")) == Some("1".into()) {
        if let Some(b) = el("results-body") {
            b.set_hidden(false);
        }
        if let Some(t) = el("results-toggle") {
            t.set_text_content(Some(crate::i18n::t("Results ▾").as_str()));
        }
    }
}

/// Set the Graph toolbar hidden/shown and sync BOTH toggle buttons
/// (phase 2, increment 2.5: VIEW row + Groups row). toolbar-show uses this with false.
fn set_toolbar_hidden(hidden: bool) {
    if let Some(area) = el("graph-area") {
        let cl = area.class_list();
        if hidden {
            cl.add_1("toolbar-hidden").ok();
        } else {
            cl.remove_1("toolbar-hidden").ok();
        }
        let label = if hidden { crate::i18n::t("Toolbar on") } else { crate::i18n::t("Toolbar off") };
        for id in ["toolbar-toggle", "toolbar-toggle-groups"] {
            if let Some(t) = el(id) {
                t.set_text_content(Some(&label));
            }
        }
        // Without the toolbar its height is additionally available as canvas height.
        apply_graph_height_limit();
    }
}
