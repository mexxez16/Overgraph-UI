//! The checks of the Smoke-Test — ported from the Node script, in the same order.
//!
//! Principle: the JS expressions only read state from the browser; evaluation happens in Rust.
//! Everything that comes from the last drawn frame goes through `wait_for` (forces frames).

#![allow(dead_code)]

use crate::harness::{capture_num, Harness};
use crate::provision::DB_KEY;
use regex::Regex;
use serde_json::Value;

fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn n(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(|x| x.as_f64()).unwrap_or(f64::NAN)
}

fn cap<'a>(c: &'a regex::Captures<'a>, i: usize) -> &'a str {
    c.get(i).map(|g| g.as_str()).unwrap_or("")
}

fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(|x| x.as_bool()).unwrap_or(false)
}

/// Node count from a `#graph-counts` text ("102 nodes · 91 edges" -> 102).
fn nodes_in(counts: &str) -> Option<f64> {
    Regex::new(r"(\d+)\s*nodes").ok()?.captures(counts)?.get(1)?.as_str().parse().ok()
}

/// Waits for a JSON result that satisfies `done`, forcing frames in the process.
/// When time runs out, the last value is returned — the check decides.
/// Clicks an element by ID; `false` if it is missing.
fn klick(h: &mut Harness, id: &str) -> bool {
    let expr = format!("(() => {{ const b = document.getElementById('{id}'); if (!b) return false; b.click(); return true; }})()");
    matches!(h.eval(&expr), Value::Bool(true))
}

fn wait_json(h: &mut Harness, timeout_ms: u64, expr: &str, done: impl Fn(&Value) -> bool) -> Value {
    let start = std::time::Instant::now();
    loop {
        let _ = h.cdp.screenshot_b64(None);
        let v = h.eval(expr);
        if done(&v) || start.elapsed() > std::time::Duration::from_millis(timeout_ms) {
            return v;
        }
        Harness::sleep(220);
    }
}

fn wait_text(h: &mut Harness, timeout_ms: u64, expr: &str, done: impl Fn(&str) -> bool) -> String {
    let start = std::time::Instant::now();
    loop {
        let _ = h.cdp.screenshot_b64(None);
        let v = h.text(expr);
        if done(&v) || start.elapsed() > std::time::Duration::from_millis(timeout_ms) {
            return v;
        }
        Harness::sleep(220);
    }
}

/// Screen capture of a rectangle in CSS pixels, clipped to the viewport.
fn shot(h: &mut Harness, rect: (f64, f64, f64, f64)) -> String {
    let (x, y, w, hh) = rect;
    let vp = h.eval("({ w: innerWidth, h: innerHeight })");
    let vw = if n(&vp, "w").is_finite() { n(&vp, "w") } else { 1200.0 };
    let vh = if n(&vp, "h").is_finite() { n(&vp, "h") } else { 800.0 };
    let x0 = x.max(0.0);
    let y0 = y.max(0.0);
    let x1 = (x + w).min(vw);
    let y1 = (y + hh).min(vh);
    let clip = (x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0));
    match h.cdp.screenshot_b64(Some(clip)) {
        Ok(v) => v,
        Err(e) => {
            h.problems.push(format!("Screenshot: {e}"));
            String::new()
        }
    }
}

const JS_STATE: &str = r#"(() => {
  const t = (id) => { const e = document.getElementById(id); return e ? e.textContent.trim() : null; };
  return {
    title: document.title,
    badgeVisible: t('badge-visible'),
    badgeFrame: t('badge-frame'),
    fps: t('fps-badge'),
    zoom: t('zoom-label'),
    counts: t('graph-counts'),
    conn: t('conn-status'),
    tabs: document.querySelectorAll('#db-tabs .db-tab').length,
    runStatus: t('run-status'),
  };
})()"#;

const JS_PIXELS_2D: &str = r#"(() => {
  const cv = document.getElementById('graph-canvas');
  if (!cv || cv.clientWidth === 0) return { err: 'canvas missing or invisible' };
  const ctx = cv.getContext('2d');
  const im = ctx.getImageData(0, 0, cv.width, cv.height).data;
  let n = 0;
  for (let i = 0; i < im.length; i += 4) {
    if (Math.abs(im[i] - 250) > 6 || Math.abs(im[i + 1] - 248) > 6 || Math.abs(im[i + 2] - 244) > 6) n++;
  }
  return { px: n, w: cv.width, h: cv.height };
})()"#;

const JS_PIXELS_3D: &str = r#"(async () => {
  const cv = document.getElementById('graph3d-canvas');
  if (!cv || cv.clientWidth === 0) return { err: 'canvas missing or invisible' };
  const gl = cv.getContext('webgl');
  const attrs = gl.getContextAttributes ? gl.getContextAttributes() : {};
  const url = cv.toDataURL();
  const img = new Image();
  await new Promise((res, rej) => { img.onload = res; img.onerror = rej; img.src = url; });
  const c = document.createElement('canvas');
  c.width = img.width; c.height = img.height;
  const cx = c.getContext('2d');
  cx.drawImage(img, 0, 0);
  const im = cx.getImageData(0, 0, c.width, c.height).data;
  let n = 0;
  for (let i = 0; i < im.length; i += 4) {
    if (im[i + 3] > 10 && (Math.abs(im[i] - 250) > 6 || Math.abs(im[i + 1] - 247) > 6 || Math.abs(im[i + 2] - 240) > 6)) n++;
  }
  return { px: n, buf: cv.width + 'x' + cv.height, css: cv.clientWidth + 'x' + cv.clientHeight, preserve: !!attrs.preserveDrawingBuffer,
    bufOk: cv.width === Math.round(cv.clientWidth * devicePixelRatio) && cv.height === Math.round(cv.clientHeight * devicePixelRatio),
    dpr: devicePixelRatio };
})()"#;

const JS_SOFT_EDGES: &str = r#"(async () => {
  const cv = document.getElementById('graph3d-canvas');
  if (!cv || cv.clientWidth === 0) return { err: 'canvas missing or invisible' };
  const gl = cv.getContext('webgl');
  const attrs = gl && gl.getContextAttributes ? gl.getContextAttributes() : {};
  const url = cv.toDataURL();
  const img = new Image();
  await new Promise((res, rej) => { img.onload = res; img.onerror = rej; img.src = url; });
  const c = document.createElement('canvas');
  c.width = img.width; c.height = img.height;
  const cx = c.getContext('2d');
  cx.drawImage(img, 0, 0);
  const im = cx.getImageData(0, 0, c.width, c.height).data;
  // The background is (250, 247, 240). Fully opaque ink lies far from it; an
  // antialiased edge lands in between — we count exactly these intermediate values.
  let soft = 0, ink = 0;
  for (let i = 0; i < im.length; i += 4) {
    const d = Math.max(Math.abs(im[i] - 250), Math.abs(im[i + 1] - 247), Math.abs(im[i + 2] - 240));
    if (d >= 8 && d <= 45) soft++;
    if (d > 60) ink++;
  }
  return {
    err: '',
    antialias: attrs.antialias === true,
    blend: gl ? gl.isEnabled(gl.BLEND) : false,
    soft, ink,
  };
})()"#;

const JS_MINIMAP: &str = r#"(() => {
  const cv = document.getElementById('graph-minimap');
  if (!cv) return { err: 'no minimap' };
  const ctx = cv.getContext('2d');
  const im = ctx.getImageData(0, 0, cv.width, cv.height).data;
  let n = 0;
  for (let i = 0; i < im.length; i += 4) {
    if (Math.abs(im[i] - 250) > 6 || Math.abs(im[i + 1] - 248) > 6 || Math.abs(im[i + 2] - 244) > 6) n++;
  }
  return { px: n };
})()"#;

const RUN_STATUS: &str = "(() => document.getElementById('run-status').textContent.trim())()";
const GRAPH_COUNTS: &str = "(() => document.getElementById('graph-counts').textContent.trim())()";

const JS_DRAW_STATS: &str = "window.__ogDrawStats ? window.__ogDrawStats() : null";

const JS_FOCUS_ON: &str = r#"(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const b = document.querySelector('[data-popup-action="focus-node"][data-hops="2"]');
  if (!b) return { err: 'no focus button' };
  b.click();
  await wait(900);
  return { focusBadge: document.getElementById('badge-focus').textContent.trim() };
})()"#;

const JS_PATH: &str = r#"(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const txt = (id) => { const e = document.getElementById(id); return e ? e.textContent.trim() : ''; };
  const from = document.querySelector('[data-popup-action="path-from"]');
  if (from) { from.click(); await wait(300); }
  const startBadge = txt('badge-path');
  const search = document.getElementById('graph-search');
  search.value = 'smoke';
  // Enter cycles through the hits (toolbar review fix #2: Enter only, first Enter takes the
  // first hit). The first hit can be the start node itself or a node without a connection,
  // so cycle until a chain computes (success status names the arrow "from → to") — the way
  // a user would search for a connected target.
  let pathBadge = startBadge;
  let pathStatus = '';
  for (let attempt = 0; attempt < 30; attempt++) {
    search.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await wait(500);
    const to = document.querySelector('[data-popup-action="path-to"]');
    if (to) { to.click(); await wait(500); }
    pathStatus = txt('run-status');
    pathBadge = txt('badge-path');
    if (pathStatus.includes('→')) break;
  }
  return { startBadge, pathBadge, pathStatus };
})()"#;

const JS_FOCUS_OFF: &str = r#"(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const b = document.querySelector('[data-popup-action="clear-view"]');
  if (b) { b.click(); await wait(700); }
  return {
    focusBadge: document.getElementById('badge-focus').textContent.trim(),
    pathBadge: document.getElementById('badge-path').textContent.trim(),
  };
})()"#;

pub fn run(h: &mut Harness, connect: &str) {
    grundlagen(h, connect);
    toolbar_gruppen(h);
    batch2(h);
    batch4a(h);
    batch6(h);
    dreidimensional(h);
    fokus_und_pfad(h);
    kontextmenue(h);
    ketten_modus(h);
    popup_platzierung(h);
    batch5(h);
    hoehe_und_vollbild(h);
    weitere_panels(h, connect);
    aggregation_und_export(h);
    batch3(h);
    destruktiv(h);
    batch7(h);
    thema_ueber_url(h);
    kontrast_und_editor(h);
    predefined_themes_kontrast(h);
    theme_toggle_zyklus(h);
    dark_kontrast_audit(h);
    toolbar_layout(h);
    toolbar_groups_row(h);
    toolbar_2d_zeile(h);
    toolbar_3d_themes(h);
    icon_toggles(h);
    icon_style_mode(h);
    zoom_und_layout(h);
    overlay_und_edit(h);
    assistant(h, connect);
    datenbanken(h);
    kontextmenue_dbs(h);
    import_in_db(h, connect);
    leerer_sidecar(h, connect);
}


// ---------------------------------------------------------------- Assistant

/// Assistant: state, Dropdowns, approval mode, tool catalog, docs, prompt, DB gate.
/// These checks are new because the Assistant did not appear in any check before (F10) and the
/// Dropdown bugs (F1/F2/F3/F12) went unnoticed for exactly that reason.
fn assistant(h: &mut Harness, connect: &str) {
    let opened = klick(h, "assistant-toggle");
    h.check(opened, "Assistant dock opens via toggle", "");
    h.frames(2);

    let st = h.eval("(() => { const f = window.__ogAssistant; return f ? JSON.parse(f()) : null; })()");
    h.check(!st.is_null(), "state accessor __ogAssistant() present", &st.to_string());

    let opts = h.eval(
        r#"(() => {
             const o = id => { const e = document.getElementById(id); return e ? e.options.length : -1; };
             return { provider: o('assistant-provider'), model: o('assistant-model'),
                      thinking: o('assistant-thinking'), approval: o('assistant-approval') };
           })()"#,
    );
    h.check(n(&opts, "provider") >= 4.0, "provider select has 4 options", &opts.to_string());
    h.check(
        n(&opts, "thinking") == 6.0,
        "thinking select has 6 options (previously 0 without a DB connection)",
        &opts.to_string(),
    );
    h.check(
        n(&opts, "approval") == 4.0,
        "approval levels for Vibe: 4 (own vocabulary)",
        &opts.to_string(),
    );
    h.check(n(&opts, "model") >= 2.0, "model select is never empty", &opts.to_string());

    // The approval level must land in the state and survive the re-render (F2/F12)
    h.eval(
        r#"(() => { const s = document.getElementById('assistant-approval'); s.value = 'accept-edits';
                    s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()"#,
    );
    h.frames(1);
    let st = h.eval("(() => JSON.parse(window.__ogAssistant()))()");
    h.check(s(&st, "approval") == "accept-edits", "approval level arrives in the state", &s(&st, "approval"));
    h.check(s(&st, "mode") == "accept-edits", "gate follows the level", &s(&st, "mode"));
    let approval_visible = h.text(
        r#"(() => { const s = document.getElementById('assistant-approval'); return s ? s.value : 'missing'; })()"#,
    );
    h.check(approval_visible == "accept-edits", "level stays selected after the re-render", &approval_visible);

    // Provider switch: own vocabulary, own model list, Thinking only where it exists
    let switch = h.eval(
        r#"(() => {
             const set = (id, v) => { const e = document.getElementById(id); if (!e) return false;
                                      e.value = v; e.dispatchEvent(new Event('change', { bubbles: true })); return true; };
             set('assistant-provider', 'claude-cli');
             return { ok: true };
           })()"#,
    );
    h.frames(3);
    let claude = h.eval(
        r#"(() => {
             const n = id => { const e = document.getElementById(id); return e ? e.options.length : -1; };
             const opts = id => { const e = document.getElementById(id);
                                  return e ? Array.from(e.options).map(o => o.value) : []; };
             return { approval: n('assistant-approval'), model: n('assistant-model'),
                      thinking: n('assistant-thinking'), approvals: opts('assistant-approval'),
                      models: opts('assistant-model') };
           })()"#,
    );
    h.check(flag(&switch, "ok"), "provider switch to Claude triggered", "");
    h.check(
        n(&claude, "approval") == 6.0,
        "Claude offers 6 approval levels (CLI vocabulary)",
        &claude.to_string(),
    );
    let cap = claude.get("approvals").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    h.check(
        cap.iter().any(|v| v.as_str() == Some("bypassPermissions"))
            && cap.iter().any(|v| v.as_str() == Some("plan")),
        "Claude levels include plan and bypassPermissions",
        &format!("{cap:?}"),
    );
    let st = h.eval("(() => JSON.parse(window.__ogAssistant()))()");
    h.check(
        s(&st, "approval") == "ask" || s(&st, "approval") == "manual",
        "the switch sets the level to the new provider's safe vocabulary",
        &s(&st, "approval"),
    );
    h.check(
        n(&claude, "thinking") == -1.0,
        "thinking field is hidden for Claude (no --thinking in the CLI)",
        &claude.to_string(),
    );
    let cmodels = claude.get("models").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    h.check(
        cmodels.len() >= 5 && cmodels.iter().any(|v| v.as_str() == Some("opus")),
        "Claude shows its own model catalog",
        &format!("{} entries", cmodels.len()),
    );

    // Back to Vibe: the Thinking field must come back
    h.eval(
        r#"(() => { const e = document.getElementById('assistant-provider'); e.value = 'vibe-cli';
                    e.dispatchEvent(new Event('change', { bubbles: true })); return true; })()"#,
    );
    h.frames(3);
    let back = h.eval(
        r#"(() => {
             const n = id => { const e = document.getElementById(id); return e ? e.options.length : -1; };
             return { approval: n('assistant-approval'), thinking: n('assistant-thinking') };
           })()"#,
    );
    h.check(
        n(&back, "thinking") == 6.0 && n(&back, "approval") == 4.0,
        "Vibe offers thinking and its 4 levels again",
        &back.to_string(),
    );

    // Model selection: set it, fire change, read the state — and read it again after a re-render
    let picked = h.text(
        r#"(() => {
             const s = document.getElementById('assistant-model');
             const opt = Array.from(s.options).find(o => o.value && o.value !== '__custom__');
             if (!opt) return 'no option';
             s.value = opt.value;
             s.dispatchEvent(new Event('change', { bubbles: true }));
             return opt.value;
           })()"#,
    );
    h.frames(1);
    let st = h.eval("(() => JSON.parse(window.__ogAssistant()))()");
    h.check(
        !picked.is_empty() && picked != "no option" && s(&st, "model") == picked,
        "model selection lands in the state",
        &format!("picked {picked}, state {}", s(&st, "model")),
    );
    let after = h.text(
        r#"(() => { const s = document.getElementById('assistant-model');
             return s && s.value === Array.from(s.options).map(o => o.value).find(v => v && v !== '__custom__') ? 'ok' : (s ? s.value : 'missing'); })()"#,
    );
    h.check(after == "ok", "selection survives catalog reload (no reset)", &after);

    // Header (Round 38): the audit log sits in the header, and density is toggleable.
    let audit_in_head = h.eval(
        r#"(() => {
             const head = document.getElementById('assistant-head');
             const audit = document.getElementById('assistant-audit');
             if (!head || !audit) return { ok: false, where: audit ? 'no header' : 'no audit log' };
             return { ok: head.contains(audit), where: audit.parentElement ? audit.parentElement.id : '' };
           })()"#,
    );
    h.check(
        flag(&audit_in_head, "ok"),
        "audit log sits in the assistant header",
        &audit_in_head.to_string(),
    );

    let size_before = h.eval(
        "(() => { const p = document.getElementById('assistant-provider'); \
         return { h: p ? p.getBoundingClientRect().height : 0, w: p ? p.getBoundingClientRect().width : 0 }; })()",
    );
    h.eval(r#"(() => { const b = document.querySelector('[data-act="head-toggle"]'); if (b) b.click(); return true; })()"#);
    h.frames(2);
    let dense = h.eval(
        r#"(() => {
             const head = document.getElementById('assistant-head');
             const hint = document.getElementById('assistant-mode-hint');
             const p = document.getElementById('assistant-provider');
             const r = p ? p.getBoundingClientRect() : { width: 0, height: 0 };
             const st = JSON.parse(window.__ogAssistant());
             return { minimal: head ? head.classList.contains('assistant-head-minimal') : false,
                      hintHidden: hint ? (hint.offsetParent === null || getComputedStyle(hint).display === 'none') : true,
                      h: r.height, w: r.width, head: st.head };
           })()"#,
    );
    h.check(
        flag(&dense, "minimal") && s(&dense, "head") == "minimal",
        "toggle switches to minimal",
        &dense.to_string(),
    );
    h.check(flag(&dense, "hintHidden"), "minimal hides the descriptive texts", &dense.to_string());
    h.check(
        n(&dense, "h") < n(&size_before, "h") && n(&dense, "w") < n(&size_before, "w"),
        "minimal makes the controls smaller",
        &format!(
            "{:.0}x{:.0} -> {:.0}x{:.0}",
            n(&size_before, "w"),
            n(&size_before, "h"),
            n(&dense, "w"),
            n(&dense, "h")
        ),
    );
        // Third variant (three-way switch): the next click collapses the header to its switch row
    h.eval(r#"(() => { const b = document.querySelector('[data-act="head-toggle"]'); if (b) b.click(); return true; })()"#);
    h.frames(2);
    let collapsed = h.eval(
        r#"(() => {
             const head = document.getElementById('assistant-head');
             const hint = document.getElementById('assistant-mode-hint');
             const st = JSON.parse(window.__ogAssistant());
             return { hiddenClass: head ? head.classList.contains('assistant-head-hidden') : false,
                      rows: head ? head.querySelectorAll('.assistant-row').length : -1,
                      hintGone: !hint,
                      provider: !!document.getElementById('assistant-provider'),
                      toggle: !!document.querySelector('[data-act="head-toggle"]'),
                      head: st.head };
           })()"#,
    );
    h.check(
        flag(&collapsed, "hiddenClass") && s(&collapsed, "head") == "hidden",
        "third variant collapses the header",
        &collapsed.to_string(),
    );
    h.check(
        n(&collapsed, "rows") == 1.0 && flag(&collapsed, "hintGone"),
        "collapsed header keeps only the switch row",
        &collapsed.to_string(),
    );
    h.check(
        flag(&collapsed, "provider") && flag(&collapsed, "toggle"),
        "collapsed header stays operable",
        &collapsed.to_string(),
    );
    h.eval(r#"(() => { const b = document.querySelector('[data-act="head-toggle"]'); if (b) b.click(); return true; })()"#);
    h.frames(2);
    let back_dense = h.eval(
        r#"(() => {
             const head = document.getElementById('assistant-head');
             const hint = document.getElementById('assistant-mode-hint');
             const st = JSON.parse(window.__ogAssistant());
             return { minimal: head ? head.classList.contains('assistant-head-minimal') : true,
                      hiddenClass: head ? head.classList.contains('assistant-head-hidden') : true,
                      hintHidden: hint ? (hint.offsetParent === null) : true,
                      provider: !!document.getElementById('assistant-provider'),
                      head: st.head };
           })()"#,
    );
    h.check(
        !flag(&back_dense, "minimal")
            && !flag(&back_dense, "hiddenClass")
            && s(&back_dense, "head") == "default"
            && !flag(&back_dense, "hintHidden")
            && flag(&back_dense, "provider"),
        "the third click is back to default",
        &back_dense.to_string(),
    );

    // llama.cpp: its own provider, local address as default, no key
    h.eval(
        r#"(() => { const e = document.getElementById('assistant-provider');
                    e.value = 'llama-cpp'; e.dispatchEvent(new Event('change', { bubbles: true })); return true; })()"#,
    );
    h.frames(3);
    let llama = h.eval(
        r#"(() => {
             const b = document.getElementById('assistant-baseurl');
             const k = document.getElementById('assistant-apikey');
             const a = document.getElementById('assistant-approval');
             const st = JSON.parse(window.__ogAssistant());
             return { base: b ? b.value : 'missing', key: k ? 'present' : 'missing',
                      approval: a ? a.options.length : -1, provider: st.provider,
                      baseField: b ? 'present' : 'missing', models: !!document.getElementById('assistant-model') };
           })()"#,
    );
    h.check(
        s(&llama, "provider") == "llama-cpp" && s(&llama, "base") == "http://127.0.0.1:8080/v1",
        "llama.cpp brings the local address",
        &llama.to_string(),
    );
    h.check(
        s(&llama, "key") == "missing" && n(&llama, "approval") == 4.0 && flag(&llama, "models"),
        "llama.cpp asks for no key, offers 4 levels and a model list",
        &llama.to_string(),
    );
    h.eval(
        r#"(() => { const e = document.getElementById('assistant-provider');
                    e.value = 'vibe-cli'; e.dispatchEvent(new Event('change', { bubbles: true })); return true; })()"#,
    );
    h.frames(2);

    // Settings owns ONE provider profile block (per-provider model/address/key/thinking/approval),
    // bound to the same owner in assistant::config: no legacy duplicate ids, and the provider
    // select mirrors the dock (single source of truth).
    h.eval(r#"(() => { const b = document.querySelector('[data-page="settings"]'); if (b) b.click(); return true; })()"#);
    h.frames(2);
    let set_state = h.eval(
        r#"(() => {
             const legacy = ['set-provider','set-model','set-thinking','set-baseurl','set-apikey','set-rounds'];
             const dupIds = legacy.filter(id => document.getElementById(id));
             const provider = document.getElementById('set-a-provider');
             const model = document.getElementById('set-a-model');
             const save = document.getElementById('set-a-save');
             const forget = document.getElementById('set-a-forget');
             const dock = document.getElementById('assistant-provider');
             return {
               legacy: dupIds.join(','),
               block: !!(provider && model && save && forget),
               mirrored: !!(provider && dock && provider.value === dock.value),
               profile: provider ? provider.value : ''
             };
           })()"#,
    );
    h.check(
        s(&set_state, "legacy").is_empty() && flag(&set_state, "block"),
        "Settings owns one Assistant profile block, no legacy duplicates",
        set_state["legacy"].as_str().unwrap_or("none"),
    );
    h.check(
        flag(&set_state, "mirrored"),
        "Settings profile block mirrors the dock provider (one owner)",
        &format!("{} / {}", s(&set_state, "profile"), s(&set_state, "block")),
    );
    h.eval(r#"(() => { const b = document.querySelector('[data-page="query"]'); if (b) b.click(); return true; })()"#);
    h.frames(1);

    // Tool catalog and documentation are embedded
    let tools = h.text("(() => (window.__ogAssistantTools ? window.__ogAssistantTools() : ''))()");
    h.check(
        tools.contains("view_focus") && tools.contains("view_chain") && tools.split(',').count() >= 14,
        "tool catalog in the UI has the view tools",
        &format!("{} names", tools.split(',').count()),
    );
    let docs = h.text("(() => (window.__ogAssistantDocs ? window.__ogAssistantDocs() : ''))()");
    let api_sections = docs
        .split(',')
        .find_map(|p| p.strip_prefix("api:"))
        .and_then(|n| n.parse::<f64>().ok())
        .unwrap_or(0.0);
    h.check(
        docs.contains("gql:") && docs.contains("overgraph:") && docs.contains("ui:") && api_sections > 100.0,
        "documentation embedded (api/gql/overgraph/ui)",
        &format!("{api_sections} sections in api"),
    );

    // Prompt: structured, English, tools included
    let prompt_txt = h.text("(() => (window.__ogAssistantPrompt ? window.__ogAssistantPrompt() : ''))()");
    let has_sections = ["# Overgraph Assistant", "# Environment", "# Rules", "# Tools", "# Reference", "# Output"]
        .iter()
        .all(|x| prompt_txt.contains(x));
    h.check(has_sections, "prompt has the six sections", &format!("{} characters", prompt_txt.len()));
    h.check(
        prompt_txt.contains("view_focus(") && prompt_txt.contains("docs_get("),
        "prompt lists the tools from the catalog",
        "signature",
    );
    h.check(
        prompt_txt.contains("https://overgraph.io/api-reference.md") && !prompt_txt.contains("Du bist"),
        "prompt is English and names the reference",
        &format!("{} characters", prompt_txt.len()),
    );

    // DB gate: without project/db the Sidecar refuses, with project/db it answers (F7)
    let db = s(&h.eval("(() => JSON.parse(window.__ogAssistant()))()"), "db");
    let proj = db.trim_matches('"').split('/').next().unwrap_or("").to_string();
    let name = db.trim_matches('"').split('/').nth(1).unwrap_or("").to_string();
    if !proj.is_empty() && !name.is_empty() {
        let no_db = h.eval(
            &r#"(async () => {
                 const r = await fetch('__BASE__/assistant/tool', { method: 'POST',
                   headers: { 'Content-Type': 'application/json' },
                   body: JSON.stringify({ name: 'graph_stats', args: '{}' }) });
                 return { status: r.status };
               })()"#
                .replace("__BASE__", connect),
        );
        let status = n(&no_db, "status");
        h.check(
            status >= 400.0,
            "tool call without DB details is rejected",
            &format!("HTTP {status}"),
        );
        let with_db = h.eval(&format!(
            r#"(async () => {{
                 const r = await fetch('{connect}/assistant/tool', {{ method: 'POST',
                   headers: {{ 'Content-Type': 'application/json' }},
                   body: JSON.stringify({{ name: 'graph_stats', args: '{{}}', project: '{proj}', db: '{name}' }}) }});
                 const t = await r.text();
                 return {{ status: r.status, body: t }};
               }})()"#
        ));
        h.check(
            n(&with_db, "status") == 200.0 && s(&with_db, "body").contains("nodes"),
            "tool call with the named DB returns statistics",
            &format!("HTTP {} · {}", n(&with_db, "status"), &s(&with_db, "body")[..s(&with_db, "body").len().min(80)]),
        );
        // Two approval levels: read and edit are separate buttons
        let labels = h.eval(
            r#"(() => {
                 const r = document.querySelector('[data-act="grant"]');
                 const w = document.querySelector('[data-act="grant-write"]');
                 return { read: r ? r.textContent.trim() : 'missing', write: w ? w.textContent.trim() : 'missing' };
               })()"#,
        );
        h.check(
            s(&labels, "read") == "Allow DB access: Read"
                && s(&labels, "write") == "Allow DB access: Edit",
            "DB approval is labeled in two steps",
            &labels.to_string(),
        );
        let grant = h.eval(
            r#"(() => { const b = document.querySelector('[data-act="grant"]');
                 if (!b) return { found: false }; b.click(); return { found: true }; })()"#,
        );
        h.frames(1);
        let st = h.eval("(() => JSON.parse(window.__ogAssistant()))()");
        h.check(
            flag(&grant, "found") && flag(&st, "granted") && s(&st, "access") == "read",
            "DB approval is granted in the dock and tracked in the state",
            &format!("granted={}, access={}", s(&st, "granted"), s(&st, "access")),
        );
        // After read approval only the write button remains
        let after_read = h.eval(
            r#"(() => {
                 const r = document.querySelector('[data-act="grant"]');
                 const w = document.querySelector('[data-act="grant-write"]');
                 return { read: r ? 'present' : 'missing', write: w ? 'present' : 'missing' };
               })()"#,
        );
        h.check(
            s(&after_read, "read") == "missing" && s(&after_read, "write") == "present",
            "after read approval only edit is offered",
            &after_read.to_string(),
        );
        h.eval(r#"(() => { const b = document.querySelector('[data-act="grant-write"]'); if (b) b.click(); return true; })()"#);
        h.frames(1);
        let st = h.eval("(() => JSON.parse(window.__ogAssistant()))()");
        h.check(
            s(&st, "access") == "write",
            "edit extends the approval to write",
            &s(&st, "access"),
        );
        h.eval(r#"(() => { const b = document.querySelector('[data-act="revoke"]'); if (b) b.click(); return true; })()"#);
        h.frames(1);
        let st = h.eval("(() => JSON.parse(window.__ogAssistant()))()");
        h.check(
            !flag(&st, "granted") && s(&st, "access") == "none",
            "approval can be revoked",
            &format!("granted={}, access={}", s(&st, "granted"), s(&st, "access")),
        );
    } else {
        // No database: correct only while no tab is open. The Sidecar has no global "current"
        // any more (`/db/current` is gone), so a database the Assistant names here would be
        // invented — it must stay empty instead.
        let tabs = h.eval("(() => document.querySelectorAll('#db-tabs .db-tab').length)()");
        h.check(
            tabs.as_f64().unwrap_or(-1.0) == 0.0,
            "Assistant names no database while no tab is open",
            &format!("Tabs {}, db {db}", tabs.as_f64().unwrap_or(-1.0)),
        );
    }
}


// ---------------------------------------------------------------- Databases page

/// Databases page + multi-DB Sidecar: one port, several databases, one tab per database.
///
/// Before, a connection *was* a database: the Sidecar held exactly one engine (`current`),
/// `POST /db/select` switched it process-wide, and the page therefore offered "Create project"
/// as its main action — even though the UI only ever reads existing Overgraph data. These
/// checks pin down the new behaviour: the page lists what the root holds, a click opens a tab,
/// two tabs hold two databases at the same time, and creating is out of the main path.
fn datenbanken(h: &mut Harness) {
    // Round 33: the databases page was rebuilt around a Sidecar block (address, static vs.
    // dynamic port, explanation) and one dialog for "new database" / "attach folder". The old
    // checks clicked buttons that no longer exist, so they now drive the real path: group
    // actions in the tree, the folder browser against `/fs/list`, and a click on the *text*
    // of a database row (the rows were only half clickable before).
    let r = h.eval(
        r#"(async () => {
        const wait = (ms) => new Promise((r) => setTimeout(r, ms));
        const seite = document.querySelector('[data-page="dbs"]');
        if (!seite) return { err: 'no Databases page' };
        seite.click();
        await wait(1500);
        const tree = document.getElementById('dbs-tree');
        const items = () => Array.from(document.querySelectorAll('#dbs-tree .db-item'));
        const groups = () => Array.from(document.querySelectorAll('#dbs-tree .db-group'));
        const keys = () => items().map((b) => b.getAttribute('data-key'));
        const statusText = () => document.getElementById('dbs-status').textContent.trim();

        // 1) Sidecar block: address, check, port mode, explanation. Without the explanation the
        //    page told nobody what a sidecar is and why the UI needs one.
        const urlFeld = document.getElementById('dbs-url');
        const modus = document.getElementById('dbs-mode');
        const abschnitt = document.querySelectorAll('#page-dbs section.dbs-section')[0];
        const erklaerung = abschnitt ? abschnitt.textContent.trim() : '';
        let modusHinweis = '';
        if (modus) {
          modus.value = 'dynamic';
          modus.dispatchEvent(new Event('change', { bubbles: true }));
          await wait(250);
          modusHinweis = document.getElementById('dbs-mode-hint').textContent.trim();
          modus.value = 'static';
          modus.dispatchEvent(new Event('change', { bubbles: true }));
          await wait(250);
        }
        let connText = '', connOk = false;
        const checkBtn = document.getElementById('dbs-check');
        if (checkBtn) {
          checkBtn.click();
          await wait(1500);
          const pill = document.getElementById('dbs-conn');
          connText = pill.textContent.trim();
          connOk = pill.className.includes('status-ok');
        }

        // 2) A group with a space in its name — the case that used to be refused.
        const feld = document.getElementById('dbs-new-group');
        const gruppe = 'Check Gruppe 1';
        let gruppeImBaum = false, gruppeStatus = '';
        if (feld) {
          feld.value = gruppe;
          feld.dispatchEvent(new Event('input', { bubbles: true }));
          document.getElementById('dbs-create-group').click();
          await wait(2000);
          gruppeStatus = statusText();
          gruppeImBaum = groups().some((g) => g.getAttribute('data-key') === gruppe);
        }

        // 3) Both group actions have to be visible inside the tree — one of them was clipped.
        const g = groups().find((x) => x.getAttribute('data-key') === gruppe) || groups()[0];
        const aktionen = g ? Array.from(g.querySelectorAll('.db-group-actions button')) : [];
        const rahmen = tree ? tree.getBoundingClientRect() : { left: 0, right: 0 };
        const sichtbar = aktionen.length === 2 && aktionen.every((b) => {
          const r = b.getBoundingClientRect();
          return r.width > 8 && r.height > 8 && r.left >= rahmen.left - 1 && r.right <= rahmen.right + 1;
        });

        // 4) "+ Database" and "+ Folder" open one dialog each, in the matching mode.
        const dlg = document.getElementById('db-dialog');
        let createSichtbar = false, createName = false, createAttach = false, createTitel = '';
        let attachSichtbar = false, attachFeld = false, attachCreate = false;
        let browserZeilen = 0, browserPfad = '';
        if (aktionen.length === 2) {
          aktionen[0].click();
          await wait(400);
          createSichtbar = !dlg.hidden;
          createTitel = document.getElementById('db-dialog-title').textContent.trim();
          createName = !document.getElementById('db-dialog-create').hidden;
          createAttach = !document.getElementById('db-dialog-attach').hidden;
          document.getElementById('db-dialog-cancel').click();
          await wait(300);
          aktionen[1].click();
          await wait(400);
          attachSichtbar = !dlg.hidden;
          attachFeld = !document.getElementById('db-dialog-attach').hidden;
          attachCreate = !document.getElementById('db-dialog-create').hidden;
          // The browser reads a real directory through the sidecar (GET /fs/list).
          const pfad = document.getElementById('db-dialog-path');
          pfad.value = '/tmp';
          pfad.dispatchEvent(new Event('input', { bubbles: true }));
          document.getElementById('db-browse').click();
          await wait(2000);
          browserZeilen = document.querySelectorAll('#db-browser-list .db-browser-row').length;
          browserPfad = document.getElementById('db-browser-path').value.trim();
          document.getElementById('db-dialog-cancel').click();
          await wait(300);
        }

        // 5) A click on the text of a row opens its tab (only the frame was clickable before).
        const aktivJetzt = document.querySelector('#db-tabs .db-tab.active');
        const ziel = items().find((b) => b.getAttribute('data-key') !== (aktivJetzt ? aktivJetzt.textContent.trim() : '')) || items()[0];
        let klickKey = '', klickAktiv = '';
        if (ziel) {
          klickKey = ziel.getAttribute('data-key');
          const text = ziel.querySelector('strong') || ziel;
          text.click();
          await wait(2500);
          const aktiv = document.querySelector('#db-tabs .db-tab.active');
          klickAktiv = aktiv ? aktiv.textContent.trim() : '';
        }
        const manage = document.querySelector('.sidebar-nav [data-page="dbs"]');
        return {
          err: '',
          keys: keys().join(','), anzahl: keys().length,
          gruppen: groups().map((x) => x.getAttribute('data-key')).join(','),
          hatAdresse: !!urlFeld, hatModus: !!modus,
          erklaerungLaenge: erklaerung.length, modusHinweis, connText, connOk,
          gruppe, gruppeImBaum, gruppeStatus,
          aktionenAnzahl: aktionen.length, aktionenSichtbar: sichtbar,
          createSichtbar, createName, createAttach, createTitel,
          attachSichtbar, attachFeld, attachCreate, browserZeilen, browserPfad,
          klickKey, klickAktiv, tabs: document.querySelectorAll('#db-tabs .db-tab').length,
          manageLabel: manage ? manage.textContent.trim() : '',
        };
      })()"#,
    );
    let fehler = s(&r, "err");
    h.check(fehler.is_empty(), "Databases page exists and opens", if fehler.is_empty() { "Seite offen" } else { &fehler });
    h.check(
        n(&r, "anzahl") > 0.0,
        "Databases page lists the databases under the sidecar root",
        &format!("{} Einträge: {}", n(&r, "anzahl"), s(&r, "keys")),
    );
    h.check(
        flag(&r, "hatAdresse") && flag(&r, "hatModus") && n(&r, "erklaerungLaenge") > 200.0,
        "the Sidecar block carries the address, the port mode and an explanation",
        &format!(
            "Adresse {}, Modus {}, Erklärtext {} Zeichen",
            flag(&r, "hatAdresse"),
            flag(&r, "hatModus"),
            n(&r, "erklaerungLaenge")
        ),
    );
    let modus_hinweis = s(&r, "modusHinweis");
    h.check(
        modus_hinweis.contains("--port 0"),
        "choosing the dynamic port explains how the sidecar reports its address",
        &format!("Hinweis: {modus_hinweis}"),
    );
    h.check(
        flag(&r, "connOk"),
        "Check reports the sidecar as reachable",
        &format!("Statuszeile \"{}\"", s(&r, "connText")),
    );
    // Der gemeldete Defekt: "Test Group 1" scheiterte an der Namensprüfung, und eine leere
    // Gruppe erschien gar nicht im Baum.
    let gruppe = s(&r, "gruppe");
    h.check(
        flag(&r, "gruppeImBaum"),
        "a group with a space in its name is created and appears in the tree",
        &format!("\"{gruppe}\" im Baum {}, Status \"{}\", Gruppen: {}", flag(&r, "gruppeImBaum"), s(&r, "gruppeStatus"), s(&r, "gruppen")),
    );
    // Der zweite Defekt: `btn btn-tiny db-group-add` lag teilweise außerhalb des sichtbaren Baums.
    h.check(
        n(&r, "aktionenAnzahl") == 2.0 && flag(&r, "aktionenSichtbar"),
        "both group actions sit visible inside the tree",
        &format!("{} Aktionen, vollständig sichtbar {}", n(&r, "aktionenAnzahl"), flag(&r, "aktionenSichtbar")),
    );
    h.check(
        flag(&r, "createSichtbar") && flag(&r, "createName") && !flag(&r, "createAttach"),
        "+ Database opens a dialog that asks for a name",
        &format!("Dialog offen {}, Titel \"{}\", Namensfeld {}, Ordnerfeld {}", flag(&r, "createSichtbar"), s(&r, "createTitel"), flag(&r, "createName"), flag(&r, "createAttach")),
    );
    h.check(
        flag(&r, "attachSichtbar") && flag(&r, "attachFeld") && !flag(&r, "attachCreate"),
        "+ Folder opens a dialog with the folder field",
        &format!("Dialog offen {}, Ordnerfeld {}, Namensfeld {}", flag(&r, "attachSichtbar"), flag(&r, "attachFeld"), flag(&r, "attachCreate")),
    );
    h.check(
        n(&r, "browserZeilen") > 0.0 && s(&r, "browserPfad") == "/tmp",
        "Browse reads a directory through the sidecar",
        &format!("{} Zeilen für \"{}\"", n(&r, "browserZeilen"), s(&r, "browserPfad")),
    );
    let klick_key = s(&r, "klickKey");
    h.check(
        !klick_key.is_empty() && s(&r, "klickAktiv") == klick_key,
        "a click on the text of a database opens its tab",
        &format!("angeklickt \"{klick_key}\", aktiv \"{}\", {} Tabs", s(&r, "klickAktiv"), n(&r, "tabs")),
    );
    let manage = s(&r, "manageLabel");
    h.check(
        manage == "Manage DB" || manage == "DB verwalten",
        "the sidebar entry for the databases page is labelled \"Manage DB\"",
        &format!("Label \"{manage}\""),
    );
}

// ---------------------------------------------------------------- Context menu (Databases)

/// Right-click in the database tree: a group offers what is created inside it, a database what
/// is done with it. Without the menu the page had exactly the two tiny buttons per group, and
/// nothing at all on a database.
fn kontextmenue_dbs(h: &mut Harness) {
    let r = h.eval(
        &r#"(async () => {
      const wait = (ms) => new Promise((r) => setTimeout(r, ms));
      const seite = document.querySelector('[data-page="dbs"]');
      if (seite) { seite.click(); await wait(1500); }
      const menu = document.getElementById('db-menu');
      const items = () => Array.from(document.querySelectorAll('#db-menu [data-menu]')).map((b) => b.getAttribute('data-menu'));
      const rechtsklick = (el, x, y) => {
        el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: x || 120, clientY: y || 200 }));
      };
      // 1) Gruppe
      const gruppe = Array.from(document.querySelectorAll('#dbs-tree .db-group')).find((g) => g.getAttribute('data-key') === 'default');
      let gruppenMenue = [], menueOffen = false;
      if (gruppe) {
        const kopf = gruppe.querySelector('summary') || gruppe;
        rechtsklick(kopf, 120, 200);
        await wait(200);
        menueOffen = !menu.hidden;
        gruppenMenue = items();
      }
      // 2) "+ Datenbank" aus dem Menü öffnet den Dialog für genau diese Gruppe
      let dialogTitel = '', dialogOffen = false;
      const eintrag = document.querySelector('#db-menu [data-menu="create"]');
      if (eintrag) {
        eintrag.click();
        await wait(400);
        dialogOffen = !document.getElementById('db-dialog').hidden;
        dialogTitel = document.getElementById('db-dialog-title').textContent.trim();
        document.getElementById('db-dialog-cancel').click();
        await wait(250);
      }
      // 3) Datenbank: Menü mit "Öffnen"
      const db = document.querySelector('#dbs-tree .db-item[data-key="__DBKEY__"]');
      let dbMenue = [], dbMenueOffen = false;
      if (db) {
        rechtsklick(db, 140, 260);
        await wait(200);
        dbMenueOffen = !menu.hidden;
        dbMenue = items();
      }
      let aktivNachKlick = '';
      const oeffnen = document.querySelector('#db-menu [data-menu="open"]');
      if (oeffnen) {
        oeffnen.click();
        await wait(2500);
        const aktiv = document.querySelector('#db-tabs .db-tab.active');
        aktivNachKlick = aktiv ? aktiv.textContent.trim() : '';
      }
      const menueNachKlick = menu.hidden;
      // 4) Escape schließt das Menü — das Element neu holen: der Tab hat den Baum neu
      //    gerendert, das alte ist abgehängt und blubbert nicht mehr zum Seiten-Listener.
      const dbFrisch = document.querySelector('#dbs-tree .db-item[data-key="__DBKEY__"]');
      rechtsklick(dbFrisch || document.getElementById('dbs-tree'), 140, 260);
      await wait(150);
      const vorEscape = !menu.hidden;
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
      await wait(150);
      const nachEscape = menu.hidden;
      return {
        gruppenMenue: gruppenMenue.join(','), menueOffen,
        dialogTitel, dialogOffen,
        dbMenue: dbMenue.join(','), dbMenueOffen,
        aktivNachKlick, menueNachKlick,
        vorEscape, nachEscape,
      };
    })()"#
        .replace("__DBKEY__", DB_KEY),
    );
    h.check(
        flag(&r, "menueOffen") && s(&r, "gruppenMenue").contains("create") && s(&r, "gruppenMenue").contains("attach"),
        "right-click on a group offers its actions",
        &format!("Menü offen {}, Einträge \"{}\"", flag(&r, "menueOffen"), s(&r, "gruppenMenue")),
    );
    h.check(
        flag(&r, "dialogOffen") && s(&r, "dialogTitel").contains("default"),
        "the menu entry opens the create dialog for that group",
        &format!("Dialog offen {}, Titel \"{}\"", flag(&r, "dialogOffen"), s(&r, "dialogTitel")),
    );
    h.check(
        flag(&r, "dbMenueOffen") && s(&r, "dbMenue").contains("open") && s(&r, "dbMenue").contains("browse"),
        "right-click on a database offers open and show-folder",
        &format!("Menü offen {}, Einträge \"{}\"", flag(&r, "dbMenueOffen"), s(&r, "dbMenue")),
    );
    h.check(
        s(&r, "aktivNachKlick") == DB_KEY && flag(&r, "menueNachKlick"),
        "the menu entry opens the database tab and closes the menu",
        &format!("aktiv \"{}\", Menü zu {}", s(&r, "aktivNachKlick"), flag(&r, "menueNachKlick")),
    );
    h.check(
        flag(&r, "vorEscape") && flag(&r, "nachEscape"),
        "Escape closes the context menu",
        &format!("offen vorher {}, zu danach {}", flag(&r, "vorEscape"), flag(&r, "nachEscape")),
    );

    // 5) Der Ordner-Browser: den offenen Ordner als Quelle nehmen und per Breadcrumb springen
    let b = h.eval(
        r#"(async () => {
      const wait = (ms) => new Promise((r) => setTimeout(r, ms));
      const seite = document.querySelector('[data-page="dbs"]');
      if (seite) { seite.click(); await wait(800); }
      const gruppe = Array.from(document.querySelectorAll('#dbs-tree .db-group')).find((g) => g.getAttribute('data-key') === 'default');
      const attach = gruppe ? gruppe.querySelector('[data-action="attach"]') : null;
      if (attach) { attach.click(); }
      await wait(400);
      const pfad = document.getElementById('db-dialog-path');
      pfad.value = '';
      pfad.dispatchEvent(new Event('input', { bubbles: true }));
      document.getElementById('db-browse').click();
      await wait(1800);
      const browserPfad = document.getElementById('db-browser-path').value.trim();
      const crumbs = document.querySelectorAll('#db-browser-crumbs .db-crumb').length;
      // Der Browser startet im Home des Sidecar-Nutzers; "Root" springt dorthin, wo die
      // Datenbanken liegen.
      const rootText = document.getElementById('dbs-root').textContent.trim();
      document.getElementById('db-browser-root').click();
      await wait(1500);
      const rootPfad = document.getElementById('db-browser-path').value.trim();
      document.getElementById('db-browser-home').click();
      await wait(1500);
      const homePfad = document.getElementById('db-browser-path').value.trim();
      // Pfad tippen statt klicken
      const feld = document.getElementById('db-browser-path');
      feld.value = rootText;
      feld.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
      await wait(1500);
      const getipptPfad = document.getElementById('db-browser-path').value.trim();
      // Erst hier den Stand lesen: die Sprünge oben haben den Ordner gewechselt, ein früher
      // gelesener Pfad wäre veraltet.
      const vorUse = document.getElementById('db-browser-path').value.trim();
      document.getElementById('db-browser-use').click();
      await wait(300);
      const uebernommen = document.getElementById('db-dialog-path').value;
      const nameNach = document.getElementById('db-dialog-name').value;
      // Breadcrumb: erster Eintrag führt zur obersten Ebene
      const erste = document.querySelector('#db-browser-crumbs .db-crumb');
      let crumbZiel = '', crumbPfad = '';
      if (erste) {
        crumbZiel = erste.getAttribute('data-path');
        erste.click();
        await wait(1500);
        crumbPfad = document.getElementById('db-browser-path').value.trim();
      }
      document.getElementById('db-dialog-cancel').click();
      await wait(200);
      return { browserPfad: vorUse, crumbs, uebernommen, nameNach, crumbZiel, crumbPfad, rootText, rootPfad, homePfad, getipptPfad };
    })()"#,
    );
    let browsed = s(&b, "browserPfad");
    h.check(
        !browsed.is_empty() && s(&b, "uebernommen") == browsed && !s(&b, "nameNach").is_empty(),
        "the folder shown in the browser can be taken as the source",
        &format!(
            "Browser \"{}\", übernommen \"{}\", Name \"{}\"",
            browsed,
            s(&b, "uebernommen"),
            s(&b, "nameNach")
        ),
    );
    h.check(
        !s(&b, "rootText").is_empty() && s(&b, "rootPfad") == s(&b, "rootText"),
        "the Root button jumps to the sidecar root",
        &format!("Root \"{}\", im Browser \"{}\"", s(&b, "rootText"), s(&b, "rootPfad")),
    );
    h.check(
        !s(&b, "homePfad").is_empty() && s(&b, "homePfad") != s(&b, "rootText") && s(&b, "getipptPfad") == s(&b, "rootText"),
        "Home jumps back and a typed path is opened",
        &format!(
            "Home \"{}\", getippt \"{}\"",
            s(&b, "homePfad"),
            s(&b, "getipptPfad")
        ),
    );
    h.check(
        n(&b, "crumbs") > 0.0 && !s(&b, "crumbZiel").is_empty() && s(&b, "crumbPfad") == s(&b, "crumbZiel"),
        "the breadcrumb jumps to the level it names",
        &format!(
            "{} Ebenen, Klick auf \"{}\" landet in \"{}\"",
            n(&b, "crumbs"),
            s(&b, "crumbZiel"),
            s(&b, "crumbPfad")
        ),
    );
}

// ---------------------------------------------------------------- Import into a db item

/// A database item is not only a folder. This check imports a JSON file through the context
/// menu into an existing database and proves with `/stats` that the data arrived — before,
/// there was no way at all to put data into an existing database from this page.
fn import_in_db(h: &mut Harness, connect: &str) {
    let db_name = DB_KEY.rsplit('/').next().unwrap_or(DB_KEY);
    // Property values are tagged (`{"t":"s","v":"A"}`) — the format of the Overgraph export;
    // without `t` the Sidecar rejects the file with "val: missing t".
    // `key` is the elementKey (required, it makes the import idempotent), property values are
    // tagged — the format of the Overgraph export.
    // Unique elementKeys per run: the import is idempotent by elementKey, so fixed keys
    // would add nothing on the second run and the node count could not prove insertion.
    let datei = r#"{"nodes":[{"id":1,"key":"ogui-import-__PID__-1","labels":["Importiert"],"props":{"name":{"t":"s","v":"A"}}},{"id":2,"key":"ogui-import-__PID__-2","labels":["Importiert"],"props":{"name":{"t":"s","v":"B"}}}],"edges":[{"id":1,"from":1,"to":2,"label":"kennt"}]}"#
        .replace("__PID__", &std::process::id().to_string());
    let js = r#"(async () => {
      const wait = (ms) => new Promise((r) => setTimeout(r, ms));
      const schluessel = '__DBKEY__';
      const kodiert = schluessel.split('/').map(encodeURIComponent).join('/');
      const statistik = async () => {
        const r = await fetch('__BASE__/stats', { headers: { 'X-OG-Db': kodiert } });
        return r.ok ? await r.json() : { nodes: -1 };
      };
      const seite = document.querySelector('[data-page="dbs"]');
      if (seite) { seite.click(); await wait(1200); }
      const vorher = await statistik();
      const item = document.querySelector('#dbs-tree .db-item[data-key="' + schluessel + '"]');
      let menueEintrag = false;
      if (item) {
        item.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 150, clientY: 250 }));
        await wait(250);
        menueEintrag = !!document.querySelector('#db-menu [data-menu="import"]');
        const eintrag = document.querySelector('#db-menu [data-menu="import"]');
        if (eintrag) { eintrag.click(); }
      }
      await wait(400);
      const dialogOffen = !document.getElementById('db-import').hidden;
      const titel = document.getElementById('db-import-title').textContent.trim();
      const input = document.getElementById('db-import-file');
      if (input) {
        const dt = new DataTransfer();
        dt.items.add(new File([__TEXT__], 'ogui-import.json', { type: 'application/json' }));
        input.files = dt.files;
        input.dispatchEvent(new Event('change', { bubbles: true }));
      }
      await wait(800);
      const vorschau = document.getElementById('db-import-preview').textContent.trim();
      const okKnopf = document.getElementById('db-import-ok');
      const freigegeben = !!okKnopf && !okKnopf.hasAttribute('disabled');
      if (okKnopf) { okKnopf.click(); }
      await wait(3000);
      const nachher = await statistik();
      return {
        vorher: vorher.nodes, nachher: nachher.nodes,
        menueEintrag, dialogOffen, titel, vorschau, freigegeben,
        dialogZu: document.getElementById('db-import').hidden,
        status: document.getElementById('dbs-status').textContent.trim(),
      };
    })()"#
        .replace("__TEXT__", &serde_json::to_string(&datei).unwrap_or_else(|_| "\"\"".to_string()))
        .replace("__BASE__", connect)
        .replace("__DBKEY__", DB_KEY);
    let r = h.eval(&js);
    let v = n(&r, "vorher");
    let nach = n(&r, "nachher");
    h.check(
        flag(&r, "menueEintrag") && flag(&r, "dialogOffen") && s(&r, "titel").contains(db_name),
        "a database offers \"Add data\" and opens the import dialog for it",
        &format!(
            "Menüeintrag {}, Dialog offen {}, Titel \"{}\"",
            flag(&r, "menueEintrag"),
            flag(&r, "dialogOffen"),
            s(&r, "titel")
        ),
    );
    h.check(
        flag(&r, "freigegeben") && s(&r, "vorschau").contains("nodes"),
        "the chosen file is read and previewed before importing",
        &format!("Vorschau \"{}\", Knopf frei {}", s(&r, "vorschau"), flag(&r, "freigegeben")),
    );
    h.check(
        nach >= v + 2.0 && flag(&r, "dialogZu"),
        "the import adds the nodes to that database",
        &format!(
            "nodes {} -> {} · Status \"{}\"",
            v,
            nach,
            s(&r, "status")
        ),
    );
}

// ---------------------------------------------------------------- Empty Sidecar

/// A Sidecar with an empty root — the state the user reported: Connect answers
/// "connected — but no database under the root", and after that nothing worked, because every
/// action on the Databases page needed an open database (a session). This check starts its own
/// Sidecar on a scratch root and walks the whole way out: connect, the action next to the pill,
/// create a group, create a database, open its tab.
fn leerer_sidecar(h: &mut Harness, connect: &str) {
    use std::process::{Command, Stdio};

    let root = dl_dir("leer");
    let Some(bin) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("overgraphd")))
        .filter(|p| p.exists())
    else {
        h.check(false, "empty sidecar: overgraphd next to ogsmoke", "build it: cargo build --bin overgraphd");
        return;
    };
    let Ok(port) = super::cdp::free_port() else {
        h.check(false, "empty sidecar: no free port", "");
        return;
    };
    let mut child = match Command::new(&bin)
        .arg("--root")
        .arg(&root)
        .arg("--port")
        .arg(port.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            h.check(false, "empty sidecar: does not start", &format!("{}: {e}", bin.display()));
            return;
        }
    };
    // Wait until it answers — the probe needs an Origin header, otherwise the gate answers 403.
    let mut up = false;
    for _ in 0..40 {
        if let Ok(body) = super::serve::http_get_origin(port, "/projects", "http://127.0.0.1:8090") {
            if body.contains("\"root\"") {
                up = true;
                break;
            }
        }
        Harness::sleep(150);
    }
    if !up {
        let _ = child.kill();
        let _ = child.wait();
        h.check(false, "empty sidecar: answers /projects", &format!("Port {port}"));
        return;
    }
    let base = format!("http://127.0.0.1:{port}");
    let root_text = root.to_string_lossy().to_string();
    // Unique per run: the scratch root is fresh, but the *suite's* root is not — a fixed name
    // would collide with a database of an earlier run and make the tab count meaningless.
    let gruppe = format!("Leer Gruppe {}", std::process::id());
    let key = format!("{gruppe}/db1");

    // Phase A: connect to the empty root, follow the action, create a group, open the dialog.
    let a = h.eval(
        &r#"(async () => {
      const wait = (ms) => new Promise((r) => setTimeout(r, ms));
      const seite = document.querySelector('[data-page="dbs"]');
      if (seite) { seite.click(); await wait(800); }
      const url = document.getElementById('dbs-url');
      if (url) {
        url.value = '__BASE__';
        url.dispatchEvent(new Event('input', { bubbles: true }));
      }
      const connectBtn = document.getElementById('dbs-connect');
      if (connectBtn) { connectBtn.click(); }
      await wait(2000);
      const pill = document.getElementById('conn-status');
      const statusText = pill ? pill.textContent.trim() : '';
      const statusClass = pill ? pill.className : '';
      const action = document.getElementById('conn-action');
      const actionVisible = !!action && !action.hidden;
      const actionLabel = action ? action.textContent.trim() : '';
      if (actionVisible) { action.click(); }
      await wait(800);
      const nav = document.querySelector('[data-page="dbs"]');
      const aufDbSeite = !!nav && nav.classList.contains('active');
      // A group without any open database — the step that used to answer "not connected".
      const feld = document.getElementById('dbs-new-group');
      if (feld) {
        feld.value = '__GRUPPE__';
        feld.dispatchEvent(new Event('input', { bubbles: true }));
      }
      const createGroup = document.getElementById('dbs-create-group');
      if (createGroup) { createGroup.click(); }
      await wait(2000);
      const gruppenStatus = document.getElementById('dbs-status').textContent.trim();
      const gruppen = Array.from(document.querySelectorAll('#dbs-tree .db-group')).map((g) => g.getAttribute('data-key'));
      const gruppe = Array.from(document.querySelectorAll('#dbs-tree .db-group')).find((g) => g.getAttribute('data-key') === '__GRUPPE__');
      const dbAktion = gruppe ? gruppe.querySelector('[data-action="create"]') : null;
      if (dbAktion) { dbAktion.click(); }
      await wait(500);
      const name = document.getElementById('db-dialog-name');
      if (name) { name.value = 'db1'; }
      const tabsJetzt = Array.from(document.querySelectorAll('#db-tabs .db-tab')).map((t) => t.textContent.trim());
      return {
        statusText, statusClass, actionVisible, actionLabel, aufDbSeite,
        gruppenStatus, gruppen: gruppen.join(','),
        dialogOffen: !document.getElementById('db-dialog').hidden,
        tabs: tabsJetzt.join(','),
      };
    })()"#
            .replace("__BASE__", &base)
            .replace("__GRUPPE__", &gruppe),
    );

    let text = s(&a, "statusText");
    h.check(
        s(&a, "statusClass").contains("status-ok") && text.to_lowercase().contains("no database"),
        "an address with an empty root counts as connected, not as an error",
        &format!("Pille \"{}\" ({})", text, s(&a, "statusClass")),
    );
    h.check(
        text.contains(&root_text),
        "the message names the root the sidecar looked at",
        &format!("Erwartet \"{root_text}\" in \"{text}\""),
    );
    h.check(
        flag(&a, "actionVisible"),
        "the way out sits next to the pill",
        &format!("Aktion \"{}\" sichtbar {}", s(&a, "actionLabel"), flag(&a, "actionVisible")),
    );
    h.check(
        flag(&a, "aufDbSeite"),
        "that action leads to the Databases page",
        &format!("Datenbanken-Seite aktiv {}", flag(&a, "aufDbSeite")),
    );
    h.check(
        s(&a, "gruppen").contains(&gruppe),
        "a group can be created although no database is open",
        &format!("Status \"{}\", Gruppen: {}", s(&a, "gruppenStatus"), s(&a, "gruppen")),
    );
    // The page must act on the address in its field, not on the address of a tab that is
    // still open on another Sidecar — otherwise the group lands on the wrong one.
    let gruppen_auf_anderem = s(&a, "gruppen").contains("Check Gruppe 1");
    h.check(
        flag(&a, "dialogOffen") && !gruppen_auf_anderem,
        "the create database dialog opens from the group of *this* sidecar",
        &format!(
            "Dialog offen {}, Gruppen \"{}\", Tabs \"{}\"",
            flag(&a, "dialogOffen"),
            s(&a, "gruppen"),
            s(&a, "tabs")
        ),
    );

    // Phase B: one click on "Create" — and the network shows whether it stays one POST.
    h.cdp.requests.clear();
    let b = h.eval(
        &r#"(async () => {
      const wait = (ms) => new Promise((r) => setTimeout(r, ms));
      const name = document.getElementById('db-dialog-name');
      if (name) { name.value = 'db1'; }
      const ok = document.getElementById('db-dialog-ok');
      if (ok) { ok.click(); }
      await wait(3500);
      const tabs = Array.from(document.querySelectorAll('#db-tabs .db-tab')).map((t) => t.textContent.trim());
      const titel = Array.from(document.querySelectorAll('#db-tabs .db-tab')).map((t) => t.getAttribute('title') || '');
      const gleich = tabs.filter((t) => t === '__KEY__').length;
      const dlg = document.getElementById('db-dialog');
      return {
        tabs: tabs.join(','), tabAnzahl: tabs.length, titel: titel.join(' | '), gleich,
        dialogOffen: !dlg.hidden,
        dbStatus: document.getElementById('dbs-status').textContent.trim(),
      };
    })()"#
        .replace("__KEY__", &key),
    );
    let posts_dbs: Vec<String> = h
        .cdp
        .requests
        .iter()
        .filter(|r| r.starts_with("POST") && r.contains("/dbs"))
        .cloned()
        .collect();
    let tabs = s(&b, "tabs");
    h.check(
        n(&b, "gleich") == 1.0 && !flag(&b, "dialogOffen") && posts_dbs.len() == 1,
        "one click creates one database, closes the dialog and opens exactly one tab",
        &format!(
            "Tabs: {tabs} (davon Ziel {}), Titel: {}, Dialog offen {}, POST /dbs: {} ({:?}), Status \"{}\"",
            n(&b, "gleich"),
            s(&b, "titel"),
            flag(&b, "dialogOffen"),
            posts_dbs.len(),
            posts_dbs,
            s(&b, "dbStatus")
        ),
    );

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&root);

    // Back to the address the rest of the suite works against — the run must not end pointing
    // at a deleted scratch sidecar.
    let z = h.eval(
        &r#"(async () => {
      const wait = (ms) => new Promise((r) => setTimeout(r, ms));
      const url = document.getElementById('dbs-url');
      if (url) {
        url.value = '__BASE__';
        url.dispatchEvent(new Event('input', { bubbles: true }));
      }
      const btn = document.getElementById('dbs-connect');
      if (btn) { btn.click(); }
      await wait(2500);
      return { verbindung: document.getElementById('conn-status').textContent.trim() };
    })()"#
            .replace("__BASE__", connect),
    );
    h.check(
        !s(&z, "verbindung").to_lowercase().contains("no database"),
        "the suite ends on the original sidecar",
        &s(&z, "verbindung"),
    );
}

// ---------------------------------------------------------------- Basics

fn grundlagen(h: &mut Harness, connect: &str) {
    let mut counts = String::new();
    for _ in 0..120 {
        let st = h.eval(JS_STATE);
        let c = s(&st, "counts");
        if c.chars().count() > 2 {
            counts = c;
            break;
        }
        Harness::sleep(250);
    }
    h.initial_nodes = nodes_in(&counts).unwrap_or(0.0);
    let detail = if counts.is_empty() {
        // Say what actually happened: a missing result is not the same as an unreachable
        // Sidecar — the connection status and the tab count tell them apart.
        let st = h.eval(JS_STATE);
        format!(
            "no #graph-counts — Sidecar {connect}, Verbindung: \"{}\", {} Tabs, Lauf: \"{}\"",
            s(&st, "conn"),
            n(&st, "tabs"),
            s(&st, "runStatus")
        )
    } else {
        counts.clone()
    };
    h.check(!counts.is_empty(), "query result loaded", &detail);
    Harness::sleep(5000);

    let re_fps = Regex::new(r"fps\s*\d+").unwrap();
    let st = wait_json(h, 8000, JS_STATE, |st| re_fps.is_match(&s(st, "fps")));
    h.check(re_fps.is_match(&s(&st, "fps")), "Render-Loop alive (fps badge)", &s(&st, "fps"));

    let vis_text = s(&st, "badgeVisible");
    let re_vis = Regex::new(r"(\d+)\s*/\s*(\d+)").unwrap();
    let vis_ok = re_vis
        .captures(&vis_text)
        .map(|c| {
            let a: f64 = c[1].parse().unwrap_or(0.0);
            let b: f64 = c[2].parse().unwrap_or(0.0);
            a > 0.0 && (a - b).abs() < 0.5
        })
        .unwrap_or(false);
    h.check(vis_ok, "badge \"visible N/N\" up to date", &vis_text);

    let frame_text = s(&st, "badgeFrame");
    let ms = capture_num(&Regex::new(r"([\d.]+)\s*ms").unwrap(), &frame_text).unwrap_or(0.0);
    h.check(ms > 0.0, "badge frame time > 0", &frame_text);

    let p2 = h.eval(JS_PIXELS_2D);
    h.check(
        n(&p2, "px") > 3000.0,
        "2D canvas has content",
        &format!("{} pixels at {}x{}", n(&p2, "px"), n(&p2, "w"), n(&p2, "h")),
    );

    let mm = h.eval(JS_MINIMAP);
    h.check(n(&mm, "px") > 50.0, "minimap drawn", &format!("{} pixels", n(&mm, "px")));

    let hd2 = hidpi_probe(h, "graph-canvas");
    h.check(hd2.0, "HiDPI (dpr 2): 2D buffer == CSS size × 2", &hd2.1);

    idle_zeichnen(h);
}

/// N7: idle must not draw — draw counter against tick counter.
fn idle_zeichnen(h: &mut Harness) {
    let phys = h.text(
        r#"(() => {
          const b = document.getElementById('physics-toggle');
          if (!b) return '';
          if (!/off/.test(b.textContent)) b.click();
          return b.textContent.trim();
        })()"#,
    );
    h.frames(3);
    let ds0 = h.eval(JS_DRAW_STATS);
    h.frames(7);
    let ds1 = h.eval(JS_DRAW_STATS);
    let d_ticks = n(&ds1, "ticks") - n(&ds0, "ticks");
    let d_draws = n(&ds1, "draws") - n(&ds0, "draws");
    h.check(
        !ds0.is_null() && !ds1.is_null() && d_ticks >= 5.0 && (0.0..=1.0).contains(&d_draws),
        "idle does not draw (physics off)",
        &format!("Ticks +{d_ticks}, Draws +{d_draws} ({phys})"),
    );
    h.eval(r#"(() => { const b = document.getElementById('edges-toggle'); if (b) b.click(); return true; })()"#);
    h.frames(3);
    let ds2 = h.eval(JS_DRAW_STATS);
    let change_draws = n(&ds2, "draws") - n(&ds1, "draws");
    h.check(
        change_draws >= 1.0,
        "a real state change draws a frame",
        &format!("Draws +{change_draws} after the edges toggle"),
    );
    h.eval(r#"(() => { const b = document.getElementById('edges-toggle'); if (b) b.click(); return true; })()"#);
    h.frames(2);
}

/// HiDPI check for a Canvas: set dpr 2, compare the buffer against CSS×2, restore afterwards.
fn hidpi_probe(h: &mut Harness, which: &str) -> (bool, String) {
    let vp = h.eval("({ w: innerWidth, h: innerHeight })");
    let width = n(&vp, "w").max(1200.0);
    let height = n(&vp, "h").max(800.0);
    let _ = h.cdp.call(
        "Emulation.setDeviceMetricsOverride",
        serde_json::json!({
            "width": width.round() as i64,
            "height": height.round() as i64,
            "deviceScaleFactor": 2,
            "mobile": false
        }),
    );
    let probe = format!(
        r#"(() => {{ const c = document.getElementById('{which}'); return c ? {{ dpr: window.devicePixelRatio || 1, w: c.width, h: c.height, cw: c.clientWidth, ch: c.clientHeight }} : null; }})()"#
    );
    let ok = |v: &Value| {
        let cw = n(v, "cw");
        let chh = n(v, "ch");
        !v.is_null()
            && cw > 0.0
            && chh > 0.0
            && (n(v, "w") - cw * 2.0).abs() <= 1.0
            && (n(v, "h") - chh * 2.0).abs() <= 1.0
    };
    let v = wait_json(h, 6000, &probe, |r| ok(r));
    // Back to the fixed viewport (not `clear`: that would restore the screen-dependent size).
    h.cdp.set_viewport();
    h.frames(2);
    let detail = format!(
        "buffer {}x{} / CSS {}x{} at dpr {}",
        n(&v, "w"),
        n(&v, "h"),
        n(&v, "cw"),
        n(&v, "ch"),
        n(&v, "dpr")
    );
    (ok(&v), detail)
}

// ---------------------------------------------------------------- Toolbar groups (Round 36)

/// The graph toolbar can be hidden group by group; the toggles themselves remain unchanged.
fn toolbar_gruppen(h: &mut Harness) {
    let vorher = h.eval(
        r#"(() => {
          const chips = [...document.querySelectorAll('#tb-groups [data-tb-group]')];
          const w = (id) => { const e = document.getElementById(id); return e ? e.offsetWidth : -1; };
          return {
            chips: chips.length,
            alle: chips.every((c) => c.classList.contains('active')),
            gruppen: chips.map((c) => c.dataset.tbGroup).join(','),
            undo: w('undo-btn'),
            zoom: w('zoom-in-btn'),
            store: localStorage.getItem('ogui-toolbar-off') || '',
          };
        })()"#,
    );
    h.check(
        n(&vorher, "chips") == 5.0 && flag(&vorher, "alle") && n(&vorher, "undo") > 20.0 && n(&vorher, "zoom") > 20.0,
        "toolbar groups: all chips active, all buttons visible",
        &format!(
            "{} chips ({}), undo {}px, zoom {}px, storage \"{}\"",
            n(&vorher, "chips"),
            s(&vorher, "gruppen"),
            n(&vorher, "undo"),
            n(&vorher, "zoom"),
            s(&vorher, "store")
        ),
    );

    let aus = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const chip = document.querySelector('#tb-groups [data-tb-group="bearbeiten"]');
          if (!chip) return { err: 'no chip' };
          chip.click();
          await wait(400);
          const w = (id) => { const e = document.getElementById(id); return e ? e.offsetWidth : 0; };
          const erste = {
            undo: w('undo-btn'),
            zoom: w('zoom-in-btn'),
            active: chip.classList.contains('active'),
            store: localStorage.getItem('ogui-toolbar-off') || '',
            klasse: document.getElementById('graph-toolbar').className,
          };
          chip.click();
          await wait(400);
          return {
            err: '',
            undo: erste.undo,
            zoom: erste.zoom,
            active: erste.active,
            store: erste.store,
            klasse: erste.klasse,
            undoWieder: w('undo-btn'),
            storeWieder: localStorage.getItem('ogui-toolbar-off') || '',
          };
        })()"#,
    );
    h.check(
        s(&aus, "err").is_empty()
            && n(&aus, "undo") == 0.0
            && n(&aus, "zoom") > 20.0
            && !flag(&aus, "active")
            && s(&aus, "store").contains("bearbeiten")
            && n(&aus, "undoWieder") > 20.0
            && !s(&aus, "storeWieder").contains("bearbeiten"),
        "switching a group off hides only its elements and is persisted",
        &format!(
            "Edit off: undo {}px, zoom {}px, class \"{}\", storage \"{}\" -> after switching on undo {}px, storage \"{}\"",
            n(&aus, "undo"),
            n(&aus, "zoom"),
            s(&aus, "klasse"),
            s(&aus, "store"),
            n(&aus, "undoWieder"),
            s(&aus, "storeWieder")
        ),
    );
}

// ---------------------------------------------------------------- Batch 2

fn batch2(h: &mut Harness) {
    let s_fit = h.eval(JS_DRAW_STATS);
    let zoom_clicks = h.text(
        r#"(async () => {
          const b = document.getElementById('zoom-in-btn');
          for (let i = 0; i < 12; i++) b.click();
          await new Promise((r) => setTimeout(r, 150));
          return document.getElementById('zoom-label').textContent;
        })()"#,
    );
    h.frames(4);
    let s_in = h.eval(JS_DRAW_STATS);

    let fit_nodes = n(&s_fit, "nodes");
    let fit_culled = n(&s_fit, "nodesCulled");
    h.check(
        !s_fit.is_null() && fit_culled == 0.0 && fit_nodes > 0.0,
        "fitted view shows all nodes without culling",
        &format!("nodes {fit_nodes}, culled {fit_culled}, zoom {:.2}", n(&s_fit, "zoom")),
    );
    let in_nodes = n(&s_in, "nodes");
    let in_culled = n(&s_in, "nodesCulled");
    h.check(
        !s_in.is_null() && in_culled > 0.0 && (in_nodes + in_culled - fit_nodes).abs() < 0.5,
        "culling clips what lies outside the viewport (A1/A2)",
        &format!(
            "nodes {in_nodes} + culled {in_culled} = {} at zoom {:.2} ({zoom_clicks})",
            in_nodes + in_culled,
            n(&s_in, "zoom")
        ),
    );
    let fit_labels = n(&s_fit, "labels");
    let in_labels = n(&s_in, "labels");
    h.check(
        !s_fit.is_null() && !s_in.is_null() && fit_labels <= 3.0 && in_labels > fit_labels,
        "Semantic Zoom: low zoom names one per type, high zoom names all nodes (N16)",
        &format!(
            "labels {fit_labels} at zoom {:.2} -> {in_labels} at zoom {:.2} ({} nodes visible, {} without label)",
            n(&s_fit, "zoom"),
            n(&s_in, "zoom"),
            n(&s_in, "nodes"),
            n(&s_in, "labelsSkipped")
        ),
    );
    h.check(
        n(&s_in, "edgeLabels") > 0.0,
        "edge labels appear when zooming in (N2)",
        &format!("{} edge labels", n(&s_in, "edgeLabels")),
    );
    h.check(
        n(&s_in, "arrows") > 0.0,
        "arrowheads are drawn (A29)",
        &format!("{} arrows", n(&s_in, "arrows")),
    );

    // Round 33: labels of nodes and edges can be toggled individually.
    // First establish that the toggles are visible in the 2D toolbar at all.
    let sicht = h.eval(
        r#"(() => {
          const w = (id) => { const e = document.getElementById(id); return e ? e.offsetWidth : -1; };
          return { knoten: w('node-labels-toggle'), kanten: w('edge-labels-toggle') };
        })()"#,
    );
    h.check(
        n(&sicht, "knoten") > 40.0 && n(&sicht, "kanten") > 40.0,
        "label toggles are visible in the 2D toolbar",
        &format!(
            "width {}px / {}px",
            n(&sicht, "knoten"),
            n(&sicht, "kanten")
        ),
    );
    let knoten_labels_an = n(&s_in, "labels");
    let kanten_labels_an = n(&s_in, "edgeLabels");
    assert!(klick(h, "node-labels-toggle"));
    h.frames(3);
    let ohne_knoten = h.eval(JS_DRAW_STATS);
    let btn_knoten_aus = h.text("(() => document.getElementById('node-labels-toggle').textContent.trim())()");
    assert!(klick(h, "node-labels-toggle"));
    h.frames(3);
    let mit_knoten = h.eval(JS_DRAW_STATS);
    let btn_knoten_an = h.text("(() => document.getElementById('node-labels-toggle').textContent.trim())()");
    h.check(
        n(&ohne_knoten, "labels") == 0.0 && n(&mit_knoten, "labels") == knoten_labels_an && knoten_labels_an > 0.0,
        "node labels can be switched off and back on",
        &format!(
            "labels {knoten_labels_an} -> {} (toggle \"{btn_knoten_aus}\") -> {} (\"{btn_knoten_an}\"), {} nodes remain drawn",
            n(&ohne_knoten, "labels"),
            n(&mit_knoten, "labels"),
            n(&ohne_knoten, "nodes")
        ),
    );

    assert!(klick(h, "edge-labels-toggle"));
    h.frames(3);
    let ohne_kanten = h.eval(JS_DRAW_STATS);
    let btn_kanten_aus = h.text("(() => document.getElementById('edge-labels-toggle').textContent.trim())()");
    assert!(klick(h, "edge-labels-toggle"));
    h.frames(3);
    let mit_kanten = h.eval(JS_DRAW_STATS);
    let btn_kanten_an = h.text("(() => document.getElementById('edge-labels-toggle').textContent.trim())()");
    h.check(
        n(&ohne_kanten, "edgeLabels") == 0.0
            && n(&mit_kanten, "edgeLabels") == kanten_labels_an
            && kanten_labels_an > 0.0
            && n(&ohne_kanten, "edges") == n(&mit_kanten, "edges"),
        "edge labels can be switched off and back on",
        &format!(
            "edge labels {kanten_labels_an} -> {} (toggle \"{btn_kanten_aus}\") -> {} (\"{btn_kanten_an}\"), edges unchanged at {}",
            n(&ohne_kanten, "edgeLabels"),
            n(&mit_kanten, "edgeLabels"),
            n(&mit_kanten, "edges")
        ),
    );

    h.eval(r#"(() => { document.getElementById('fit-btn').click(); return true; })()"#);
    h.frames(3);
    let s_back = h.eval(JS_DRAW_STATS);
    h.check(
        !s_back.is_null() && n(&s_back, "nodesCulled") == 0.0 && n(&s_back, "nodes") > 0.0,
        "fit brings the whole graph back",
        &format!(
            "nodes {}, culled {}, zoom {:.2}",
            n(&s_back, "nodes"),
            n(&s_back, "nodesCulled"),
            n(&s_back, "zoom")
        ),
    );

    let leg = h.eval(
        r#"(() => {
          const t = document.getElementById('legend-toggle');
          if (t && document.getElementById('graph-legend').hidden) t.click();
          const box = document.getElementById('graph-legend');
          return {
            hidden: box.hidden,
            sum: (box.querySelector('.legend-sum') || {}).textContent || '',
            buttons: box.querySelectorAll('[data-legend-all]').length,
            rows: box.querySelectorAll('input[type=checkbox]').length,
          };
        })()"#,
    );
    h.check(
        !flag(&leg, "hidden") && n(&leg, "buttons") == 2.0 && n(&leg, "rows") > 0.0 && s(&leg, "sum").contains("labels"),
        "legend shows counters and two master toggles (N9)",
        &format!("{} rows, toggles {}, \"{}\"", n(&leg, "rows"), n(&leg, "buttons"), s(&leg, "sum").trim()),
    );
    let leg_off = h.eval(
        r#"(() => {
          document.querySelector('[data-legend-all="off"]').click();
          const box = document.getElementById('graph-legend');
          const checks = [...box.querySelectorAll('input[type=checkbox]')];
          return { checked: checks.filter((c) => c.checked).length, total: checks.length };
        })()"#,
    );
    h.frames(2);
    let off_stats = h.eval(JS_DRAW_STATS);
    h.check(
        n(&leg_off, "checked") == 0.0 && n(&off_stats, "nodes") == 0.0,
        "\"all off\" hides all labels",
        &format!(
            "checked {}/{}, drawn nodes {}",
            n(&leg_off, "checked"),
            n(&leg_off, "total"),
            n(&off_stats, "nodes")
        ),
    );
    h.eval(r#"(() => { document.querySelector('[data-legend-all="on"]').click(); return true; })()"#);
    h.frames(3);
    let on_stats = h.eval(JS_DRAW_STATS);
    h.check(
        n(&on_stats, "nodes") > 0.0,
        "\"all on\" brings the graph back",
        &format!("drawn nodes {}", n(&on_stats, "nodes")),
    );
}

// ---------------------------------------------------------------- Batch 4a: search and counters

fn batch4a(h: &mut Harness) {
    let search = h.eval(
        r#"(async () => {
          const inp = document.getElementById('graph-search');
          inp.value = 'smoke';
          inp.dispatchEvent(new Event('input', { bubbles: true }));
          await new Promise((r) => setTimeout(r, 500));
          const box = document.getElementById('search-hits');
          const head = box.querySelector('.hits-head');
          return { hidden: box.hidden, head: head ? head.textContent.trim() : '', hits: box.querySelectorAll('[data-search-id]').length };
        })()"#,
    );
    let hits = n(&search, "hits");
    h.check(
        hits > 0.0 && !flag(&search, "hidden") && s(&search, "head").contains("hits"),
        "search lists hits below the search field (A13)",
        &format!("{hits} rows, head \"{}\"", s(&search, "head")),
    );
    let jumped = h.eval(
        r#"(async () => {
          document.querySelector('#search-hits [data-search-id]').click();
          await new Promise((r) => setTimeout(r, 600));
          return {
            status: document.getElementById('run-status').textContent.trim(),
            hidden: document.getElementById('search-hits').hidden,
            sel: (document.getElementById('badge-sel') || {}).textContent.trim() || '',
          };
        })()"#,
    );
    h.check(
        s(&jumped, "status").contains("Jumped to hit") && flag(&jumped, "hidden"),
        "clicking a hit jumps to the node (A13)",
        &format!(
            "status \"{}\", list closed={}, {}",
            s(&jumped, "status"),
            flag(&jumped, "hidden"),
            s(&jumped, "sel")
        ),
    );
    h.eval(
        r#"(() => { const i = document.getElementById('graph-search'); i.value = ''; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()"#,
    );
    // Toolbar review fix #2: typing must not jump the canvas — only Enter searches.
    // (Before, every keydown searched the stale pre-update value and yanked the canvas.)
    let typed = h.eval(
        r#"(async () => {
          const inp = document.getElementById('graph-search');
          const before = document.getElementById('run-status').textContent.trim();
          inp.value = 'smoke';
          inp.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', bubbles: true }));
          await new Promise((r) => setTimeout(r, 400));
          const afterKey = document.getElementById('run-status').textContent.trim();
          inp.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
          await new Promise((r) => setTimeout(r, 600));
          return { before, afterKey, afterEnter: document.getElementById('run-status').textContent.trim() };
        })()"#,
    );
    h.check(
        s(&typed, "afterKey") == s(&typed, "before") && s(&typed, "afterEnter").contains("Hit 1/"),
        "typing does not jump, Enter takes the first hit (toolbar review #2)",
        &format!(
            "key: \"{}\" -> \"{}\", Enter: \"{}\"",
            s(&typed, "before"),
            s(&typed, "afterKey"),
            s(&typed, "afterEnter")
        ),
    );
    let toggles = h.eval(
        r#"(() => ({
          edges: document.getElementById('edges-toggle').textContent.trim(),
          iso: document.getElementById('isolate-toggle') ? document.getElementById('isolate-toggle').textContent.trim() : 'missing',
        }))()"#,
    );
    let e_ok = Regex::new(r"^Edges: on · \d+$").unwrap().is_match(&s(&toggles, "edges"));
    let i_ok = Regex::new(r"^Isolate: (on|off)$").unwrap().is_match(&s(&toggles, "iso"));
    h.check(
        e_ok && i_ok,
        "toolbar toggles show count and state respectively (A14)",
        &format!("\"{}\", \"{}\"", s(&toggles, "edges"), s(&toggles, "iso")),
    );
}

// ---------------------------------------------------------------- Batch 6: merge and expand

fn batch6(h: &mut Harness) {
    let initial = h.initial_nodes;
    h.eval(r#"(() => { document.getElementById('merge-toggle').click(); return true; })()"#);
    h.eval(
        r#"(() => {
          const ta = document.getElementById('editor');
          ta.value = 'MATCH (n)-[e]->(m) RETURN n, e, m LIMIT 400';
          ta.dispatchEvent(new Event('input', { bubbles: true }));
          document.getElementById('run-btn').click();
          return true;
        })()"#,
    );
    let merged = wait_json(
        h,
        20000,
        r#"(() => ({ status: document.getElementById('run-status').textContent.trim(), counts: document.getElementById('graph-counts').textContent.trim() }))()"#,
        |st| s(st, "status").starts_with("Merge:"),
    );
    let re_merge = Regex::new(r"Merge: \+(\d+) nodes, \+(\d+) edges, (\d+) updated .* Graph (\d+) nodes").unwrap();
    let (added, graph_nodes) = match re_merge.captures(&s(&merged, "status")) {
        Some(c) => (c[1].parse::<f64>().unwrap_or(0.0), c[4].parse::<f64>().unwrap_or(0.0)),
        None => (0.0, 0.0),
    };
    h.check(
        added > 0.0 && graph_nodes > initial && graph_nodes <= initial + 800.0,
        "merge unions new results instead of replacing (A12)",
        &format!("{} · {}", s(&merged, "status"), s(&merged, "counts")),
    );

    h.eval(r#"(() => { document.getElementById('run-btn').click(); return true; })()"#);
    let merged2 = wait_text(h, 20000, RUN_STATUS, |t| t.starts_with("Merge:"));
    let zero_ok = Regex::new(r"\+(\d+) nodes, \+(\d+) edges")
        .unwrap()
        .captures(&merged2)
        .map(|c| cap(&c, 1) == "0" && cap(&c, 2) == "0")
        .unwrap_or(false);
    h.check(zero_ok, "merge is idempotent (no duplicates on the second run)", &format!("status \"{merged2}\""));

    h.eval(r#"(() => { document.getElementById('merge-toggle').click(); return true; })()"#);
    h.eval(
        r#"(() => {
          const ta = document.getElementById('editor');
          ta.value = 'MATCH (n)-[e]->(m) RETURN n, e, m LIMIT 200';
          ta.dispatchEvent(new Event('input', { bubbles: true }));
          document.getElementById('run-btn').click();
          return true;
        })()"#,
    );
    let back = wait_text(h, 20000, GRAPH_COUNTS, |c| nodes_in(c) == Some(initial));
    h.check(nodes_in(&back) == Some(initial), "merge off replaces the graph again", &back);

    // Double-click expand with 1 hop — target point via the renderer's hit test,
    // not via guessed candidate points (Round 32).
    let expand = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const hop = document.getElementById('expand-hops');
          hop.value = '1';
          hop.dispatchEvent(new Event('change', { bubbles: true }));
          const inp = document.getElementById('graph-search');
          inp.value = 'smoke-201';
          inp.dispatchEvent(new Event('input', { bubbles: true }));
          await wait(400);
          const hit = document.querySelector('#search-hits [data-search-id]');
          if (!hit) return { err: 'no hit' };
          const target = Number(hit.getAttribute('data-search-id'));
          hit.click();
          await wait(800);
          const p = window.__ogNodeScreen ? window.__ogNodeScreen(target) : null;
          if (!p) return { err: 'no __ogNodeScreen' };
          const c = document.getElementById('graph-canvas');
          const r = c.getBoundingClientRect();
          return {
            err: '',
            target,
            x: Math.round(r.left + p.x),
            y: Math.round(r.top + p.y),
            px: Math.round(p.x),
            py: Math.round(p.y),
            imBild: p.x >= 0 && p.y >= 0 && p.x <= c.clientWidth && p.y <= c.clientHeight,
            hit: window.__ogNodeAt ? window.__ogNodeAt(p.x, p.y) : null,
            before: document.getElementById('graph-counts').textContent.trim(),
          };
        })()"#,
    );
    let ziel = n(&expand, "target");
    h.check(
        s(&expand, "err").is_empty() && n(&expand, "hit") == ziel && flag(&expand, "imBild"),
        "hit test finds the node at its screen position (__ogNodeAt)",
        &format!(
            "node {} at ({}, {}) -> __ogNodeAt {}",
            ziel,
            n(&expand, "px"),
            n(&expand, "py"),
            n(&expand, "hit")
        ),
    );
    let re_exp = Regex::new(r"^Expand: \d+ nodes").unwrap();
    let mut expanded = String::new();
    if s(&expand, "err").is_empty() {
        let (x, y) = (n(&expand, "x"), n(&expand, "y"));
        let _ = h.cdp.mouse("mouseMoved", x, y, 0, 0, "none");
        let _ = h.cdp.mouse("mousePressed", x, y, 1, 0, "left");
        let _ = h.cdp.mouse("mouseReleased", x, y, 1, 0, "left");
        let _ = h.cdp.mouse("mousePressed", x, y, 2, 0, "left");
        let _ = h.cdp.mouse("mouseReleased", x, y, 2, 0, "left");
        expanded = wait_text(h, 15000, RUN_STATUS, |t| re_exp.is_match(t));
    }
    let exp_ok = Regex::new(r"Expand: (\d+) nodes and (\d+) edges added \(1 hop\(s\) around Node (\d+)\)")
        .unwrap()
        .captures(&expanded)
        .map(|c| c[3].parse::<f64>().unwrap_or(0.0) > 0.0 && (cap(&c, 1) != "0" || cap(&c, 2) != "0"))
        .unwrap_or(false);
    let after = h.text(r#"(() => document.getElementById('graph-counts').textContent.trim())()"#);
    h.check(
        exp_ok,
        "double-click adds the neighborhood from the DB (A8/A9)",
        &format!("status \"{expanded}\", counters {} -> {after}", s(&expand, "before")),
    );
    h.eval(
        r#"(async () => {
          const pop = document.getElementById('node-popup');
          if (pop) pop.hidden = true;
          const i = document.getElementById('graph-search');
          i.value = '';
          i.dispatchEvent(new Event('input', { bubbles: true }));
          const ta = document.getElementById('editor');
          ta.value = 'MATCH (n)-[e]->(m) RETURN n, e, m LIMIT 200';
          ta.dispatchEvent(new Event('input', { bubbles: true }));
          document.getElementById('run-btn').click();
          await new Promise((r) => setTimeout(r, 1200));
          return true;
        })()"#,
    );
    h.frames(2);
}

// ---------------------------------------------------------------- 3D

fn dreidimensional(h: &mut Harness) {
    h.eval(r#"(() => { const b = document.getElementById('dim-toggle'); if (b) b.click(); return true; })()"#);
    Harness::sleep(2500);
    let p3 = h.eval(JS_PIXELS_3D);
    h.check(
        !p3.is_null() && flag(&p3, "bufOk"),
        "3D buffer == CSS size × dpr",
        &format!("buffer {}, CSS {}, dpr {}", s(&p3, "buf"), s(&p3, "css"), n(&p3, "dpr")),
    );
    h.check(
        n(&p3, "px") > 1000.0,
        "3D canvas has GL content",
        &format!("{} Pixel, preserveDrawingBuffer={}", n(&p3, "px"), flag(&p3, "preserve")),
    );
    let hd3 = hidpi_probe(h, "graph3d-canvas");
    h.check(hd3.0, "HiDPI (dpr 2): 3D buffer == CSS size × 2", &hd3.1);
    // Image quality: MSAA in the context, alpha blending on, and in the image actual
    // intermediate values (soft edges) instead of pure background/ink edges.
    let soft = h.eval(JS_SOFT_EDGES);
    h.check(
        flag(&soft, "antialias") && flag(&soft, "blend"),
        "3D context draws with MSAA and alpha blending",
        &format!("antialias={}, blend={}", flag(&soft, "antialias"), flag(&soft, "blend")),
    );
    h.check(
        n(&soft, "soft") > 200.0,
        "3D edges have soft edges (intermediate values in the image)",
        &format!("{} soft pixels next to {} fully inked", n(&soft, "soft"), n(&soft, "ink")),
    );
    let re_fps = Regex::new(r"fps\s*\d+").unwrap();
    let st3 = wait_json(h, 8000, JS_STATE, |st| re_fps.is_match(&s(st, "fps")));
    h.check(re_fps.is_match(&s(&st3, "fps")), "loop alive after switching to 3D", &s(&st3, "fps"));
}

// ---------------------------------------------------------------- Focus, path, isolate, minimap

fn fokus_und_pfad(h: &mut Harness) {
    let prep = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const txt = (id) => { const e = document.getElementById(id); return e ? e.textContent.trim() : ''; };
          if (txt('dim-toggle') === '2D') { document.getElementById('dim-toggle').click(); await wait(400); }
          const tab = document.querySelector('[data-rtab="auswahl"]');
          if (tab) { tab.click(); await wait(300); }
          document.getElementById('graph-search').value = 'smoke';
          document.getElementById('graph-search').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
          await wait(800);
          return {
            tabOpen: !!tab && !document.getElementById('results-auswahl').hidden,
            focusButton: !!document.querySelector('[data-popup-action="focus-node"][data-hops="2"]'),
            selBadge: txt('badge-sel'),
          };
        })()"#,
    );
    // Measure the rectangle only now: in 3D mode `graph-canvas` is hidden and thus 0x0.
    h.frames(2);
    let rect = h.eval(
        r#"(() => { const b = document.getElementById('graph-canvas').getBoundingClientRect(); return { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height), vw: innerWidth, vh: innerHeight }; })()"#,
    );
    let clip = (n(&rect, "x"), n(&rect, "y"), n(&rect, "w"), n(&rect, "h"));
    let bereich = format!(
        "canvas {}x{} at ({}, {}), viewport {}x{}",
        n(&rect, "w"),
        n(&rect, "h"),
        n(&rect, "x"),
        n(&rect, "y"),
        n(&rect, "vw"),
        n(&rect, "vh")
    );

    h.check(flag(&prep, "tabOpen"), "selection tab opens", &format!("{}", flag(&prep, "tabOpen")));
    h.check(flag(&prep, "focusButton"), "focus buttons present", &format!("{}", flag(&prep, "focusButton")));

    let before = shot(h, clip);
    let fo = h.eval(JS_FOCUS_ON);
    Harness::sleep(400);
    let after = shot(h, clip);
    let focus_badge = s(&fo, "focusBadge");
    let f_ok = Regex::new(r"Focus:\s*(\d+)\s*nodes\s*·\s*(\d+)\s*Hop")
        .unwrap()
        .captures(&focus_badge)
        .map(|c| c[1].parse::<f64>().unwrap_or(0.0) >= 2.0 && cap(&c, 2) == "2")
        .unwrap_or(false);
    h.check(f_ok, "neighborhood focus (2 hops) set", &focus_badge);
    h.check(
        !before.is_empty() && !after.is_empty() && before != after,
        "focus is drawn (screen changed)",
        &format!("{} -> {} Bytes · {bereich}", before.len(), after.len()),
    );

    // A16: Isolate
    let iso_focus = h.text(r#"(() => (document.getElementById('badge-focus') || {}).textContent.trim() || '')()"#);
    h.eval(r#"(() => { document.getElementById('isolate-toggle').click(); return true; })()"#);
    h.frames(2);
    let iso_stats = h.eval(JS_DRAW_STATS);
    let iso_label = h.text(r#"(() => document.getElementById('isolate-toggle').textContent.trim())()"#);
    let focus_size = capture_num(&Regex::new(r"Focus:\s*(\d+)").unwrap(), &iso_focus).unwrap_or(0.0);
    h.check(
        focus_size > 0.0 && n(&iso_stats, "nodes") == focus_size && iso_label.ends_with("on"),
        "isolate draws only the neighborhood (A16)",
        &format!(
            "focus {focus_size} nodes, drawn {}, toggle \"{iso_label}\"",
            n(&iso_stats, "nodes")
        ),
    );
    h.eval(r#"(() => { document.getElementById('isolate-toggle').click(); return true; })()"#);
    h.frames(2);
    let iso_off = h.eval(JS_DRAW_STATS);
    let iso_label2 = h.text(r#"(() => document.getElementById('isolate-toggle').textContent.trim())()"#);
    h.check(
        n(&iso_off, "nodes") > focus_size && iso_label2.ends_with("off"),
        "isolate off shows all nodes again",
        &format!("drawn {} (focus {focus_size}), toggle \"{iso_label2}\"", n(&iso_off, "nodes")),
    );

    // A17: minimap click
    let mm_before = shot(h, clip);
    let mm = h.eval(
        r#"(() => {
          const m = document.getElementById('graph-minimap');
          const r = m.getBoundingClientRect();
          m.dispatchEvent(new MouseEvent('click', { bubbles: true, clientX: r.left + r.width * 0.2, clientY: r.top + r.height * 0.25 }));
          return { box: [Math.round(r.width), Math.round(r.height)] };
        })()"#,
    );
    h.frames(3);
    let mm_after = shot(h, clip);
    let box_dims = mm
        .get("box")
        .and_then(|b| b.as_array())
        .map(|a| format!("{}x{}", a[0], a[1]))
        .unwrap_or_default();
    h.check(
        !mm_before.is_empty() && !mm_after.is_empty() && mm_before != mm_after,
        "minimap click centers the view (A17)",
        &format!("{} -> {} Bytes, Minimap {box_dims} · {bereich}", mm_before.len(), mm_after.len()),
    );

    // Path (continuation of the focus flow)
    let pa = h.eval(JS_PATH);
    let path_badge = s(&pa, "pathBadge");
    let pm = Regex::new(r"Path:\s*(\d+)\s*nodes\s*·\s*(\d+)\s*edges").unwrap();
    let path_ok = pm
        .captures(&path_badge)
        .map(|c| c[1].parse::<f64>().unwrap_or(0.0) >= 2.0 && c[2].parse::<f64>().unwrap_or(0.0) >= 1.0)
        .unwrap_or_else(|| s(&pa, "pathStatus").contains("no connection between"));
    h.check(
        path_ok,
        "path between two nodes computed",
        &format!("{} / {}", path_badge, s(&pa, "pathStatus")),
    );
    let nach_pfad = shot(h, clip);
    let off = h.eval(JS_FOCUS_OFF);
    Harness::sleep(400);
    let nach_aufheben = shot(h, clip);
    h.check(
        s(&off, "focusBadge").is_empty() && s(&off, "pathBadge").is_empty(),
        "focus/path cleared again",
        &format!("focus=\"{}\" path=\"{}\"", s(&off, "focusBadge"), s(&off, "pathBadge")),
    );
    h.check(
        !nach_pfad.is_empty() && !nach_aufheben.is_empty() && nach_pfad != nach_aufheben,
        "image reacts to clearing",
        &format!("{} -> {} Bytes", nach_pfad.len(), nach_aufheben.len()),
    );
}

// ---------------------------------------------------------------- Batch 5: selection and groups

fn batch5(h: &mut Harness) {
    h.eval(r#"(() => { document.getElementById('fit-btn').click(); return true; })()"#);
    h.frames(2);
    let r5 = h.eval(
        r#"(() => { const b = document.getElementById('graph-canvas').getBoundingClientRect(); return { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height) }; })()"#,
    );
    // Middle third: with a fitted view, nodes sit there.
    // Increment 2.5: drag from the top-left corner instead of 35%/30% — the toolbar label
    // column (point 10) changed the canvas geometry and the old start point hit a node
    // ("Jumped to hit"). Behavior under test is unchanged: Shift+drag on EMPTY canvas
    // draws a selection band; with a fitted view the corner is guaranteed empty.
    let bx = n(&r5, "x") + (n(&r5, "w") * 0.03).round();
    let by = n(&r5, "y") + (n(&r5, "h") * 0.04).round();
    let ex = bx + (n(&r5, "w") * 0.35).round();
    let ey = by + (n(&r5, "h") * 0.45).round();
    let shift = 8;
    let _ = h.cdp.mouse("mousePressed", bx, by, 1, shift, "left");
    let _ = h.cdp.mouse("mouseMoved", ex, ey, 1, shift, "left");
    h.frames(1);
    let band = h.eval(JS_DRAW_STATS);
    let _ = h.cdp.mouse("mouseReleased", ex, ey, 1, shift, "left");
    h.frames(2);
    let box_status = h.text(RUN_STATUS);
    let box_count = capture_num(&Regex::new(r"Rectangular selection:\s*(\d+)").unwrap(), &box_status).unwrap_or(0.0);
    h.check(
        box_count > 0.0,
        "rectangular selection via Shift+drag selects nodes (A18)",
        &format!("status \"{box_status}\", {} nodes in the image", n(&band, "nodes")),
    );

    let grp = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const tab = document.querySelector('[data-rtab="auswahl"]');
          if (tab) tab.click();
          await wait(350);
          const head = document.getElementById('results-auswahl').textContent;
          const btn = document.querySelector('[data-group-action="isolate"]');
          if (!btn) return { err: 'no isolate button', head: head.slice(0, 120) };
          btn.click();
          await wait(500);
          return {
            err: '',
            head: head.slice(0, 120),
            focus: (document.getElementById('badge-focus') || {}).textContent.trim() || '',
            status: document.getElementById('run-status').textContent.trim(),
          };
        })()"#,
    );
    let group_size = capture_num(&Regex::new(r"Group\s*(\d+)").unwrap(), &s(&grp, "focus")).unwrap_or(0.0);
    h.check(
        s(&grp, "err").is_empty() && group_size == box_count,
        "group action \"isolate\" sets the focus to the selection (A19)",
        &format!(
            "Badge \"{}\", Status \"{}\"{}{}",
            s(&grp, "focus"),
            s(&grp, "status"),
            if s(&grp, "err").is_empty() { "" } else { " — " },
            s(&grp, "err")
        ),
    );
    h.eval(r#"(() => { document.getElementById('isolate-toggle').click(); return true; })()"#);
    h.frames(2);
    let iso_group = h.eval(JS_DRAW_STATS);
    h.check(
        n(&iso_group, "nodes") == group_size,
        "isolate shows exactly the selection",
        &format!("{} of {} nodes, selection {group_size}", n(&iso_group, "nodes"), h.initial_nodes),
    );
    h.eval(r#"(() => { document.getElementById('isolate-toggle').click(); return true; })()"#);
    h.frames(1);
    let cleared = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const btn = document.querySelector('[data-group-action="clear"]');
          if (btn) btn.click();
          await wait(400);
          return {
            focus: (document.getElementById('badge-focus') || {}).textContent.trim() || '',
            head: document.getElementById('results-auswahl').textContent.trim().slice(0, 80),
          };
        })()"#,
    );
    h.check(
        !s(&cleared, "focus").contains("Group"),
        "group action \"clear\" clears selection and focus (A19)",
        &format!("Badge \"{}\"", s(&cleared, "focus")),
    );

    // Shift+click on a known node — position from the hit test (Round 32).
    let sc = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const inp = document.getElementById('graph-search');
          inp.value = 'smoke';
          inp.dispatchEvent(new Event('input', { bubbles: true }));
          await wait(400);
          const hit = document.querySelector('#search-hits [data-search-id]');
          if (!hit) return { err: 'no hit' };
          const target = Number(hit.getAttribute('data-search-id'));
          hit.click();
          await wait(700);
          const p = window.__ogNodeScreen ? window.__ogNodeScreen(target) : null;
          if (!p) return { err: 'no __ogNodeScreen' };
          const c = document.getElementById('graph-canvas');
          const r = c.getBoundingClientRect();
          return {
            err: '',
            target,
            x: Math.round(r.left + p.x),
            y: Math.round(r.top + p.y),
            hit: window.__ogNodeAt ? window.__ogNodeAt(p.x, p.y) : null,
          };
        })()"#,
    );
    if s(&sc, "err").is_empty() {
        let (x, y) = (n(&sc, "x"), n(&sc, "y"));
        let _ = h.cdp.mouse("mousePressed", x, y, 1, shift, "left");
        let _ = h.cdp.mouse("mouseReleased", x, y, 1, shift, "left");
        h.frames(2);
    }
    let shift_status = h.text(RUN_STATUS);
    let multi = capture_num(&Regex::new(r"Multi-selection:\s*(\d+)").unwrap(), &shift_status).unwrap_or(0.0);
    h.check(
        s(&sc, "err").is_empty() && multi == 1.0 && n(&sc, "hit") == n(&sc, "target"),
        "Shift+click extends the multi-selection (A18)",
        &format!(
            "Status \"{shift_status}\", __ogNodeAt on node {}{}{}",
            n(&sc, "hit"),
            if s(&sc, "err").is_empty() { "" } else { " — " },
            s(&sc, "err")
        ),
    );
    h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const pop = document.getElementById('node-popup');
          if (pop) pop.hidden = true;
          const tab = document.querySelector('[data-rtab="auswahl"]');
          if (tab) tab.click();
          await wait(200);
          const btn = document.querySelector('[data-group-action="clear"]');
          if (btn) btn.click();
          await wait(300);
          const i = document.getElementById('graph-search');
          i.value = '';
          i.dispatchEvent(new Event('input', { bubbles: true }));
          return true;
        })()"#,
    );
    h.frames(1);
}

// ---------------------------------------------------------------- Context menu (Round 35)

/// Right-click on a node: set the chain's start/target in any order.
fn kontextmenue(h: &mut Harness) {
    let r = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const cv = document.getElementById('graph-canvas');
          const menu = document.getElementById('node-menu');
          const rechts = (id) => {
            const p = window.__ogNodeScreen ? window.__ogNodeScreen(id) : null;
            if (!p) return false;
            const cr = cv.getBoundingClientRect();
            cv.dispatchEvent(new MouseEvent('contextmenu', {
              bubbles: true, cancelable: true,
              clientX: cr.left + p.x, clientY: cr.top + p.y,
            }));
            return true;
          };
          const springe = async (q) => {
            const inp = document.getElementById('graph-search');
            inp.value = q;
            inp.dispatchEvent(new Event('input', { bubbles: true }));
            await wait(500);
            const hit = document.querySelector('#search-hits [data-search-id]');
            if (!hit) return null;
            const id = Number(hit.getAttribute('data-search-id'));
            hit.click();
            await wait(800);
            return id;
          };
          const ziel = await springe('smoke-1');
          if (ziel === null) return { err: 'no hit for smoke-1' };
          // order deliberately reversed: target first, then start
          if (!rechts(ziel)) return { err: 'no node at the position' };
          await wait(200);
          const offen = !menu.hidden;
          const kopf = menu.textContent.trim().slice(0, 40);
          const eintraege = menu.querySelectorAll('[data-menu]').length;
          const zielBtn = menu.querySelector('[data-menu="ziel"]');
          if (!zielBtn) return { err: 'no target entry', offen, kopf, eintraege };
          zielBtn.click();
          await wait(500);
          const statusZiel = document.getElementById('run-status').textContent.trim();

          const start = await springe('smoke-5');
          if (start === null) return { err: 'no hit for smoke-5' };
          if (!rechts(start)) return { err: 'no node at the second position' };
          await wait(200);
          const startBtn = menu.querySelector('[data-menu="start"]');
          if (!startBtn) return { err: 'no start entry' };
          startBtn.click();
          await wait(900);
          const list = document.getElementById('chain-list');
          return {
            err: '',
            ziel, start, offen, kopf, eintraege, statusZiel,
            statusKette: document.getElementById('run-status').textContent.trim(),
            kettenSichtbar: list ? !list.hidden : false,
            hops: document.querySelectorAll('#chain-list .chain-hop').length,
            btn: document.getElementById('chain-toggle').textContent.trim(),
          };
        })()"#,
    );
    h.check(
        s(&r, "err").is_empty() && flag(&r, "offen") && n(&r, "eintraege") >= 8.0 && s(&r, "kopf").contains("Node"),
        "right-click opens the node menu",
        &format!(
            "{} entries, head \"{}\", node {}",
            n(&r, "eintraege"),
            s(&r, "kopf"),
            n(&r, "ziel")
        ),
    );
    h.check(
        s(&r, "statusZiel").contains("Target Node")
            && s(&r, "statusKette").contains("Chain:")
            && flag(&r, "kettenSichtbar")
            && n(&r, "hops") >= 2.0
            && s(&r, "btn").contains("on"),
        "target first, start after: the chain is computed anyway",
        &format!(
            "target {} → start {} · \"{}\" · \"{}\" · {} hops",
            n(&r, "ziel"),
            n(&r, "start"),
            s(&r, "statusZiel"),
            s(&r, "statusKette"),
            n(&r, "hops")
        ),
    );

    // "Clear start/target" in the menu clears the chain and the list
    let clear = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const cv = document.getElementById('graph-canvas');
          const menu = document.getElementById('node-menu');
          const p = window.__ogNodeScreen ? window.__ogNodeScreen(Number(document.getElementById('chain-list').querySelector('.chain-hop').dataset.chainId)) : null;
          if (!p) return { err: 'no node' };
          const cr = cv.getBoundingClientRect();
          cv.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: cr.left + p.x, clientY: cr.top + p.y }));
          await wait(200);
          const b = menu.querySelector('[data-menu="clear"]');
          if (!b) return { err: 'no clear entry' };
          b.click();
          await wait(600);
          return {
            err: '',
            status: document.getElementById('run-status').textContent.trim(),
            liste: document.getElementById('chain-list').hidden,
            btn: document.getElementById('chain-toggle').textContent.trim(),
          };
        })()"#,
    );
    h.check(
        s(&clear, "err").is_empty() && s(&clear, "status").contains("cleared") && flag(&clear, "liste"),
        "menu \"Clear start/target\" clears the chain",
        &format!("status \"{}\", list hidden={}, toggle \"{}\"", s(&clear, "status"), flag(&clear, "liste"), s(&clear, "btn")),
    );
    h.frames(1);
}

// ---------------------------------------------------------------- Chain mode (Round 34)

/// Chain = highlighted path: rest dimmed, hop digits, list of hops.
fn ketten_modus(h: &mut Harness) {
    let pa = h.eval(JS_PATH);
    Harness::sleep(600);
    let r = h.eval(
        r#"(() => { const b = document.getElementById('graph-canvas').getBoundingClientRect(); return { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height) }; })()"#,
    );
    let clip = (n(&r, "x"), n(&r, "y"), n(&r, "w"), n(&r, "h"));
    let vorher = shot(h, clip);
    let an = klick(h, "chain-toggle");
    h.frames(3);
    let nachher = shot(h, clip);
    let st = h.eval(
        r#"(() => {
          const l = document.getElementById('chain-list');
          const head = l.querySelector('.chain-head');
          return {
            hidden: l.hidden,
            hops: document.querySelectorAll('#chain-list .chain-hop').length,
            head: head ? head.textContent.trim() : '',
            btn: document.getElementById('chain-toggle').textContent.trim(),
          };
        })()"#,
    );
    h.check(
        an && !flag(&st, "hidden") && n(&st, "hops") >= 2.0 && s(&st, "head").contains("Chain:"),
        "chain mode shows the hop list",
        &format!(
            "{} hops, head \"{}\", toggle \"{}\" (path: {})",
            n(&st, "hops"),
            s(&st, "head"),
            s(&st, "btn"),
            s(&pa, "pathBadge")
        ),
    );
    h.check(
        !vorher.is_empty() && !nachher.is_empty() && vorher != nachher,
        "chain mode highlights the path in the image",
        &format!("{} -> {} Bytes", vorher.len(), nachher.len()),
    );
    assert!(klick(h, "chain-toggle"));
    h.frames(2);
    let aus = h.eval(
        r#"(() => ({
          hidden: document.getElementById('chain-list').hidden,
          hops: document.querySelectorAll('#chain-list .chain-hop').length,
          btn: document.getElementById('chain-toggle').textContent.trim(),
        }))()"#,
    );
    h.check(
        flag(&aus, "hidden") && n(&aus, "hops") == 0.0 && s(&aus, "btn").contains("off"),
        "chain mode off hides highlight and list",
        &format!("list hidden={}, rows {}, toggle \"{}\"", flag(&aus, "hidden"), n(&aus, "hops"), s(&aus, "btn")),
    );

    // Pattern search over edge types (Step 3)
    let suche = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const inp = document.getElementById('chain-pattern');
          inp.value = 'KNOWS';
          document.getElementById('chain-search').click();
          await wait(1500);
          const sel = document.getElementById('chain-hits');
          const list = document.getElementById('chain-list');
          return {
            status: document.getElementById('run-status').textContent.trim(),
            optionen: sel ? sel.querySelectorAll('option').length : -1,
            selHidden: sel ? sel.hidden : true,
            listeSichtbar: list ? !list.hidden : false,
            hops: document.querySelectorAll('#chain-list .chain-hop').length,
            btn: document.getElementById('chain-toggle').textContent.trim(),
          };
        })()"#,
    );
    h.check(
        n(&suche, "optionen") > 0.0
            && !flag(&suche, "selHidden")
            && flag(&suche, "listeSichtbar")
            && n(&suche, "hops") >= 2.0
            && s(&suche, "status").contains("hits"),
        "pattern search finds chains and highlights the first",
        &format!(
            "{} options, {} hops, toggle \"{}\", status \"{}\"",
            n(&suche, "optionen"),
            n(&suche, "hops"),
            s(&suche, "btn"),
            s(&suche, "status")
        ),
    );
    let leer_v = h.eval(
        r#"(async () => {
          document.getElementById('chain-pattern').value = '   ';
          document.getElementById('chain-search').click();
          await new Promise((r) => setTimeout(r, 400));
          return document.getElementById('run-status').textContent.trim();
        })()"#,
    );
    let leer = leer_v.as_str().unwrap_or("").to_string();
    h.check(
        leer.contains("pattern missing"),
        "pattern search reports a missing pattern",
        &leer,
    );
    // Step-Through (Step 4): one hop back and then back to the whole chain
    let schritt = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const kopf = () => {
            const h0 = document.querySelector('#chain-list .chain-head');
            return h0 ? h0.textContent.trim() : '';
          };
          const knopf = (was) => document.querySelector(`#chain-list [data-chain-step="${was}"]`);
          if (!knopf('prev') || !knopf('all')) return { err: 'no stepper', head: kopf() };
          const vorher = kopf();
          // the bar is rebuilt after every click — fetch the buttons fresh each time.
          knopf('prev').click();
          await wait(700);
          const zurueck = kopf();
          knopf('all').click();
          await wait(700);
          return { err: '', vorher, zurueck, ganz: kopf(), status: document.getElementById('run-status').textContent.trim() };
        })()"#,
    );
    let zurueck = s(&schritt, "zurueck");
    let ganz = s(&schritt, "ganz");
    h.check(
        s(&schritt, "err").is_empty() && zurueck.contains("Step 1/") && ganz.contains("Step 2/"),
        "Step-Through reveals the chain hop by hop",
        &format!(
            "before \"{}\", back \"{}\", whole again \"{}\"",
            s(&schritt, "vorher"),
            zurueck,
            ganz
        ),
    );

    // Cleanup: chain mode off, clear the pattern — the following blocks measure the full graph.
    if h.text("(() => document.getElementById('chain-toggle').textContent.trim())()").contains("on") {
        klick(h, "chain-toggle");
    }
    h.eval(r#"(() => { document.getElementById('chain-pattern').value = ''; return true; })()"#);
    h.frames(2);
}

// ---------------------------------------------------------------- Popup placement (Round 34)

/// The info popup sat with its corner on the click point and covered the selected node.
fn popup_platzierung(h: &mut Harness) {
    let spring = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const inp = document.getElementById('graph-search');
          inp.value = 'smoke';
          inp.dispatchEvent(new Event('input', { bubbles: true }));
          await wait(500);
          const hit = document.querySelector('#search-hits [data-search-id]');
          if (!hit) return { err: 'no hit' };
          const id = Number(hit.getAttribute('data-search-id'));
          hit.click();
          await wait(900);
          return { err: '', id };
        })()"#,
    );
    if !s(&spring, "err").is_empty() {
        h.check(false, "popup does not cover the selected node", &s(&spring, "err"));
        return;
    }
    let ziel = n(&spring, "id");
    let pos = h.eval(&format!("(() => window.__ogNodeScreen ? window.__ogNodeScreen({ziel}) : null)()"));
    let (cx, cy) = (n(&pos, "x"), n(&pos, "y"));
    let kante = h.eval(
        r#"(() => { const c = document.getElementById('graph-canvas').getBoundingClientRect(); return { x: Math.round(c.x), y: Math.round(c.y), w: Math.round(c.width), h: Math.round(c.height) }; })()"#,
    );
    let (sx, sy) = (n(&kante, "x") + cx, n(&kante, "y") + cy);
    // A single click on the node opens the info popup.
    let _ = h.cdp.mouse("mouseMoved", sx, sy, 0, 0, "none");
    let _ = h.cdp.mouse("mousePressed", sx, sy, 1, 0, "left");
    let _ = h.cdp.mouse("mouseReleased", sx, sy, 1, 0, "left");
    h.frames(2);
    let info = h.eval(&format!(
        r#"(() => {{
          const p = document.getElementById('node-popup');
          const c = document.getElementById('graph-canvas');
          const pr = p.getBoundingClientRect();
          const cr = c.getBoundingClientRect();
          const sx = {sx};
          const sy = {sy};
          const imPopup = sx >= pr.left && sx <= pr.right && sy >= pr.top && sy <= pr.bottom;
          return {{
            hidden: p.hidden,
            imPopup,
            imBereich: pr.left >= cr.left - 1 && pr.right <= cr.right + 1 && pr.top >= cr.top - 1 && pr.bottom <= cr.bottom + 1,
            // Der Popup darf aus der Canvas herausragen (der Wrapper klippt nicht mehr),
            // muss aber vollständig im Fenster liegen.
            imFenster: pr.left >= -1 && pr.top >= -1 && pr.right <= window.innerWidth + 1 && pr.bottom <= window.innerHeight + 1,
            popup: [Math.round(pr.left), Math.round(pr.top), Math.round(pr.width), Math.round(pr.height)],
            punkt: [Math.round(sx), Math.round(sy)],
          }};
        }})()"#
    ));
    let popup = info
        .get("popup")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as i64).collect::<Vec<i64>>())
        .unwrap_or_default();
    let punkt = info
        .get("punkt")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as i64).collect::<Vec<i64>>())
        .unwrap_or_default();
    h.check(
        !flag(&info, "hidden") && !flag(&info, "imPopup"),
        "popup does not cover the selected node",
        &format!(
            "popup {}x{} at ({}, {}), click point ({}, {})",
            popup.get(2).copied().unwrap_or(0),
            popup.get(3).copied().unwrap_or(0),
            popup.first().copied().unwrap_or(0),
            popup.get(1).copied().unwrap_or(0),
            punkt.first().copied().unwrap_or(0),
            punkt.get(1).copied().unwrap_or(0)
        ),
    );
    // Anforderung geändert: Popups dürfen die Canvas verlassen und nur das Fenster nicht.
    h.check(
        flag(&info, "imFenster"),
        "popup stays inside the window (may leave the canvas)",
        &format!(
            "popup {}x{} at ({}, {})",
            popup.get(2).copied().unwrap_or(0),
            popup.get(3).copied().unwrap_or(0),
            popup.first().copied().unwrap_or(0),
            popup.get(1).copied().unwrap_or(0)
        ),
    );
    klick(h, "node-popup-close");
    h.frames(1);
}

// ---------------------------------------------------------------- Height and fullscreen

const JS_HEIGHT_NORMAL: &str = r#"(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const mc = document.getElementById('main-col');
  mc.scrollTop = 0;
  document.getElementById('graph-area').style.setProperty('--graph-h', '5000px');
  await wait(400);
  const w = document.querySelector('.graph-canvas-wrap');
  const r = w.getBoundingClientRect();
  const tb = document.getElementById('graph-toolbar').getBoundingClientRect();
  return {
    vh: innerHeight,
    top: Math.round(r.top),
    h: Math.round(r.height),
    bottom: Math.round(r.bottom),
    tb: Math.round(tb.height),
    free: Math.round(innerHeight - r.top - 8),
    cap: getComputedStyle(w).maxHeight,
  };
})()"#;

fn hoehe_und_vollbild(h: &mut Harness) {
    // 5) Height: the Canvas should grow down to the window's bottom edge, no fixed cap.
    let hn = h.eval(JS_HEIGHT_NORMAL);
    let frei = n(&hn, "free");
    let hoehe = n(&hn, "h");
    let vh = n(&hn, "vh");
    h.check(
        hn.is_object() && hoehe >= frei - 2.0,
        "canvas height uses the free window space",
        &format!(
            "{}px of {}px free (cap {}, window {}px, top edge {}px)",
            hoehe,
            frei,
            s(&hn, "cap"),
            vh,
            n(&hn, "top")
        ),
    );
    let unten = n(&hn, "bottom");
    h.check(
        hn.is_object() && unten <= vh && unten >= vh - 16.0,
        "canvas ends at the window bottom edge",
        &format!("bottom edge {unten}px at a {vh}px window"),
    );

    // The toolbar sits below the Canvas and must remain reachable by scrolling.
    let hs = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const mc = document.getElementById('main-col');
          const tb0 = document.getElementById('graph-toolbar').getBoundingClientRect();
          const need = Math.max(0, Math.round(tb0.top));
          mc.scrollTop = Math.min(mc.scrollHeight - mc.clientHeight, need);
          await wait(300);
          const tb = document.getElementById('graph-toolbar').getBoundingClientRect();
          const out = {
            scrollTop: Math.round(mc.scrollTop),
            scrollMax: Math.round(mc.scrollHeight - mc.clientHeight),
            tbTop: Math.round(tb.top),
            tbBottom: Math.round(tb.bottom),
            vh: innerHeight,
          };
          mc.scrollTop = 0;
          document.getElementById('graph-area').style.removeProperty('--graph-h');
          await wait(300);
          return out;
        })()"#,
    );
    h.check(
        n(&hs, "tbTop") >= 0.0 && n(&hs, "tbBottom") <= n(&hs, "vh") && n(&hs, "scrollMax") > 0.0,
        "toolbar remains reachable by scrolling",
        &format!(
            "toolbar {}..{}px in the {}px window after scrolling {}/{}px",
            n(&hs, "tbTop"),
            n(&hs, "tbBottom"),
            n(&hs, "vh"),
            n(&hs, "scrollTop"),
            n(&hs, "scrollMax")
        ),
    );

    // 6) The view follows a height resize: the center of mass shifts by half the difference.
    // Physics must be off for this, otherwise gravity pulls toward the new center.
    let foff = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const pt = document.getElementById('physics-toggle');
          const wasOn = /on/.test(pt.textContent.trim());
          if (wasOn) { pt.click(); await wait(300); }
          const cv = document.getElementById('graph-canvas');
          return { wasOn, cssH: cv.clientHeight, buf: cv.height, dpr: window.devicePixelRatio || 1 };
        })()"#,
    );
    const SCHWERPUNKT: &str = r#"(() => {
      const cv = document.getElementById('graph-canvas');
      const ctx = cv.getContext('2d');
      const im = ctx.getImageData(0, 0, cv.width, cv.height).data;
      const dpr = window.devicePixelRatio || 1;
      let n = 0, sy = 0;
      for (let y = 0; y < cv.height; y += 2) {
        for (let x = 0; x < cv.width; x += 2) {
          const i = (y * cv.width + x) * 4;
          if (Math.abs(im[i] - 250) > 12 || Math.abs(im[i + 1] - 248) > 12 || Math.abs(im[i + 2] - 244) > 12) { n++; sy += y; }
        }
      }
      window.__ogsmokeY = n ? Math.round(sy / n / dpr) : null;
      return true;
    })()"#;
    h.frames(3);
    h.eval(SCHWERPUNKT);
    let h0 = h.num("(() => document.getElementById('graph-canvas').clientHeight)()");
    let before = h.num("(() => (window.__ogsmokeY === null ? -1 : window.__ogsmokeY))()");
    let zoom0 = h.text(ZOOM_LABEL);
    h.eval(
        r#"(() => {
          const cv = document.getElementById('graph-canvas');
          document.getElementById('graph-area').style.setProperty('--graph-h', (cv.clientHeight + 200) + 'px');
          return true;
        })()"#,
    );
    h.frames(4);
    h.eval(SCHWERPUNKT);
    let fol = h.eval(
        r#"(() => {
          const cv = document.getElementById('graph-canvas');
          const dpr = window.devicePixelRatio || 1;
          const out = {
            after: window.__ogsmokeY === null ? -1 : window.__ogsmokeY,
            h1: cv.clientHeight,
            zoom1: document.getElementById('zoom-label').textContent.trim(),
            bufOk: Math.abs(cv.height - Math.round(cv.clientHeight * dpr)) <= 1,
            buf: cv.height,
            dpr,
          };
          document.getElementById('graph-area').style.removeProperty('--graph-h');
          return out;
        })()"#,
    );
    if flag(&foff, "wasOn") {
        h.eval(r#"(() => { const p = document.getElementById('physics-toggle'); if (/on/.test(p.textContent.trim())) p.click(); return true; })()"#);
        Harness::sleep(300);
    }
    let after = n(&fol, "after");
    let h1 = n(&fol, "h1");
    let dy = after - before;
    let dh = h1 - h0;
    h.check(
        before >= 0.0 && after >= 0.0 && dh > 150.0 && flag(&fol, "bufOk") && (dy - dh / 2.0).abs() <= 25.0 && zoom0 == s(&fol, "zoom1"),
        "view follows the height resize (half the difference, zoom unchanged)",
        &format!(
            "height {h0} -> {h1}px (buffer {} @dpr {}, fits={}), content {before} -> {after}px (Δ {dy}, half height {}), zoom {zoom0} -> {}",
            n(&fol, "buf"),
            n(&fol, "dpr"),
            flag(&fol, "bufOk"),
            dh / 2.0,
            s(&fol, "zoom1")
        ),
    );
    Harness::sleep(300);

    // 7) Fullscreen without toolbar: the Canvas fills the height, the toolbar stays re-showable.
    let fh = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          document.getElementById('fs-toggle').click();
          await wait(300);
          document.getElementById('toolbar-toggle').click();
          await wait(400);
          const w = document.querySelector('.graph-canvas-wrap');
          const b = document.getElementById('toolbar-show');
          const br = b.getBoundingClientRect();
          return {
            h: Math.round(w.getBoundingClientRect().height),
            vh: innerHeight,
            toolbar: getComputedStyle(document.getElementById('graph-toolbar')).display,
            btn: getComputedStyle(b).display,
            btnRect: [Math.round(br.left), Math.round(br.top), Math.round(br.width), Math.round(br.height)],
          };
        })()"#,
    );
    h.check(
        s(&fh, "toolbar") == "none" && n(&fh, "h") >= n(&fh, "vh") - 60.0,
        "fullscreen without toolbar fills the height",
        &format!(
            "canvas {}px at a {}px window, toolbar {}",
            n(&fh, "h"),
            n(&fh, "vh"),
            s(&fh, "toolbar")
        ),
    );
    let knopf_breite = fh
        .get("btnRect")
        .and_then(|b| b.as_array())
        .and_then(|a| a.get(2))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    h.check(
        s(&fh, "btn") != "none" && knopf_breite > 40.0,
        "\"Toolbar on\" button visible while toolbar hidden",
        &format!(
            "display={}, area {}x{}",
            s(&fh, "btn"),
            knopf_breite,
            fh.get("btnRect").and_then(|b| b.as_array()).and_then(|a| a.get(3)).and_then(|v| v.as_f64()).unwrap_or(0.0)
        ),
    );
    let fback = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          document.getElementById('toolbar-show').click();
          await wait(400);
          const t = getComputedStyle(document.getElementById('graph-toolbar')).display;
          const b = getComputedStyle(document.getElementById('toolbar-show')).display;
          const label = document.getElementById('toolbar-toggle').textContent.trim();
          document.getElementById('fs-toggle').click();
          await wait(300);
          document.getElementById('graph-area').style.removeProperty('--graph-h');
          await wait(200);
          return { toolbar: t, btn: b, label };
        })()"#,
    );
    h.check(
        s(&fback, "toolbar") != "none" && s(&fback, "btn") == "none" && s(&fback, "label") == "Toolbar off",
        "button brings the toolbar back",
        &format!(
            "Toolbar={}, button={}, toggle=\"{}\"",
            s(&fback, "toolbar"),
            s(&fback, "btn"),
            s(&fback, "label")
        ),
    );
}

// ---------------------------------------------------------------- Panels

fn weitere_panels(h: &mut Harness, connect: &str) {
    // Round 32: connecting repeatedly to the same address stacked tabs, and the open page
    // stayed on "not connected" because it was not re-rendered after connecting.
    // The "different address" is the same sidecar via localhost — a different URL string
    // opens a new tab, which is what this check pins down.
    let port = connect
        .rsplit_once(':')
        .and_then(|(_, p)| p.parse::<u16>().ok())
        .map(|p| p.to_string())
        .unwrap_or_else(|| "8091".to_string());
    let hw = h.eval(
        &r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const tabsAnzahl = () => document.querySelectorAll('#db-tabs .db-tab').length;
          const aktiv = () => {
            const t = document.querySelector('#db-tabs .db-tab.active');
            return t ? t.textContent.trim() : '';
          };
          const schemaText = () => {
            const c = document.getElementById('schema-content');
            return c ? c.textContent.trim().replace(/\s+/g, ' ').slice(0, 60) : '';
          };
          const seite = document.querySelector('[data-page="schema"]');
          if (seite) { seite.click(); await wait(900); }
          const tabsVorher = tabsAnzahl();
          // 1) connect to the same address twice more — must not add a tab
          document.getElementById('db-connect').click();
          await wait(1200);
          document.getElementById('db-connect').click();
          await wait(1200);
          const tabsDoppelt = tabsAnzahl();
          const statusDoppelt = document.getElementById('conn-status').textContent.trim();
          // 2) different address (localhost) — the address lives on the databases page now
          const dbPage = document.querySelector('[data-page="dbs"]');
          if (dbPage) { dbPage.click(); await wait(600); }
          const url = document.getElementById('dbs-url');
          if (url) {
            url.value = 'http://localhost:__PORT__';
            url.dispatchEvent(new Event('input', { bubbles: true }));
          }
          const dbsConnect = document.getElementById('dbs-connect');
          if (dbsConnect) { dbsConnect.click(); }
          await wait(2000);
          if (seite) { seite.click(); await wait(1500); }
          const tabsZweit = tabsAnzahl();
          const schemaZweit = schemaText();
          const statusZweit = document.getElementById('conn-status').textContent.trim();
          const aktivZweit = aktiv();
          // 3) back to the first tab
          const first = document.querySelector('#db-tabs .db-tab');
          if (first) { first.click(); await wait(1500); }
          const aktivZurueck = aktiv();
          const schemaZurueck = schemaText();
          const statsZurueck = document.getElementById('stats-bar').textContent.trim();
          const store = localStorage.getItem('ogui-settings') || '';
          const dbUrlSaved = store.includes('"db_url":"http://localhost:__PORT__"') || store.includes('"db_url":"http://127.0.0.1:__PORT__"');
          const item = document.querySelector('#lib-list .lib-item');
          const before = document.getElementById('editor').value;
          let want = null;
          if (item) {
            want = item.getAttribute('data-q');
            item.click();
            await wait(300);
          }
          return {
            tabsVorher, tabsDoppelt, statusDoppelt,
            tabsZweit, schemaZweit, statusZweit, aktivZweit,
            aktivZurueck, schemaZurueck, statsZurueck,
            dbUrlSaved,
            libItem: !!item, want, before,
            after: document.getElementById('editor').value,
            status: document.getElementById('run-status').textContent.trim(),
          };
        })()"#
            .replace("__PORT__", &port),
    );
    h.check(
        n(&hw, "tabsDoppelt") == n(&hw, "tabsVorher"),
        "repeatedly connecting to the same address does not create a second tab",
        &format!(
            "{} tabs before, {} after two more clicks, status \"{}\"",
            n(&hw, "tabsVorher"),
            n(&hw, "tabsDoppelt"),
            s(&hw, "statusDoppelt")
        ),
    );
    let schema_zweit = s(&hw, "schemaZweit");
    h.check(
        n(&hw, "tabsZweit") == n(&hw, "tabsVorher") + 1.0
            && !schema_zweit.contains("not connected")
            && !schema_zweit.is_empty(),
        "new address opens a tab and the open page reloads",
        &format!(
            "{} -> {} tabs, active \"{}\", schema \"{}\"",
            n(&hw, "tabsVorher"),
            n(&hw, "tabsZweit"),
            s(&hw, "aktivZweit"),
            schema_zweit
        ),
    );
    let schema_zurueck = s(&hw, "schemaZurueck");
    h.check(
        !schema_zurueck.contains("not connected") && !s(&hw, "aktivZurueck").is_empty(),
        "tab click shows the schema of the active connection",
        &format!(
            "active \"{}\", schema \"{}\", stats \"{}\"",
            s(&hw, "aktivZurueck"),
            schema_zurueck,
            s(&hw, "statsZurueck")
        ),
    );
    let want = s(&hw, "want")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    let nach = s(&hw, "after");
    h.check(
        flag(&hw, "libItem") && !want.is_empty() && nach == want,
        "library entry lands in the editor on click",
        &format!(
            "entry present={}, editor after \"{}…\", status \"{}\"",
            flag(&hw, "libItem"),
            nach.chars().take(40).collect::<String>(),
            s(&hw, "status")
        ),
    );
    h.check(
        flag(&hw, "dbUrlSaved"),
        "Sidecar address persisted in the settings",
        &format!("ogui-settings contains db_url: {}", flag(&hw, "dbUrlSaved")),
    );
}

const ZOOM_LABEL: &str = "(() => document.getElementById('zoom-label').textContent.trim())()";

// ---------------------------------------------------------------- Pin, Aggregation, Export

/// Fresh download directory in the temp folder.
fn dl_dir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!("ogui-dl-{tag}-{}-{nanos}", std::process::id()));
    let _ = std::fs::create_dir_all(&p);
    p
}

fn dateien_mit(dir: &std::path::Path, ext: &str) -> Vec<std::path::PathBuf> {
    let mut out: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some(ext))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// PNG header: width and height are stored as u32 (big endian) starting at byte 16.
fn png_maße(path: &std::path::Path) -> Option<(u32, u32)> {
    let b = std::fs::read(path).ok()?;
    if b.len() < 24 {
        return None;
    }
    let w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
    let h = u32::from_be_bytes([b[20], b[21], b[22], b[23]]);
    Some((w, h))
}

fn aggregation_und_export(h: &mut Harness) {
    // Pin: the badge counts the pinned nodes, "unpin all" clears it.
    let vw = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const txt = (id) => { const e = document.getElementById(id); return e ? e.textContent.trim() : ''; };
          if (txt('dim-toggle') === '2D') { document.getElementById('dim-toggle').click(); await wait(400); }
          const tab = document.querySelector('[data-rtab="auswahl"]');
          if (tab) { tab.click(); await wait(300); }
          document.getElementById('graph-search').value = 'smoke';
          document.getElementById('graph-search').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
          await wait(900);
          const pinBtn = document.querySelector('[data-popup-action="pin-node"]');
          const before = txt('badge-view');
          if (pinBtn) { pinBtn.click(); await wait(400); }
          const afterPin = txt('badge-view');
          const statusPin = txt('run-status');
          const unpin = document.querySelector('[data-popup-action="unpin-all"]');
          if (unpin) { unpin.click(); await wait(400); }
          return { pinBtn: !!pinBtn, before, afterPin, statusPin, afterUnpin: txt('badge-view') };
        })()"#,
    );
    h.frames(2);
    let pin_n = capture_num(&Regex::new(r"Pin\s+(\d+)").unwrap(), &s(&vw, "afterPin")).unwrap_or(0.0);
    h.check(
        flag(&vw, "pinBtn") && pin_n == 1.0 && s(&vw, "afterUnpin").is_empty(),
        "pin a node and unpin all pins",
        &format!(
            "badge before \"{}\", after pin \"{}\", after unpin \"{}\", status \"{}\"",
            s(&vw, "before"),
            s(&vw, "afterPin"),
            s(&vw, "afterUnpin"),
            s(&vw, "statusPin")
        ),
    );

    // Label aggregation: the badge value comes from the frame, so force frames.
    let ag_pre = h.eval(
        r#"(() => {
          const txt = (id) => { const e = document.getElementById(id); return e ? e.textContent.trim() : ''; };
          const vis0 = txt('badge-visible');
          document.getElementById('agg-toggle').click();
          return { vis0 };
        })()"#,
    );
    let agg_teil = r#"(() => {
          const txt = (id) => { const e = document.getElementById(id); return e ? e.textContent.trim() : ''; };
          return { badge: txt('badge-view'), vis: txt('badge-visible'), label: document.getElementById('agg-toggle').textContent.trim() };
        })()"#;
    let ag_on = wait_json(h, 6000, agg_teil, |v| s(v, "badge").contains("Aggregated"));
    h.eval(r#"(() => { document.getElementById('agg-toggle').click(); return true; })()"#);
    let vis0 = capture_num(&Regex::new(r"(\d+)\s*/\s*(\d+)").unwrap(), &s(&ag_pre, "vis0")).unwrap_or(-1.0);
    let vis0_gesamt = {
        let re = Regex::new(r"(\d+)\s*/\s*(\d+)").unwrap();
        re.captures(&s(&ag_pre, "vis0"))
            .and_then(|c| c.get(2))
            .and_then(|g| g.as_str().parse::<f64>().ok())
            .unwrap_or(-1.0)
    };
    let _ = vis0;
    let ag_off = wait_json(h, 8000, agg_teil, |v| {
        let re = Regex::new(r"(\d+)\s*/\s*(\d+)").unwrap();
        re.captures(&s(v, "vis"))
            .and_then(|c| c.get(2))
            .and_then(|g| g.as_str().parse::<f64>().ok())
            == Some(vis0_gesamt)
    });
    let zahl_gesamt = |t: &str| {
        Regex::new(r"(\d+)\s*/\s*(\d+)")
            .unwrap()
            .captures(t)
            .and_then(|c| c.get(2))
            .and_then(|g| g.as_str().parse::<f64>().ok())
            .unwrap_or(-1.0)
    };
    h.check(
        Regex::new(r"Aggregated:\s*\d+\s*labels").unwrap().is_match(&s(&ag_on, "badge"))
            && zahl_gesamt(&s(&ag_on, "vis")) > 0.0
            && zahl_gesamt(&s(&ag_on, "vis")) < zahl_gesamt(&s(&ag_pre, "vis0")),
        "label aggregation shows the meta-graph",
        &format!(
            "visible {} -> {}, badge \"{}\", toggle \"{}\"",
            s(&ag_pre, "vis0"),
            s(&ag_on, "vis"),
            s(&ag_on, "badge"),
            s(&ag_on, "label")
        ),
    );
    h.check(
        s(&ag_off, "badge").is_empty() && zahl_gesamt(&s(&ag_off, "vis")) == zahl_gesamt(&s(&ag_pre, "vis0")),
        "aggregation off again (original graph back)",
        &format!(
            "visible {} (expected {}), badge \"{}\", toggle \"{}\"",
            s(&ag_off, "vis"),
            s(&ag_pre, "vis0"),
            s(&ag_off, "badge"),
            s(&ag_off, "label")
        ),
    );

    // Export: allow downloads into a dedicated directory and verify the files.
    let dl = dl_dir("2d");
    let _ = h.cdp.call(
        "Page.setDownloadBehavior",
        serde_json::json!({ "behavior": "allow", "downloadPath": dl.to_string_lossy() }),
    );
    let exp = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const st = () => document.getElementById('run-status').textContent.trim();
          document.querySelector('[data-popup-action="export-json"]').click();
          await wait(700);
          const json = st();
          document.querySelector('[data-popup-action="export-png"]').click();
          await wait(700);
          return { json, png: st() };
        })()"#,
    );
    Harness::sleep(1200);
    let json_d = dateien_mit(&dl, "json").pop();
    let png_d = dateien_mit(&dl, "png").pop();
    let json_ok = json_d
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|body| body.contains("\"nodes\":[") && body.contains("\"edges\":[") && body.contains("\"zoom\":"))
        .unwrap_or(false);
    h.check(
        !exp.is_null() && json_d.is_some() && json_ok,
        "view exported as JSON",
        &format!(
            "{} ({}), Status \"{}\"",
            json_d.as_ref().map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string()).unwrap_or_else(|| "no file".into()),
            if json_ok { "structure ok" } else { "structure missing" },
            s(&exp, "json")
        ),
    );
    let png_bytes = png_d.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len()).unwrap_or(0);
    h.check(
        png_d.is_some(),
        "view exported as PNG",
        &format!(
            "{}{}, Status \"{}\"",
            png_d.as_ref().map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string()).unwrap_or_else(|| "no file".into()),
            if png_d.is_some() { format!(" ({png_bytes} Bytes)") } else { String::new() },
            s(&exp, "png")
        ),
    );
    let _ = h.cdp.call("Page.setDownloadBehavior", serde_json::json!({ "behavior": "deny" }));
    let _ = std::fs::remove_dir_all(&dl);

    // 3D export: the WebGL canvas must be exported, not the hidden 2D canvas.
    let dl3 = dl_dir("3d");
    let _ = h.cdp.call(
        "Page.setDownloadBehavior",
        serde_json::json!({ "behavior": "allow", "downloadPath": dl3.to_string_lossy() }),
    );
    let d3pre = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const t = document.getElementById('dim-toggle');
          if (t.textContent.trim() === '3D') { t.click(); await wait(800); }
          const c = document.getElementById('graph3d-canvas');
          return { buf: [c.width, c.height], modus: t.textContent.trim(), hidden: c.hidden };
        })()"#,
    );
    h.frames(3);
    h.eval(
        r#"(async () => {
          document.querySelector('[data-popup-action="export-png"]').click();
          await new Promise((r) => setTimeout(r, 900));
          return true;
        })()"#,
    );
    Harness::sleep(1200);
    let png3 = dateien_mit(&dl3, "png").pop();
    let dims = png3.as_ref().and_then(|p| png_maße(p));
    let puffer = d3pre.get("buf").and_then(|b| b.as_array()).map(|a| {
        (
            a.first().and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            a.get(1).and_then(|v| v.as_u64()).unwrap_or(0) as u32,
        )
    });
    h.check(
        !flag(&d3pre, "hidden") && dims.is_some() && puffer == dims,
        "PNG export in 3D mode uses the WebGL canvas",
        &format!(
            "{}: PNG {} vs. 3D buffer {}",
            png3.as_ref().map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string()).unwrap_or_else(|| "no file".into()),
            dims.map(|(w, hh)| format!("{w}x{hh}")).unwrap_or_else(|| "?".into()),
            puffer.map(|(w, hh)| format!("{w}x{hh}")).unwrap_or_else(|| "?".into())
        ),
    );
    let _ = h.cdp.call("Page.setDownloadBehavior", serde_json::json!({ "behavior": "deny" }));
    let _ = std::fs::remove_dir_all(&dl3);

    // Back to 2D, otherwise the following blocks measure the hidden canvas.
    h.eval(
        r#"(async () => {
          const t = document.getElementById('dim-toggle');
          if (t.textContent.trim() === '2D') { t.click(); await new Promise((r) => setTimeout(r, 500)); }
          const pop = document.getElementById('node-popup');
          if (pop) pop.hidden = true;
          return true;
        })()"#,
    );
    h.frames(2);
}

// ---------------------------------------------------------------- Batch 3: large graph, Layout

fn batch3(h: &mut Harness) {
    let vorher = h.text(GRAPH_COUNTS);
    h.eval(
        r#"(() => {
          const ta = document.getElementById('editor');
          ta.value = 'MATCH (n)-[e]->(m) RETURN n, e, m LIMIT 4000';
          ta.dispatchEvent(new Event('input', { bubbles: true }));
          document.getElementById('run-btn').click();
          return true;
        })()"#,
    );
    let gross = wait_text(h, 25000, GRAPH_COUNTS, |t| {
        capture_num(&Regex::new(r"(\d+)\s*nodes").unwrap(), t).unwrap_or(0.0) > 256.0
    });
    let knoten = capture_num(&Regex::new(r"(\d+)\s*nodes").unwrap(), &gross).unwrap_or(0.0);
    h.check(
        knoten > 256.0,
        "large graph loaded (above the Barnes-Hut threshold)",
        &format!("{vorher} -> {gross}"),
    );

    h.eval(
        r#"(() => {
          const sel = document.getElementById('layout-select');
          sel.value = '1';
          sel.dispatchEvent(new Event('change', { bubbles: true }));
          return true;
        })()"#,
    );
    let bh = wait_json(h, 20000, JS_DRAW_STATS, |v| n(v, "bhTicks") > 0.0);
    h.check(
        n(&bh, "bhTicks") > 0.0,
        "Barnes-Hut repulsion runs on the large graph (A5)",
        &format!(
            "{} quadtree ticks, {knoten} nodes, zoom {:.2}",
            n(&bh, "bhTicks").round(),
            n(&bh, "zoom")
        ),
    );

    let fps_gross = wait_text(
        h,
        20000,
        "(() => document.getElementById('fps-badge').textContent.trim())()",
        |t| {
            let re = Regex::new(r"fps\s*(\d+)\s*·\s*(\d+)\s*nodes").unwrap();
            re.captures(t)
                .map(|c| {
                    c.get(2).and_then(|g| g.as_str().parse::<f64>().ok()).unwrap_or(0.0) > 256.0
                        && c.get(1).and_then(|g| g.as_str().parse::<f64>().ok()).unwrap_or(0.0) > 0.0
                })
                .unwrap_or(false)
        },
    );
    let fps_ok = Regex::new(r"fps\s*[1-9]\d*\s*·\s*(\d+)\s*nodes")
        .unwrap()
        .captures(&fps_gross)
        .map(|c| c.get(1).and_then(|g| g.as_str().parse::<f64>().ok()).unwrap_or(0.0) > 256.0)
        .unwrap_or(false);
    h.check(fps_ok, "Render-Loop keeps running with the large graph (fps badge names 2600+ nodes)", &fps_gross);

    let layout = h.eval(
        r#"(() => {
          const sel = document.getElementById('layout-select');
          sel.value = '2';
          sel.dispatchEvent(new Event('change', { bubbles: true }));
          return { badge: (document.getElementById('badge-layout') || {}).textContent || '', value: sel.value };
        })()"#,
    );
    h.frames(2);
    let layout_badge = h.text("(() => (document.getElementById('badge-layout') || {}).textContent || '')()");
    h.check(
        layout_badge.contains("Hierarchical"),
        "layout switch sets hierarchical (A7)",
        &format!("switch {}, badge \"{}\"", s(&layout, "value"), layout_badge.trim()),
    );
    h.eval(
        r#"(() => {
          const sel = document.getElementById('layout-select');
          sel.value = '1';
          sel.dispatchEvent(new Event('change', { bubbles: true }));
          return true;
        })()"#,
    );
    h.frames(2);
    let kraft = h.text("(() => (document.getElementById('badge-layout') || {}).textContent || '')()");
    h.check(
        kraft.contains("Force"),
        "layout switch sets Force back",
        &format!("Badge \"{}\"", kraft.trim()),
    );

    h.eval(
        r#"(() => {
          const ta = document.getElementById('editor');
          ta.value = 'MATCH (n)-[e]->(m) RETURN n, e, m LIMIT 200';
          ta.dispatchEvent(new Event('input', { bubbles: true }));
          document.getElementById('run-btn').click();
          return true;
        })()"#,
    );
    let initial = h.initial_nodes;
    let klein = wait_text(h, 20000, GRAPH_COUNTS, |t| nodes_in(t) == Some(initial));
    h.check(nodes_in(&klein) == Some(initial), "initial graph loaded again", &klein);
}

// ---------------------------------------------------------------- Destructive Query

fn destruktiv(h: &mut Harness) {
    let marker = h.cdp.dialogs.len();
    // Toggling the gate itself asks for confirmation.
    h.cdp.accept_dialogs = true;
    h.eval(r#"(() => { document.getElementById('gate-toggle').click(); return true; })()"#);
    Harness::sleep(600);
    let gate = h.text("(() => document.getElementById('gate-toggle').textContent.trim())()");
    h.cdp.accept_dialogs = false;
    let vorher = h.text(GRAPH_COUNTS);
    h.eval(
        r#"(() => {
          const ta = document.getElementById('editor');
          ta.value = 'MATCH (n:NumberOfNothing) DETACH DELETE n';
          ta.dispatchEvent(new Event('input', { bubbles: true }));
          document.getElementById('run-btn').click();
          return true;
        })()"#,
    );
    Harness::sleep(900);
    let destr = h.eval(
        r#"(() => ({
          status: document.getElementById('run-status').textContent.trim(),
          counts: document.getElementById('graph-counts').textContent.trim(),
        }))()"#,
    );
    let meldungen: Vec<String> = h.cdp.dialogs[marker..]
        .iter()
        .filter(|m| m.starts_with("DESTRUCTIVE"))
        .cloned()
        .collect();
    h.check(
        meldungen.len() == 1 && s(&destr, "status").starts_with("cancelled") && s(&destr, "counts") == vorher,
        "destructive query: clear confirmation prompt, rejection aborts",
        &format!(
            "dialog \"{}…\", status \"{}\", counters {} -> {} (gate {})",
            meldungen.first().cloned().unwrap_or_else(|| "(keiner)".into()).chars().take(60).collect::<String>(),
            s(&destr, "status"),
            vorher,
            s(&destr, "counts"),
            gate
        ),
    );
    h.cdp.accept_dialogs = true;
    h.eval(r#"(() => { document.getElementById('gate-toggle').click(); return true; })()"#);
    Harness::sleep(500);
    h.cdp.accept_dialogs = false;
    let gate_zurueck = h.text("(() => document.getElementById('gate-toggle').textContent.trim())()");
    h.check(
        gate_zurueck.contains("read-only"),
        "gate back to read-only after the test",
        &gate_zurueck,
    );
    h.eval(r#"(() => { const p = document.getElementById('node-popup'); if (p) p.hidden = true; return true; })()"#);
}

// ---------------------------------------------------------------- Batch 7: Robustheit

fn batch7(h: &mut Harness) {
    // 12a) Chunking: LIMIT 400 first returns 200 rows and a load-more button.
    h.eval(
        r#"(() => {
          const ta = document.getElementById('editor');
          ta.value = 'MATCH (n)-[e]->(m) RETURN n, e, m LIMIT 400';
          ta.dispatchEvent(new Event('input', { bubbles: true }));
          document.getElementById('run-btn').click();
          const body = document.getElementById('results-body');
          if (body && body.hidden) document.getElementById('results-toggle').click();
          const tab = document.querySelector('[data-rtab="data"]');
          if (tab) tab.click();
          return true;
        })()"#,
    );
    let chunk_probe = r#"(() => {
          const rows = document.querySelectorAll('#results tbody tr').length;
          const more = document.querySelector('#results [data-more]');
          return { rows, more: !!more, text: more ? more.textContent.trim() : '' };
        })()"#;
    let chunk = wait_json(h, 20000, chunk_probe, |v| n(v, "rows") == 200.0 && flag(v, "more"));
    h.check(
        n(&chunk, "rows") == 200.0 && flag(&chunk, "more"),
        "results are rendered in chunks (N6)",
        &format!("{} rows visible, button \"{}\"", n(&chunk, "rows"), s(&chunk, "text")),
    );
    let chunk2 = h.eval(
        r#"(async () => {
          const b = document.querySelector('#results [data-more]');
          if (b) b.click();
          await new Promise((r) => setTimeout(r, 600));
          return {
            rows: document.querySelectorAll('#results tbody tr').length,
            more: !!document.querySelector('#results [data-more]'),
            text: (document.querySelector('#results .results-more') || {}).textContent || '',
          };
        })()"#,
    );
    h.check(
        n(&chunk2, "rows") == 400.0 && !flag(&chunk2, "more"),
        "\"load more rows\" appends the next chunk",
        &format!("{} rows, after: \"{}\"", n(&chunk2, "rows"), s(&chunk2, "text").trim()),
    );

    // 12b) Cancel discards the result.
    let cancel = h.eval(
        r#"(async () => {
          const before = document.getElementById('graph-counts').textContent.trim();
          document.getElementById('run-btn').click();
          document.getElementById('run-cancel').click();
          await new Promise((r) => setTimeout(r, 1500));
          return {
            before,
            status: document.getElementById('run-status').textContent.trim(),
            after: document.getElementById('graph-counts').textContent.trim(),
          };
        })()"#,
    );
    h.check(
        s(&cancel, "status").starts_with("Query cancelled"),
        "cancel discards the running query (A26)",
        &format!(
            "status \"{}\", counters {} -> {}",
            s(&cancel, "status"),
            s(&cancel, "before"),
            s(&cancel, "after")
        ),
    );

    // 12c) Time limit: 1 ms, then the abort of the wait kicks in.
    let timed = h.eval(
        r#"(async () => {
          const alt = window.__ogRunTimeout();
          window.__ogSetRunTimeout(1);
          document.getElementById('run-btn').click();
          await new Promise((r) => setTimeout(r, 1500));
          const status = document.getElementById('run-status').textContent.trim();
          window.__ogSetRunTimeout(alt);
          return { status, alt, now: window.__ogRunTimeout() };
        })()"#,
    );
    h.check(
        s(&timed, "status").contains("Timeout of"),
        "time limit aborts the wait (A26)",
        &format!("status \"{}\", timeout back to {} ms", s(&timed, "status"), n(&timed, "now")),
    );

    // 12d) Library tabs: history and collections.
    let lib = h.eval(
        r#"(async () => {
          const wait = (ms) => new Promise((r) => setTimeout(r, ms));
          const det = document.querySelector('details.library summary');
          if (det) det.click();
          await wait(400);
          const tabs = [...document.querySelectorAll('#lib-list [data-libt]')].map((b) => b.textContent.trim());
          const entries = document.querySelectorAll('#lib-list .lib-item').length;
          const coll = document.querySelector('#lib-list [data-libt="1"]');
          if (coll) coll.click();
          await wait(300);
          const afterColl = document.getElementById('lib-list').textContent.trim().slice(0, 90);
          const back = document.querySelector('#lib-list [data-libt="0"]');
          if (back) back.click();
          await wait(300);
          return { tabs, entries, afterColl };
        })()"#,
    );
    let tab_anzahl = lib.get("tabs").and_then(|t| t.as_array()).map(|a| a.len()).unwrap_or(0);
    h.check(
        tab_anzahl == 2 && n(&lib, "entries") > 0.0 && s(&lib, "afterColl").contains("Collections"),
        "library has tabs for history and collections (N13)",
        &format!(
            "{} tabs · {} history entries",
            lib.get("tabs")
                .and_then(|t| t.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" / "))
                .unwrap_or_default(),
            n(&lib, "entries")
        ),
    );

    // 12e) GEXF import via the file input. The file is set in the page context
    // (DataTransfer + change event, like a real file dialog). The earlier route via
    // `DOM.setFileInputFiles` serialized the whole DOM — with full result tables
    // the call never answered and the run hung without a message.
    let inhalt = r#"<?xml version="1.0" encoding="UTF-8"?>
<gexf xmlns="http://gexf.net/1.3" version="1.3">
  <graph mode="static" defaultedgetype="directed">
    <nodes>
      <node id="0" label="Alice"><category label="Person"/></node>
      <node id="1" label="Bob"/>
      <node id="2" label="Cem"/>
    </nodes>
    <edges>
      <edge id="10" source="0" target="1" label="kennt"/>
      <edge id="11" source="1" target="2" label="kennt"/>
    </edges>
  </graph>
</gexf>
"#;
    let mut gexf_status = String::new();
    let js = r#"(() => {
        const input = document.getElementById('gexf-file');
        if (!input) return { ok: false, err: 'no #gexf-file' };
        const dt = new DataTransfer();
        dt.items.add(new File([__TEXT__], 'smoke-beispiel.gexf', { type: 'application/xml' }));
        input.files = dt.files;
        input.dispatchEvent(new Event('change', { bubbles: true }));
        return { ok: true };
    })()"#
        .replace("__TEXT__", &serde_json::to_string(inhalt).unwrap_or_else(|_| "\"\"".to_string()));
    let injected = h.eval(&js);
    if flag(&injected, "ok") {
        gexf_status = wait_text(
            h,
            12000,
            "(() => (document.getElementById('gexf-status') || {}).textContent.trim() || '')()",
            |t| t.contains("imported"),
        );
    } else {
        h.problems.push(format!("GEXF file input: {}", s(&injected, "err")));
    }
    let gexf_counts = h.text(GRAPH_COUNTS);
    h.check(
        Regex::new(r"3 nodes, 2 edges imported").unwrap().is_match(&gexf_status)
            && Regex::new(r"3\s*nodes").unwrap().is_match(&gexf_counts),
        "GEXF file is imported and drawn (N12)",
        &format!("status \"{gexf_status}\", counters {gexf_counts}"),
    );
    // Original graph back again, so the rest stays comparable.
    h.eval(
        r#"(() => {
          const ta = document.getElementById('editor');
          ta.value = 'MATCH (n)-[e]->(m) RETURN n, e, m LIMIT 200';
          ta.dispatchEvent(new Event('input', { bubbles: true }));
          document.getElementById('run-btn').click();
          return true;
        })()"#,
    );
    let initial = h.initial_nodes;
    let zurueck = wait_text(h, 20000, GRAPH_COUNTS, |t| nodes_in(t) == Some(initial));
    h.check(
        nodes_in(&zurueck) == Some(initial),
        "after the GEXF test the DB graph is back",
        &zurueck,
    );
}

// ---------------------------------------------------------------- Theme per URL (Round 34)

/// The former inline script in `index.html` set `data-theme` from `?theme=`. It has been removed;
/// here we establish that the Rust version (layout::apply_theme_early) serves the same parameter.
fn thema_ueber_url(h: &mut Harness) {
    let vorher = h.text("(() => document.documentElement.dataset.theme || '')()");
    let href = h.text("(() => location.href)()");
    if href.is_empty() {
        h.check(false, "theme via query parameter sets data-theme (without inline JS)", "location.href empty");
        return;
    }
    let trenner = if href.contains('?') { '&' } else { '?' };
    let ziel = format!("{href}{trenner}theme=dark");
    // The intentional reload tears down the execution context; eval errors from this phase
    // are not an app finding and must not taint the final check "no exception".
    let vorher_problems = h.problems.len();
    let _ = h.cdp.call("Page.navigate", serde_json::json!({ "url": ziel }));
    Harness::sleep(1200);
    let nachher = wait_text(
        h,
        25000,
        "(() => document.documentElement.dataset.theme || '')()",
        |t| t == "dark",
    );
    h.problems.truncate(vorher_problems);
    h.check(
        nachher == "dark" && vorher == "light",
        "theme via query parameter sets data-theme (without inline JS)",
        &format!("before \"{vorher}\", after ?theme=dark \"{nachher}\""),
    );

    // The fps badge is only filled once the loop is running — wait for both values.
    let re_fps = Regex::new(r"fps\s*\d+").unwrap();
    let st = wait_json(h, 25000, JS_STATE, |v| {
        s(v, "counts").contains("nodes") && re_fps.is_match(&s(v, "fps"))
    });
    h.check(
        s(&st, "counts").contains("nodes") && re_fps.is_match(&s(&st, "fps")),
        "UI starts normally after reloading with ?theme=dark",
        &format!("{}, {}", s(&st, "counts"), s(&st, "fps")),
    );
}

// ---------------------------------------------------------------- Kontrast & Editor

/// Min-WCAG-Kontrast (WCAG 2.1) über alle Textträger eines Selektors: effektiver Hintergrund
/// wird über die Ahnenkette aufgelöst, halbtransparente Flächen werden verrechnet.
/// Gibt {ratio, text, sel} des schlechtesten Elements zurück.
fn min_kontrast_js(sel: &str) -> String {
    format!(
        r#"(() => {{
  const SEL = {sel:?};
  const parse = c => {{ const m = String(c).match(/rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)(?:,\s*([\d.]+))?\)/); return m ? [+m[1], +m[2], +m[3], m[4] === undefined ? 1 : +m[4]] : null; }};
  const lum = rgb => {{ const f = v => {{ v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }}; return 0.2126 * f(rgb[0]) + 0.7152 * f(rgb[1]) + 0.0722 * f(rgb[2]); }};
  const blend = (f, b) => {{ const a = f[3]; return [f[0]*a + b[0]*(1-a), f[1]*a + b[1]*(1-a), f[2]*a + b[2]*(1-a), 1]; }};
  const bgOf = el => {{
    let cur = el, acc = null;
    while (cur) {{
      const c = parse(getComputedStyle(cur).backgroundColor);
      if (c && c[3] > 0) {{ acc = acc ? blend(acc, c) : c; if (c[3] >= 0.999) return acc; }}
      cur = cur.parentElement;
    }}
    return acc || parse(getComputedStyle(document.body).backgroundColor);
  }};
  let worst = {{ ratio: 99, text: '', sel: '' }};
  for (const el of document.querySelectorAll(SEL)) {{
    if (!el.getClientRects().length) continue;
    const txt = (el.textContent || '').trim();
    if (!txt) continue;
    const bg = bgOf(el);
    const fg = blend(parse(getComputedStyle(el).color), bg);
    const la = lum(fg), lb = lum(bg);
    const r = (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
    if (r < worst.ratio) {{
      worst = {{ ratio: Math.round(r * 100) / 100, text: txt.slice(0, 22), sel: el.tagName + (el.id ? '#' + el.id : '.' + String(el.className).split(' ')[0]) }};
    }}
  }}
  return {{ ratio: worst.ratio === 99 ? -1 : worst.ratio, text: worst.text, sel: worst.sel }};
}})()"#
    )
}

/// Bringt die Query-Seite nach vorne und blendet die Graph-Toolbar ein, wenn ein früherer
/// Check sie ausgeblendet hat (sonst haben alle Toolbar-Elemente keine Box).
fn graph_in_den_vordergrund(h: &mut Harness) {
    h.eval("(() => { const b = document.querySelector('[data-page=\"query\"]'); if (b) b.click(); return !!b; })()");
    h.frames(2);
    let hoehe = h.num("(() => { const t = document.getElementById('graph-toolbar'); return t ? t.getBoundingClientRect().height : -1; })()");
    if hoehe < 1.0 {
        let _ = klick(h, "toolbar-show");
        h.frames(2);
    }
}

/// Increment 3.1: Theme deterministisch über das Settings-Select setzen. Der Topbar-Toggle
/// zyklisch durch ALLE predefined Themes — blinde Toggle-Klicks wären von der
/// Registry-Reihenfolge abhängig und damit fragil.
fn theme_setzen(h: &mut Harness, id: &str) {
    h.eval(&format!(
        "(() => {{ const s = document.getElementById('set-theme'); if (!s) return false; s.value = {id:?}; s.dispatchEvent(new Event('change', {{bubbles: true}})); return true; }})()"
    ));
    h.frames(2);
}

/// Increment 3.1: der Topbar-Toggle zyklisch durch ALLE predefined Themes in
/// Registry-Reihenfolge und synchronisiert sb-theme, set-theme und das Toggle-Label
/// (zentral über appearance::web::apply). Die erwartete Reihenfolge wird aus den
/// sb-theme-Optionen gelesen — die werden aus appearance::PREDEFINED_THEMES generiert,
/// bleibt also single source.
fn theme_toggle_zyklus(h: &mut Harness) {
    theme_setzen(h, "dark");
    let roh = h.text("(() => Array.from(document.querySelectorAll('#sb-theme option')).map(o => o.value + '=' + o.textContent).filter(p => !p.startsWith('custom=')).join('|'))()");
    let paare: Vec<(&str, &str)> = roh.split('|').filter_map(|p| p.split_once('=')).collect();
    if paare.len() < 2 {
        h.check(false, "theme toggle: registry options readable from sb-theme", &roh);
        return;
    }
    let ids: Vec<&str> = paare.iter().map(|(id, _)| *id).collect();
    let start = ids.iter().position(|i| *i == "dark").unwrap_or(0);
    let n = ids.len();
    let mut ok = true;
    let mut details = Vec::new();
    for schritt in 1..=n {
        let idx = (start + schritt) % n;
        let (erwartet_id, erwartet_label) = paare[idx]; // Increment 3.8: Label zeigt das AKTUELLE Theme
        let _ = klick(h, "theme-toggle");
        h.frames(2);
        let ist = h.text("(() => document.documentElement.dataset.theme || '')()");
        let sb = h.text("(() => { const s = document.getElementById('sb-theme'); return s ? s.value : 'missing'; })()");
        let st = h.text("(() => { const s = document.getElementById('set-theme'); return s ? s.value : 'missing'; })()");
        let label = h.text("(() => { const b = document.getElementById('theme-toggle'); return b ? (b.textContent || '').trim() : 'missing'; })()");
        ok = ok && ist == erwartet_id && sb == erwartet_id && st == erwartet_id && label == erwartet_label;
        details.push(format!("{erwartet_id}: theme={ist} sb={sb} set={st} label={label} (Label erwartet: {erwartet_label})"));
    }
    h.check(
        ok,
        "theme toggle cycles all predefined themes and syncs sb-theme/set-theme/label",
        &details.join(" | "),
    );
}

/// Increment 3.2: Kontrast setzen über das Sidebar-Select (sb-contrast).
fn kontrast_setzen(h: &mut Harness, wert: &str) {
    h.eval(&format!(
        "(() => {{ const s = document.getElementById('sb-contrast'); if (!s) return false; s.value = {wert:?}; s.dispatchEvent(new Event('change', {{bubbles: true}})); return true; }})()"
    ));
    h.frames(2);
}

/// Increment 3.2: Kontrast-Audit im Dark-Theme über einen erweiterten Selektor-Set
/// (u.a. .sidebar-section, .hint, .stats-bar — sie nutzen --color-ink-secondary, das im
/// High-Contrast-Fall bisher fast schwarz auf fast schwarz rendete, gemessen ~1.1:1,
/// weil der generische [data-contrast="high"]-Block in 09-sidebar-appearance.css mit
/// #1a1a1a gewann). Gemessen wird normal und mit High Contrast; danach zurück.
fn dark_kontrast_audit(h: &mut Harness) {
    let sel = ".btn, .status-pill, .sidebar-item, .db-tab, .card, .stats-bar, .conn-status, .sidebar-section, .hint, .tb-groups-label, .badge, .app-version";
    theme_setzen(h, "dark");
    kontrast_setzen(h, "normal");
    let normal = h.eval(&min_kontrast_js(sel));
    h.check(
        n(&normal, "ratio") >= 4.5,
        "dark theme: worst text contrast >= 4.5 (extended selectors incl. sidebar-section)",
        &format!("{} - {}", n(&normal, "ratio"), normal["text"].as_str().unwrap_or("")),
    );
    kontrast_setzen(h, "high");
    let high = h.eval(&min_kontrast_js(sel));
    h.check(
        n(&high, "ratio") >= 4.5,
        "dark theme + high contrast: worst text contrast >= 4.5 (ink-secondary override)",
        &format!(
            "{} - {} ({})",
            n(&high, "ratio"),
            high["text"].as_str().unwrap_or(""),
            high["sel"].as_str().unwrap_or("")
        ),
    );
    kontrast_setzen(h, "normal");
    theme_setzen(h, "dark");
}

/// Increment 3.3: Toolbar-Layout — jede .tb-group auf eigener Zeile (niemals nebeneinander),
/// Label fett (font-weight >= 700) und alle Buttons RECHTS der Label-Spalte (auch umbrechende
/// Zeilen; vorher startete die zweite Zeile unter dem Label).
fn toolbar_layout(h: &mut Harness) {
    graph_in_den_vordergrund(h);
    let messung = h.eval(r#"(() => {
      const groups = Array.from(document.querySelectorAll('#graph-toolbar .tb-group'));
      const sicht = groups.filter(g => g.getClientRects().length);
      if (sicht.length < 2) return { ok: false, grund: 'zu wenige sichtbare Gruppen: ' + sicht.length };
      let untereinander = true;
      for (let i = 1; i < sicht.length; i++) {
        if (sicht[i].getBoundingClientRect().top < sicht[i-1].getBoundingClientRect().bottom - 1) untereinander = false;
      }
      let fett = true, rechts = true, detail = '';
      for (const g of sicht) {
        const cs = getComputedStyle(g, '::before');
        if (parseInt(cs.fontWeight) < 700) fett = false;
        const gl = g.getBoundingClientRect();
        const labelRechts = gl.left + parseFloat(cs.left || '0') + parseFloat(cs.width || '0');
        for (const b of g.querySelectorAll('.btn, .db-url, .conn-status')) {
          if (!b.getClientRects().length) continue;
          if (b.getBoundingClientRect().left < labelRechts - 1) { rechts = false; detail = b.id || b.className; }
        }
      }
      return { ok: untereinander && fett && rechts, untereinander, fett, rechts, detail, n: sicht.length };
    })()"#);
    h.check(
        messung["ok"].as_bool().unwrap_or(false),
        "toolbar: groups stacked vertically, label bold, buttons right of the label column",
        &format!("{:?}", messung),
    );
}

/// Increment 3.3b: Groups-Zeile (tb-groups) wie die Gruppen-Panels gestaltet — Label-Spalte
/// fett links, Chips rechts davon, .tb-core (3D/Fullscreen) rechtsbuendig. Geprueft bei
/// breiter Toolbar und nach Viewport-Wechsel auf 500px (Container-Query-Fallback:
/// Label eigene Zeile, fuer .tb-groups UND .tb-group).
fn toolbar_groups_row(h: &mut Harness) {
    graph_in_den_vordergrund(h);
    let breit = h.eval(r#"(() => {
      const row = document.getElementById('tb-groups');
      if (!row) return { ok: false, grund: 'tb-groups fehlt' };
      const style = getComputedStyle(row);
      const rl = row.getBoundingClientRect();
      const label = row.querySelector('.tb-groups-label');
      const cs = getComputedStyle(label);
      const labelRechts = rl.left + parseFloat(style.borderLeftWidth) + parseFloat(cs.left || '0') + parseFloat(cs.width || '0');
      let chipsRechts = true;
      for (const c of row.querySelectorAll('.tb-group-chip, #toolbar-toggle-groups')) {
        if (!c.getClientRects().length) continue;
        if (c.getBoundingClientRect().left < labelRechts - 1) chipsRechts = false;
      }
      const core = document.getElementById('tb-core');
      const cr = core.getBoundingClientRect();
      const inhaltRechts = rl.right - parseFloat(style.borderRightWidth) - parseFloat(style.paddingRight);
      const coreRechts = Math.abs(cr.right - inhaltRechts) < 2;
      const fett = parseInt(cs.fontWeight) >= 700;
      return { ok: fett && chipsRechts && coreRechts, fett, chipsRechts, coreRechts };
    })()"#);
    h.check(
        breit["ok"].as_bool().unwrap_or(false),
        "groups row: bold label column, chips right of it, core right-aligned (wide toolbar)",
        &format!("{:?}", breit),
    );

    // Schmal: Viewport auf 500px — der Container-Query-Fallback muss greifen.
    let _ = h.cdp.call(
        "Emulation.setDeviceMetricsOverride",
        serde_json::json!({"width": 500, "height": 800, "deviceScaleFactor": 1, "mobile": false}),
    );
    h.frames(3);
    let schmal = h.eval(r#"(() => {
      const row = document.getElementById('tb-groups');
      if (!row) return { ok: false, grund: 'tb-groups fehlt' };
      const label = row.querySelector('.tb-groups-label');
      const cs = getComputedStyle(label);
      const lr = label.getBoundingClientRect();
      const chip = row.querySelector('.tb-group-chip');
      const cr = chip ? chip.getBoundingClientRect() : null;
      const labelEigeneZeile = cs.position === 'static' && (!cr || !cr.width || lr.bottom <= cr.top + 1);
      const g = document.querySelector('#graph-toolbar .tb-group');
      const gcs = g ? getComputedStyle(g, '::before') : null;
      const gruppenFallback = !gcs || gcs.position === 'static';
      return { ok: labelEigeneZeile && gruppenFallback, labelEigeneZeile, gruppenFallback, position: cs.position };
    })()"#);
    h.check(
        schmal["ok"].as_bool().unwrap_or(false),
        "groups row: narrow toolbar falls back to own-line label (container query)",
        &format!("{:?}", schmal),
    );
    h.cdp.set_viewport();
    h.frames(3);
}

/// Increment 3.7/3.9 (Option A + surface-sunken): In 2D hebt sich die Groups-Zeile per
/// Hintergrund von den Gruppen-Panels ab (Zeile surface-sunken mit Fallback surface-base,
/// Panels surface-elevated). Geprueft in ALLEN predefined Themes: RGB-Distanz Zeile vs.
/// Panel >= 24 (seit 3.9 ist Navy mit 26 die knappste Stufe; Light/Classic White liegen
/// durch surface-sunken bei 51). Defensive: vorher sicher in den 2D-Modus wechseln.
fn toolbar_2d_zeile(h: &mut Harness) {
    graph_in_den_vordergrund(h);
    let _ = h.eval("(() => { const b = document.getElementById('dim-toggle'); const tb = document.getElementById('graph-toolbar'); if (b && tb && tb.classList.contains('graph-toolbar-3d')) b.click(); return true; })()");
    h.frames(2);
    let roh = h.text("(() => Array.from(document.querySelectorAll('#sb-theme option')).map(o => o.value).filter(v => v !== 'custom').join(','))()");
    let ids: Vec<&str> = roh.split(',').filter(|s| !s.is_empty()).collect();
    if ids.len() < 2 {
        h.check(false, "2D Zeile: registry options readable from sb-theme", &roh);
        return;
    }
    let mut ok = true;
    let mut details = Vec::new();
    for id in &ids {
        theme_setzen(h, id);
        let stufen = h.eval(r#"(() => {
          const bg = el => { const m = getComputedStyle(el).backgroundColor.match(/\d+/g); return m ? m.slice(0,3).map(Number) : null; };
          const row = bg(document.getElementById('tb-groups'));
          const panel = bg(document.querySelector('#graph-toolbar .tb-group'));
          const modus2d = !document.getElementById('graph-toolbar').classList.contains('graph-toolbar-3d');
          if (!row || !panel) return { ok: false, delta: -1, modus2d };
          const delta = Math.abs(row[0]-panel[0]) + Math.abs(row[1]-panel[1]) + Math.abs(row[2]-panel[2]);
          return { ok: modus2d && delta >= 24, delta, modus2d };
        })()"#);
        let stufe_ok = stufen["ok"].as_bool().unwrap_or(false);
        ok = ok && stufe_ok;
        details.push(format!("{id}: delta={} 2d={}", n(&stufen, "delta"), stufen["modus2d"].as_bool().unwrap_or(false)));
    }
    h.check(
        ok,
        "2D groups row: background distinct from group panels in all themes",
        &details.join(" | "),
    );
    theme_setzen(h, "dark");
}

/// Increment 3.6: 3D-Toolbar in ALLEN predefined Themes — jede Theme hat eine eigene
/// Palette (User-freigegeben). Geprueft wird pro Theme: (a) Textkontrast >= 4.5 in der
/// 3D-Leiste, (b) Groups-Zeile und Gruppen-Panels haben messbar unterschiedliche
/// Hintergruende (Stufen-Distanz >= 24 über die RGB-Kanäle). Danach 2D + dark.
fn toolbar_3d_themes(h: &mut Harness) {
    graph_in_den_vordergrund(h);
    let tb_sel = "#graph-toolbar .btn, #graph-toolbar .badge, #graph-toolbar .tb-group-chip, #graph-toolbar .conn-status, #graph-toolbar .tb-groups-label";
    let roh = h.text("(() => Array.from(document.querySelectorAll('#sb-theme option')).map(o => o.value).filter(v => v !== 'custom').join(','))()");
    let ids: Vec<&str> = roh.split(',').filter(|s| !s.is_empty()).collect();
    if ids.len() < 2 {
        h.check(false, "3D themes: registry options readable from sb-theme", &roh);
        return;
    }
    let im_3d = h.eval("(() => { const b = document.getElementById('dim-toggle'); const tb = document.getElementById('graph-toolbar'); if (!b || !tb) return false; if (!tb.classList.contains('graph-toolbar-3d')) b.click(); return true; })()");
    h.frames(3);
    let mut ok = im_3d.as_bool().unwrap_or(false);
    let mut details = Vec::new();
    for id in &ids {
        theme_setzen(h, id);
        let messung = h.eval(&min_kontrast_js(tb_sel));
        let ratio = n(&messung, "ratio");
        let stufen = h.eval(r#"(() => {
          const bg = el => { const m = getComputedStyle(el).backgroundColor.match(/\d+/g); return m ? m.slice(0,3).map(Number) : null; };
          const row = bg(document.getElementById('tb-groups'));
          const panel = bg(document.querySelector('#graph-toolbar .tb-group'));
          if (!row || !panel) return { ok: false, delta: -1 };
          const delta = Math.abs(row[0]-panel[0]) + Math.abs(row[1]-panel[1]) + Math.abs(row[2]-panel[2]);
          return { ok: delta >= 24, delta };
        })()"#);
        let stufen_ok = stufen["ok"].as_bool().unwrap_or(false);
        ok = ok && ratio >= 4.5 && stufen_ok;
        details.push(format!("{id}: kontrast={ratio} stufen-delta={}", n(&stufen, "delta")));
    }
    h.check(
        ok,
        "3D toolbar: per-theme palettes, groups row distinct from panels, contrast >= 4.5 in all themes",
        &details.join(" | "),
    );
    let _ = h.eval("(() => { const b = document.getElementById('dim-toggle'); const tb = document.getElementById('graph-toolbar'); if (b && tb && tb.classList.contains('graph-toolbar-3d')) b.click(); return true; })()");
    h.frames(2);
    theme_setzen(h, "dark");
}

/// Increment 3.4: ALLE predefined Themes (Registry — gelesen aus den sb-theme-Optionen,
/// die aus appearance::PREDEFINED_THEMES generiert werden) sind über das Settings-Select
/// live wählbar, schlechter Textkontrast >= 4.5 (WCAG) je Theme, danach zurück nach dark —
/// die folgenden Checks setzen den ?theme=dark-Zustand voraus.
/// Ersetzt den früheren Space-only-Check (space_theme).
fn predefined_themes_kontrast(h: &mut Harness) {
    let roh = h.text("(() => Array.from(document.querySelectorAll('#sb-theme option')).map(o => o.value).filter(v => v !== 'custom').join(','))()");
    let ids: Vec<&str> = roh.split(',').filter(|s| !s.is_empty()).collect();
    if ids.len() < 2 {
        h.check(false, "predefined themes: registry options readable from sb-theme", &roh);
        return;
    }
    let sel = ".btn, .status-pill, .sidebar-item, .db-tab, .card, .stats-bar, .conn-status";
    let mut ok = true;
    let mut details = Vec::new();
    for id in &ids {
        theme_setzen(h, id);
        let thema = h.text("(() => document.documentElement.dataset.theme || '')()");
        let messung = h.eval(&min_kontrast_js(sel));
        let ratio = n(&messung, "ratio");
        ok = ok && thema == *id && ratio >= 4.5;
        details.push(format!("{id}: {ratio} - {}", messung["text"].as_str().unwrap_or("")));
    }
    h.check(
        ok,
        "all predefined themes selectable, worst text contrast >= 4.5 each",
        &details.join(" | "),
    );
    theme_setzen(h, "dark");
    let zurueck = h.text("(() => document.documentElement.dataset.theme || '')()");
    h.check(zurueck == "dark", "theme check returns to the dark theme", &zurueck);
}

/// Increment 2.3: die Icon-Toggles in Settings schalten das ::before-Icon aus und
/// wieder an. Der Checkbox-Change bubbelt zur Gruppe, der Handler baut icons_off neu,
/// speichert und wendet an; gemessen wird der berechnete ::before-Inhalt.
fn icon_toggles(h: &mut Harness) {
    let setzen = |h: &mut Harness, an: bool| {
        h.eval(&format!(
            "(() => {{ const cb = document.getElementById('icon-query'); if (!cb) return 'missing'; cb.checked = {an}; cb.dispatchEvent(new Event('change', {{bubbles: true}})); return 'ok'; }})()"
        ));
        h.frames(2);
    };
    let inhalt = |h: &mut Harness| {
        h.text("(() => { const el = document.querySelector('.sidebar-item[data-page=\"query\"]'); return el ? String(getComputedStyle(el, '::before').content) : 'missing'; })()")
    };
    setzen(h, false);
    let aus = inhalt(h);
    h.check(
        aus == "none",
        "icon toggle off removes the ::before icon (content: none)",
        &format!("content = {aus}"),
    );
    setzen(h, true);
    let an = inhalt(h);
    h.check(
        an != "none" && an != "missing" && !an.is_empty(),
        "icon toggle on restores the ::before icon",
        &format!("content = {an}"),
    );
    // Persistenz: icons_off muss in den Settings gelandet sein (und nach dem Re-Aktivieren leer).
    let gespeichert = h.text("(() => { try { const s = JSON.parse(localStorage.getItem('ogui-settings') || '{}'); return String(s.icons_off === undefined ? 'missing' : s.icons_off); } catch (e) { return 'error'; } })()");
    h.check(
        gespeichert.is_empty(),
        "icon toggle persists icons_off in ogui-settings (empty after re-enabling)",
        &gespeichert,
    );
}

/// Increment 2.4: der Appearance-Schalter wechselt zwischen Glyphen-Modus (Default,
/// SVG-Maske aus der Rust-Injektion) und Emoji-Modus (Opt-in). Gemessen werden
/// mask-image bzw. content des Sidebar-Query-Icons und die Persistenz.
fn icon_style_mode(h: &mut Harness) {
    let maske = |h: &mut Harness| {
        h.text("(() => { const el = document.querySelector('.sidebar-item[data-page=\"query\"]'); if (!el) return 'missing'; const cs = getComputedStyle(el, '::before'); return String(cs.maskImage || cs.webkitMaskImage || 'none'); })()")
    };
    let inhalt = |h: &mut Harness| {
        h.text("(() => { const el = document.querySelector('.sidebar-item[data-page=\"query\"]'); return el ? String(getComputedStyle(el, '::before').content) : 'missing'; })()")
    };
    let klicken = |h: &mut Harness, mode: &str| {
        h.eval(&format!(
            "(() => {{ const b = document.querySelector('[data-icon-style=\"{mode}\"]'); if (!b) return 'missing'; b.click(); return 'ok'; }})()"
        ));
        h.frames(2);
    };
    // Default: Glyphen-Modus — SVG-Maske, kein Emoji-Content.
    let m0 = maske(h);
    h.check(
        m0.contains("data:image/svg+xml"),
        "default icon mode is SVG glyphs (mask-image data-uri from the Rust injection)",
        &m0.chars().take(90).collect::<String>(),
    );
    // Wechsel auf Emoji über den Appearance-Schalter.
    klicken(h, "emoji");
    let i1 = inhalt(h);
    h.check(
        i1.contains('🔍'),
        "appearance switch to emoji mode renders the emoji icon",
        &i1,
    );
    let gespeichert = h.text("(() => { try { const s = JSON.parse(localStorage.getItem('ogui-settings') || '{}'); return String(s.icon_style || 'missing'); } catch (e) { return 'error'; } })()");
    h.check(gespeichert == "emoji", "icon style persists in ogui-settings", &gespeichert);
    // Zurück auf Glyphen (Default für alle folgenden Checks).
    klicken(h, "glyphs");
    let m2 = maske(h);
    h.check(
        m2.contains("data:image/svg+xml"),
        "appearance switch back to glyph mode restores the SVG mask",
        &m2.chars().take(90).collect::<String>(),
    );
}

/// Kontrast in beiden Themes, Canvas-Hintergrund im dunklen Theme, Editor-Drag und
/// Einklapp-Schalter. Diese vier waren gemeldet und von keinem Check abgedeckt:
/// im dunklen Theme stand near-white Tinte auf den Pastellflächen (1.05:1), die 3D-Toolbar
/// erbte Theme-Tokens (dunkle Tinte auf dunklen Chips, 1.25:1), der Canvas blieb hell und
/// der Editor-Höhengriff klemmte am Minimum.
fn kontrast_und_editor(h: &mut Harness) {
    // thema_ueber_url hat die App mit ?theme=dark laufen lassen
    let thema = h.text("(() => document.documentElement.dataset.theme || '')()");

    let akzent = ".btn, .status-pill, .sidebar-item.active, .db-tab.active";
    let dunkel = h.eval(&min_kontrast_js(akzent));
    h.check(
        thema == "dark" && n(&dunkel, "ratio") >= 4.5,
        "dark theme: text on the pastel accent surfaces stays readable",
        &format!("{thema}: {} - {}", n(&dunkel, "ratio"), dunkel["text"].as_str().unwrap_or("")),
    );

    // Canvas malt seine Fläche selbst — im dunklen Theme muss sie dunkel sein
    let pixel = h.eval(
        "(() => { const c = document.getElementById('graph-canvas'); if (!c || !c.getContext) return -1;          const ctx = c.getContext('2d'); if (!ctx) return -1; const d = ctx.getImageData(2, 2, 1, 1).data;          return Math.round((d[0] + d[1] + d[2]) / 3); })()",
    );
    h.check(
        n(&dunkel, "ratio") >= 0.0 && pixel.as_f64().unwrap_or(255.0) < 70.0,
        "2D canvas background follows the dark theme",
        &format!("mean brightness at (2,2): {} (light theme was 248)", pixel),
    );

    // 3D-Toolbar ist ein dunkles Instrumentenbrett — in BEIDEN Themes mit eigenem Ink.
    // Nach dem Theme-Reload kann eine andere Seite vorne stehen oder die Toolbar per
    // Schalter ausgeblendet sein: erst den Graphen in den Vordergrund holen, sonst misst
    // der Kontrast-Check nur unsichtbare Elemente.
    graph_in_den_vordergrund(h);
    let tb_sel = "#graph-toolbar .btn, #graph-toolbar .badge, #graph-toolbar .tb-group-chip, #graph-toolbar .conn-status";
    let im_3d = h.eval("(() => { const b = document.getElementById('dim-toggle'); if (!b) return false; b.click(); return true; })()");
    h.frames(3);
    let tb_dunkel = h.eval(&min_kontrast_js(tb_sel));
    h.check(
        im_3d.as_bool().unwrap_or(false) && n(&tb_dunkel, "ratio") >= 4.5,
        "3D toolbar readable in the dark theme",
        &format!("{} - {}", n(&tb_dunkel, "ratio"), tb_dunkel["sel"].as_str().unwrap_or("")),
    );

    // helles Theme: gleiche Leiste, gleiche Anforderung
    // Increment 3.1: der Toggle zyklisch jetzt durch ALLE Themes — das Theme hier
    // deterministisch über das Settings-Select setzen statt blind zu klicken.
    theme_setzen(h, "light");
    let hell = h.text("(() => document.documentElement.dataset.theme || '')()");
    let tb_hell = h.eval(&min_kontrast_js(tb_sel));
    h.check(
        hell == "light" && n(&tb_hell, "ratio") >= 4.5,
        "3D toolbar readable in the light theme (dark panel, own ink)",
        &format!(
            "{hell}: {} - {} / {}",
            n(&tb_hell, "ratio"),
            tb_hell["sel"].as_str().unwrap_or(""),
            tb_hell["text"].as_str().unwrap_or("")
        ),
    );
    let akzent_hell = h.eval(&min_kontrast_js(akzent));
    h.check(
        n(&akzent_hell, "ratio") >= 4.5,
        "light theme: text on the pastel accent surfaces stays readable",
        &format!("{}", n(&akzent_hell, "ratio")),
    );
    let _ = klick(h, "dim-toggle"); // zurück auf 2D
    h.frames(2);

    // Editor: Höhengriff zieht wirklich (er klemmte am Minimum) und der Schalter klappt ein/aus
    theme_setzen(h, "dark"); // zurück ins dunkle Theme wie am Blockanfang
    let seite = h.eval("(() => { const b = document.querySelector('[data-page=\"query\"]'); if (!b) return false; b.click(); return true; })()");
    h.frames(3);
    let h0 = h.num("(() => { const a = document.getElementById('editor-area'); return a ? a.getBoundingClientRect().height : -1; })()");
    let gezogen = h.num(
        "(() => { const r = document.getElementById('editor-resize'); const a = document.getElementById('editor-area'); \
         if (!r || !a) return -1; const y = r.getBoundingClientRect().top + 2; \
         const ev = (t, el, cy) => el.dispatchEvent(new MouseEvent(t, {bubbles: true, cancelable: true, clientY: cy, clientX: 300})); \
         ev('mousedown', r, y); ev('mousemove', window, y + 80); ev('mouseup', window, y + 80); \
         return a.getBoundingClientRect().height; })()",
    );
    h.check(
        seite.as_bool().unwrap_or(false) && gezogen > h0 + 40.0,
        "editor height drag grows the editor (was clamped to the minimum)",
        &format!("{h0:.0}px -> {gezogen:.0}px"),
    );

    let zu = h.eval(
        "(() => { const b = document.getElementById('editor-collapse'); if (!b) return null; b.click(); \
         const a = document.getElementById('editor-area'); const p = document.querySelector('#editor-area .pane'); \
         return { h: Math.round(a.getBoundingClientRect().height), aria: b.getAttribute('aria-expanded'), \
                  pane: p ? getComputedStyle(p).display : 'none', label: b.textContent }; })()",
    );
    h.check(
        s(&zu, "aria") == "false" && s(&zu, "pane") == "none" && n(&zu, "h") < h0,
        "editor collapses via its switch",
        &format!("{}px, aria-expanded={}, {}", n(&zu, "h"), s(&zu, "aria"), s(&zu, "label")),
    );
    let auf = h.eval(
        "(() => { const b = document.getElementById('editor-collapse'); b.click(); \
         const a = document.getElementById('editor-area'); const p = document.querySelector('#editor-area .pane'); \
         return { h: Math.round(a.getBoundingClientRect().height), aria: b.getAttribute('aria-expanded'), \
                  pane: p ? getComputedStyle(p).display : 'none', label: b.textContent }; })()",
    );
    h.check(
        s(&auf, "aria") == "true" && s(&auf, "pane") != "none" && n(&auf, "h") > h0,
        "editor expands again via its switch",
        &format!("{}px, aria-expanded={}, {}", n(&auf, "h"), s(&auf, "aria"), s(&auf, "label")),
    );
}

// ---------------------------------------------------------------- Zoom & Layout

/// Der UI-Zoom (root font-size) muss alles Layout-Relevante mitnehmen, und die drei
/// Spalten (Graph, Editor, Results) müssen links auf derselben Kante stehen.
/// Gemeldet waren: Tabs/Sidebar-Leiste blieben bei 13.33px (Formularelemente erben die
/// Schrift nicht), Sidebar-Breite und Minimap standen in px, und die Result-Tabelle stand
/// 1rem links von Graph und Editor.
fn zoom_und_layout(h: &mut Harness) {
    graph_in_den_vordergrund(h);
    // Die Zoom-Knöpfe sitzen in der Sidebar — ggf. erst aufklappen
    if !klick_probe(h, "sb-zoom-in") {
        let _ = klick(h, "sidebar-toggle");
        h.frames(2);
    }
    let messen = r#"(() => {
        const w = s => { const e = document.querySelector(s); return e && e.getClientRects().length ? Math.round(e.getBoundingClientRect().width) : -1; };
        const fs = s => { const e = document.querySelector(s); return e ? Math.round(parseFloat(getComputedStyle(e).fontSize) * 100) / 100 : -1; };
        return { root: Math.round(parseFloat(getComputedStyle(document.documentElement).fontSize) * 100) / 100,
                 sb: w('#sidebar'), mini: w('.graph-minimap'), tab: fs('.editor-tabs .tab'), nav: fs('.sidebar-item') };
      })()"#;
    let a = h.eval(messen);
    for _ in 0..2 {
        let _ = klick(h, "sb-zoom-in");
        h.frames(1);
    }
    h.frames(2);
    let b = h.eval(messen);
    let k = n(&b, "root") / n(&a, "root").max(0.01);
    let verhaeltnis = |key: &str| {
        let v = n(&a, key);
        if v <= 0.0 { return k; } // nicht sichtbar (z. B. Minimap aus) — nicht bewerten
        n(&b, key) / v
    };
    let (rs, rm, rt, rn) = (verhaeltnis("sb"), verhaeltnis("mini"), verhaeltnis("tab"), verhaeltnis("nav"));
    let passt = |r: f64| (r - k).abs() < 0.08;
    h.check(
        k > 1.1 && passt(rs) && passt(rm) && passt(rt) && passt(rn),
        "UI zoom scales sidebar, minimap, tabs and sidebar items",
        &format!("root x{k:.2} · sidebar x{rs:.2} · minimap x{rm:.2} · tab x{rt:.2} · nav x{rn:.2}"),
    );
    for _ in 0..2 {
        let _ = klick(h, "sb-zoom-out");
        h.frames(1);
    }
    h.frames(2);

    // Linke Kante: Graph, Editor und die Result-Tabelle. Die Results sind zugeklappt,
    // solange niemand eine Query gefahren hat — hier aufklappen, sonst prüft der Check nichts.
    let auf = h.eval("(() => { const b = document.getElementById('results-body'); const t = document.getElementById('results-toggle'); if (b && b.hidden && t) { t.click(); return true; } return false; })()");
    if auf.as_bool() == Some(true) {
        h.frames(2);
    }
    let kanten = h.eval(
        r#"(() => {
        const x = id => { const e = document.getElementById(id); return e ? Math.round(e.getBoundingClientRect().x) : -1; };
        const t = document.querySelector('.result-table');
        return { graph: x('graph-area'), editor: x('editor-area'),
                 table: t && t.getClientRects().length ? Math.round(t.getBoundingClientRect().x) : -1,
                 handle: x('editor-resize') };
      })()"#,
    );
    h.check(
        n(&kanten, "graph") == n(&kanten, "editor") && n(&kanten, "handle") == n(&kanten, "graph"),
        "graph, editor and its drag handle share the left edge",
        &format!("graph {}, editor {}, handle {}", n(&kanten, "graph"), n(&kanten, "editor"), n(&kanten, "handle")),
    );
    h.check(
        n(&kanten, "table") < 0.0 || n(&kanten, "table") == n(&kanten, "graph"),
        "result table lines up with the graph on the left border",
        &format!("table {} vs graph {} (ungemessen, wenn Results zu)", n(&kanten, "table"), n(&kanten, "graph")),
    );

    // Griff unter der Editor-Fläche; die Pane wächst mit
    let griff = h.eval(
        r#"(() => {
        const r = document.getElementById('editor-resize').getBoundingClientRect();
        const a = document.getElementById('editor-area').getBoundingClientRect();
        const pane = document.getElementById('pane-query');
        const wrap = document.querySelector('#pane-query .editor-wrap');
        const h = e => e ? Math.round(e.getBoundingClientRect().height) : -1;
        const y = r.top + 2, ev = (t, el, cy) => el.dispatchEvent(new MouseEvent(t, {bubbles: true, cancelable: true, clientY: cy, clientX: 300}));
        const vorher = {area: h(document.getElementById('editor-area')), wrap: h(wrap)};
        const oben = Math.round(r.top) >= Math.round(a.bottom) - 2 && Math.abs(r.x - a.x) < 1.5 && Math.abs(r.width - a.width) < 1.5;
        ev('mousedown', document.getElementById('editor-resize'), y);
        ev('mousemove', window, y + 80);
        ev('mouseup', window, y + 80);
        return { oben, before: vorher,
                 after: {area: h(document.getElementById('editor-area')), wrap: h(wrap), pane: h(pane)} };
      })()"#,
    );
    h.check(
        flag(&griff, "oben"),
        "drag handle sits below the editor area and spans its width",
        "below + same x/width",
    );
    let (ba, bw) = (
        n(&griff["before"], "area"),
        n(&griff["before"], "wrap"),
    );
    let (aa, aw) = (n(&griff["after"], "area"), n(&griff["after"], "wrap"));
    h.check(
        aa > ba + 40.0 && aw > bw + 40.0,
        "the editor pane grows with the dragged height",
        &format!("area {ba:.0}->{aa:.0}px, pane text {bw:.0}->{aw:.0}px"),
    );
}

/// Klickt nur, wenn das Element existiert (für optionale Schalter wie die Sidebar).
fn klick_probe(h: &mut Harness, id: &str) -> bool {
    let da = h.eval(&format!("(() => !!document.getElementById({id:?}))()"));
    if da.as_bool() != Some(true) {
        return false;
    }
    klick(h, id)
}

// ---------------------------------------------------------------- Overlays & Edit

/// Popups und Edit-Karte lagen hinter Canvas/Toolbar: `.node-popup` war ein absolut
/// positioniertes Kind der klippenden Canvas-Wrapper (abgeschnitten), `.edit-dialog` hatte
/// z-index 60 und lag damit unter `.graph-area.graph-fullscreen` (200) sowie unter den
/// Resize-Griffen (65/66). Dieser Block prüft beides, in Fenster- und Vollbildmodus.
fn overlay_und_edit(h: &mut Harness) {
    graph_in_den_vordergrund(h);
    // Node-Menü per Kontextmenü öffnen und prüfen, dass es über die Canvas hinausragen darf
    let menu = h.eval(
        r#"(() => {
        const c = document.getElementById('graph-canvas');
        const w = document.querySelector('.graph-canvas-wrap').getBoundingClientRect();
        const p = (window.__ogNodeScreen ? window.__ogNodeScreen(1) : null) || { x: 60, y: 60 };
        c.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true,
                                                        clientX: p.x + w.x, clientY: p.y + w.y }));
        const m = document.getElementById('node-menu');
        if (!m || m.hidden) return { open: false };
        const r = m.getBoundingClientRect();
        const st = getComputedStyle(m);
        return { open: true, pos: st.position, z: st.zIndex,
                 inViewport: r.x >= -1 && r.y >= -1 && r.right <= innerWidth + 1 && r.bottom <= innerHeight + 1,
                 insideCanvas: r.right < w.right && r.bottom < w.bottom,
                 size: Math.round(r.width) + 'x' + Math.round(r.height) };
      })()"#,
    );
    h.check(
        flag(&menu, "open") && s(&menu, "pos") == "fixed" && flag(&menu, "inViewport"),
        "node menu is fixed-positioned and stays inside the window",
        &format!("pos {}, size {}, im Fenster {}", s(&menu, "pos"), s(&menu, "size"), flag(&menu, "inViewport")),
    );
    // Der geometrische Beweis ("ragt über die Canvas hinaus") hing davon ab, wo Node 1 gerade
    // liegt: ein 229x302 px großes Menü passt in eine 770x500-Canvas, wenn der Node mittig
    // sitzt — grün nur am Rand, also zufällig. Geprüft wird deshalb die Eigenschaft, die den
    // Ausschlag gibt: die Canvas clippt (overflow: hidden), das Menü ist `fixed` und zwischen
    // beiden liegt kein Containing-Block (transform/filter/contain/will-change), der das
    // `fixed` wieder an die Canvas binden und damit abschneiden würde.
    let clip = h.eval(
        r#"(() => {
        const m = document.getElementById('node-menu');
        const wrap = document.querySelector('.graph-canvas-wrap');
        if (!m || m.hidden || !wrap) return { open: false };
        const st = getComputedStyle(m);
        const blockiert = [];
        for (let e = m.parentElement; e && e !== document.documentElement; e = e.parentElement) {
          const s = getComputedStyle(e);
          const cb = s.transform !== 'none' || s.filter !== 'none' || s.perspective !== 'none'
            || s.contain !== 'none' || s.backdropFilter !== 'none'
            || /transform|filter|perspective|contain/.test(s.willChange || '');
          if (cb) blockiert.push(e.id || e.className || e.tagName);
        }
        const r = m.getBoundingClientRect();
        const w = wrap.getBoundingClientRect();
        return { open: true, fixed: st.position === 'fixed', offsetParent: m.offsetParent === null,
                 wrapClip: getComputedStyle(wrap).overflow !== 'visible',
                 blockiert: blockiert.join(', '),
                 ragtUeberCanvas: r.right > w.right + 1 || r.bottom > w.bottom + 1,
                 size: Math.round(r.width) + 'x' + Math.round(r.height) };
      })()"#,
    );
    h.check(
        flag(&clip, "open") && flag(&clip, "fixed") && flag(&clip, "wrapClip") && s(&clip, "blockiert").is_empty(),
        "node menu is not clipped by the wrapper (fixed, no containing block in between)",
        &format!(
            "fixed {}, offsetParent null {}, Canvas clippt {}, Blocker [{}], ragt gerade über die Canvas: {}",
            flag(&clip, "fixed"),
            flag(&clip, "offsetParent"),
            flag(&clip, "wrapClip"),
            s(&clip, "blockiert"),
            flag(&clip, "ragtUeberCanvas")
        ),
    );

    // Edit-Karte im Fenster: offen, über allem, anklickbar
    let edit_js = r#"(() => {
        const btn = document.querySelector('#node-menu [data-menu="edit"]');
        if (!btn) return null;
        btn.click();
        return true;
      })()"#;
    let _ = h.eval(edit_js);
    h.frames(6);
    let karte = wait_json(h, 8000, JS_EDIT_CARD, |v| flag(v, "open"));
    h.check(
        flag(&karte, "open") && flag(&karte, "onTop") && n(&karte, "z") >= 250.0,
        "edit card sits above toolbar and resize handles",
        &format!("z {}, onTop {}", n(&karte, "z"), flag(&karte, "onTop")),
    );
    h.check(
        flag(&karte, "compact") && flag(&karte, "fitsWindow"),
        "edit card is compact and fits the window",
        &format!("{}x{}, overflow {}", n(&karte, "w"), n(&karte, "h"), flag(&karte, "overflow")),
    );
    let _ = klick(h, "edit-cancel-btn");
    h.frames(2);

    // Dasselbe im Vollbild: dort lag die Karte unter der Canvas (z-index 200)
    let _ = klick(h, "fs-toggle");
    h.frames(3);
    let _ = h.eval(
        r#"(() => {
        const c = document.getElementById('graph-canvas');
        const w = document.querySelector('.graph-canvas-wrap').getBoundingClientRect();
        const p = (window.__ogNodeScreen ? window.__ogNodeScreen(1) : null) || { x: 60, y: 60 };
        c.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true,
                                                        clientX: p.x + w.x, clientY: p.y + w.y }));
        return true;
      })()"#,
    );
    h.frames(2);
    let _ = h.eval(edit_js);
    h.frames(6);
    let fs = wait_json(h, 8000, JS_EDIT_CARD, |v| flag(v, "open"));
    h.check(
        flag(&fs, "open") && flag(&fs, "onTop") && flag(&fs, "fullscreen"),
        "edit card is usable in fullscreen (was hidden behind the graph area)",
        &format!("fullscreen {}, z {}, onTop {}", flag(&fs, "fullscreen"), n(&fs, "z"), flag(&fs, "onTop")),
    );
    let _ = klick(h, "edit-cancel-btn");
    h.frames(2);
    let _ = klick(h, "fs-toggle");
    h.frames(2);
}

/// Zustand der Edit-Karte: offen, oberstes Element an der Kartenmitte, Größe, Vollbild.
const JS_EDIT_CARD: &str = r#"(() => {
  const d = document.getElementById('edit-dialog');
  const card = d ? d.querySelector('.edit-card') : null;
  if (!card || d.hidden) return { open: false };
  const r = card.getBoundingClientRect();
  const top = document.elementFromPoint(Math.round(r.x + r.width / 2), Math.round(r.y + 14));
  const area = document.getElementById('graph-area');
  const fs = area.classList.contains('graph-fullscreen');
  return { open: true, z: parseFloat(getComputedStyle(d).zIndex) || 0,
           onTop: !!(top && top.closest('#edit-dialog')),
           compact: r.width <= 34 * 16 + 2,
           fitsWindow: r.x >= 0 && r.y >= 0 && r.right <= innerWidth + 1 && r.bottom <= innerHeight + 1,
           overflow: card.scrollHeight > card.clientHeight + 1,
           w: Math.round(r.width), h: Math.round(r.height), fullscreen: fs };
})()"#;

// ---------------------------------------------------------------- blocks not yet ported

fn batch5_stub() {}
