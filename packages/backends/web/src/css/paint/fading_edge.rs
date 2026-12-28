//! Shared fading-edge rule inspection, scroll-timeline fallback math (Firefox / Safari < 26),
//! overlay-scrollbar edge proximity detection, and mask-layer formatting.

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::tables::{Overflow, Responsive, Scroll, ScrollAxes, Scrollbars, Visual};

const SOLID: &str = "linear-gradient(#000 0 0)";
const H_GRAD_DIR: &str = "calc(90deg + var(--nv-rtl,0) * 180deg)";

/// Edge-hover margin (CSS px) within which moving the pointer activates an overlay scrollbar
/// mask exemption on macOS/iOS hosts when `Scrollbars::Auto` is active.
pub const OVERLAY_SCROLLBAR_HOVER_ZONE_PX: f32 = 16.0;

fn write_fade_grad(dir: &str, s: &str, e: &str, buf: &mut String) {
    buf.push_str("linear-gradient(");
    buf.push_str(dir);
    buf.push_str(",rgb(0 0 0 / var(");
    buf.push_str(s);
    buf.push_str(
        ",1)) 0,#000 min(var(--nv-fe,0px),50%),#000 calc(100% - min(var(--nv-fe,0px),50%)),rgb(0 0 0 / var(",
    );
    buf.push_str(e);
    buf.push_str(",1)) 100%)");
}

/// Appends the fading-edge `mask-image` layer list into `out`, returning the number of layers.
pub(crate) fn write_fade_layers(axes: ScrollAxes, clear_scrollbars: bool, out: &mut String) -> usize {
    match (axes, clear_scrollbars) {
        (ScrollAxes::Vertical, false) => {
            write_fade_grad("to bottom", "--nv-ft", "--nv-fb", out);
            1
        }
        (ScrollAxes::Horizontal, false) => {
            write_fade_grad(H_GRAD_DIR, "--nv-fl", "--nv-fr", out);
            1
        }
        (ScrollAxes::Both, false) => {
            write_fade_grad("to bottom", "--nv-ft", "--nv-fb", out);
            out.push(',');
            write_fade_grad(H_GRAD_DIR, "--nv-fl", "--nv-fr", out);
            2
        }
        (ScrollAxes::Vertical, true) => {
            write_fade_grad("to bottom", "--nv-ft", "--nv-fb", out);
            for _ in 0..3 {
                out.push(',');
                out.push_str(SOLID);
            }
            4
        }
        (ScrollAxes::Horizontal, true) => {
            write_fade_grad(H_GRAD_DIR, "--nv-fl", "--nv-fr", out);
            for _ in 0..3 {
                out.push(',');
                out.push_str(SOLID);
            }
            4
        }
        (ScrollAxes::Both, true) => {
            for _ in 0..4 {
                out.push_str(SOLID);
                out.push(',');
            }
            write_fade_grad("to bottom", "--nv-ft", "--nv-fb", out);
            out.push(',');
            write_fade_grad(H_GRAD_DIR, "--nv-fl", "--nv-fr", out);
            6
        }
        (ScrollAxes::None, _) => 0,
    }
}

/// Per-property fading-edge mask tails shared by CSS stylesheet composition (`scroll.rs`) and
/// Fast Path 2 WASM cutout composition (`wasm/box_shape/cutout.rs`).
pub(crate) struct FadeMaskTails {
    pub(crate) clip: &'static str,
    pub(crate) pos: &'static str,
    pub(crate) size: &'static str,
    pub(crate) comp: Option<(&'static str, &'static str)>,
}

pub(crate) fn fade_mask_tails(axes: ScrollAxes, clear_scrollbars: bool) -> Option<FadeMaskTails> {
    let clip = match (axes, clear_scrollbars) {
        (ScrollAxes::Vertical | ScrollAxes::Horizontal, false) => "padding-box",
        (ScrollAxes::Both, false) => "padding-box,padding-box",
        (ScrollAxes::Vertical | ScrollAxes::Horizontal, true) => {
            "padding-box,padding-box,border-box,padding-box"
        }
        (ScrollAxes::Both, true) => {
            "padding-box,padding-box,border-box,padding-box,padding-box,padding-box"
        }
        (ScrollAxes::None, _) => return None,
    };
    let pos = match (axes, clear_scrollbars) {
        (ScrollAxes::Vertical | ScrollAxes::Horizontal, false) => "0 0",
        (ScrollAxes::Both, false) => "0 0,0 0",
        (ScrollAxes::Vertical, true) => "0 0,calc((1 - var(--nv-rtl,0)) * 100%) 0,0 0,0 0",
        (ScrollAxes::Horizontal, true) => "0 0,0 100%,0 0,0 0",
        (ScrollAxes::Both, true) => "calc((1 - var(--nv-rtl,0)) * 100%) 0,0 100%,0 0,0 0,0 0,0 0",
        (ScrollAxes::None, _) => return None,
    };
    let size = match (axes, clear_scrollbars) {
        (ScrollAxes::Vertical | ScrollAxes::Horizontal, false) => "100% 100%",
        (ScrollAxes::Both, false) => "100% 100%,100% 100%",
        (ScrollAxes::Vertical, true) => "100% 100%,var(--nv-sb-inline,0px) 100%,100% 100%,100% 100%",
        (ScrollAxes::Horizontal, true) => "100% 100%,100% var(--nv-sb-block,0px),100% 100%,100% 100%",
        (ScrollAxes::Both, true) => {
            "var(--nv-sb-inline,0px) 100%,100% var(--nv-sb-block,0px),100% 100%,100% 100%,100% 100%,100% 100%"
        }
        (ScrollAxes::None, _) => return None,
    };
    let comp = match (axes, clear_scrollbars) {
        (ScrollAxes::Vertical | ScrollAxes::Horizontal, false) => None,
        (ScrollAxes::Both, false) => Some(("intersect", "source-in")),
        (ScrollAxes::Vertical | ScrollAxes::Horizontal, true) => {
            Some(("add,add,subtract", "source-over,source-over,source-out"))
        }
        (ScrollAxes::Both, true) => Some((
            "add,add,subtract,subtract,intersect",
            "source-over,source-over,source-out,source-out,source-in",
        )),
        (ScrollAxes::None, _) => None,
    };
    Some(FadeMaskTails { clip, pos, size, comp })
}

/// Result of inspecting a node's `Responsive::style_rules` for scroll fading-edge behavior.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StyleRuleFadeInfo {
    pub(crate) has_fade_rule: bool,
    pub(crate) rule_sx: bool,
    pub(crate) rule_sy: bool,
    pub(crate) has_always_scrollbars: bool,
    pub(crate) has_auto_scrollbars: bool,
}

/// Inspects `style_rules_of(store, id)` once without allocations.
pub(crate) fn style_rules_fading_edge_info(store: &NodeStore, id: NodeId) -> StyleRuleFadeInfo {
    let mut info = StyleRuleFadeInfo::default();
    if !nativeview_tables::usage::style_rules_used() || !store.has::<Responsive>(id) {
        return info;
    }
    let Some(rules) = style_rules_of(store, id) else {
        return info;
    };
    for rv in rules.iter() {
        if let Some(len) = rv.patch.get_prop(Scroll::FADING_EDGE_LENGTH)
            && len.is_finite()
            && len > 0.0
        {
            info.has_fade_rule = true;
        }
        if let Some(axes) = rv.patch.get_prop(Scroll::AXES) {
            info.rule_sx |= matches!(axes, ScrollAxes::Horizontal | ScrollAxes::Both);
            info.rule_sy |= matches!(axes, ScrollAxes::Vertical | ScrollAxes::Both);
        }
        if let Some(ox) = rv.patch.get_prop(Visual::OVERFLOW_X)
            && matches!(ox, Overflow::Auto | Overflow::Scroll)
        {
            info.rule_sx = true;
        }
        if let Some(oy) = rv.patch.get_prop(Visual::OVERFLOW_Y)
            && matches!(oy, Overflow::Auto | Overflow::Scroll)
        {
            info.rule_sy = true;
        }
        if let Some(sb) = rv.patch.get_prop(Scroll::SCROLLBARS) {
            if sb == Scrollbars::Always {
                info.has_always_scrollbars = true;
            } else if sb == Scrollbars::Auto {
                info.has_auto_scrollbars = true;
            }
        }
    }
    info
}

/// Exact fading-edge scroll axes `(fex, fey)` that need `.nv-fex` / `.nv-fey` scroll timelines
/// (or the non-scroll-timeline JS fallback), plus whether any active/conditional rule uses
/// `Scrollbars::Always` (`.nv-sba`) or non-`Never` scrollbars.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct NodeFadingEdgePlan {
    pub(crate) fex: bool,
    pub(crate) fey: bool,
    pub(crate) has_fade_rule: bool,
    pub(crate) always_scrollbars: bool,
    pub(crate) auto_scrollbars: bool,
}

#[cfg(target_arch = "wasm32")]
impl NodeFadingEdgePlan {
    #[inline]
    pub(crate) const fn any_fade(self) -> bool {
        self.fex || self.fey
    }
}

pub(crate) fn node_fading_edge_plan(store: &NodeStore, id: NodeId) -> NodeFadingEdgePlan {
    let sc = nativeview_tables::usage::scroll_used()
        .then(|| store.try_row::<Scroll>(id))
        .flatten();
    let base_fade = sc.is_some_and(|s| s.fading_edge_length().is_finite() && s.fading_edge_length() > 0.0);
    let rule_info = style_rules_fading_edge_info(store, id);
    if !base_fade && !rule_info.has_fade_rule {
        return NodeFadingEdgePlan::default();
    }
    let mut sx = rule_info.rule_sx;
    let mut sy = rule_info.rule_sy;
    if let Some(s) = sc {
        sx |= matches!(s.axes(), ScrollAxes::Horizontal | ScrollAxes::Both);
        sy |= matches!(s.axes(), ScrollAxes::Vertical | ScrollAxes::Both);
    }
    if let Some(v) = store.try_row::<Visual>(id) {
        sx |= matches!(v.overflow_x(), Overflow::Auto | Overflow::Scroll);
        sy |= matches!(v.overflow_y(), Overflow::Auto | Overflow::Scroll);
    }
    if !sx && !sy {
        return NodeFadingEdgePlan::default();
    }
    let base_bars = sc.map_or(Scrollbars::Auto, |s| s.scrollbars());
    NodeFadingEdgePlan {
        fex: sx,
        fey: sy,
        has_fade_rule: rule_info.has_fade_rule,
        always_scrollbars: base_bars == Scrollbars::Always || rule_info.has_always_scrollbars,
        auto_scrollbars: base_bars == Scrollbars::Auto || rule_info.has_auto_scrollbars,
    }
}

/// Computes `(start_alpha, end_alpha)` in `[0.0, 1.0]` for the JS scroll-timeline fallback
/// (Firefox stable / Safari < 26), matching Chrome's pixel-bounded
/// `animation-range: 0px var(--nv-fe), calc(100% - var(--nv-fe)) 100%` ramp across LTR and RTL.
///
/// - `1.0` = crisp (opaque at the edge); `0.0` = fully faded to transparent at the edge.
/// - For horizontal RTL (`is_rtl = true`), `scroll_pos <= 0.0` (`0.0` = physical right start edge,
///   `-max_scroll` = physical left end edge), matching Chrome/Firefox/Safari `scrollLeft` sign and
///   the CSS `calc(90deg + var(--nv-rtl,0) * 180deg)` gradient direction (`--nv-fl` = logical start
///   = physical right, `--nv-fr` = logical end = physical left).
#[must_use]
pub fn compute_fading_edge_alphas(
    scroll_pos: f32,
    scroll_extent: f32,
    client_extent: f32,
    fade_len: f32,
    is_rtl: bool,
) -> (f32, f32) {
    if !scroll_pos.is_finite()
        || !scroll_extent.is_finite()
        || !client_extent.is_finite()
        || !fade_len.is_finite()
        || fade_len <= 0.0
    {
        return (1.0, 1.0);
    }
    let max_scroll = (scroll_extent - client_extent).max(0.0);
    if max_scroll <= 0.5 {
        return (1.0, 1.0);
    }
    let dist_start = if is_rtl {
        (-scroll_pos).clamp(0.0, max_scroll)
    } else {
        scroll_pos.clamp(0.0, max_scroll)
    };
    let dist_end = (max_scroll - dist_start).max(0.0);
    let start_alpha = (1.0 - dist_start / fade_len).clamp(0.0, 1.0);
    let end_alpha = (1.0 - dist_end / fade_len).clamp(0.0, 1.0);
    (start_alpha, end_alpha)
}

/// Returns `(near_inline_vbar, near_block_hbar)` indicating whether local pointer coordinates
/// `(local_x, local_y)` inside a container of size `(client_w, client_h)` are within
/// [`OVERLAY_SCROLLBAR_HOVER_ZONE_PX`] of the trailing vertical scrollbar edge (right in LTR, left
/// in RTL) or bottom horizontal scrollbar edge.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn pointer_near_scrollbar_edge(
    local_x: f32,
    local_y: f32,
    client_w: f32,
    client_h: f32,
    overflow_y: bool,
    overflow_x: bool,
    is_rtl: bool,
) -> (bool, bool) {
    if !local_x.is_finite()
        || !local_y.is_finite()
        || client_w <= 0.0
        || client_h <= 0.0
        || local_x < 0.0
        || local_y < 0.0
        || local_x > client_w
        || local_y > client_h
    {
        return (false, false);
    }
    let zone = OVERLAY_SCROLLBAR_HOVER_ZONE_PX;
    let near_v = overflow_y
        && if is_rtl {
            local_x <= zone
        } else {
            local_x >= (client_w - zone).max(0.0)
        };
    let near_h = overflow_x && local_y >= (client_h - zone).max(0.0);
    (near_v, near_h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, RowPatch};
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::tables::register_core_tables;
    use nativeview_tables::{RulePredicate, StyleRule, StyleRules};

    #[test]
    fn scrollbar_never_base_with_both_auto_and_always_rules_tracks_both_flags() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Scroll>(n)
            .axes(ScrollAxes::Vertical)
            .scrollbars(Scrollbars::Never)
            .fading_edge_length(20.0);
        let mut p_auto = RowPatch::new();
        p_auto.set(Scroll::SCROLLBARS, Scrollbars::Auto);
        let mut p_always = RowPatch::new();
        p_always.set(Scroll::SCROLLBARS, Scrollbars::Always);
        let rules = StyleRules(
            vec![
                StyleRule::new(RulePredicate::media(MediaQuery::min_width(640)), p_auto),
                StyleRule::new(RulePredicate::media(MediaQuery::min_width(1024)), p_always),
            ]
            .into(),
        );
        tx.edit::<Responsive>(n).style_rules(Some(&rules));
        tx.commit_into(&mut changes);

        let plan = node_fading_edge_plan(&store, n);
        assert!(plan.fey && !plan.fex);
        assert!(plan.always_scrollbars);
        assert!(plan.auto_scrollbars);
    }
}
