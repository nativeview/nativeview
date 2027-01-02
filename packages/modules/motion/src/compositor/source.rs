//! [`MotionSource`] and [`ProjectionLayout`] adapters bridging compositor-resolved `TargetsOf` /
//! `StyleCascade` / `layout_of` / `scroll_of` closures into [`crate::DeclarativeMotionTickHook`].

use nativeview_abi::NvScrollContainer;
use nativeview_compositor::{LayoutOffsets, NodeTargets, StyleCascade, TargetsOf};
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore, NvTable, ResourceId};
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::shape::BoxShapeRes;
use nativeview_tables::tables::{Overlay, Responsive};
use nativeview_tables::transform::Transform2D;

use crate::declarative::MotionSource;
use crate::engine::{filter_list_of, ChannelValues, CornerValue};
use crate::pose::MotionPose;
use crate::presence::PresenceMotion;
use crate::projection::{authored_transform, ProjectionLayout};
use crate::{
    resolve_transition_for, Animations, Motion, TransitionProperty, TransitionSpec, Transitions,
};

/// The animatable channels of a resolved compositor paint target.
#[inline]
pub(super) fn channel_values(
    visual: &VisualSnapshot,
    transform: Transform2D,
    corners: CornerValue,
) -> ChannelValues {
    ChannelValues {
        background: visual.background,
        border_color: visual.border_color,
        border_radius: visual.border_radius,
        opacity: visual.opacity,
        text_color: visual.text_color,
        transform,
        corners,
        ..ChannelValues::default()
    }
}

/// The animatable channels of `t`, its corners and filters read from `store`.
#[inline]
pub(super) fn targets_values(store: &NodeStore, t: &NodeTargets) -> ChannelValues {
    let shape = (!t.border_shape.is_none())
        .then(|| store.resource::<BoxShapeRes>(t.border_shape))
        .flatten();
    let corners = CornerValue::of_shaped(
        shape,
        t.visual.border_radius,
        t.visual.corner_shape,
        t.visual.corner_curve,
    );
    ChannelValues {
        filter: filter_list_of(store, t.filter),
        backdrop_filter: filter_list_of(store, t.backdrop_filter),
        ..channel_values(&t.visual, t.transform, corners)
    }
}

/// Returns `true` when `id` carries `StyleRules` containing at least one `nv.motion` patch.
#[inline]
pub(super) fn has_motion_style_rules(store: &NodeStore, id: NodeId) -> bool {
    style_rules_of(store, id)
        .is_some_and(|rules| rules.summary_mask().contains(RuleSummaryMask::AFFECTS_MOTION))
}

/// Returns `true` when `id` carries `StyleRules` containing at least one `nv.motion` patch
/// gated on `@media` or `@container` queries.
#[inline]
pub(super) fn has_responsive_motion_style_rules(store: &NodeStore, id: NodeId) -> bool {
    style_rules_of(store, id).is_some_and(|rules| {
        let m = rules.summary_mask();
        m.contains(RuleSummaryMask::AFFECTS_MOTION)
            && m.intersects(RuleSummaryMask::HAS_MEDIA | RuleSummaryMask::HAS_CONTAINER)
    })
}

/// Returns `true` when `MotionDriver` should track `id` (either a base `Motion` row or a
/// `StyleRules` table patching `nv.motion`).
#[inline]
pub(super) fn node_tracks_motion(store: &NodeStore, id: NodeId) -> bool {
    store.has::<Motion>(id) || has_motion_style_rules(store, id)
}

/// Resolves the cascaded `(transitions, animations)` resource handles for `id` with zero heap
/// allocations. Falls back to the base `Motion` row when `cascade` is `None` or when no
/// `AFFECTS_MOTION` rules exist on `id`.
#[inline]
pub(super) fn resolve_motion_resources(
    store: &NodeStore,
    id: NodeId,
    cascade: Option<&StyleCascade<'_>>,
) -> (ResourceId, ResourceId) {
    if let Some(cascade) = cascade {
        const WORDS: usize = Motion::DESC.words();
        let mut buf = [0u32; WORDS];
        if cascade.resolve_table::<Motion>(store, id, &mut buf) {
            return (Motion::TRANSITIONS.get(&buf), Motion::ANIMATIONS.get(&buf));
        }
    }
    store
        .try_row::<Motion>(id)
        .map_or((ResourceId::NONE, ResourceId::NONE), |m| {
            (m.transitions(), m.animations())
        })
}

/// Zero-allocation [`MotionSource`] reading pre-resolved [`NodeTargets`] and cascaded [`Motion`]
/// resources for `CompositorFrameHook`.
pub(super) struct CompositorSource<'a> {
    pub(super) store: &'a NodeStore,
    pub(super) targets: TargetsOf<'a>,
    pub(super) cascade: Option<&'a StyleCascade<'a>>,
}

impl MotionSource for CompositorSource<'_> {
    #[inline]
    fn is_live(&self, id: NodeId) -> bool {
        self.store.is_live(id)
    }

    #[inline]
    fn has_motion(&self, id: NodeId) -> bool {
        node_tracks_motion(self.store, id)
    }

    #[inline]
    fn has_scroll_animations(&self, id: NodeId) -> bool {
        MotionSource::has_scroll_animations(self.store, id)
    }

    #[inline]
    fn read_scroll_animations_into(&self, id: NodeId, out: &mut Vec<u32>) -> bool {
        MotionSource::read_scroll_animations_into(self.store, id, out)
    }

    #[inline]
    fn scroll_name(&self, id: NodeId) -> u64 {
        MotionSource::scroll_name(self.store, id)
    }

    #[inline]
    fn is_anchored(&self, id: NodeId) -> bool {
        !self.store.has::<Overlay>(id)
            && self
                .store
                .try_row::<Responsive>(id)
                .is_some_and(|r| r.has_anchor_target())
    }

    #[inline]
    fn read_targets(&self, id: NodeId) -> ChannelValues {
        targets_values(self.store, &(self.targets)(id))
    }

    #[inline]
    fn resolve_spec(&self, id: NodeId, prop: TransitionProperty) -> Option<TransitionSpec> {
        let (trans_res, _) = resolve_motion_resources(self.store, id, self.cascade);
        if trans_res.is_none() {
            return None;
        }
        let specs = self.store.resource::<Transitions>(trans_res)?;
        resolve_transition_for(specs.iter(), prop)
    }

    #[inline]
    fn read_animations_into(&self, id: NodeId, out: &mut Vec<u32>) {
        out.clear();
        let (_, anim_res) = resolve_motion_resources(self.store, id, self.cascade);
        if !anim_res.is_none()
            && let Some(v) = self.store.resource::<Animations>(anim_res)
        {
            out.extend_from_slice(v.words());
        }
    }

    #[inline]
    fn read_starting_pose(&self, id: NodeId) -> Option<MotionPose> {
        MotionSource::read_starting_pose(self.store, id)
    }

    #[inline]
    fn read_presence(&self, id: NodeId) -> Option<PresenceMotion> {
        MotionSource::read_presence(self.store, id)
    }
}

/// [`ProjectionLayout`] adapter borrowing a compositor's `layout_of`, `scroll_of`, and
/// `offsets_of` closures.
pub(super) struct CompositorLayout<'a> {
    pub(super) store: &'a NodeStore,
    pub(super) layout_of: &'a dyn Fn(NodeId) -> Option<LayoutRect>,
    pub(super) scroll_of: &'a dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
    pub(super) offsets_of: Option<&'a dyn Fn(NodeId) -> LayoutOffsets>,
}

impl ProjectionLayout for CompositorLayout<'_> {
    #[inline]
    fn rect(&self, id: NodeId) -> Option<LayoutRect> {
        (self.layout_of)(id)
    }

    #[inline]
    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.store.parent(id)
    }

    #[inline]
    fn transform(&self, id: NodeId) -> Option<Transform2D> {
        authored_transform(self.store, id)
    }

    #[inline]
    fn scroll_offset(&self, id: NodeId) -> Option<[f32; 2]> {
        (self.scroll_of)(id).map(|(_, (x, y))| [x, y])
    }

    #[inline]
    fn sticky_offset(&self, id: NodeId) -> [f32; 2] {
        self.offsets_of.map_or([0.0; 2], |f| f(id).sticky)
    }

    #[inline]
    fn overlay_origin_delta(&self, id: NodeId) -> Option<[f32; 2]> {
        self.offsets_of.and_then(|f| f(id).overlay_delta)
    }

    #[inline]
    fn layout_offsets(&self, id: NodeId) -> ([f32; 2], Option<[f32; 2]>) {
        self.offsets_of.map_or(([0.0; 2], None), |f| {
            let o = f(id);
            (o.sticky, o.overlay_delta)
        })
    }
}
