//! Legend markup (graph overlay): labels and edge types with counts, checkbox hides/shows.
//! Pure logic without DOM — testable on the host (round 30, N5: DB labels land masked in attributes).

use crate::view::style::esc_html;

/// HTML of the legend. `labels`/`edges`: (name, count, is hidden).
pub fn legend_html(labels: &[(String, usize, bool)], edges: &[(String, usize, bool)]) -> String {
    let tr = |s: &str| crate::i18n::t(s);
    // N9 (round 31): header row with counters and bulk toggles — previously there were only
    // individual clicks per row, with no overview of how much is currently hidden.
    let off = labels.iter().filter(|(_, _, h)| *h).count()
        + edges.iter().filter(|(_, _, h)| *h).count();
    let mut html = format!(
        "<h4>{legend} <span class=\"legend-sum\">{n_labels} {labels} · {n_edges} {edge_types} · {n_off} {off_lbl}</span></h4>\
         <div class=\"legend-actions\"><button class=\"legend-all\" data-legend-all=\"on\">{all_on}</button>\
         <button class=\"legend-all\" data-legend-all=\"off\">{all_off}</button></div>\
         <div class=\"legend-list\">",
        legend = tr("Legend"),
        n_labels = labels.len(),
        labels = tr("labels"),
        n_edges = edges.len(),
        edge_types = tr("edge types"),
        n_off = off,
        off_lbl = tr("off"),
        all_on = tr("all on"),
        all_off = tr("all off"),
    );
    for (label, count, hidden) in labels {
        html.push_str(&format!(
            "<label class=\"legend-row\"><input type=\"checkbox\" data-legend-label=\"{}\"{}> <span>{}</span> <em>{}</em></label>",
            esc_html(label),
            if *hidden { "" } else { " checked" },
            esc_html(label),
            count
        ));
    }
    for (label, count, hidden) in edges {
        html.push_str(&format!(
            "<label class=\"legend-row\"><input type=\"checkbox\" data-legend-edge=\"{}\"{}> <span>→ {}</span> <em>{}</em></label>",
            esc_html(label),
            if *hidden { "" } else { " checked" },
            esc_html(label),
            count
        ));
    }
    html.push_str("</div>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legend_escapes_attribute_values() {
        let labels = vec![("A\"<script>alert(1)</script>".to_string(), 3usize, false)];
        let edges = vec![("x' onmouseover='y".to_string(), 1usize, true)];
        let html = legend_html(&labels, &edges);
        assert!(!html.contains("<script"), "raw script tag in the legend HTML: {html}");
        assert!(html.contains("&quot;"), "quote not escaped: {html}");
        assert!(html.contains("&#39;"), "apostrophe not escaped: {html}");
        // attribute stays syntactically intact: exactly one data-legend-label with a masked value
        assert_eq!(html.matches("data-legend-label=\"").count(), 1);
        let attr = html
            .split("data-legend-label=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        assert!(!attr.contains('<') && !attr.contains('\''), "attribute value unclean: {attr}");
    }

    #[test]
    fn legend_marks_hidden_rows() {
        let labels = vec![("A".to_string(), 1usize, false), ("B".to_string(), 2usize, true)];
        let html = legend_html(&labels, &[]);
        assert_eq!(html.matches(" checked").count(), 1, "{html}");
    }
}
