//! Style-cascade candidate collection and row-level patching helpers for [`super::overrides`].
//!
//! Visits `StyleCascade` (`base -> @media -> @container -> StateRules`, `[INV:single-style-cascade]`)
//! in O(styled nodes) with zero steady-state allocations, then layers [`ScenePublishOverrides`]
//! (animated motion overrides) on top.

use nativeview_abi::NodeId;
use nativeview_engine::{
    NodePublishOverride, OVERRIDE_BACKGROUND, OVERRIDE_BORDER_COLOR, OVERRIDE_BORDER_RADIUS,
    OVERRIDE_MIX_BLEND_MODE, OVERRIDE_OPACITY, OVERRIDE_PERSPECTIVE, OVERRIDE_RESOURCES,
    OVERRIDE_RES_BORDER_SHAPE, OVERRIDE_RES_BOX_BORDERS, OVERRIDE_ROTATE_DEG, OVERRIDE_ROTATE_X,
    OVERRIDE_ROTATE_Y, OVERRIDE_SCALE_X, OVERRIDE_SCALE_Y, OVERRIDE_SKEW_X, OVERRIDE_SKEW_Y,
    OVERRIDE_TRANSFORM, OVERRIDE_TRANSLATE_X, OVERRIDE_TRANSLATE_Y, OVERRIDE_TRANSLATE_Z,
};
use nativeview_layout::{DynLayoutEngine, LaidOutScene, StyleCascade};
use nativeview_store::{prop_written, FlatResource, NodeStore, NvTable, Rgba};
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::shape::BoxShapeRes;
use nativeview_tables::tables::{
    BoxBorders, CornerRadiusMode, CornerShapeKind, Transform, Typography, Visual,
};

use super::override_resources::OverrideResources;
use super::shadow::{patch_row_prop, EpochStamp};

pub(super) const MASK_VISUAL: u8 = 1 << 0;
pub(super) const MASK_TRANSFORM: u8 = 1 << 1;
pub(super) const MASK_TYPOGRAPHY: u8 = 1 << 2;
pub(super) const MASK_LAYOUT: u8 = 1 << 3;

const PUBLISH_SUMMARY_MASK: RuleSummaryMask = RuleSummaryMask::from_bits_truncate(
    RuleSummaryMask::AFFECTS_VISUAL.bits()
        | RuleSummaryMask::AFFECTS_TRANSFORM.bits()
        | RuleSummaryMask::AFFECTS_TYPOGRAPHY.bits(),
);

/// Returns `true` when `id`'s base `Visual` row requires publish-time resource synthesis
/// (non-default `corner_shape`, RTL logical corners, or semantic-slot `BoxBorders`).
#[inline]
pub(super) fn visual_needs_base_synthesis(
    store: &NodeStore,
    has_tokens: bool,
    id: NodeId,
) -> bool {
    let Some(v) = store.try_row::<Visual>(id) else {
        return false;
    };
    if v.corner_shape() != CornerShapeKind::Round
        || v.corners_logical()
        || v.corner_radius_mode() == CornerRadiusMode::Concentric
    {
        return true;
    }
    if has_tokens
        && !v.box_borders().is_none()
        && store
            .resource::<BoxBorders>(v.box_borders())
            .is_some_and(|b| b.has_any_semantic_binding())
    {
        return true;
    }
    false
}

/// Computes the `{MASK_VISUAL, MASK_TRANSFORM, MASK_TYPOGRAPHY}` override bitmask for one live
/// node across store-native semantic color bindings, base `Visual` synthesis, parent `divide-*`,
/// and `StyleCascade`. Zero allocations.
#[inline]
pub(super) fn node_cascade_mask(
    store: &NodeStore,
    cascade: StyleCascade<'_, DynLayoutEngine>,
    has_tokens: bool,
    id: NodeId,
) -> u8 {
    let mut mask = 0u8;
    if visual_needs_base_synthesis(store, has_tokens, id) {
        mask |= MASK_VISUAL;
    }
    if has_tokens
        && let Some(bindings) = store.semantic_color_bindings(id)
        && let Some(palette) = store.resolve_node_palette(id)
    {
        if bindings.background.resolve(&palette.colors).is_some()
            || bindings.border_color.resolve(&palette.colors).is_some()
            || bindings.outline_color.resolve(&palette.colors).is_some()
        {
            mask |= MASK_VISUAL;
        }
        if bindings.text_color.resolve(&palette.colors).is_some() {
            mask |= MASK_TYPOGRAPHY;
        }
    }
    let has_own = style_rules_of(store, id).is_some_and(|r| r.has_any(PUBLISH_SUMMARY_MASK));
    let has_parent_divide = store
        .parent(id)
        .filter(|&p| p != id)
        .and_then(|p| style_rules_of(store, p))
        .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_CHILD_DIVIDE));
    if has_own || has_parent_divide {
        cascade.visit(store, id, |_, pv| {
            if pv.has_table::<Visual>() {
                mask |= MASK_VISUAL;
            }
            if pv.has_table::<Transform>() {
                mask |= MASK_TRANSFORM;
            }
            if pv.has_table::<Typography>() {
                mask |= MASK_TYPOGRAPHY;
            }
        });
    }
    mask
}

/// Collects deduplicated live candidate nodes from `Responsive::style_rules` (using `summary_mask`
/// O(1) skip) and store-native `TokenTable` semantic color bindings, probing each once through
/// `TokenTable` + `cascade.visit` to record which of `{Visual, Transform, Typography}` are actively
/// overridden. Zero allocations once `candidates` / `cascade_nodes` / `stamp` are warm.
#[allow(clippy::too_many_arguments)]
pub(super) fn collect_cascade_nodes(
    store: &NodeStore,
    scene: &LaidOutScene<DynLayoutEngine>,
    resp_owners: &[NodeId],
    stamp: &mut EpochStamp,
    candidates: &mut Vec<NodeId>,
    cascade_nodes: &mut Vec<(NodeId, u8)>,
) -> u8 {
    candidates.clear();
    cascade_nodes.clear();
    let has_tokens = store.tokens().has_any_palette();
    let has_token_bindings = has_tokens && store.tokens().has_bindings();

    let cap = store.capacity();
    let cur_epoch = stamp.advance(cap);

    if has_token_bindings {
        for (id, bindings) in store.tokens().iter_bindings() {
            let idx = id.index();
            if idx >= cap || stamp[idx] == cur_epoch || bindings.is_empty() || !store.is_live(id) {
                continue;
            }
            stamp[idx] = cur_epoch;
            candidates.push(id);
        }
    }

    for &id in resp_owners {
        let idx = id.index();
        if idx >= cap || !store.is_live(id) {
            continue;
        }
        if let Some(rules) = style_rules_of(store, id) {
            if stamp[idx] != cur_epoch && rules.has_any(PUBLISH_SUMMARY_MASK) {
                stamp[idx] = cur_epoch;
                candidates.push(id);
            }
            if rules.has_any(RuleSummaryMask::HAS_CHILD_DIVIDE) {
                for &child in store.children(id) {
                    let cidx = child.index();
                    if cidx < cap && stamp[cidx] != cur_epoch && store.is_live(child) {
                        stamp[cidx] = cur_epoch;
                        candidates.push(child);
                    }
                }
            }
        }
    }

    // Collect any live Visual rows requiring base resource synthesis (`corner_shape != Round`,
    // `corners_logical`, or `BoxBorders` with semantic slots when a palette is active).
    for i in 0..cap {
        if stamp[i] == cur_epoch {
            continue;
        }
        let Some(id) = store.id_at(i) else { continue };
        if visual_needs_base_synthesis(store, has_tokens, id) {
            stamp[i] = cur_epoch;
            candidates.push(id);
        }
    }

    if candidates.is_empty() {
        return 0;
    }

    let cascade = scene.style_cascade();
    let mut any_mask = 0u8;
    for &id in candidates.iter() {
        let mask = node_cascade_mask(store, cascade, has_tokens, id);
        if mask != 0 {
            cascade_nodes.push((id, mask));
            any_mask |= mask;
        }
    }
    any_mask
}

/// Applies all matching `StyleCascade` `Visual` patches in exact `base -> @media -> @container ->
/// StateRules` order onto `row`, and synthesizes any dynamically composed `RectShape`
/// (`Visual::border_shape`) or merged/palette-resolved `BoxBorders` (`Visual::box_borders`) into
/// `override_resources` with zero warm heap allocations.
#[inline]
pub(super) fn apply_cascade_visual_row(
    cascade: StyleCascade<'_, DynLayoutEngine>,
    store: &NodeStore,
    id: NodeId,
    row: &mut [u32],
    override_resources: &mut OverrideResources,
) {
    const VIS_WORDS: usize = Visual::DESC.words();
    let bg_fill_word = Visual::BACKGROUND_FILL.word() as usize;
    let palette = store.resolve_node_palette(id).map(|p| &p.colors);
    if let Some(bindings) = store.semantic_color_bindings(id)
        && let Some(colors) = palette
    {
        if let Some(bg) = bindings.background.resolve(colors) {
            patch_row_prop(row, Visual::BACKGROUND, Rgba::from(bg));
            row[bg_fill_word] = 0;
        }
        if let Some(bc) = bindings.border_color.resolve(colors) {
            patch_row_prop(row, Visual::BORDER_COLOR, Rgba::from(bc));
        }
        if let Some(oc) = bindings.outline_color.resolve(colors) {
            patch_row_prop(row, Visual::OUTLINE_COLOR, Rgba::from(oc));
        }
    }
    let mut saw_box_borders_patch = false;
    let mut saw_border_shorthand_patch = false;
    cascade.visit(store, id, |_, pv| {
        let mut written = [0u32; VIS_WORDS];
        if pv.apply_table_with_mask_and_palette::<Visual>(palette, row, &mut written) {
            if pv.get_res_id(Visual::BACKGROUND_FILL).is_none()
                && prop_written(&written, Visual::BACKGROUND)
            {
                row[bg_fill_word] = 0;
            }
            if pv.get_res_id(Visual::BOX_BORDERS).is_some() {
                saw_box_borders_patch = true;
            }
            if prop_written(&written, Visual::BORDER_WIDTH)
                || prop_written(&written, Visual::BORDER_COLOR)
                || prop_written(&written, Visual::BORDER_STYLE)
            {
                saw_border_shorthand_patch = true;
            }
        }
    });

    // Dynamic `RectShape` composition (`corner_shape` + `border_radius` + `corners_logical` + `border_shape`):
    // publish synthesized `nv.res.box_shape` into `Visual::border_shape` so all 9 native hosts get
    // composable corner shapes and RTL logical corners with zero extra host code.
    if let Some(rect) = cascade.effective_composed_rect_shape(store, id) {
        let words = rect.to_words();
        if words.len > 0 {
            let rid = override_resources.publish_cascade(
                id,
                OVERRIDE_RES_BORDER_SHAPE,
                BoxShapeRes::KIND,
                words.as_slice(),
            );
            if !rid.is_none() {
                row[Visual::BORDER_SHAPE.word() as usize] = rid.0;
            }
        } else {
            override_resources.remove_cascade(id, OVERRIDE_RES_BORDER_SHAPE);
        }
    } else {
        override_resources.remove_cascade(id, OVERRIDE_RES_BORDER_SHAPE);
    }

    // Dynamic `BoxBorders` merge + palette resolution: publish concrete RGBA `nv.res.box_borders`
    // whenever `BoxBorders` was merged across rules/parent-divide or resolved against a palette.
    let base_bb_id = store.try_row::<Visual>(id).map_or(nativeview_store::ResourceId::NONE, |v| v.box_borders());
    let base_has_sem = palette.is_some()
        && !base_bb_id.is_none()
        && store
            .resource::<BoxBorders>(base_bb_id)
            .is_some_and(|b| b.has_any_semantic_binding());
    let needs_bb_synth = saw_box_borders_patch || (saw_border_shorthand_patch && !base_bb_id.is_none()) || base_has_sem;
    if needs_bb_synth {
        if let Some(mut bb) = cascade.effective_box_borders(store, id) {
            if let Some(colors) = palette {
                bb.resolve_palette(colors, true);
            }
            let (buf, len) = bb.to_words_buf();
            if len > 0 {
                let rid = override_resources.publish_cascade(
                    id,
                    OVERRIDE_RES_BOX_BORDERS,
                    BoxBorders::KIND,
                    &buf[..len],
                );
                if !rid.is_none() {
                    row[Visual::BOX_BORDERS.word() as usize] = rid.0;
                }
            } else {
                row[Visual::BOX_BORDERS.word() as usize] = 0;
                override_resources.remove_cascade(id, OVERRIDE_RES_BOX_BORDERS);
            }
        } else {
            row[Visual::BOX_BORDERS.word() as usize] = 0;
            override_resources.remove_cascade(id, OVERRIDE_RES_BOX_BORDERS);
        }
    } else {
        override_resources.remove_cascade(id, OVERRIDE_RES_BOX_BORDERS);
    }
}

/// Applies all matching `StyleCascade` `Transform` patches in exact cascade order onto `row`.
#[inline]
pub(super) fn apply_cascade_transform_row(
    cascade: StyleCascade<'_, DynLayoutEngine>,
    store: &NodeStore,
    id: NodeId,
    row: &mut [u32],
) {
    cascade.visit(store, id, |_, pv| {
        pv.apply_table::<Transform>(row);
    });
}

/// Applies all matching `StyleCascade` `Typography` patches in exact cascade order onto `row`.
/// `RowPatch` encodes word-0 `__explicit` bits for inherited tables automatically.
#[inline]
pub(super) fn apply_cascade_typography_row(
    cascade: StyleCascade<'_, DynLayoutEngine>,
    store: &NodeStore,
    id: NodeId,
    row: &mut [u32],
) {
    let palette = store.resolve_node_palette(id).map(|p| &p.colors);
    if let Some(bindings) = store.semantic_color_bindings(id)
        && let Some(colors) = palette
        && let Some(tc) = bindings.text_color.resolve(colors)
    {
        patch_row_prop(row, Typography::COLOR, Rgba::from(tc));
    }
    cascade.visit(store, id, |_, pv| {
        pv.apply_table_with_palette::<Typography>(palette, row);
    });
}

/// Layers a motion [`NodePublishOverride`]'s `Visual` fields on top of base + cascade `row`.
#[inline]
pub(super) fn patch_visual_motion(row: &mut [u32], entry: &NodePublishOverride) {
    if (entry.mask & OVERRIDE_BACKGROUND) != 0 {
        patch_row_prop(row, Visual::BACKGROUND, Rgba::from(entry.background));
        row[Visual::BACKGROUND_FILL.word() as usize] = 0;
    }
    if (entry.mask & OVERRIDE_BORDER_COLOR) != 0 {
        patch_row_prop(row, Visual::BORDER_COLOR, Rgba::from(entry.border_color));
    }
    if (entry.mask & OVERRIDE_BORDER_RADIUS) != 0 {
        patch_row_prop(row, Visual::BORDER_RADIUS, entry.border_radius.max(0.0));
    }
    if (entry.mask & OVERRIDE_OPACITY) != 0 {
        patch_row_prop(row, Visual::OPACITY, entry.opacity.clamp(0.0, 1.0));
    }
    if (entry.mask & OVERRIDE_MIX_BLEND_MODE) != 0 {
        patch_row_prop(row, Visual::MIX_BLEND_MODE, entry.mix_blend_mode);
    }
    if (entry.mask & OVERRIDE_RESOURCES) != 0 {
        for (field, id) in [
            Visual::BORDER_SHAPE.word(),
            Visual::FILTER.word(),
            Visual::BACKDROP_FILTER.word(),
            Visual::BOX_BORDERS.word(),
            Visual::MASK_IMAGE.word(),
        ]
        .into_iter()
        .zip(entry.resources)
        {
            if !id.is_none() {
                row[field as usize] = id.0;
            }
        }
    }
}

/// Layers a motion [`NodePublishOverride`]'s `Transform` fields on top of base + cascade `row`.
///
/// When [`OVERRIDE_TRANSFORM`] is set, all 7 transform channels are replaced (full-transform
/// transitions / exit holds). Otherwise only the channels flagged by `OVERRIDE_TRANSLATE_X..`
/// `OVERRIDE_ROTATE_DEG` are patched so post-cascade `:hover` / `@media` / `@container` and
/// authored channels on other axes stay intact.
#[inline]
pub(super) fn patch_transform_motion(row: &mut [u32], entry: &NodePublishOverride) {
    let tf = entry.transform;
    let m = entry.mask;
    if (m & OVERRIDE_TRANSFORM) != 0 {
        patch_row_prop(row, Transform::TRANSLATE_X, tf.translate_x);
        patch_row_prop(row, Transform::TRANSLATE_Y, tf.translate_y);
        patch_row_prop(row, Transform::SCALE_X, tf.scale_x);
        patch_row_prop(row, Transform::SCALE_Y, tf.scale_y);
        patch_row_prop(row, Transform::ROTATE_DEG, tf.rotate_deg);
        patch_row_prop(row, Transform::ORIGIN_X, tf.origin_x);
        patch_row_prop(row, Transform::ORIGIN_Y, tf.origin_y);
        patch_row_prop(row, Transform::ROTATE_X, tf.rotate_x);
        patch_row_prop(row, Transform::ROTATE_Y, tf.rotate_y);
        patch_row_prop(row, Transform::TRANSLATE_Z, tf.translate_z);
        patch_row_prop(row, Transform::PERSPECTIVE, tf.perspective);
        patch_row_prop(row, Transform::PERSPECTIVE_ORIGIN_X, tf.perspective_origin_x);
        patch_row_prop(row, Transform::PERSPECTIVE_ORIGIN_Y, tf.perspective_origin_y);
        patch_row_prop(row, Transform::TRANSFORM_STYLE, tf.transform_style);
        patch_row_prop(row, Transform::BACKFACE_VISIBILITY, tf.backface_visibility);
        patch_row_prop(row, Transform::SKEW_X, tf.skew_x);
        patch_row_prop(row, Transform::SKEW_Y, tf.skew_y);
    } else {
        if (m & OVERRIDE_TRANSLATE_X) != 0 {
            patch_row_prop(row, Transform::TRANSLATE_X, tf.translate_x);
        }
        if (m & OVERRIDE_TRANSLATE_Y) != 0 {
            patch_row_prop(row, Transform::TRANSLATE_Y, tf.translate_y);
        }
        if (m & OVERRIDE_SCALE_X) != 0 {
            patch_row_prop(row, Transform::SCALE_X, tf.scale_x);
        }
        if (m & OVERRIDE_SCALE_Y) != 0 {
            patch_row_prop(row, Transform::SCALE_Y, tf.scale_y);
        }
        if (m & OVERRIDE_ROTATE_DEG) != 0 {
            patch_row_prop(row, Transform::ROTATE_DEG, tf.rotate_deg);
        }
        if (m & OVERRIDE_ROTATE_X) != 0 {
            patch_row_prop(row, Transform::ROTATE_X, tf.rotate_x);
        }
        if (m & OVERRIDE_ROTATE_Y) != 0 {
            patch_row_prop(row, Transform::ROTATE_Y, tf.rotate_y);
        }
        if (m & OVERRIDE_TRANSLATE_Z) != 0 {
            patch_row_prop(row, Transform::TRANSLATE_Z, tf.translate_z);
        }
        if (m & OVERRIDE_PERSPECTIVE) != 0 {
            patch_row_prop(row, Transform::PERSPECTIVE, tf.perspective);
        }
        if (m & OVERRIDE_SKEW_X) != 0 {
            patch_row_prop(row, Transform::SKEW_X, tf.skew_x);
        }
        if (m & OVERRIDE_SKEW_Y) != 0 {
            patch_row_prop(row, Transform::SKEW_Y, tf.skew_y);
        }
    }
}

/// Layers a motion [`NodePublishOverride`]'s `Typography::COLOR` on top of base + cascade `row`.
#[inline]
pub(super) fn patch_typography_motion(row: &mut [u32], entry: &NodePublishOverride) {
    patch_row_prop(row, Typography::COLOR, Rgba::from(entry.text_color));
}
