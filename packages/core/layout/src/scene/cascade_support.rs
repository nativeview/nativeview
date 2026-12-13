//! Supporting traits, snapshot records, transform helpers, and `StateRules` predicates for
//! [`super::style_cascade::StyleCascade`].

use nativeview_store::{Length, NodeId, NodeStore, RowPatchView, Word};
use nativeview_tables::media::ConditionalTier;
use nativeview_tables::tables::{
    Display, GridItem, GridLayout, Isolation, Layout, Overflow, Position,
    Transform as TransformTable, Typography, Visibility,
};
use nativeview_tables::transform::Transform2D;

use crate::StoreLayoutEngine;
use super::style_cascade::state_rules_of;

/// Responsive (`@media` / `@container`) patches of one node under a layout engine's committed
/// environment, in cascade order.
pub trait ResponsivePatches {
    /// Invokes `f` with each active `@media` and `@container` patch for `id` in cascade order.
    fn visit_responsive_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    );

    /// `id`'s `show_on` gate fails (`display: none` beating every rule, like Web's `!important`).
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool;

    /// Committed container-query length basis `(cq_w, cq_h)` for `id`, falling back to the
    /// viewport on uncontained axes (`(0.0, 0.0)` when unavailable).
    #[inline]
    fn committed_cq_basis(&self, _id: NodeId) -> (f32, f32) {
        (0.0, 0.0)
    }
}

impl<L: StoreLayoutEngine + ?Sized> ResponsivePatches for L {
    #[inline]
    fn visit_responsive_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    ) {
        StoreLayoutEngine::visit_responsive_patches(self, store, id, f);
    }

    #[inline]
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        StoreLayoutEngine::is_show_on_hidden(self, store, id)
    }

    #[inline]
    fn committed_cq_basis(&self, id: NodeId) -> (f32, f32) {
        StoreLayoutEngine::committed_cq_basis(self, id)
    }
}

/// A style source without responsive rules (stacking plans built outside a laid-out scene).
pub struct NoResponsivePatches;

impl ResponsivePatches for NoResponsivePatches {
    #[inline]
    fn visit_responsive_patches<'a>(
        &self,
        _: &'a NodeStore,
        _: NodeId,
        _: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    ) {
    }

    #[inline]
    fn is_show_on_hidden(&self, _: &NodeStore, _: NodeId) -> bool {
        false
    }
}

/// Every style input of CSS 2.1 Appendix E stacking for one node, from one cascade visit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StackingStyle {
    pub(crate) display: Display,
    pub(crate) position: Position,
    pub(crate) z_index: Option<i32>,
    pub(crate) opacity: f32,
    pub(crate) isolation: Isolation,
    /// Non-identity transform before backend animation overrides.
    pub(crate) transform: Option<Transform2D>,
    pub(crate) visibility: Option<Visibility>,
    pub(crate) overflow_x: Option<Overflow>,
    pub(crate) overflow_y: Option<Overflow>,
    pub(crate) has_clip_path: bool,
    pub(crate) has_border_shape: bool,
}

/// Cascaded box-sizing and viewport-inset fields for unanchored top-layer overlays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct OverlayBoxLayout {
    pub(crate) inset_top: Length,
    pub(crate) inset_right: Length,
    pub(crate) inset_bottom: Length,
    pub(crate) inset_left: Length,
    pub(crate) width: Length,
    pub(crate) height: Length,
    pub(crate) min_width: Length,
    pub(crate) max_width: Length,
    pub(crate) min_height: Length,
    pub(crate) max_height: Length,
}

#[inline]
pub(crate) fn transform_from_words(store: &NodeStore, words: &[Word; 7]) -> Option<Transform2D> {
    let t = store.row_from_words::<TransformTable>(words);
    let tf = Transform2D {
        translate_x: t.translate_x(),
        translate_y: t.translate_y(),
        scale_x: t.scale_x(),
        scale_y: t.scale_y(),
        rotate_deg: t.rotate_deg(),
        origin_x: t.origin_x(),
        origin_y: t.origin_y(),
    };
    (!tf.is_identity()).then_some(tf)
}

#[inline]
pub(crate) fn transform_of_row(store: &NodeStore, id: NodeId) -> Option<Transform2D> {
    let t = store.try_row::<TransformTable>(id)?;
    let tf = Transform2D {
        translate_x: t.translate_x(),
        translate_y: t.translate_y(),
        scale_x: t.scale_x(),
        scale_y: t.scale_y(),
        rotate_deg: t.rotate_deg(),
        origin_x: t.origin_x(),
        origin_y: t.origin_y(),
    };
    (!tf.is_identity()).then_some(tf)
}

/// Returns `true` if any of `id`'s `StateRules` patches `display`, `position`, or `container_type`.
pub fn state_rules_patch_box(store: &NodeStore, id: NodeId) -> bool {
    state_rules_of(store, id).is_some_and(|rules| {
        rules.iter().any(|(_, pv)| {
            pv.get_prop(Layout::DISPLAY).is_some()
                || pv.get_prop(Layout::POSITION).is_some()
                || pv.get_prop(Layout::CONTAINER_TYPE).is_some()
        })
    })
}

/// Returns `true` if any of `id`'s `StateRules` patches `Layout::direction`.
pub(crate) fn state_rules_patch_direction(store: &NodeStore, id: NodeId) -> bool {
    state_rules_of(store, id)
        .is_some_and(|rules| rules.iter().any(|(_, pv)| pv.get_prop(Layout::DIRECTION).is_some()))
}

/// Whether any of `id`'s `StateRules` patches `Transform` (containing-block candidacy).
#[cfg(feature = "taffy")]
pub(crate) fn state_rules_patch_transform(store: &NodeStore, id: NodeId) -> bool {
    state_rules_of(store, id)
        .is_some_and(|rules| rules.iter().any(|(_, pv)| pv.has_table::<TransformTable>()))
}

pub(crate) fn state_rules_touch_layout(store: &NodeStore, id: NodeId) -> bool {
    state_rules_of(store, id).is_some_and(|rules| {
        rules.iter().any(|(_, pv)| {
            pv.has_table::<Layout>()
                || pv.has_table::<GridLayout>()
                || pv.has_table::<GridItem>()
                || pv.has_table::<Typography>()
                || pv.has_table::<TransformTable>()
        })
    })
}
