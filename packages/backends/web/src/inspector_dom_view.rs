//! Box-model geometry, stacking-context badge pool, and HUD rendering helpers for
//! [`super::WebInspectorOverlay`] (`wasm32`).

use std::cell::Cell;
use std::rc::Rc;

use nve_abi::hash::HashMap;
use nve_abi::NodeId;
use nve_layout::InspectorFlags;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

pub(super) const MAX_FLASH_POOL: usize = 64;
pub(super) const MAX_SC_POOL: usize = 32;
pub(super) const FLASH_DURATION_MS: f64 = 340.0;

pub(super) const OVERLAY_CSS: &str = r#"
:host{position:fixed;inset:0;pointer-events:none;z-index:2147483647;font-family:ui-monospace,SFMono-Regular,Menlo,Monaco,Consolas,monospace}
*{box-sizing:border-box}
.band{position:fixed;pointer-events:none;display:none}
.m{background:rgba(249,115,22,.36)}
.b{background:rgba(250,204,21,.45)}
.p{background:rgba(34,197,94,.38)}
.c{background:rgba(56,189,248,.38)}
.o{border:1px solid rgba(56,189,248,.92)}
.flash{position:fixed;pointer-events:none;border:2px solid transparent;border-radius:2px;opacity:0;display:none;transition:opacity 300ms ease-out}
.sc{position:fixed;pointer-events:none;display:none;padding:1px 5px;border-radius:4px;font-size:10px;line-height:14px;font-weight:700;color:#fff;white-space:nowrap;border:1px solid rgba(255,255,255,.35);box-shadow:0 1px 4px rgba(0,0,0,.4)}
.tip{position:fixed;pointer-events:none;display:none;max-width:calc(100vw - 16px);padding:4px 8px;border-radius:6px;background:rgba(15,23,42,.95);border:1px solid rgba(56,189,248,.85);color:#f1f5f9;font-size:11px;line-height:15px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;box-shadow:0 6px 18px rgba(0,0,0,.45)}
.hud{position:fixed;right:12px;bottom:12px;pointer-events:auto;display:flex;align-items:center;gap:6px;flex-wrap:wrap;max-width:calc(100vw - 24px);padding:6px 10px;border-radius:10px;background:rgba(15,23,42,.94);border:1px solid rgba(56,189,248,.55);color:#e2e8f0;font-size:11px;line-height:16px;box-shadow:0 10px 28px rgba(0,0,0,.5);backdrop-filter:blur(8px)}
.dot{width:8px;height:8px;border-radius:999px;background:#38bdf8;box-shadow:0 0 8px rgba(56,189,248,.85);flex-shrink:0}
.title{font-weight:700;letter-spacing:.04em;color:#f8fafc;margin-right:2px}
.btn{appearance:none;border:1px solid rgba(148,163,184,.35);background:rgba(30,41,59,.85);color:#cbd5e1;border-radius:6px;padding:2px 7px;font:inherit;font-weight:600;cursor:pointer;line-height:16px}
.btn[data-active="true"]{background:rgba(56,189,248,.22);border-color:#38bdf8;color:#7dd3fc}
.btn-x{border-color:rgba(248,113,113,.4);color:#fca5a5}
.stats{color:#94a3b8;font-variant-numeric:tabular-nums;white-space:nowrap}
@media (max-width:639px){.hud{left:8px;right:8px;bottom:8px;max-width:none;padding:6px 8px;gap:4px;font-size:10px}.btn{padding:2px 6px}.btn-x{margin-left:auto}.stats{order:10;width:100%;font-size:10px}}
"#;

pub(super) struct BandElements {
    pub(super) layer: web_sys::HtmlElement,
    pub(super) margin: [web_sys::HtmlElement; 4],
    pub(super) border: [web_sys::HtmlElement; 4],
    pub(super) padding: [web_sys::HtmlElement; 4],
    pub(super) content: web_sys::HtmlElement,
    pub(super) outline: web_sys::HtmlElement,
    pub(super) tooltip: web_sys::HtmlElement,
}

pub(super) struct FlashSlot {
    pub(super) el: web_sys::HtmlElement,
    pub(super) expires_at_ms: f64,
    pub(super) active: bool,
}

pub(super) struct PickerGuards {
    pub(super) _move: Closure<dyn FnMut(web_sys::PointerEvent)>,
    pub(super) _ptr: Closure<dyn FnMut(web_sys::PointerEvent)>,
    pub(super) _click: Closure<dyn FnMut(web_sys::MouseEvent)>,
    pub(super) _key: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
}

pub(super) struct SharedOverlay {
    pub(super) mount_root: web_sys::Element,
    pub(super) host: web_sys::HtmlElement,
    pub(super) flags: Rc<Cell<InspectorFlags>>,
    pub(super) bands: BandElements,
    pub(super) flashes: Vec<FlashSlot>,
    pub(super) flash_cursor: usize,
    pub(super) sc_pool: Vec<web_sys::HtmlElement>,
    pub(super) hud: web_sys::HtmlElement,
    pub(super) hud_buttons: [(InspectorFlags, web_sys::HtmlElement); 4],
    pub(super) stats_el: web_sys::HtmlElement,
    pub(super) pinned_el: Option<web_sys::Element>,
    pub(super) hovered_el: Option<web_sys::Element>,
    pub(super) last_node_count: usize,
    pub(super) last_commit_us: u64,
    pub(super) decay_timer_id: Option<i32>,
    pub(super) _decay_cb: Option<Closure<dyn FnMut()>>,
    pub(super) picker: Option<PickerGuards>,
}

pub(super) fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map_or(0.0, |p| p.now())
}

pub(super) fn make_div(doc: &web_sys::Document, class: &str) -> web_sys::HtmlElement {
    let el: web_sys::HtmlElement = doc
        .create_element("div")
        .expect("create inspector div")
        .unchecked_into();
    el.set_class_name(class);
    el
}

pub(super) fn make_btn(
    doc: &web_sys::Document,
    label: &str,
    role: &str,
    extra_cls: &str,
) -> web_sys::HtmlElement {
    let el: web_sys::HtmlElement = doc
        .create_element("button")
        .expect("create inspector button")
        .unchecked_into();
    el.set_class_name(if extra_cls.is_empty() { "btn" } else { extra_cls });
    let _ = el.set_attribute("type", "button");
    let _ = el.set_attribute("data-flag", role);
    el.set_text_content(Some(label));
    el
}

fn set_band_rect(el: &web_sys::HtmlElement, x: f64, y: f64, w: f64, h: f64) {
    let s = el.style();
    if w > 0.05 && h > 0.05 {
        let _ = s.set_property("display", "block");
        let _ = s.set_property("left", &format!("{x:.2}px"));
        let _ = s.set_property("top", &format!("{y:.2}px"));
        let _ = s.set_property("width", &format!("{w:.2}px"));
        let _ = s.set_property("height", &format!("{h:.2}px"));
    } else {
        let _ = s.set_property("display", "none");
    }
}

fn parse_px(cs: &web_sys::CssStyleDeclaration, prop: &str) -> f64 {
    cs.get_property_value(prop)
        .ok()
        .and_then(|s| s.trim().strip_suffix("px").unwrap_or(s.trim()).parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

fn fmt_quad(v: [f64; 4]) -> String {
    let [t, r, b, l] = v.map(|x| x.round() as i32);
    if t == r && r == b && b == l {
        format!("{t}")
    } else if t == b && l == r {
        format!("{t}/{r}")
    } else {
        format!("{t}/{r}/{b}/{l}")
    }
}

#[allow(clippy::too_many_arguments)]
fn set_ring_bands(
    els: &[web_sys::HtmlElement; 4],
    ox: f64,
    oy: f64,
    ow: f64,
    oh: f64,
    ix: f64,
    iy: f64,
    iw: f64,
    ih: f64,
) {
    let top_h = (iy - oy).max(0.0);
    let bot_y = (iy + ih).max(oy);
    let bot_h = (oy + oh - bot_y).max(0.0);
    let left_w = (ix - ox).max(0.0);
    let right_x = (ix + iw).max(ox);
    let right_w = (ox + ow - right_x).max(0.0);
    let mid_y = iy.max(oy);
    let mid_h = ((oy + oh).min(iy + ih) - mid_y).max(0.0);
    set_band_rect(&els[0], ox, oy, ow, top_h);
    set_band_rect(&els[1], right_x, mid_y, right_w, mid_h);
    set_band_rect(&els[2], ox, bot_y, ow, bot_h);
    set_band_rect(&els[3], ox, mid_y, left_w, mid_h);
}

pub(super) fn find_nve_element(
    target: Option<web_sys::EventTarget>,
    mount_root: &web_sys::Element,
) -> Option<web_sys::Element> {
    let mut cur = target
        .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
        .and_then(|n| n.dyn_into::<web_sys::Element>().ok());
    while let Some(el) = cur {
        if !mount_root.contains(Some(&el)) {
            return None;
        }
        if el.has_attribute("data-nve-id") {
            return Some(el);
        }
        cur = el.parent_element();
    }
    None
}

pub(super) fn element_at_point(
    x: f64,
    y: f64,
    mount_root: &web_sys::Element,
) -> Option<web_sys::Element> {
    let doc = web_sys::window()?.document()?;
    let mut cur = doc.element_from_point(x as f32, y as f32);
    while let Some(el) = cur {
        if !mount_root.contains(Some(&el)) {
            return None;
        }
        if el.has_attribute("data-nve-id") {
            return Some(el);
        }
        cur = el.parent_element();
    }
    None
}

impl SharedOverlay {
    pub(super) fn active_flash_count(&self) -> usize {
        self.flashes.iter().filter(|f| f.active).count()
    }

    pub(super) fn hide_box_model(&self) {
        let _ = self.bands.layer.remove_attribute("data-node-id");
        let _ = self.bands.layer.remove_attribute("data-border-rect");
        for e in self
            .bands
            .margin
            .iter()
            .chain(&self.bands.border)
            .chain(&self.bands.padding)
        {
            let _ = e.style().set_property("display", "none");
        }
        let _ = self.bands.content.style().set_property("display", "none");
        let _ = self.bands.outline.style().set_property("display", "none");
        let _ = self.bands.tooltip.style().set_property("display", "none");
    }

    pub(super) fn render_box_model_for(&self, el: &web_sys::Element, flushes: Option<u64>) {
        let Some(win) = web_sys::window() else { return };
        if !self.mount_root.contains(Some(el)) {
            self.hide_box_model();
            return;
        }
        let r = el.get_bounding_client_rect();
        if r.width() <= 0.0 && r.height() <= 0.0 {
            self.hide_box_model();
            return;
        }
        let Ok(Some(cs)) = win.get_computed_style(el) else {
            self.hide_box_model();
            return;
        };
        let mt = parse_px(&cs, "margin-top");
        let mr = parse_px(&cs, "margin-right");
        let mb = parse_px(&cs, "margin-bottom");
        let ml = parse_px(&cs, "margin-left");
        let bt = parse_px(&cs, "border-top-width").max(0.0);
        let br = parse_px(&cs, "border-right-width").max(0.0);
        let bb = parse_px(&cs, "border-bottom-width").max(0.0);
        let bl = parse_px(&cs, "border-left-width").max(0.0);
        let pt = parse_px(&cs, "padding-top").max(0.0);
        let pr = parse_px(&cs, "padding-right").max(0.0);
        let pb = parse_px(&cs, "padding-bottom").max(0.0);
        let pl = parse_px(&cs, "padding-left").max(0.0);

        let (bx, by, bw, bh) = (r.left(), r.top(), r.width(), r.height());
        let (mx, my, mw, mh) = (bx - ml, by - mt, (bw + ml + mr).max(0.0), (bh + mt + mb).max(0.0));
        let (px, py, pw, ph) = (bx + bl, by + bt, (bw - bl - br).max(0.0), (bh - bt - bb).max(0.0));
        let (cx, cy, cw, ch) = (px + pl, py + pt, (pw - pl - pr).max(0.0), (ph - pt - pb).max(0.0));

        set_ring_bands(&self.bands.margin, mx, my, mw, mh, bx, by, bw, bh);
        set_ring_bands(&self.bands.border, bx, by, bw, bh, px, py, pw, ph);
        set_ring_bands(&self.bands.padding, px, py, pw, ph, cx, cy, cw, ch);
        set_band_rect(&self.bands.content, cx, cy, cw, ch);
        set_band_rect(&self.bands.outline, bx, by, bw, bh);

        let nid = el.get_attribute("data-nve-id").unwrap_or_default();
        let tid = el.get_attribute("data-testid").unwrap_or_default();
        let _ = self.bands.layer.set_attribute("data-node-id", &nid);
        let _ = self.bands.layer.set_attribute("data-test-id", &tid);
        let _ = self.bands.layer.set_attribute("data-margin-rect", &format!("{mx:.2},{my:.2},{mw:.2},{mh:.2}"));
        let _ = self.bands.layer.set_attribute("data-border-rect", &format!("{bx:.2},{by:.2},{bw:.2},{bh:.2}"));
        let _ = self.bands.layer.set_attribute("data-padding-rect", &format!("{px:.2},{py:.2},{pw:.2},{ph:.2}"));
        let _ = self.bands.layer.set_attribute("data-content-rect", &format!("{cx:.2},{cy:.2},{cw:.2},{ch:.2}"));

        let vw = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1280.0);
        let vh = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(800.0);
        let display_idx = crate::key_events::parse_dom_node_id(&nid)
            .map(|n| n.index().to_string())
            .unwrap_or_else(|| nid.clone());
        let z = cs.get_property_value("z-index").unwrap_or_default();
        let sc_tag = if z != "auto" && !z.is_empty() { format!(" · SC(z={z})") } else { String::new() };
        let flush_tag = flushes.map(|n| format!(" · flushes:{n}")).unwrap_or_default();
        let m_str = fmt_quad([mt, mr, mb, ml]);
        let b_str = fmt_quad([bt, br, bb, bl]);
        let p_str = fmt_quad([pt, pr, pb, pl]);
        let label = if vw < 500.0 && !tid.is_empty() {
            format!("[{tid}] {bw:.0}x{bh:.0} · m:{m_str} b:{b_str} p:{p_str}{sc_tag}{flush_tag}")
        } else if tid.is_empty() {
            format!("#{display_idx} {bw:.0}x{bh:.0} · m:{m_str} b:{b_str} p:{p_str}{sc_tag}{flush_tag}")
        } else {
            format!("#{display_idx} [{tid}] {bw:.0}x{bh:.0} · m:{m_str} b:{b_str} p:{p_str}{sc_tag}{flush_tag}")
        };
        self.bands.tooltip.set_text_content(Some(&label));
        let tip_y = if by >= 36.0 { by - 28.0 } else { (by + bh + 6.0).min((vh - 30.0).max(6.0)) };
        let est_w = (label.len() as f64 * 6.8 + 18.0).min((vw - 16.0).max(80.0));
        let tip_x = bx.clamp(8.0, (vw - est_w - 8.0).max(8.0));
        let ts = self.bands.tooltip.style();
        let _ = ts.set_property("display", "block");
        let _ = ts.set_property("left", &format!("{tip_x:.1}px"));
        let _ = ts.set_property("top", &format!("{tip_y:.1}px"));
    }

    pub(super) fn refresh_box_model(&self) {
        if !self.flags.get().contains(InspectorFlags::BOX_MODEL) {
            self.hide_box_model();
            return;
        }
        if let Some(el) = self.pinned_el.as_ref().or(self.hovered_el.as_ref()) {
            self.render_box_model_for(el, None);
        } else {
            self.hide_box_model();
        }
    }

    pub(super) fn refresh_hud(&self) {
        let flags = self.flags.get();
        let enabled = flags.is_enabled();
        let _ = self.host.style().set_property("display", if enabled { "block" } else { "none" });
        let _ = self.host.set_attribute("data-flags", &flags.bits().to_string());
        let active_flashes = self.active_flash_count();
        let _ = self.host.set_attribute("data-active-flashes", &active_flashes.to_string());
        for (bit, btn) in &self.hud_buttons {
            let on = flags.contains(*bit);
            let _ = btn.set_attribute("data-active", if on { "true" } else { "false" });
            let _ = btn.set_attribute("aria-pressed", if on { "true" } else { "false" });
        }
        let ms = self.last_commit_us as f64 / 1000.0;
        self.stats_el.set_text_content(Some(&format!(
            "{} nodes · {} flashes · {:.1}ms",
            self.last_node_count, active_flashes, ms
        )));
    }

    pub(super) fn clear_flashes(&mut self) {
        for slot in &mut self.flashes {
            slot.active = false;
            slot.expires_at_ms = 0.0;
            let _ = slot.el.set_attribute("data-active", "0");
            let _ = slot.el.style().set_property("display", "none");
            let _ = slot.el.style().set_property("opacity", "0");
        }
    }

    pub(super) fn clear_sc_badges(&self) {
        for el in &self.sc_pool {
            let _ = el.set_attribute("data-active", "0");
            let _ = el.style().set_property("display", "none");
        }
    }

    pub(super) fn refresh_sc_badges(&self, live_elements: &HashMap<NodeId, web_sys::Element>) {
        self.clear_sc_badges();
        if !self.flags.get().contains(InspectorFlags::STACKING_BADGES) {
            return;
        }
        let Some(win) = web_sys::window() else { return };
        let vw = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1280.0);
        let vh = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(800.0);
        let mut idx = 0usize;
        for (&id, el) in live_elements {
            if idx >= self.sc_pool.len() || id == NodeId::ROOT {
                continue;
            }
            let r = el.get_bounding_client_rect();
            if r.width() < 16.0 || r.height() < 16.0 || r.right() <= 0.0 || r.bottom() <= 0.0 || r.left() >= vw || r.top() >= vh {
                continue;
            }
            let Ok(Some(cs)) = win.get_computed_style(el) else { continue };
            let z = cs.get_property_value("z-index").unwrap_or_default();
            let op = cs.get_property_value("opacity").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(1.0);
            let tf = cs.get_property_value("transform").unwrap_or_default();
            let iso = cs.get_property_value("isolation").unwrap_or_default();
            let pos = cs.get_property_value("position").unwrap_or_default();
            let is_top = el.matches(":popover-open, dialog[open]").unwrap_or(false);

            let (label, bg) = if is_top {
                ("TOP".to_string(), "rgba(126,34,206,.92)")
            } else if z != "auto" && !z.is_empty() {
                (format!("SC z={z}"), "rgba(55,48,163,.9)")
            } else if pos == "sticky" {
                ("STICKY".to_string(), "rgba(15,118,110,.9)")
            } else if iso == "isolate" {
                ("SC iso".to_string(), "rgba(55,48,163,.9)")
            } else if !tf.is_empty() && tf != "none" {
                ("SC tf".to_string(), "rgba(3,105,161,.9)")
            } else if op < 0.999 {
                ("SC op".to_string(), "rgba(71,85,105,.9)")
            } else {
                continue;
            };
            let chip = &self.sc_pool[idx];
            chip.set_text_content(Some(&label));
            let _ = chip.set_attribute("data-active", "1");
            let st = chip.style();
            let _ = st.set_property("display", "block");
            let _ = st.set_property("background", bg);
            let _ = st.set_property("left", &format!("{:.1}px", (r.right() - 46.0).clamp(4.0, (vw - 52.0).max(4.0))));
            let _ = st.set_property("top", &format!("{:.1}px", (r.top() - 8.0).clamp(2.0, (vh - 18.0).max(2.0))));
            idx += 1;
        }
    }

    pub(super) fn detach_picker(&mut self) {
        if let Some(guards) = self.picker.take()
            && let Some(win) = web_sys::window()
        {
            let _ = win.remove_event_listener_with_callback_and_bool("pointermove", guards._move.as_ref().unchecked_ref(), true);
            let _ = win.remove_event_listener_with_callback_and_bool("pointerdown", guards._ptr.as_ref().unchecked_ref(), true);
            let _ = win.remove_event_listener_with_callback_and_bool("pointerup", guards._ptr.as_ref().unchecked_ref(), true);
            let _ = win.remove_event_listener_with_callback_and_bool("click", guards._click.as_ref().unchecked_ref(), true);
            let _ = win.remove_event_listener_with_callback_and_bool("keydown", guards._key.as_ref().unchecked_ref(), true);
        }
    }
}
