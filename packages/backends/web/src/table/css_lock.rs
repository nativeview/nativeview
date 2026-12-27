//! Inline CSS a plugin measures in the browser ([`LiveInlineCss`]) and HiDPI geometry helpers
//! for [`super::WebTableSystem`] leaves declaring [`super::WebTableCaps::INLINE_CSS`].
//!
//! Some declarations depend on live layout, not on the store: when raising a replaced element's
//! physical backing buffer at `dpr > 1` would expand an unconstrained (`auto`) CSS axis, the leaf
//! locks that axis to its logical CSS pixel size (so `ResizeObserver` never enters a feedback
//! growth loop); an `object-view-box` emulation places the image from its measured box. The leaf
//! applies them through CSSOM in the frame it measures them and re-emits them from
//! `write_inline_css`, so the core's inline-style write keeps them: the core owns `style`
//! ([INV:web-plugin-dom-ownership]) and nobody reads it back ([INV:web-no-dom-readback]).

use std::cell::RefCell;
use std::collections::HashMap;

use nativeview_abi::num::write_f32;
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{CalcTable, Layout, LayoutRef, Position};

use crate::ResolvedNodeStyle;
use crate::css::{
    CalcTables, canonical_f32, write_compact_length_with_calc, write_pct, write_px,
};

/// Live CSS property-value pairs keyed by `(system_id, node_id)`.
type InlineDeclMap = HashMap<(u64, NodeId), Vec<(&'static str, String)>>;

/// Per-module table of the live inline declarations of `(system_id, node_id)`.
#[derive(Default)]
pub struct LiveInlineCss {
    decls: RefCell<InlineDeclMap>,
}

impl LiveInlineCss {
    /// Creates an empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `(system, node)` currently holds a declaration of `prop`.
    #[must_use]
    pub fn has(&self, system: u64, node: NodeId, prop: &str) -> bool {
        self.decls.borrow().get(&(system, node)).is_some_and(|d| d.iter().any(|(p, _)| *p == prop))
    }

    /// Records `prop: value` (`None` drops it) for `(system, node)` without touching any element;
    /// returns whether the record changed.
    pub fn record(&self, system: u64, node: NodeId, prop: &'static str, value: Option<&str>) -> bool {
        let mut m = self.decls.borrow_mut();
        let decls = m.entry((system, node)).or_default();
        let pos = decls.iter().position(|(p, _)| *p == prop);
        let changed = match (pos, value) {
            (Some(i), Some(v)) if decls[i].1 == v => false,
            (Some(i), Some(v)) => {
                decls[i].1.clear();
                decls[i].1.push_str(v);
                true
            }
            (None, Some(v)) => {
                decls.push((prop, v.to_owned()));
                true
            }
            (Some(i), None) => {
                decls.remove(i);
                true
            }
            (None, None) => false,
        };
        if decls.is_empty() {
            m.remove(&(system, node));
        }
        changed
    }

    /// Records `prop: value` and applies it to `el` through CSSOM.
    #[cfg(target_arch = "wasm32")]
    pub fn set(&self, system: u64, node: NodeId, el: &web_sys::HtmlElement, prop: &'static str, value: &str) {
        self.record(system, node, prop, Some(value));
        let _ = el.style().set_property(prop, value);
    }

    /// [`Self::set`] of `px` logical CSS pixels.
    #[cfg(target_arch = "wasm32")]
    pub fn set_px(&self, system: u64, node: NodeId, el: &web_sys::HtmlElement, prop: &'static str, px: f64) {
        let mut value = String::with_capacity(16);
        nativeview_abi::num::write_f64(&mut value, px);
        value.push_str("px");
        self.set(system, node, el, prop, &value);
    }

    /// Drops `prop` and removes it from `el` through CSSOM.
    #[cfg(target_arch = "wasm32")]
    pub fn remove(&self, system: u64, node: NodeId, el: &web_sys::HtmlElement, prop: &'static str) {
        self.record(system, node, prop, None);
        let _ = el.style().remove_property(prop);
    }

    /// Drops every declaration of `(system, node)` (its element is gone or no longer tracked).
    pub fn forget(&self, system: u64, node: NodeId) {
        self.decls.borrow_mut().remove(&(system, node));
    }

    /// Drops every declaration of `system`.
    pub fn forget_system(&self, system: u64) {
        self.decls.borrow_mut().retain(|&(s, _), _| s != system);
    }

    /// Appends the declarations of `(system, node)` (`prop:value;`) to `out`.
    pub fn write_css(&self, system: u64, node: NodeId, out: &mut String) {
        for (prop, value) in self.decls.borrow().get(&(system, node)).into_iter().flatten() {
            out.push_str(prop);
            out.push(':');
            out.push_str(value);
            out.push(';');
        }
    }
}

/// Resolves logical CSS pixel dimensions: prefers live positive finite layout bounds
/// (`clientWidth`/`clientHeight`), falling back to explicit `Layout` points, then `300x150`.
#[inline]
#[must_use]
pub fn resolve_logical_size(
    rect_w: f64,
    rect_h: f64,
    explicit_w: Option<f64>,
    explicit_h: Option<f64>,
) -> (f64, f64) {
    let pick = |rect: f64, explicit: Option<f64>, fallback: f64| {
        if rect.is_finite() && rect > 0.0 {
            rect
        } else if let Some(v) = explicit.filter(|v| v.is_finite() && *v > 0.0) {
            v
        } else {
            fallback
        }
    };
    (pick(rect_w, explicit_w, 300.0), pick(rect_h, explicit_h, 150.0))
}

/// Returns `true` when raising a physical backing attribute to `backing` expanded its CSS box
/// past `logical`, proving the axis is CSS `auto` and must lock to `logical`px.
#[inline]
#[must_use]
pub fn auto_axis_needs_css_lock(logical: f64, after_backing_css: f64, backing: u32) -> bool {
    f64::from(backing) > logical + 0.5
        && after_backing_css.is_finite()
        && after_backing_css > logical + 0.5
}

/// Returns `true` when a resize-observer repaint (`!force_all`) should skip a hidden `0x0` box.
#[inline]
#[must_use]
pub fn should_skip_hidden_resize(force_all: bool, css_w: f64, css_h: f64) -> bool {
    !force_all && !(css_w.is_finite() && css_h.is_finite() && css_w > 0.0 && css_h > 0.0)
}

/// Computes DPR-scaled physical backing dimensions clamped to `[1, max_dim]`.
#[inline]
#[must_use]
pub fn compute_backing_size(logical_w: f64, logical_h: f64, dpr: f64, max_dim: u32) -> (u32, u32) {
    (
        ((logical_w * dpr).round() as u32).clamp(1, max_dim),
        ((logical_h * dpr).round() as u32).clamp(1, max_dim),
    )
}

/// Stack-formats a decimal `usize` into `buf` without heap allocation.
#[inline]
pub fn format_usize_ascii(mut v: usize, buf: &mut [u8; 20]) -> &str {
    if v == 0 {
        buf[19] = b'0';
        return core::str::from_utf8(&buf[19..]).unwrap_or("0");
    }
    let mut pos = buf.len();
    while v > 0 {
        pos -= 1;
        buf[pos] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    core::str::from_utf8(&buf[pos..]).unwrap_or("0")
}

/// Returns `(width_stretched, height_stretched)` when `layout` uses `position: absolute | fixed`
/// with opposing insets (`left`+`right` / `top`+`bottom`), non-auto margins, and an `auto` axis
/// size. HTML replaced elements (`<canvas>`) otherwise collapse to their intrinsic `300x150` size
/// under CSS 2.1 §10.3.8 / §10.6.5 instead of stretching across the inset rect like native layout.
#[inline]
#[must_use]
pub fn inset_stretched_axes(layout: LayoutRef<'_>) -> (bool, bool) {
    if !matches!(layout.position(), Position::Absolute | Position::Fixed) {
        return (false, false);
    }
    let w = layout.width().is_auto()
        && !layout.inset_left().is_auto()
        && !layout.inset_right().is_auto()
        && !layout.margin_left().is_auto()
        && !layout.margin_right().is_auto();
    let h = layout.height().is_auto()
        && !layout.inset_top().is_auto()
        && !layout.inset_bottom().is_auto()
        && !layout.margin_top().is_auto()
        && !layout.margin_bottom().is_auto();
    (w, h)
}

fn write_signed_inset_term(len: Length, calc_table: CalcTables<'_>, out: &mut String) -> bool {
    if len.is_auto() || len.is_intrinsic_keyword() {
        return false;
    }
    if len.is_calc() {
        out.push_str(" - ");
        write_compact_length_with_calc(len, calc_table, out);
        return true;
    }
    let v = canonical_f32(len.value());
    if v == 0.0 {
        return false;
    }
    if v < 0.0 {
        out.push_str(" + ");
        let mag = -v;
        if len.is_points() {
            write_px(mag, out);
        } else if len.is_percent() {
            write_pct(mag, out);
        } else if let Some(unit) = len.container_unit() {
            write_f32(out, mag);
            out.push_str(unit.css_suffix());
        } else if let Some(unit) = len.viewport_unit() {
            write_f32(out, mag);
            out.push_str(unit.css_suffix());
        } else {
            return false;
        }
    } else {
        out.push_str(" - ");
        write_compact_length_with_calc(len, calc_table, out);
    }
    true
}

fn write_inset_axis_size_decl(
    prop: &str,
    terms: [Length; 4],
    calc_table: CalcTables<'_>,
    out: &mut String,
) {
    let mut sub = String::new();
    for len in terms {
        write_signed_inset_term(len, calc_table, &mut sub);
    }
    out.push_str(prop);
    if sub.is_empty() {
        out.push_str("100%;");
    } else {
        out.push_str("calc(100%");
        out.push_str(&sub);
        out.push_str(");");
    }
}

/// Emits a `@layer nv-base` sizing rule (`width:100%` / `calc(100% - ...)`, same for `height`)
/// when a replaced `<canvas>` node relies on `position: absolute | fixed` opposing insets with
/// `auto` width/height, matching native Yoga/Taffy layout without overriding higher-layer rules.
pub fn push_replaced_inset_size_rule(
    store: &NodeStore,
    node: NodeId,
    out: &mut ResolvedNodeStyle,
) {
    let Some(l) = store.try_row::<Layout>(node) else {
        return;
    };
    let (stretch_w, stretch_h) = inset_stretched_axes(l);
    if !stretch_w && !stretch_h {
        return;
    }
    let calc_table = CalcTables::single(
        if !nativeview_tables::usage::calc_exprs_used() || l.calc_exprs().is_none() {
            None
        } else {
            store.resource::<CalcTable>(l.calc_exprs())
        },
    );
    let mut decls = String::with_capacity(48);
    if stretch_w {
        write_inset_axis_size_decl(
            "width:",
            [l.inset_left(), l.inset_right(), l.margin_left(), l.margin_right()],
            calc_table,
            &mut decls,
        );
    }
    if stretch_h {
        write_inset_axis_size_decl(
            "height:",
            [l.inset_top(), l.inset_bottom(), l.margin_top(), l.margin_bottom()],
            calc_table,
            &mut decls,
        );
    }
    if !decls.is_empty() {
        out.push_hashed_base_class_rule("nv-rbox-", decls);
    }
}

/// Returns the browser window's `devicePixelRatio` clamped to `[1.0, 4.0]`.
#[cfg(target_arch = "wasm32")]
#[inline]
#[must_use]
pub fn current_clamped_dpr() -> f64 {
    web_sys::window()
        .map(|win| win.device_pixel_ratio())
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(1.0)
        .clamp(1.0, 4.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::ChangeSet;

    fn resolve_rule(edit: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId)) -> Option<String> {
        let mut store = NodeStore::new();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            edit(&mut tx, n);
            tx.commit_into(&mut ChangeSet::default());
            n
        };
        let mut style = ResolvedNodeStyle::default();
        push_replaced_inset_size_rule(&store, node, &mut style);
        style.base_class_rules.pop().map(|(_, decls)| decls.into_owned())
    }

    #[test]
    fn replaced_inset_size_rule_covers_zero_asymmetric_negative_margins_and_opt_outs() {
        assert_eq!(
            resolve_rule(|tx, n| {
                tx.edit::<Layout>(n)
                    .position(Position::Absolute)
                    .inset_top(Length::points(0.0))
                    .inset_right(Length::points(0.0))
                    .inset_bottom(Length::points(0.0))
                    .inset_left(Length::points(0.0));
            })
            .as_deref(),
            Some("width:100%;height:100%;")
        );

        assert_eq!(
            resolve_rule(|tx, n| {
                tx.edit::<Layout>(n)
                    .position(Position::Absolute)
                    .inset_top(Length::points(-12.0))
                    .inset_right(Length::points(8.0))
                    .inset_bottom(Length::points(-12.0))
                    .inset_left(Length::percent(10.0))
                    .margin_left(Length::points(4.0));
            })
            .as_deref(),
            Some("width:calc(100% - 10% - 8px - 4px);height:calc(100% + 12px + 12px);")
        );

        // Explicit width stretches height only; margin:auto opts out so CSS centering still works.
        assert_eq!(
            resolve_rule(|tx, n| {
                tx.edit::<Layout>(n)
                    .position(Position::Fixed)
                    .width(Length::points(200.0))
                    .inset_top(Length::points(0.0))
                    .inset_bottom(Length::points(0.0))
                    .inset_left(Length::points(0.0))
                    .inset_right(Length::points(0.0));
            })
            .as_deref(),
            Some("height:100%;")
        );

        assert_eq!(
            resolve_rule(|tx, n| {
                tx.edit::<Layout>(n)
                    .position(Position::Absolute)
                    .inset_top(Length::points(0.0))
                    .inset_right(Length::points(0.0))
                    .inset_bottom(Length::points(0.0))
                    .inset_left(Length::points(0.0))
                    .margin_left(Length::AUTO)
                    .margin_right(Length::AUTO)
                    .margin_top(Length::AUTO)
                    .margin_bottom(Length::AUTO);
            }),
            None
        );

        assert_eq!(
            resolve_rule(|tx, n| {
                tx.edit::<Layout>(n)
                    .position(Position::Relative)
                    .inset_top(Length::points(0.0))
                    .inset_right(Length::points(0.0))
                    .inset_bottom(Length::points(0.0))
                    .inset_left(Length::points(0.0));
            }),
            None
        );
    }
}
