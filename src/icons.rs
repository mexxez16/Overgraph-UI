//! Icon glyphs as simplified SVG sources (phase 2, increment 2.4).
//!
//! The glyphs are defined HERE in Rust (thick strokes: 2.5 at a 24 viewBox, round caps —
//! deliberately not thin) and injected at runtime as one stylesheet (<style id="ogui-icon-style">).
//! Two modes, switched in Appearance (Settings.icon_style, applied via data-icon-style):
//! - "glyphs" (default): SVG masks, monochrome via background-color: currentColor.
//!   The SVG alpha defines the shape; the mask paints it in the theme ink color.
//! - "emoji" (opt-in): the emoji tokens from 01-base-tokens.css (--icon-*).
//!
//! The per-icon off-switches (increment 2.3) live in 17-icons.css with HIGHER specificity
//! (html.icon-off-<key> …) than these injected enable rules, so they win in both modes
//! regardless of injection order. Panel labels (.tb-group) intentionally carry no icon:
//! one pseudo-element cannot combine a mask with text — the Groups chips carry the icons.

/// One glyph: settings key + inner SVG markup (the wrapper adds viewBox/stroke attributes).
pub struct Glyph {
    pub key: &'static str,
    pub body: &'static str,
}

/// All glyphs. Keys match appearance::ICON_KEYS; "analysis" is the sidebar chart,
/// "analyse" the toolbar flask.
pub const GLYPHS: &[Glyph] = &[
    Glyph { key: "query", body: "<circle cx='10' cy='10' r='6'/><path d='M14.5 14.5 L20 20'/>" },
    Glyph { key: "schema", body: "<rect x='4' y='4' width='16' height='16' rx='2'/><path d='M4 12 H20 M12 4 V20'/>" },
    Glyph { key: "analysis", body: "<path d='M4 4 V20 H20'/><path d='M7 16 L11 10 L14 13 L19 6'/>" },
    Glyph { key: "io", body: "<path d='M8 20 V6 M4 10 L8 6 L12 10'/><path d='M16 4 V18 M12 14 L16 18 L20 14'/>" },
    Glyph { key: "library", body: "<path d='M12 6 C10 4 6 4 4 6 V19 C6 17 10 17 12 19 C14 17 18 17 20 19 V6 C18 4 14 4 12 6 Z'/><path d='M12 6 V19'/>" },
    Glyph { key: "dbs", body: "<ellipse cx='12' cy='6' rx='7' ry='3'/><path d='M5 6 V18 C5 19.7 8.1 21 12 21 C15.9 21 19 19.7 19 18 V6'/><path d='M5 12 C5 13.7 8.1 15 12 15 C15.9 15 19 13.7 19 12'/>" },
    Glyph { key: "settings", body: "<circle cx='12' cy='12' r='6.5'/><circle cx='12' cy='12' r='2.5'/><path d='M12 2.5 V6 M12 18 V21.5 M2.5 12 H6 M18 12 H21.5 M5.3 5.3 L7.8 7.8 M16.2 16.2 L18.7 18.7 M18.7 5.3 L16.2 7.8 M7.8 16.2 L5.3 18.7' stroke-width='4.5'/>" },
    Glyph { key: "appearance", body: "<circle cx='12' cy='12' r='8.5'/><circle cx='8' cy='10' r='1.4' fill='black' stroke='none'/><circle cx='12' cy='7.5' r='1.4' fill='black' stroke='none'/><circle cx='16' cy='10' r='1.4' fill='black' stroke='none'/>" },
    Glyph { key: "theme", body: "<path d='M15 3 A9 9 0 1 0 21 15 A7 7 0 0 1 15 3 Z'/>" },
    Glyph { key: "assistant", body: "<path d='M4 5 H20 V15 H12 L8 19 V15 H4 Z'/>" },
    Glyph { key: "connect", body: "<path d='M8 5 L19 12 L8 19 Z' fill='black' stroke='none'/>" },
    Glyph { key: "disconnect", body: "<path d='M9 3 V8 M15 3 V8'/><path d='M6 8 H18 V12 A6 6 0 0 1 6 12 Z'/><path d='M12 18 V21'/>" },
    Glyph { key: "view", body: "<path d='M2 12 C6 5 18 5 22 12 C18 19 6 19 2 12 Z'/><circle cx='12' cy='12' r='3'/>" },
    Glyph { key: "show", body: "<path d='M4 6 H20 M4 12 H20 M4 18 H20'/>" },
    Glyph { key: "chain", body: "<rect x='2.5' y='9' width='10' height='6' rx='3'/><rect x='11.5' y='9' width='10' height='6' rx='3'/>" },
    Glyph { key: "analyse", body: "<path d='M10 3 H14 M11 3 V9 L6 20 H18 L13 9 V3'/><path d='M8.5 15 H15.5'/>" },
    Glyph { key: "edit", body: "<path d='M4 20 L5.5 14.5 L16 4 L20 8 L9.5 18.5 Z'/><path d='M14 6 L18 10'/>" },
    Glyph { key: "fullscreen", body: "<path d='M4 9 V4 H9 M15 4 H20 V9 M20 15 V20 H15 M9 20 H4 V15'/>" },
];

/// Selector targets per icon key — the ::before of each selector carries the icon.
/// Keys match appearance::ICON_KEYS. Panel labels (.tb-group) intentionally excluded
/// (see module doc: mask and text cannot share one pseudo-element).
pub const TARGETS: &[(&str, &[&str])] = &[
    ("query", &[".sidebar-item[data-page=\"query\"]"]),
    ("schema", &[".sidebar-item[data-page=\"schema\"]"]),
    ("analysis", &[".sidebar-item[data-page=\"analyse\"]"]),
    ("io", &[".sidebar-item[data-page=\"io\"]"]),
    ("library", &[".sidebar-item[data-page=\"library\"]"]),
    ("dbs", &[".sidebar-item[data-page=\"dbs\"]"]),
    ("settings", &[".sidebar-item[data-page=\"settings\"]"]),
    ("appearance", &[".sidebar-item[data-page=\"appearance\"]"]),
    ("theme", &["#theme-toggle"]),
    ("assistant", &["#assistant-toggle", "#sidebar-assistant"]),
    ("connect", &["#db-connect.btn-connect"]),
    ("disconnect", &["#db-connect.btn-disconnect"]),
    ("view", &[".tb-group-chip[data-tb-group=\"ansicht\"]"]),
    ("show", &[".tb-group-chip[data-tb-group=\"zeigen\"]"]),
    ("chain", &[".tb-group-chip[data-tb-group=\"kette\"]"]),
    ("analyse", &[".tb-group-chip[data-tb-group=\"analyse\"]"]),
    ("edit", &[".tb-group-chip[data-tb-group=\"bearbeiten\"]"]),
    ("fullscreen", &["#fs-toggle"]),
];

/// Full SVG document for one glyph: thick round strokes, black (masks use alpha only).
pub fn svg_document(body: &str) -> String {
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='black' stroke-width='2.5' stroke-linecap='round' stroke-linejoin='round'>{body}</svg>"
    )
}

/// Minimal percent-encoding for data-URIs: space, <, >, #, " must not appear raw.
/// Single quotes are valid unencoded in URIs and keep the SVG readable.
pub fn encode_data_uri(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 32);
    for c in s.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '#' => out.push_str("%23"),
            '"' => out.push_str("%22"),
            _ => out.push(c),
        }
    }
    out
}

/// `:root{--glyph-<key>:url("data:image/svg+xml,...");…}` for all glyphs.
pub fn glyph_tokens_css() -> String {
    let mut css = String::from(":root{");
    for g in GLYPHS {
        let uri = encode_data_uri(&svg_document(g.body));
        css.push_str(&format!("--glyph-{}:url(\"data:image/svg+xml,{}\");", g.key, uri));
    }
    css.push('}');
    css
}

/// Append ::before to EVERY selector of a comma-separated list — appending it only to the
/// joined string would style the leading elements themselves (that bug made the topbar
/// buttons invisible: background = currentColor on the element, contrast ratio 1).
fn with_before(selectors: &str) -> String {
    selectors
        .split(',')
        .map(|s| format!("{}::before", s.trim()))
        .collect::<Vec<_>>()
        .join(",")
}

/// Shared mask-box properties for one selector group (glyph mode).
fn mask_box(selectors: &str, size: &str, gap: &str) -> String {
    format!(
        "{}{{content:\"\";display:inline-block;width:{size};height:{size};margin-right:{gap};vertical-align:-.2rem;background-color:currentColor;-webkit-mask-repeat:no-repeat;mask-repeat:no-repeat;-webkit-mask-position:center;mask-position:center;-webkit-mask-size:contain;mask-size:contain}}",
        with_before(selectors)
    )
}

/// Shared emoji-box properties for one selector group (emoji mode).
fn emoji_box(selectors: &str, size: &str, gap: &str) -> String {
    format!(
        "{}{{content:\"\";display:inline-block;width:{size};margin-right:{gap};font-size:1.1rem;font-family:var(--font-display);text-align:center}}",
        with_before(selectors)
    )
}

/// Complete stylesheet for one mode. Enable rules deliberately use LOW specificity
/// (no html prefix) so the off-rules in 17-icons.css (html.icon-off-<key> …) always win.
pub fn mode_css(mode: &str) -> String {
    let emoji = mode == "emoji";
    let mut css = String::new();
    if !emoji {
        css.push_str(&glyph_tokens_css());
    }
    // Shared boxes per group.
    let groups: [(&str, &str, &str); 3] = [
        (".sidebar-item", "1.25rem", ".35rem"),
                ("#theme-toggle,#assistant-toggle,#db-connect", "1.25rem", ".35rem"),
        (".tb-group-chip", "1.1rem", ".3rem"),
    ];
    for (sel, size, gap) in groups {
        if emoji {
            css.push_str(&emoji_box(sel, size, gap));
        } else {
            css.push_str(&mask_box(sel, size, gap));
        }
    }
    // Per-icon rules.
    for (key, selectors) in TARGETS {
        for sel in *selectors {
            if emoji {
                css.push_str(&format!("{sel}::before{{content:var(--icon-{key})}}"));
            } else {
                css.push_str(&format!(
                    "{sel}::before{{-webkit-mask-image:var(--glyph-{key});mask-image:var(--glyph-{key})}}"
                ));
            }
        }
    }
    css
}

/// Inject (or replace) the icon stylesheet for one mode. Called from appearance::apply,
/// so startup, mode switches and icon toggles all re-apply through the same path.
#[cfg(target_arch = "wasm32")]
pub fn apply_icon_style(mode: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let css = mode_css(mode);
    if let Some(e) = doc.get_element_by_id("ogui-icon-style") {
        e.set_text_content(Some(&css));
        return;
    }
    if let Ok(style) = doc.create_element("style") {
        style.set_id("ogui-icon-style");
        style.set_text_content(Some(&css));
        if let Some(body) = doc.body() {
            let _ = body.append_child(&style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_document_has_viewbox_and_thick_stroke() {
        let svg = svg_document("<circle cx='12' cy='12' r='6'/>");
        assert!(svg.contains("viewBox='0 0 24 24'"));
        assert!(svg.contains("stroke-width='2.5'"));
        assert!(svg.contains("<circle cx='12' cy='12' r='6'/>"));
    }

    #[test]
    fn data_uri_encoding_escapes_the_critical_chars() {
        assert_eq!(encode_data_uri("a b<c>d#e\"f"), "a%20b%3Cc%3Ed%23e%22f");
        // single quotes stay readable and valid
        assert_eq!(encode_data_uri("stroke='black'"), "stroke='black'");
    }

    #[test]
    fn glyph_mode_has_tokens_and_masks_emoji_mode_has_content() {
        let glyphs = mode_css("glyphs");
        assert!(glyphs.contains("--glyph-query:url(\"data:image/svg+xml,"));
        assert!(glyphs.contains("mask-image:var(--glyph-query)"));
        assert!(!glyphs.contains("content:var(--icon-query)"));
        let emoji = mode_css("emoji");
        assert!(emoji.contains("content:var(--icon-query)"));
        assert!(!emoji.contains("--glyph-query"));
        // unknown mode falls back to glyphs (default)
        assert!(mode_css("kaputt").contains("mask-image"));
    }

    #[test]
    fn targets_cover_every_icon_key() {
        for g in GLYPHS {
            assert!(TARGETS.iter().any(|(k, _)| *k == g.key), "missing target for {}", g.key);
        }
        assert_eq!(GLYPHS.len(), TARGETS.len());
    }

    #[test]
    fn every_generated_selector_targets_a_pseudo_element() {
        // Regression: a joined selector list with ::before only on the last entry styled
        // the leading ELEMENTS themselves (invisible topbar buttons, contrast ratio 1).
        for mode in ["glyphs", "emoji"] {
            let css = mode_css(mode);
            for rule in css.split('}') {
                let Some((selector, _)) = rule.split_once('{') else { continue };
                if selector.contains(":root") {
                    continue; // token block, no pseudo intended
                }
                for sel in selector.split(',') {
                    let sel = sel.trim();
                    if sel.is_empty() {
                        continue;
                    }
                    assert!(
                        sel.ends_with("::before"),
                        "selector without ::before in {mode} mode: {sel}"
                    );
                }
            }
        }
    }
}
