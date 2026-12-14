//! Zero-serialization CSS emission for directional/safe-area horizontal padding and [`Transform2D`]
//! in [`crate::WebBackend`].

use nativeview_store::{Length, NodeId, NodeStore, RowPatchView};
use nativeview_tables::tables::{
    ContainerRules, Direction, Interaction, Layout, LayoutRef, Responsive, ResponsiveRules,
    StateRules, Transform, Visual,
};
use nativeview_tables::transform::Transform2D;

use crate::css::{canonical_f32, write_calc_px, write_compact_length, write_px};

/// Threshold below which [`nativeview_abi::num::write_f32`] rounds a magnitude to `"0"`
/// (`FRACTION_DIGITS == 3` -> half of `0.001`).
const SUB_MILLIPIXEL: f32 = 0.0005;

/// Composed horizontal `padding-left` declaration driven by non-inheriting `--nv-p*` custom
/// properties and inherited `--nv-rtl`.
pub(crate) const COMPOSED_HPAD_LEFT_DECL: &str = "padding-left:calc(var(--nv-pl,0px) * (1 - var(--nv-pil,0) * var(--nv-rtl,0)) + var(--nv-pr,0px) * var(--nv-pil,0) * var(--nv-rtl,0) + var(--nv-pxl,0px));";

/// Composed horizontal `padding-right` declaration driven by non-inheriting `--nv-p*` custom
/// properties and inherited `--nv-rtl`.
pub(crate) const COMPOSED_HPAD_RIGHT_DECL: &str = "padding-right:calc(var(--nv-pr,0px) * (1 - var(--nv-pil,0) * var(--nv-rtl,0)) + var(--nv-pl,0px) * var(--nv-pil,0) * var(--nv-rtl,0) + var(--nv-pxr,0px));";

/// Emits compact native CSS `transform:` (and optional `transform-origin:`) declarations into `out`.
pub fn write_compact_transform_into(tf: Option<Transform2D>, out: &mut String) {
    if let Some(tf) = tf {
        crate::css::write_transform_decls(&tf, false, out);
    }
}

/// Snaps non-finite, negative, or sub-millipixel (`< 0.0005`, which `write_f32` prints as `"0"`)
/// values to `0.0`.
#[inline]
pub fn snap_non_neg_px(v: f32) -> f32 {
    if v.is_finite() && v >= SUB_MILLIPIXEL {
        v
    } else {
        0.0
    }
}

#[inline]
pub(crate) fn pad_points(len: Length) -> Option<f32> {
    if len.is_auto() {
        Some(0.0)
    } else if len.is_points() {
        Some(snap_non_neg_px(len.value()))
    } else if canonical_f32(len.value()) < SUB_MILLIPIXEL {
        Some(0.0)
    } else {
        None
    }
}

/// Writes `len` as a non-negative CSS `<length-percentage>` with an explicit unit (never bare `0`,
/// safe inside CSS `calc()` and typed `@property` declarations).
#[inline]
pub(crate) fn write_composed_pad_len(len: Length, out: &mut String) {
    if let Some(px) = pad_points(len) {
        write_calc_px(px, out);
    } else {
        write_compact_length(len, out);
    }
}

#[derive(Default)]
struct HpadPatchFlags {
    phys: bool,
    logical_true: bool,
    logical_false: bool,
    hpad: bool,
    dir: bool,
}

impl HpadPatchFlags {
    #[inline]
    fn scan(&mut self, pv: RowPatchView<'_>) {
        if pv.get_prop(Layout::PADDING_PHYS_LEFT).is_some()
            || pv.get_prop(Layout::PADDING_PHYS_RIGHT).is_some()
        {
            self.phys = true;
        }
        match pv.get_prop(Layout::PADDING_INLINE_LOGICAL) {
            Some(true) => self.logical_true = true,
            Some(false) => self.logical_false = true,
            None => {}
        }
        if pv.get_prop(Layout::PADDING_LEFT).is_some()
            || pv.get_prop(Layout::PADDING_RIGHT).is_some()
        {
            self.hpad = true;
        }
        if pv.get_prop(Layout::DIRECTION).is_some() {
            self.dir = true;
        }
    }
}

/// Returns `true` when `id` has conditional rules (`StateRules`, `@media`, `@container`) that
/// interact with `padding_phys_*` or `padding_inline_logical`, so horizontal padding must compose
/// via `--nv-pl`/`--nv-pr`/`--nv-pil`/`--nv-pxl`/`--nv-pxr` custom properties instead of baking
/// final `padding-left`/`padding-right` literals.
///
/// Nodes without conditional rules exit immediately in O(1) without scanning any patches.
pub(crate) fn node_needs_composed_hpad(store: &NodeStore, id: NodeId) -> bool {
    let inter_rules = store
        .try_row::<Interaction>(id)
        .map(|i| i.state_rules())
        .filter(|r| !r.is_none());
    let resp = store.try_row::<Responsive>(id);
    let resp_rules = resp.map(|r| r.rules()).filter(|r| !r.is_none());
    let cq_rules = resp.map(|r| r.container_rules()).filter(|r| !r.is_none());
    if inter_rules.is_none() && resp_rules.is_none() && cq_rules.is_none() {
        return false;
    }

    let mut flags = HpadPatchFlags::default();
    if let Some(rid) = inter_rules
        && let Some(rules) = store.resource::<StateRules>(rid)
    {
        for (_, pv) in rules.iter() {
            flags.scan(pv);
        }
    }
    if let Some(rid) = resp_rules
        && let Some(rules) = store.resource::<ResponsiveRules>(rid)
    {
        for (_, pv) in rules.iter() {
            flags.scan(pv);
        }
    }
    if let Some(rid) = cq_rules
        && let Some(rules) = store.resource::<ContainerRules>(rid)
    {
        for rule in rules.iter_named() {
            flags.scan(rule.patch);
        }
    }

    if flags.phys {
        return true;
    }
    let Some(l) = store.try_row::<Layout>(id) else {
        return flags.logical_true && flags.hpad;
    };
    let has_base_phys =
        snap_non_neg_px(l.padding_phys_left()) > 0.0 || snap_non_neg_px(l.padding_phys_right()) > 0.0;
    let base_logical = l.padding_inline_logical();
    let has_base_hpad =
        pad_points(l.padding_left()) != Some(0.0) || pad_points(l.padding_right()) != Some(0.0);

    (has_base_phys
        && (flags.hpad
            || flags.logical_true
            || flags.logical_false
            || (base_logical && l.direction() != Direction::Inherit && flags.dir)))
        || (base_logical && (flags.hpad || flags.logical_true || flags.logical_false))
        || (flags.logical_true && (has_base_hpad || flags.hpad))
}

#[inline]
fn patch_touches_compositor(pv: RowPatchView<'_>) -> bool {
    pv.get_prop(Visual::OPACITY).is_some()
        || pv.get_prop(Visual::Z_INDEX).is_some()
        || pv.get_prop(Visual::ISOLATION).is_some()
        || pv.get_prop(Transform::TRANSLATE_X).is_some()
        || pv.get_prop(Transform::TRANSLATE_Y).is_some()
        || pv.get_prop(Transform::SCALE_X).is_some()
        || pv.get_prop(Transform::SCALE_Y).is_some()
        || pv.get_prop(Transform::ROTATE_DEG).is_some()
        || pv.get_prop(Transform::ORIGIN_X).is_some()
        || pv.get_prop(Transform::ORIGIN_Y).is_some()
}

/// Returns `true` when `id` has conditional rules (`StateRules`, `@media`, `@container`) that
/// override any compositor property (`opacity`, `z-index`, `isolation`, `transform`,
/// `transform-origin`).
///
/// When `true`, base compositor declarations are emitted inside the structural stylesheet class
/// (`@layer nv-s`) instead of inline `style="..."`, so higher cascade layers (`nv-m`, `nv-cq`,
/// `nv-st0..8` such as `:hover` / `._g:hover` / `@media`) can override them.
///
/// Nodes without conditional rules exit immediately in O(1).
pub(crate) fn node_uses_stylesheet_compositor(store: &NodeStore, id: NodeId) -> bool {
    let inter_rules = store
        .try_row::<Interaction>(id)
        .map(|i| i.state_rules())
        .filter(|r| !r.is_none());
    let resp = store.try_row::<Responsive>(id);
    let resp_rules = resp.map(|r| r.rules()).filter(|r| !r.is_none());
    let cq_rules = resp.map(|r| r.container_rules()).filter(|r| !r.is_none());
    if inter_rules.is_none() && resp_rules.is_none() && cq_rules.is_none() {
        return false;
    }
    if let Some(rid) = inter_rules
        && let Some(rules) = store.resource::<StateRules>(rid)
        && rules.iter().any(|(_, pv)| patch_touches_compositor(pv))
    {
        return true;
    }
    if let Some(rid) = resp_rules
        && let Some(rules) = store.resource::<ResponsiveRules>(rid)
        && rules.iter().any(|(_, pv)| patch_touches_compositor(pv))
    {
        return true;
    }
    if let Some(rid) = cq_rules
        && let Some(rules) = store.resource::<ContainerRules>(rid)
        && rules.iter_named().any(|rule| patch_touches_compositor(rule.patch))
    {
        return true;
    }
    false
}

/// Emits base `--nv-p*` custom properties and composed `padding-left`/`padding-right` `calc()`
/// bindings for a node whose horizontal padding participates in conditional patches.
pub(crate) fn write_composed_base_hpad(l: Option<LayoutRef<'_>>, out: &mut String) {
    if let Some(l) = l {
        if pad_points(l.padding_left()) != Some(0.0) {
            out.push_str("--nv-pl:");
            write_composed_pad_len(l.padding_left(), out);
            out.push(';');
        }
        if pad_points(l.padding_right()) != Some(0.0) {
            out.push_str("--nv-pr:");
            write_composed_pad_len(l.padding_right(), out);
            out.push(';');
        }
        if l.padding_inline_logical() {
            out.push_str("--nv-pil:1;");
        }
        let ex_l = snap_non_neg_px(l.padding_phys_left());
        if ex_l > 0.0 {
            out.push_str("--nv-pxl:");
            write_calc_px(ex_l, out);
            out.push(';');
        }
        let ex_r = snap_non_neg_px(l.padding_phys_right());
        if ex_r > 0.0 {
            out.push_str("--nv-pxr:");
            write_calc_px(ex_r, out);
            out.push(';');
        }
    }
    out.push_str(COMPOSED_HPAD_LEFT_DECL);
    out.push_str(COMPOSED_HPAD_RIGHT_DECL);
}

fn emit_single_pad(prop: &str, len: Length, ex: f32, emit_zero: bool, out: &mut String) {
    if let Some(px) = pad_points(len) {
        let total = snap_non_neg_px(px + ex);
        if total != 0.0 || emit_zero {
            out.push_str(prop);
            write_px(total, out);
            out.push(';');
        }
        return;
    }
    out.push_str(prop);
    if ex >= SUB_MILLIPIXEL {
        out.push_str("calc(");
        write_composed_pad_len(len, out);
        out.push_str(" + ");
        write_calc_px(ex, out);
        out.push_str(");");
    } else {
        write_compact_length(len, out);
        out.push(';');
    }
}

fn emit_dir_calc_pad(
    prop: &str,
    ltr: Length,
    rtl: Length,
    ex: f32,
    emit_zero: bool,
    out: &mut String,
) {
    if ltr == rtl {
        emit_single_pad(prop, ltr, ex, emit_zero, out);
        return;
    }
    if let (Some(ltr_px), Some(rtl_px)) = (pad_points(ltr), pad_points(rtl)) {
        let ltr_v = snap_non_neg_px(ltr_px + ex);
        let rtl_v = snap_non_neg_px(rtl_px + ex);
        let delta = rtl_v - ltr_v;
        if delta.abs() < SUB_MILLIPIXEL {
            if ltr_v != 0.0 || emit_zero {
                out.push_str(prop);
                write_px(ltr_v, out);
                out.push(';');
            }
            return;
        }
        out.push_str(prop);
        out.push_str("calc(");
        if ltr_v < SUB_MILLIPIXEL {
            write_calc_px(delta, out);
        } else {
            write_calc_px(ltr_v, out);
            if delta > 0.0 {
                out.push_str(" + ");
                write_calc_px(delta, out);
            } else {
                out.push_str(" - ");
                write_calc_px(-delta, out);
            }
        }
        out.push_str(" * var(--nv-rtl,0));");
        return;
    }
    let has_ltr = pad_points(ltr) != Some(0.0);
    let has_rtl = pad_points(rtl) != Some(0.0);
    let has_ex = ex >= SUB_MILLIPIXEL;
    if !has_ltr && !has_rtl && !has_ex {
        if emit_zero {
            out.push_str(prop);
            out.push_str("0;");
        }
        return;
    }
    out.push_str(prop);
    out.push_str("calc(");
    let mut need_plus = false;
    if has_ltr {
        write_composed_pad_len(ltr, out);
        out.push_str(" * (1 - var(--nv-rtl,0))");
        need_plus = true;
    }
    if has_rtl {
        if need_plus {
            out.push_str(" + ");
        }
        write_composed_pad_len(rtl, out);
        out.push_str(" * var(--nv-rtl,0)");
        need_plus = true;
    }
    if has_ex {
        if need_plus {
            out.push_str(" + ");
        }
        write_calc_px(ex, out);
    }
    out.push_str(");");
}

/// Emits physical CSS `padding-left` / `padding-right` combining logical inline padding
/// (`pad_left` = start, `pad_right` = end when `logical`) with additive physical
/// `PaddingInsets` (`extra_left`, `extra_right`), honoring inherited RTL via `--nv-rtl` and
/// preserving non-point [`Length`] units (such as `%` and `cq*`) via CSS `calc()`.
pub fn write_directional_padding_css(
    dir: Direction,
    logical: bool,
    pad_left: Length,
    pad_right: Length,
    extra_left: f32,
    extra_right: f32,
    out: &mut String,
) {
    let ex_l = snap_non_neg_px(extra_left);
    let ex_r = snap_non_neg_px(extra_right);
    if !logical {
        emit_single_pad("padding-left:", pad_left, ex_l, false, out);
        emit_single_pad("padding-right:", pad_right, ex_r, false, out);
        return;
    }
    match dir {
        Direction::Ltr => {
            emit_single_pad("padding-left:", pad_left, ex_l, false, out);
            emit_single_pad("padding-right:", pad_right, ex_r, false, out);
        }
        Direction::Rtl => {
            emit_single_pad("padding-left:", pad_right, ex_l, false, out);
            emit_single_pad("padding-right:", pad_left, ex_r, false, out);
        }
        Direction::Inherit => {
            emit_dir_calc_pad("padding-left:", pad_left, pad_right, ex_l, false, out);
            emit_dir_calc_pad("padding-right:", pad_right, pad_left, ex_r, false, out);
        }
    }
}
