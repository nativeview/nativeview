//! Pure-read / pure-write box-model geometry, stacking-context badge pool, and HUD helpers for
//! [`super::WebInspectorOverlay`] (`wasm32`).
//!
//! Strictly separates DOM reads (`read_*`) from DOM writes (`write_*`) so commits never interleave
//! layout queries with style mutations (eliminating N forced synchronous reflows).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_layout::{margin_edge_bands, ring_bands, CompactEdges, InspectorFlags};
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
    pub(super) _suppress: Closure<dyn FnMut(web_sys::Event)>,
    pub(super) _click: Closure<dyn FnMut(web_sys::MouseEvent)>,
}

pub(super) struct SessionGuards {
    pub(super) _escape: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
    pub(super) _reposition: Closure<dyn FnMut(web_sys::Event)>,
    pub(super) _clear_hover: Closure<dyn FnMut(web_sys::Event)>,
}

pub(super) struct ScBadgeRead {
    pub(super) label: String,
    pub(super) bg: &'static str,
    pub(super) left: f64,
    pub(super) top: f64,
}

pub(super) struct BoxModelRead {
    pub(super) border_box: LayoutRect,
    pub(super) margin: [f32; 4],
    pub(super) border: [f32; 4],
    pub(super) padding: [f32; 4],
    pub(super) nid: String,
    pub(super) tid: String,
    pub(super) z_tag: Option<String>,
    pub(super) vw: f64,
    pub(super) vh: f64,
}

pub(super) struct SharedOverlay {
    pub(super) mount_root: web_sys::Element,
    pub(super) host: web_sys::HtmlElement,
    pub(super) flags: Rc<Cell<InspectorFlags>>,
    pub(super) on_close: Option<Rc<dyn Fn()>>,
    pub(super) on_flags_change: Option<Rc<dyn Fn(InspectorFlags)>>,
    pub(super) bands: BandElements,
    pub(super) flashes: Vec<FlashSlot>,
    pub(super) flash_cursor: usize,
    pub(super) sc_pool: Vec<web_sys::HtmlElement>,
    pub(super) sc_elements: Vec<web_sys::Element>,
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
    pub(super) session_guards: Option<SessionGuards>,
}

/// Resolves the `(Document, Window)` owning `mount_root` so popup / multi-window surfaces attach
/// overlays, timers, and listeners to their own window rather than the global opener window.
pub(super) fn owner_doc_and_win(
    mount_root: &web_sys::Element,
) -> Option<(web_sys::Document, web_sys::Window)> {
    let doc = mount_root.owner_document()?;
    let win = doc.default_view()?;
    Some((doc, win))
}

pub(super) fn now_ms(win: &web_sys::Window) -> f64 {
    win.performance().map_or(0.0, |p| p.now())
}

pub(super) fn viewport_size(win: &web_sys::Window) -> (f64, f64) {
    let vw = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1280.0);
    let vh = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(800.0);
    (vw, vh)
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

fn set_band_rect(el: &web_sys::HtmlElement, r: LayoutRect) {
    let s = el.style();
    if r.width > 0.05 && r.height > 0.05 {
        let _ = s.set_property("display", "block");
        let _ = s.set_property("left", &format!("{:.2}px", r.x));
        let _ = s.set_property("top", &format!("{:.2}px", r.y));
        let _ = s.set_property("width", &format!("{:.2}px", r.width));
        let _ = s.set_property("height", &format!("{:.2}px", r.height));
    } else {
        let _ = s.set_property("display", "none");
    }
}

fn parse_px(cs: &web_sys::CssStyleDeclaration, prop: &str) -> f32 {
    cs.get_property_value(prop)
        .ok()
        .and_then(|s| s.trim().strip_suffix("px").unwrap_or(s.trim()).parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

/// Returns `true` when `el`'s parent has a flex or grid computed `display` value.
pub fn parent_is_flex_or_grid(win: &web_sys::Window, el: &web_sys::Element) -> bool {
    let Some(parent) = el.parent_element() else {
        return false;
    };
    let Ok(Some(pcs)) = win.get_computed_style(&parent) else {
        return false;
    };
    matches!(
        pcs.get_property_value("display").unwrap_or_default().as_str(),
        "flex" | "inline-flex" | "grid" | "inline-grid"
    )
}

pub(super) fn find_nv_element(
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
        if el.has_attribute("data-nv-id") {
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
    let (doc, _) = owner_doc_and_win(mount_root)?;
    let mut cur = doc.element_from_point(x as f32, y as f32);
    while let Some(el) = cur {
        if !mount_root.contains(Some(&el)) {
            return None;
        }
        if el.has_attribute("data-nv-id") {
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

    pub(super) fn cancel_decay_timer(&mut self) {
        if let Some(id) = self.decay_timer_id.take()
            && let Some((_, win)) = owner_doc_and_win(&self.mount_root)
        {
            win.clear_timeout_with_handle(id);
        }
        self._decay_cb = None;
    }

    pub(super) fn hide_box_model(&self) {
        let _ = self.bands.layer.remove_attribute("data-node-id");
        let _ = self.bands.layer.remove_attribute("data-test-id");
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

    /// Pure DOM read phase for box-model inspection (zero DOM writes).
    pub(super) fn read_box_model(&self, el: &web_sys::Element) -> Option<BoxModelRead> {
        let (_, win) = owner_doc_and_win(&self.mount_root)?;
        if !self.mount_root.contains(Some(el)) {
            return None;
        }
        let r = el.get_bounding_client_rect();
        if r.width() <= 0.0 && r.height() <= 0.0 {
            return None;
        }
        let cs = win.get_computed_style(el).ok().flatten()?;
        let margin = [
            parse_px(&cs, "margin-top"),
            parse_px(&cs, "margin-right"),
            parse_px(&cs, "margin-bottom"),
            parse_px(&cs, "margin-left"),
        ];
        let border = [
            parse_px(&cs, "border-top-width").max(0.0),
            parse_px(&cs, "border-right-width").max(0.0),
            parse_px(&cs, "border-bottom-width").max(0.0),
            parse_px(&cs, "border-left-width").max(0.0),
        ];
        let padding = [
            parse_px(&cs, "padding-top").max(0.0),
            parse_px(&cs, "padding-right").max(0.0),
            parse_px(&cs, "padding-bottom").max(0.0),
            parse_px(&cs, "padding-left").max(0.0),
        ];
        let pos = cs.get_property_value("position").unwrap_or_default();
        let z = cs.get_property_value("z-index").unwrap_or_default();
        let z_tag = if !z.is_empty()
            && z != "auto"
            && (pos != "static" || parent_is_flex_or_grid(&win, el))
        {
            Some(z)
        } else {
            None
        };
        let (vw, vh) = viewport_size(&win);
        Some(BoxModelRead {
            border_box: LayoutRect {
                x: r.left() as f32,
                y: r.top() as f32,
                width: r.width() as f32,
                height: r.height() as f32,
            },
            margin,
            border,
            padding,
            nid: el.get_attribute("data-nv-id").unwrap_or_default(),
            tid: el.get_attribute("data-testid").unwrap_or_default(),
            z_tag,
            vw,
            vh,
        })
    }

    /// Pure DOM write phase for box-model bands & clamped callout tooltip (zero DOM reads).
    pub(super) fn write_box_model(&self, d: &BoxModelRead, flushes: Option<u64>) {
        let bb = d.border_box;
        let edges = nativeview_layout::ResolvedBoxEdges {
            margin: d.margin,
            border: d.border,
            padding: d.padding,
            content_w: 0.0,
            content_h: 0.0,
        };
        let mb = edges.margin_box(bb);
        let pb = edges.padding_box(bb);
        let cb = edges.content_box(bb);

        for (el, r) in self.bands.margin.iter().zip(margin_edge_bands(bb, d.margin)) {
            set_band_rect(el, r);
        }
        for (el, r) in self.bands.border.iter().zip(ring_bands(bb, pb)) {
            set_band_rect(el, r);
        }
        for (el, r) in self.bands.padding.iter().zip(ring_bands(pb, cb)) {
            set_band_rect(el, r);
        }
        set_band_rect(&self.bands.content, cb);
        set_band_rect(&self.bands.outline, bb);

        let _ = self.bands.layer.set_attribute("data-node-id", &d.nid);
        let _ = self.bands.layer.set_attribute("data-test-id", &d.tid);
        let _ = self.bands.layer.set_attribute(
            "data-margin-rect",
            &format!("{:.2},{:.2},{:.2},{:.2}", mb.x, mb.y, mb.width, mb.height),
        );
        let _ = self.bands.layer.set_attribute(
            "data-border-rect",
            &format!("{:.2},{:.2},{:.2},{:.2}", bb.x, bb.y, bb.width, bb.height),
        );
        let _ = self.bands.layer.set_attribute(
            "data-padding-rect",
            &format!("{:.2},{:.2},{:.2},{:.2}", pb.x, pb.y, pb.width, pb.height),
        );
        let _ = self.bands.layer.set_attribute(
            "data-content-rect",
            &format!("{:.2},{:.2},{:.2},{:.2}", cb.x, cb.y, cb.width, cb.height),
        );

        let display_idx = nativeview_backend_web::key_events::parse_dom_node_id(&d.nid)
            .map(|n| n.index().to_string())
            .unwrap_or_else(|| d.nid.clone());
        let sc_tag = d.z_tag.as_ref().map(|z| format!(" · SC(z={z})")).unwrap_or_default();
        let flush_tag = flushes.map(|n| format!(" · flushes:{n}")).unwrap_or_default();
        let m = CompactEdges(d.margin);
        let b = CompactEdges(d.border);
        let p = CompactEdges(d.padding);
        let label = if d.vw < 500.0 && !d.tid.is_empty() {
            format!("[{}] {:.0}x{:.0} · m:{m} b:{b} p:{p}{sc_tag}{flush_tag}", d.tid, bb.width, bb.height)
        } else if d.tid.is_empty() {
            format!("#{display_idx} {:.0}x{:.0} · m:{m} b:{b} p:{p}{sc_tag}{flush_tag}", bb.width, bb.height)
        } else {
            format!("#{display_idx} [{}] {:.0}x{:.0} · m:{m} b:{b} p:{p}{sc_tag}{flush_tag}", d.tid, bb.width, bb.height)
        };
        self.bands.tooltip.set_text_content(Some(&label));

        // Clamp tooltip above the bottom HUD bar height on mobile so they never overlap.
        let hud_reserve = if d.vw < 640.0 { 76.0 } else { 52.0 };
        let max_y = (d.vh - hud_reserve - 26.0).max(8.0);
        let by = bb.y as f64;
        let bh = bb.height as f64;
        let tip_y = if by >= 32.0 {
            (by - 28.0).min(max_y)
        } else if by + bh + 32.0 <= d.vh - hud_reserve {
            by + bh + 6.0
        } else {
            (by + 6.0).clamp(8.0, max_y)
        };
        let est_w = (label.len() as f64 * 6.8 + 18.0).min((d.vw - 16.0).max(80.0));
        let tip_x = (bb.x as f64).clamp(8.0, (d.vw - est_w - 8.0).max(8.0));
        let ts = self.bands.tooltip.style();
        let _ = ts.set_property("display", "block");
        let _ = ts.set_property("left", &format!("{tip_x:.1}px"));
        let _ = ts.set_property("top", &format!("{tip_y:.1}px"));
    }

    pub(super) fn refresh_box_model(&self) {
        let read = self
            .flags
            .get()
            .contains(InspectorFlags::BOX_MODEL)
            .then(|| self.pinned_el.as_ref().or(self.hovered_el.as_ref()).and_then(|e| self.read_box_model(e)))
            .flatten();
        match read.as_ref() {
            Some(b) => self.write_box_model(b, None),
            None => self.hide_box_model(),
        }
    }

    /// Two-phase (read-all then write-all) refresh of box-model bands and cached SC badges for
    /// HUD toggles and `scroll`/`resize` events.
    pub(super) fn refresh_box_and_sc(&self, include_hover: bool, clear_sc_if_off: bool) {
        let flags = self.flags.get();
        let target = if include_hover {
            self.pinned_el.as_ref().or(self.hovered_el.as_ref())
        } else {
            self.pinned_el.as_ref()
        };
        let want_box = flags.contains(InspectorFlags::BOX_MODEL);
        let want_sc = flags.contains(InspectorFlags::STACKING_BADGES);
        let box_read = want_box.then(|| target.and_then(|el| self.read_box_model(el))).flatten();
        let mut sc_reads = Vec::new();
        if want_sc {
            self.read_sc_badges_from_elements(&self.sc_elements, &mut sc_reads);
        }
        if include_hover || target.is_some() {
            match box_read.as_ref() {
                Some(b) => self.write_box_model(b, None),
                None => self.hide_box_model(),
            }
        }
        if want_sc {
            self.write_sc_badges(&sc_reads);
        } else if clear_sc_if_off {
            self.clear_sc_badges();
        }
    }

    fn read_sc_badge_for_element(
        &self,
        win: &web_sys::Window,
        vw: f64,
        vh: f64,
        el: &web_sys::Element,
    ) -> Option<ScBadgeRead> {
        if !self.mount_root.contains(Some(el)) {
            return None;
        }
        let r = el.get_bounding_client_rect();
        if r.width() < 16.0 || r.height() < 16.0 || r.right() <= 0.0 || r.bottom() <= 0.0 || r.left() >= vw || r.top() >= vh {
            return None;
        }
        let cs = win.get_computed_style(el).ok().flatten()?;
        let pos = cs.get_property_value("position").unwrap_or_default();
        let z = cs.get_property_value("z-index").unwrap_or_default();
        let has_eff_z = !z.is_empty() && z != "auto" && (pos != "static" || parent_is_flex_or_grid(win, el));
        let op = cs.get_property_value("opacity").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(1.0);
        let tf = cs.get_property_value("transform").unwrap_or_default();
        let iso = cs.get_property_value("isolation").unwrap_or_default();
        let (label, bg) = if el.matches(":popover-open, dialog[open]").unwrap_or(false) {
            ("TOP".to_string(), "rgba(126,34,206,.92)")
        } else if has_eff_z {
            (format!("SC z={z}"), "rgba(55,48,163,.9)")
        } else if pos == "fixed" {
            ("FIXED".to_string(), "rgba(30,64,175,.9)")
        } else if pos == "sticky" {
            ("STICKY".to_string(), "rgba(15,118,110,.9)")
        } else if iso == "isolate" {
            ("SC iso".to_string(), "rgba(55,48,163,.9)")
        } else if !tf.is_empty() && tf != "none" {
            ("SC tf".to_string(), "rgba(3,105,161,.9)")
        } else if op < 0.999 {
            ("SC op".to_string(), "rgba(71,85,105,.9)")
        } else {
            return None;
        };
        Some(ScBadgeRead {
            label,
            bg,
            left: (r.right() - 46.0).clamp(4.0, (vw - 52.0).max(4.0)),
            top: (r.top() - 8.0).clamp(2.0, (vh - 18.0).max(2.0)),
        })
    }

    pub(super) fn read_sc_badges_from_elements(&self, elements: &[web_sys::Element], out: &mut Vec<ScBadgeRead>) {
        out.clear();
        if !self.flags.get().contains(InspectorFlags::STACKING_BADGES) {
            return;
        }
        let Some((_, win)) = owner_doc_and_win(&self.mount_root) else { return };
        let (vw, vh) = viewport_size(&win);
        for el in elements {
            if out.len() >= MAX_SC_POOL {
                break;
            }
            if let Some(badge) = self.read_sc_badge_for_element(&win, vw, vh, el) {
                out.push(badge);
            }
        }
    }

    /// Pure DOM read phase for stacking-context badges over deterministic filtered candidates,
    /// caching `<= MAX_SC_CANDIDATES` live elements for HUD toggles and `scroll`/`resize`.
    pub(super) fn read_sc_badges(
        &mut self,
        candidates: &[NodeId],
        live_elements: &HashMap<NodeId, web_sys::Element>,
        out: &mut Vec<ScBadgeRead>,
    ) {
        out.clear();
        self.sc_elements.clear();
        let max_cached = crate::state::MAX_SC_CANDIDATES;
        if candidates.len() <= max_cached || !self.flags.get().contains(InspectorFlags::STACKING_BADGES) {
            for &id in candidates {
                if self.sc_elements.len() >= max_cached {
                    break;
                }
                if id != NodeId::ROOT && let Some(el) = live_elements.get(&id) {
                    self.sc_elements.push(el.clone());
                }
            }
            self.read_sc_badges_from_elements(&self.sc_elements, out);
            return;
        }
        let Some((_, win)) = owner_doc_and_win(&self.mount_root) else { return };
        let (vw, vh) = viewport_size(&win);
        for &id in candidates {
            if out.len() >= MAX_SC_POOL {
                break;
            }
            if id == NodeId::ROOT {
                continue;
            }
            if let Some(el) = live_elements.get(&id)
                && let Some(badge) = self.read_sc_badge_for_element(&win, vw, vh, el)
            {
                if self.sc_elements.len() < max_cached {
                    self.sc_elements.push(el.clone());
                }
                out.push(badge);
            }
        }
    }

    /// Pure DOM write phase for stacking-context badges (zero DOM reads).
    pub(super) fn write_sc_badges(&self, items: &[ScBadgeRead]) {
        for (i, chip) in self.sc_pool.iter().enumerate() {
            if let Some(item) = items.get(i) {
                chip.set_text_content(Some(&item.label));
                let _ = chip.set_attribute("data-active", "1");
                let st = chip.style();
                let _ = st.set_property("display", "block");
                let _ = st.set_property("background", item.bg);
                let _ = st.set_property("left", &format!("{:.1}px", item.left));
                let _ = st.set_property("top", &format!("{:.1}px", item.top));
            } else {
                let _ = chip.set_attribute("data-active", "0");
                let _ = chip.style().set_property("display", "none");
            }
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
        self.write_sc_badges(&[]);
    }

    pub(super) fn detach_picker(&mut self) {
        if let Some(guards) = self.picker.take()
            && let Some((_, win)) = owner_doc_and_win(&self.mount_root)
        {
            let _ = win.remove_event_listener_with_callback_and_bool("pointermove", guards._move.as_ref().unchecked_ref(), true);
            for ev in ["pointerdown", "pointerup", "mousedown", "mouseup", "contextmenu"] {
                let _ = win.remove_event_listener_with_callback_and_bool(ev, guards._suppress.as_ref().unchecked_ref(), true);
            }
            let _ = win.remove_event_listener_with_callback_and_bool("click", guards._click.as_ref().unchecked_ref(), true);
        }
    }

    pub(super) fn detach_session_guards(&mut self) {
        if let Some(guards) = self.session_guards.take()
            && let Some((doc, win)) = owner_doc_and_win(&self.mount_root)
        {
            let _ = win.remove_event_listener_with_callback_and_bool("keydown", guards._escape.as_ref().unchecked_ref(), true);
            let _ = win.remove_event_listener_with_callback_and_bool("scroll", guards._reposition.as_ref().unchecked_ref(), true);
            let _ = win.remove_event_listener_with_callback("resize", guards._reposition.as_ref().unchecked_ref());
            let _ = win.remove_event_listener_with_callback("blur", guards._clear_hover.as_ref().unchecked_ref());
            if let Some(de) = doc.document_element() {
                let _ = de.remove_event_listener_with_callback("pointerleave", guards._clear_hover.as_ref().unchecked_ref());
            }
        }
    }

    pub(super) fn teardown_dom(&mut self) {
        self.detach_picker();
        self.detach_session_guards();
        self.cancel_decay_timer();
        self.clear_flashes();
        self.clear_sc_badges();
        self.sc_elements.clear();
        self.hide_box_model();
        self.pinned_el = None;
        self.hovered_el = None;
        self.host.remove();
    }
}
