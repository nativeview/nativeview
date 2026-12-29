//! Compositor adapter for `nativeview-motion`: [`MotionDriver`], a thin zero-idle-CPU
//! [`CompositorFrameHook`] wrapping [`DeclarativeMotionTickHook`] so compositor renderers
//! (Skia, TUI) and native hosts share ONE motion state machine (transitions, `@keyframes`,
//! `Presence`, anchored layout-rect glides, scroll-driven animations, and FLIP / shared-element
//! projection) with zero steady-state allocations.

use core::fmt;

use nativeview_abi::hash::HashSet;
use nativeview_abi::NvScrollContainer;
use nativeview_compositor::{CompositorFrameHook, LayoutOffsets, StyleCascade, TargetsOf};
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::filter::FilterList;
use nativeview_tables::shape::RectShape;
use nativeview_tables::tables::Responsive;
use nativeview_tables::transform::Transform2D;

use crate::declarative::direct::{push_channel_dirty, register_motion_table_slot};
use crate::engine::ChannelMask;
use crate::projection::ProjectionHandle;
use crate::{DeclarativeMotionTickHook, Motion, MotionPreference, MotionValues};

mod commit;
mod rect_descendants;
mod source;
mod value;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod anchor_glide_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod engine_parity_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod keyframe_release_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod presence_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

use rect_descendants::RectDescendants;
#[cfg(all(test, not(target_arch = "wasm32")))]
use source::{channel_values, targets_values};
use source::CompositorLayout;

pub use value::MotionValueHook;

/// Per-node declarative transition driver for compositor-backed renderers (Skia, TUI).
///
/// Wraps [`DeclarativeMotionTickHook`] directly so transitions, `@keyframes`, `Presence`,
/// scroll-driven animations, anchored rect glides, and layout projection execute the exact same
/// single state machine across all platforms.
pub struct MotionDriver {
    inner: DeclarativeMotionTickHook,
    projection_handle: ProjectionHandle,
    rect_descendants: RectDescendants,
    /// Keyframe dirty channels collected during `after_commit` (resource redefinitions), flushed
    /// in `after_layout`.
    pending_kf_dirty: Vec<(NodeId, ChannelMask)>,
    /// Scroll-driven overrides cleared during `after_commit`, flushed in `after_layout`.
    pending_scroll_comp: Vec<NodeId>,
    pending_scroll_paint: Vec<NodeId>,
    changed: HashSet<NodeId>,
    scratch: Vec<NodeId>,
    settled_scratch: Vec<NodeId>,
    override_epoch: u64,
    last_responsive_epoch: u64,
    needs_full_sync: bool,
}

impl Default for MotionDriver {
    fn default() -> Self {
        Self {
            inner: DeclarativeMotionTickHook::new_direct(),
            projection_handle: ProjectionHandle::default(),
            rect_descendants: RectDescendants::default(),
            pending_kf_dirty: Vec::new(),
            pending_scroll_comp: Vec::new(),
            pending_scroll_paint: Vec::new(),
            changed: HashSet::default(),
            scratch: Vec::new(),
            settled_scratch: Vec::new(),
            override_epoch: 0,
            last_responsive_epoch: 0,
            needs_full_sync: false,
        }
    }
}

impl Clone for MotionDriver {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone_direct(),
            projection_handle: self.projection_handle.clone(),
            rect_descendants: self.rect_descendants.clone(),
            pending_kf_dirty: self.pending_kf_dirty.clone(),
            pending_scroll_comp: self.pending_scroll_comp.clone(),
            pending_scroll_paint: self.pending_scroll_paint.clone(),
            changed: self.changed.clone(),
            scratch: self.scratch.clone(),
            settled_scratch: self.settled_scratch.clone(),
            override_epoch: self.override_epoch,
            last_responsive_epoch: self.last_responsive_epoch,
            needs_full_sync: self.needs_full_sync,
        }
    }
}

impl fmt::Debug for MotionDriver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MotionDriver")
            .field("override_epoch", &self.override_epoch)
            .field("needs_full_sync", &self.needs_full_sync)
            .field("inner", &DebugInner(&self.inner))
            .finish()
    }
}

struct DebugInner<'a>(&'a DeclarativeMotionTickHook);
impl fmt::Debug for DebugInner<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt_direct(f)
    }
}

impl MotionDriver {
    /// Creates a new [`MotionDriver`] and ensures the style transition hook is registered.
    pub fn new() -> Self {
        crate::register_motion_style_hook();
        Self::default()
    }

    /// Creates a [`MotionDriver`] whose `time_scale` follows `values`.
    pub fn with_motion_values(values: MotionValues) -> Self {
        crate::register_motion_style_hook();
        Self {
            inner: DeclarativeMotionTickHook::new_direct_with_values(values),
            ..Self::default()
        }
    }

    /// Returns the active [`MotionPreference`] (`Full` or `Reduce`).
    #[inline]
    pub fn preference(&self) -> MotionPreference {
        self.inner.preference()
    }

    /// Returns the active playback speed multiplier (defaults to `1.0`).
    #[inline]
    pub fn time_scale(&self) -> f32 {
        self.inner.time_scale()
    }

    /// Sets the playback speed multiplier (`0.05..=8.0`; non-finite/non-positive values ignored).
    pub fn set_time_scale(&self, scale: f32) {
        self.inner.set_time_scale(scale);
    }

    /// Configures adaptive layout and shared-element durations on this driver.
    pub fn set_adaptive_duration(&mut self, spec: Option<crate::AdaptiveDurationSpec>) {
        self.inner.set_adaptive_duration(spec);
    }

    /// Queue for scrubbing / releasing shared-element flights from gesture code; commands apply
    /// on the next frame.
    #[inline]
    pub fn projection_handle(&self) -> ProjectionHandle {
        self.projection_handle.clone()
    }

    #[inline]
    pub(super) fn bump_override_epoch(&mut self) {
        self.override_epoch = self.override_epoch.wrapping_add(1);
    }

    #[inline]
    pub(super) fn has_any_overrides(&self) -> bool {
        self.inner.has_any_direct_overrides()
    }

    #[allow(clippy::too_many_arguments)]
    fn after_layout_impl(
        &mut self,
        store: &NodeStore,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
        offsets_of: Option<&dyn Fn(NodeId) -> LayoutOffsets>,
        scroll_only: bool,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        let c0 = composite_dirty.len();
        let p0 = paint_dirty.len();
        let had = self.has_any_overrides();

        self.inner.sync_layout_rects_direct(layout_of, scroll_only);
        self.rect_descendants
            .sync_after_layout(&self.inner, store, layout_of);

        self.inner
            .sync_keyframes_layout_direct(layout_of, composite_dirty);
        if !self.pending_kf_dirty.is_empty() {
            let (mut c, mut p) = (Some(&mut *composite_dirty), Some(&mut *paint_dirty));
            for (id, mask) in self.pending_kf_dirty.drain(..) {
                push_channel_dirty(id, mask, &mut c, &mut p);
            }
        }

        if self.inner.projection_ref().tracked_len() > 0 {
            let proj = self.inner.projection_mut();
            proj.on_layout(
                &CompositorLayout { store, layout_of, scroll_of, offsets_of },
                scroll_only,
            );
            self.projection_handle.apply_to(proj);
            self.drain_projection(Some(composite_dirty), Some(paint_dirty), false);
        }

        if !scroll_only {
            let (sc0, sp0) = (composite_dirty.len(), paint_dirty.len());
            for id in self.pending_scroll_comp.drain(..) {
                if store.is_live(id) && !composite_dirty[..sc0].contains(&id) {
                    composite_dirty.push(id);
                }
            }
            for id in self.pending_scroll_paint.drain(..) {
                if store.is_live(id) && !paint_dirty[..sp0].contains(&id) {
                    paint_dirty.push(id);
                }
            }
            self.inner.sync_scroll_layout_direct(
                store,
                layout_of,
                scroll_of,
                composite_dirty,
                paint_dirty,
            );
        }

        if had || self.has_any_overrides() || composite_dirty.len() != c0 || paint_dirty.len() != p0 {
            self.bump_override_epoch();
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn on_scroll_impl(
        &mut self,
        scroll_id: NodeId,
        scroll_x: f32,
        scroll_y: f32,
        offsets_of: Option<&dyn Fn(NodeId) -> LayoutOffsets>,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        let (c0, p0) = (composite_dirty.len(), paint_dirty.len());
        self.inner.on_scroll_direct(scroll_id, scroll_x, scroll_y, composite_dirty, paint_dirty);
        let moved = match offsets_of {
            Some(f) => self.inner.projection_mut().set_scroll_offset_with_offsets(
                scroll_id,
                scroll_x,
                scroll_y,
                |id| {
                    let o = f(id);
                    (o.sticky, o.overlay_delta)
                },
            ),
            None => self.inner.projection_mut().set_scroll_offset(scroll_id, scroll_x, scroll_y),
        };
        if moved {
            self.drain_projection(Some(composite_dirty), Some(paint_dirty), false);
        }
        if composite_dirty.len() != c0 || paint_dirty.len() != p0 {
            self.bump_override_epoch();
        }
    }
}

impl CompositorFrameHook for MotionDriver {
    fn register_tables(&self) {
        register_motion_table_slot();
    }

    fn after_commit(&mut self, store: &NodeStore, changes: &ChangeSet, targets: TargetsOf<'_>) {
        self.commit_impl(store, changes, targets, None);
    }

    fn after_commit_with_cascade(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        targets: TargetsOf<'_>,
        cascade: &StyleCascade<'_>,
    ) {
        self.commit_impl(store, changes, targets, Some(cascade));
    }

    fn sync_nodes(&mut self, store: &NodeStore, dirty: &[NodeId], targets: TargetsOf<'_>) {
        self.sync_nodes_impl(store, dirty, targets, None);
    }

    fn sync_nodes_with_cascade(
        &mut self,
        store: &NodeStore,
        dirty: &[NodeId],
        targets: TargetsOf<'_>,
        cascade: &StyleCascade<'_>,
    ) {
        self.sync_nodes_impl(store, dirty, targets, Some(cascade));
    }

    fn advance(&mut self, dt_s: f32) -> bool {
        if !(dt_s.is_finite() && dt_s > 0.0) {
            return false;
        }
        let changed = self.step_all_collecting(dt_s, None, None);
        if changed {
            self.bump_override_epoch();
        }
        changed
    }

    fn advance_collecting(
        &mut self,
        dt_s: f32,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) -> bool {
        if !(dt_s.is_finite() && dt_s > 0.0) {
            return false;
        }
        let changed = self.step_all_collecting(dt_s, Some(composite_dirty), Some(paint_dirty));
        if changed {
            self.bump_override_epoch();
        }
        changed
    }

    fn needs_next_frame(&self) -> bool {
        self.inner.has_active_motion() || self.projection_handle.has_pending()
    }

    fn set_reduce_animations(&mut self, reduced: bool) -> bool {
        self.set_reduce_animations_impl(reduced, None, None)
    }

    fn set_reduce_animations_collecting(
        &mut self,
        _store: &NodeStore,
        reduced: bool,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) -> bool {
        self.set_reduce_animations_impl(reduced, Some(composite_dirty), Some(paint_dirty))
    }

    fn watches_changes(&self, changes: &ChangeSet) -> bool {
        changes.table(Motion::slot()).is_some()
            || changes.table(Responsive::slot()).is_some()
            || changes.tokens_changed
            || changes.suppress_transitions
            || !self.pending_kf_dirty.is_empty()
            || ((self.inner.has_scroll_anims() || self.inner.has_keyframes())
                && (!changes.resources_defined.is_empty()
                    || !changes.resources_released.is_empty()))
    }

    #[inline]
    fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) {
        self.inner.apply_visual_direct(node, style);
    }

    #[inline]
    fn overrides_text_color(&self, node: NodeId) -> bool {
        self.inner.overrides_text_color_direct(node)
    }

    #[inline]
    fn resolve_transform(&self, node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
        self.inner.resolve_transform_direct(node, target)
    }

    fn after_layout(
        &mut self, store: &NodeStore,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
        scroll_only: bool, composite_dirty: &mut Vec<NodeId>, paint_dirty: &mut Vec<NodeId>,
    ) {
        self.after_layout_impl(store, layout_of, scroll_of, None, scroll_only, composite_dirty, paint_dirty);
    }

    fn after_layout_with_offsets(
        &mut self, store: &NodeStore,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
        offsets_of: &dyn Fn(NodeId) -> LayoutOffsets,
        scroll_only: bool, composite_dirty: &mut Vec<NodeId>, paint_dirty: &mut Vec<NodeId>,
    ) {
        self.after_layout_impl(store, layout_of, scroll_of, Some(offsets_of), scroll_only, composite_dirty, paint_dirty);
    }

    fn on_scroll(
        &mut self, _store: &NodeStore, scroll_id: NodeId, scroll_x: f32, scroll_y: f32,
        composite_dirty: &mut Vec<NodeId>, paint_dirty: &mut Vec<NodeId>,
    ) {
        self.on_scroll_impl(scroll_id, scroll_x, scroll_y, None, composite_dirty, paint_dirty);
    }

    fn on_scroll_with_offsets(
        &mut self, _store: &NodeStore, scroll_id: NodeId, scroll_x: f32, scroll_y: f32,
        offsets_of: &dyn Fn(NodeId) -> LayoutOffsets,
        composite_dirty: &mut Vec<NodeId>, paint_dirty: &mut Vec<NodeId>,
    ) {
        self.on_scroll_impl(scroll_id, scroll_x, scroll_y, Some(offsets_of), composite_dirty, paint_dirty);
    }

    #[inline]
    fn has_rect_overrides(&self) -> bool {
        self.inner.has_active_rect_glides()
    }

    #[inline]
    fn resolve_rect(&self, node: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        self.inner
            .current_rect_override(node)
            .or_else(|| self.rect_descendants.resolve(node))
            .or(base)
    }

    fn take_rect_dirty(&mut self, out: &mut Vec<NodeId>) {
        self.rect_descendants.take_dirty(out);
    }

    #[inline]
    fn is_inert(&self, node: NodeId) -> bool {
        self.inner.projection_ref().pose(node).is_some_and(|p| p.inert)
    }

    fn has_top_layer_promotions(&self) -> bool {
        self.inner.projection_ref().has_promotions()
    }

    fn take_needs_full_sync(&mut self) -> bool {
        core::mem::take(&mut self.needs_full_sync)
    }

    #[inline]
    fn is_top_layer_promoted(&self, node: NodeId) -> bool {
        self.inner
            .projection_ref()
            .pose(node)
            .is_some_and(|p| p.promote)
    }

    #[inline]
    fn resolve_border_shape(&self, node: NodeId) -> Option<RectShape> {
        self.inner.resolve_border_shape_direct(node)
    }

    #[inline]
    fn resolve_filter(&self, node: NodeId, backdrop: bool) -> Option<FilterList> {
        self.inner.resolve_filter_direct(node, backdrop)
    }

    #[inline]
    fn resolve_clip_rect(&self, node: NodeId) -> Option<(LayoutRect, f32)> {
        self.inner.projection_ref().pose(node).and_then(|p| p.clip)
    }

    #[inline]
    fn overrides_epoch(&self) -> Option<u64> {
        Some(self.override_epoch)
    }

    fn reset(&mut self) {
        let handle = self.projection_handle.clone();
        let linked = self.inner.linked_motion_values();
        let time_scale = self.inner.time_scale();
        let next_epoch = self.override_epoch.wrapping_add(1);
        *self = Self::default();
        if let Some(values) = linked {
            self.inner = DeclarativeMotionTickHook::new_direct_with_values(values);
        } else {
            self.inner.set_time_scale(time_scale);
        }
        self.projection_handle = handle;
        self.override_epoch = next_epoch;
    }

    #[cfg(feature = "devtools")]
    fn collect_active_animations(
        &self,
        out: &mut Vec<nativeview_engine::devtools::ActiveAnimationInfo>,
    ) {
        nativeview_engine::FrameTickHook::collect_active_animations(&self.inner, out);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod projection_override_tests {
    use nativeview_compositor::{CompositorFrameHook, NodeTargets};
    use nativeview_engine::snapshots::VisualSnapshot;
    use nativeview_engine::LayoutRect;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_tables::transform::Transform2D;

    use super::MotionDriver;
    use crate::projection::{write_layout_projection, LayoutAnimMode, LayoutProjection};

    #[test]
    fn motion_driver_has_any_overrides_tracks_non_promoted_projection_poses() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            write_layout_projection(
                &mut tx,
                n,
                Some(LayoutProjection::new(LayoutAnimMode::Bounds)),
            );
            tx.commit_into(&mut changes);
            n
        };

        let mut driver = MotionDriver::new();
        let targets = |_: NodeId| NodeTargets {
            visual: VisualSnapshot::default(),
            transform: Transform2D::IDENTITY,
            border_shape: nativeview_store::ResourceId::NONE,
            filter: nativeview_store::ResourceId::NONE,
            backdrop_filter: nativeview_store::ResourceId::NONE,
        };
        driver.after_commit(&store, &changes, &targets);

        let rect_at = |x: f32| LayoutRect { x, y: 0.0, width: 100.0, height: 50.0 };
        let no_scroll = |_: NodeId| None;
        let (mut c_dirty, mut p_dirty) = (Vec::new(), Vec::new());

        driver.after_layout(
            &store,
            &|id| {
                (id == node)
                    .then_some(rect_at(0.0))
                    .or(Some(LayoutRect { x: 0.0, y: 0.0, width: 400.0, height: 300.0 }))
            },
            &no_scroll,
            false,
            &mut c_dirty,
            &mut p_dirty,
        );
        assert!(!driver.has_top_layer_promotions());
        assert!(!driver.inner.projection_ref().has_poses());
        assert!(!driver.has_any_overrides());
        let ep_before = driver.overrides_epoch().unwrap();

        c_dirty.clear();
        p_dirty.clear();
        driver.after_layout(
            &store,
            &|id| {
                (id == node)
                    .then_some(rect_at(200.0))
                    .or(Some(LayoutRect { x: 0.0, y: 0.0, width: 400.0, height: 300.0 }))
            },
            &no_scroll,
            false,
            &mut c_dirty,
            &mut p_dirty,
        );
        assert!(!driver.has_top_layer_promotions(), "plain FLIP pose is not top-layer promoted");
        assert!(driver.inner.projection_ref().has_poses(), "projection pose must be active");
        assert!(
            driver.has_any_overrides(),
            "has_any_overrides must include non-promoted projection poses"
        );
        assert!(driver.overrides_epoch().unwrap() > ep_before);
    }

    #[test]
    fn transform_only_commit_refreshes_scroll_driven_origin_without_relayout() {
        use nativeview_abi::{FlexDirection, SurfaceId};
        use nativeview_backend_skia::SkiaBackend;
        use nativeview_engine::{StoreBackend, Viewport};
        use nativeview_store::Length;
        use nativeview_tables::tables::{Layout, Scroll, ScrollAxes, Transform};

        use crate::{
            write_scroll_animations, ScrollAnimationSpec, ScrollDrivenProperty,
            ScrollTimelineSource,
        };

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (scroller, hero) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT).width(Length::points(200.0)).height(Length::points(100.0));
            let sc = tx.create();
            tx.edit::<Layout>(sc)
                .width(Length::points(200.0))
                .height(Length::points(100.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
            let hero = tx.create();
            tx.edit::<Layout>(hero).width(Length::points(200.0)).height(Length::points(100.0)).flex_shrink(0.0);
            tx.edit::<Transform>(hero).origin_x(0.1).origin_y(0.2);
            write_scroll_animations(
                &mut tx,
                hero,
                &[ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::RotateDeg,
                    ScrollTimelineSource::nearest_scroll(false),
                    0.0,
                    90.0,
                )],
            );
            let tail = tx.create();
            tx.edit::<Layout>(tail).width(Length::points(200.0)).height(Length::points(200.0)).flex_shrink(0.0);
            tx.set_children(sc, &[hero, tail]);
            tx.set_children(NodeId::ROOT, &[sc]);
            tx.commit_into(&mut changes);
            (sc, hero)
        };

        let mut skia = SkiaBackend::new();
        skia.register_frame_hook(MotionDriver::new());
        skia.set_viewport(SurfaceId::ROOT, Viewport { width: 200.0, height: 100.0, scale_factor: 1.0 });
        skia.commit(&store, &changes).expect("initial commit");
        skia.set_scroll_offset(&store, scroller, 0.0, 100.0);
        let tf0 = skia.animated_transform(&store, hero).expect("scroll transform");
        assert!((tf0.rotate_deg - 45.0).abs() < 1e-2);
        assert!((tf0.origin_x - 0.1).abs() < 1e-4 && (tf0.origin_y - 0.2).abs() < 1e-4);

        // Transform-only commit (no layout pass): origin_x/origin_y must refresh immediately!
        let layout_syncs_before = skia.scene().stats().layout_tree_syncs;
        {
            let mut tx = store.tx();
            tx.edit::<Transform>(hero).origin_x(0.8).origin_y(0.9);
            tx.commit_into(&mut changes);
        }
        skia.commit(&store, &changes).expect("transform-only commit");
        assert_eq!(skia.scene().stats().layout_tree_syncs, layout_syncs_before, "no relayout");
        let tf1 = skia.animated_transform(&store, hero).expect("updated scroll transform");
        assert!((tf1.rotate_deg - 45.0).abs() < 1e-2);
        assert!(
            (tf1.origin_x - 0.8).abs() < 1e-4 && (tf1.origin_y - 0.9).abs() < 1e-4,
            "Transform-only commit must refresh scroll_origin without relayout: {tf1:?}"
        );
    }
}
