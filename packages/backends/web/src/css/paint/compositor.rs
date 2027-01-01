//! Compositor (`opacity`, `z-index`, `isolation`, `mix-blend-mode`, `transform`) and
//! interaction (`pointer-events`, `touch-action`, hit-outset vars) CSS emission.

use nativeview_abi::num::{write_i64, write_u64};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    is_translucent_opacity, BlendMode, HitOutset, Interaction, InteractionRef, Isolation,
    PointerCaptureMode, TouchAction, Transform, TransformRef, Visual, VisualRef,
};

use crate::css::patch::Patched;
use crate::css::{write_compact_num, write_decl, Keyword};

#[inline]
pub(super) fn write_visual_compositor_decls(v: VisualRef<'_>, out: &mut String) {
    if is_translucent_opacity(v.opacity()) {
        out.push_str("opacity:");
        write_compact_num(v.opacity().clamp(0.0, 1.0), out);
        out.push(';');
    }
    if let Some(z) = v.z_index() {
        out.push_str("z-index:");
        write_i64(out, i64::from(z));
        out.push(';');
    }
    if v.isolation() == Isolation::Isolate {
        out.push_str("isolation:isolate;");
    }
    let bm = v.mix_blend_mode();
    if !bm.is_normal() {
        out.push_str("mix-blend-mode:");
        out.push_str(blend_mode_css(bm));
        out.push(';');
    }
}

/// CSS kebab-case keywords for `mix-blend-mode` indexed by [`BlendMode`] discriminant (`0..=16`).
const BLEND_MODE_CSS: [&str; 17] = [
    "normal",
    "multiply",
    "screen",
    "overlay",
    "darken",
    "lighten",
    "color-dodge",
    "color-burn",
    "hard-light",
    "soft-light",
    "difference",
    "exclusion",
    "hue",
    "saturation",
    "color",
    "luminosity",
    "plus-lighter",
];

#[inline(always)]
pub(crate) const fn blend_mode_css(mode: BlendMode) -> &'static str {
    BLEND_MODE_CSS[mode as usize]
}

/// Emits compositor-only inline CSS (`opacity`, `z-index`, `isolation`, `transform`) for the 120 Hz
/// fast lane.
pub fn write_compositor_css(store: &NodeStore, id: NodeId, out: &mut String) {
    if let Some(v) = store.try_row::<Visual>(id) {
        write_visual_compositor_decls(v, out);
    }
    if let Some(tf) = store.try_row::<Transform>(id) {
        write_transform_css(tf, out);
    }
}

/// Class of a node with a hit outset: the base layer (`NV_BASE_RESET_CSS`) draws its
/// invisible `::before` hit ring from the `--nv-ho*` sides.
pub(crate) const HIT_OUTSET_CLASS: &str = " nv-ho";

/// Appends the `--nv-hot`/`--nv-hor`/`--nv-hob`/`--nv-hol` CSS custom properties for each present
/// side (shared by base `Interaction` rows and state/`@media`/`@container` patches).
#[inline]
pub(crate) fn write_hit_outset_vars(
    top: Option<u8>,
    right: Option<u8>,
    bottom: Option<u8>,
    left: Option<u8>,
    out: &mut String,
) {
    for (var, side) in [
        ("--nv-hot:", top),
        ("--nv-hor:", right),
        ("--nv-hob:", bottom),
        ("--nv-hol:", left),
    ] {
        if let Some(px) = side {
            out.push_str(var);
            write_u64(out, u64::from(px));
            out.push_str("px;");
        }
    }
}

/// `Interaction` inline CSS shared by the DOM and SSR paths: `pointer-events`, `touch-action`
/// (the browser runs the gesture arena on the Web) and the hit-outset ring sides.
#[inline]
pub fn write_interaction_css(inter: InteractionRef<'_>, out: &mut String) {
    let o = HitOutset::of(inter);
    if !o.is_zero() {
        write_hit_outset_vars(Some(o.top), Some(o.right), Some(o.bottom), Some(o.left), out);
    }
    if let Some(mode) = inter.pointer_events() {
        write_decl("pointer-events:", mode.keyword(), out);
    }
    if let Some(action) = inter.touch_action().css() {
        write_decl("touch-action:", action, out);
    }
}

/// `pointer-events` and `touch-action` of a state / `@media` / `@container` patch.
pub(crate) fn write_patch_pointer_css(inter: &Patched<'_, Interaction>, out: &mut String) {
    if let Some(mode) = inter.written(Interaction::POINTER_EVENTS) {
        write_decl("pointer-events:", mode.map_or("inherit", Keyword::keyword), out);
    }
    if inter.written(Interaction::AUTHORED_TOUCH_ACTION).is_some()
        || inter.written(Interaction::SUPPRESS_TOUCH_ACTION).is_some()
    {
        let action = if inter.effective(Interaction::SUPPRESS_TOUCH_ACTION) {
            TouchAction::NONE
        } else {
            inter.effective(Interaction::AUTHORED_TOUCH_ACTION)
        };
        // A node that captures the pointer has `none` from the base layer when it says nothing.
        let captures = inter.base(Interaction::CAPTURE_MODE) == Some(PointerCaptureMode::OnPrimaryDown);
        write_decl("touch-action:", action.css().unwrap_or(if captures { "none" } else { "auto" }), out);
    }
}

/// Appends CSS `transform` and `transform-origin` declarations for `tf` into `out`.
pub fn write_transform_css(tf: TransformRef<'_>, out: &mut String) {
    let tf = nativeview_tables::transform::Transform2D::from_ref(tf);
    crate::css::write_transform_decls(&tf, false, out);
}
