//! Declarative [`Hero`] shared-element view, reactive [`ZoomSlotContext`] coordination for
//! [`super::retention::RetainedOutlet`] / [`super::ModalHost`], and `SharedTransition` table
//! attachment.

use nativeview_abi::NV_HOST_CAP_NATIVE_ZOOM_TRANSITION;
use nativeview_interop::traits::{try_use_trait, RealizedTables};
use nativeview_reactive::{
    create_effect_with_payload_in_scope, current_scope_id, on_cleanup, provide_context_in_scope,
    try_use_context, LocalSignal, Memo, ScopeId, Signal,
};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    SharedTransition, HeroTransitionMode, SharedTransitionRole,
};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{
    with_mount_cx, AnyView, ChildTarget, Modifier, MountCx, Node, View,
};

use crate::hero::{HeroRect, HeroTag, SpringSpec};

use super::hero::try_use_hero_registry;

/// Returns `true` when the active rendering host advertises [`NV_HOST_CAP_NATIVE_ZOOM_TRANSITION`]
/// (iOS 18+ UIKit/SwiftUI zoom transitions, Android Views/Compose shared-element + predictive back).
#[inline]
pub(crate) fn host_supports_native_zoom() -> bool {
    try_use_trait::<RealizedTables>()
        .is_some_and(|t| t.realizes(NV_HOST_CAP_NATIVE_ZOOM_TRANSITION.0) == Some(true))
}

/// Per-slot context provided by [`super::retention::RetainedOutlet`] and [`super::ModalHost`] so a
/// newly mounted destination [`Hero`] can claim native zoom presentation for its enclosing route
/// or modal container.
#[derive(Clone, Copy)]
pub(crate) struct ZoomSlotContext {
    zoom_tag: LocalSignal<Option<HeroTag>>,
}

impl ZoomSlotContext {
    pub(crate) fn new_in_scope(scope: ScopeId) -> Self {
        Self {
            zoom_tag: LocalSignal::new_in_scope(scope, None),
        }
    }

    pub(crate) fn provide_in_scope(self, scope: ScopeId) {
        provide_context_in_scope(scope, self);
    }

    /// Claims `tag` for this slot if none has been claimed yet.
    pub(crate) fn claim(&self, tag: HeroTag) {
        if self.zoom_tag.with_untracked(|cur| cur.is_none()) {
            self.zoom_tag.set(Some(tag));
        }
    }

    /// Clears a previously claimed `tag` when its destination hero unmounts.
    pub(crate) fn release(&self, tag: &str) {
        let matches = self
            .zoom_tag
            .try_with_untracked(|cur| cur.as_deref() == Some(tag))
            .unwrap_or(false);
        if matches {
            let _ = self.zoom_tag.try_set(None);
        }
    }

    /// Reactively reads the currently claimed zoom tag, if any.
    #[inline]
    pub(crate) fn tag(&self) -> Option<HeroTag> {
        self.zoom_tag.get()
    }
}

/// Static modifier attaching a `SharedTransition` row on mount.
pub(crate) struct StaticSharedTransition {
    pub(crate) tag: HeroTag,
    pub(crate) mode: HeroTransitionMode,
    pub(crate) role: SharedTransitionRole,
}

impl Modifier for StaticSharedTransition {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        if self.mode == HeroTransitionMode::Native && !self.tag.is_empty() {
            cx.tx
                .edit::<SharedTransition>(node)
                .tag(self.tag.as_ref())
                .mode(self.mode)
                .role(self.role);
        }
    }
}

/// The nearest router's active guards, including guards inside nested pages.
#[derive(Clone, Copy)]
pub(crate) struct DismissGuard(pub(crate) Memo<bool>);

/// Reactive modifier keeping a node's `SharedTransition` row synced with `compute`.
pub(crate) struct ReactiveSharedTransition<F>(pub(crate) F);

impl<F> Modifier for ReactiveSharedTransition<F>
where
    F: Fn() -> Option<(HeroTag, HeroTransitionMode, SharedTransitionRole)> + 'static,
{
    fn apply(self, _cx: &mut MountCx<'_>, node: NodeId) {
        let scope = current_scope_id();
        let compute = self.0;
        let guard = try_use_context::<DismissGuard>();
        let mut prev = None;
        create_effect_with_payload_in_scope(scope, move |payload| {
            let next = compute().map(|(tag, mode, role)| {
                let held = role == SharedTransitionRole::ZoomDestination && guard.is_some_and(|g| g.0.get());
                (tag, mode, role, held)
            });
            if next == prev {
                return;
            }
            let _ = with_mount_cx(payload, |cx| {
                if !cx.tx.store().is_live(node) {
                    return;
                }
                match &next {
                    Some((tag, mode, role, held)) if !tag.is_empty() => {
                        cx.tx
                            .edit::<SharedTransition>(node)
                            .tag(tag.as_ref())
                            .mode(*mode)
                            .role(*role)
                            .prevent_dismiss(*held);
                    }
                    _ => {
                        if cx.tx.store().has::<SharedTransition>(node) {
                            cx.tx.detach::<SharedTransition>(node);
                        }
                    }
                }
            });
            prev = next;
        });
    }
}

/// Declarative shared-element wrapper that coordinates native shared-element / zoom transitions
/// by default on every platform (Web CSS Cross-Document View Transitions, iOS 18+ UIKit & SwiftUI
/// zoom transitions, Android Views & Compose shared-element + predictive back) and falls back
/// automatically to compositor-only [`Transform2D`] spring flights on all other hosts (or when
/// opted out via [`Hero::cross_platform`]).
pub struct Hero {
    tag: HeroTag,
    mode: HeroTransitionMode,
    role: SharedTransitionRole,
    spring: Option<SpringSpec>,
    border_radius: Option<f32>,
    style: Option<TypedStyle>,
    test_id: Option<String>,
    child: AnyView,
}

impl Hero {
    /// Wraps `child` as a shared element identified by `tag`.
    ///
    /// Uses [`HeroTransitionMode::Native`] by default on all platforms.
    pub fn new<V: View + 'static>(tag: impl Into<HeroTag>, child: V) -> Self {
        Self {
            tag: tag.into(),
            mode: HeroTransitionMode::Native,
            role: SharedTransitionRole::Element,
            spring: None,
            border_radius: None,
            style: None,
            test_id: None,
            child: AnyView::new(child),
        }
    }

    /// Wraps a destination screen or overlay `child` whose presentation zooms from the matching
    /// `tag` source element on native iOS 18+ and Android hosts (useful for standalone detail
    /// overlays outside a stack [`super::Outlet`]).
    pub fn zoom_destination<V: View + 'static>(tag: impl Into<HeroTag>, child: V) -> Self {
        Self {
            tag: tag.into(),
            mode: HeroTransitionMode::Native,
            role: SharedTransitionRole::ZoomDestination,
            spring: None,
            border_radius: None,
            style: None,
            test_id: None,
            child: AnyView::new(child),
        }
    }

    /// Configures whether this hero uses platform-native transitions ([`HeroTransitionMode::Native`],
    /// default) or forces the engine's cross-platform spring flight ([`HeroTransitionMode::CrossPlatform`]).
    #[inline]
    pub fn transition_mode(mut self, mode: HeroTransitionMode) -> Self {
        self.mode = mode;
        self
    }

    /// Opts out of platform-native zoom / CSS `view-transition-name` emission, forcing the
    /// cross-platform spring [`crate::HeroStore`] flight everywhere.
    #[inline]
    pub fn cross_platform(mut self) -> Self {
        self.mode = HeroTransitionMode::CrossPlatform;
        self
    }

    /// Overrides the [`SpringSpec`] used when flying into this hero.
    #[inline]
    pub fn spring(mut self, spec: SpringSpec) -> Self {
        self.spring = Some(spec);
        self
    }

    /// Declares this hero's resting uniform corner radius (dp) for smooth cross-route corner
    /// radius interpolation. Non-finite values (`NaN`, `±inf`) are ignored.
    #[inline]
    pub fn border_radius(mut self, radius: f32) -> Self {
        if radius.is_finite() {
            self.border_radius = Some(radius.max(0.0));
        }
        self
    }

    /// Applies a base [`TypedStyle`] to the hero wrapper node.
    #[inline]
    pub fn style(mut self, style: TypedStyle) -> Self {
        self.style = Some(style);
        self
    }

    /// Attaches a `test_id` for headless/E2E queries.
    #[inline]
    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.test_id = Some(id.into());
        self
    }
}

impl View for Hero {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let mut base_style = self.style.unwrap_or_default();
        if let Some(radius) = self.border_radius {
            base_style = base_style.border_radius(radius);
        }
        let mode = self.mode;
        let role = self.role;

        let Some(registry) = try_use_hero_registry() else {
            let mut node = Node::new()
                .style(base_style)
                .with(StaticSharedTransition {
                    tag: self.tag,
                    mode,
                    role,
                })
                .child(self.child);
            if let Some(tid) = self.test_id {
                node = node.test_id(tid);
            }
            node.mount(cx, target);
            return;
        };
        registry.attach_to_surface(cx);

        let tag = self.tag;
        let spring = self.spring;
        let radius_dp = self.border_radius.unwrap_or(0.0);
        let scope = current_scope_id();
        let mount_rev = Signal::new_in_scope(scope, 0u64);

        let had_prior_source = registry.has_source_for(tag.as_ref());
        let native_zoom_active = mode == HeroTransitionMode::Native && host_supports_native_zoom();
        if native_zoom_active && role == SharedTransitionRole::Element && had_prior_source
            && let Some(slot_zoom) = try_use_context::<ZoomSlotContext>()
        {
            slot_zoom.claim(tag.clone());
            let release_tag = tag.clone();
            on_cleanup(move || slot_zoom.release(release_tag.as_ref()));
        }

        let mount_id = registry.register_mount(tag.clone(), mount_rev);

        let cleanup_tag = tag.clone();
        on_cleanup(move || {
            registry.on_unmount(cleanup_tag.as_ref(), mount_id);
        });

        let style_tag = tag.clone();
        let animated_style = Memo::new_in_scope(scope, move || {
            let _ = mount_rev.get();
            // When the host owns native zoom presentation for this hero, skip competing
            // client-side FLIP transforms so the OS zoom transition animates cleanly.
            let suppress_flip = mode == HeroTransitionMode::Native && host_supports_native_zoom();
            if !suppress_flip
                && let Some((flip, animates_radius)) =
                    registry.sample_style_overlay_for_mount(style_tag.as_ref(), mount_id)
                && (!flip.is_identity() || animates_radius)
            {
                let mut s = base_style.clone();
                if !flip.is_identity() {
                    s = s.transform(
                        Transform2D::translate(flip.translate_x, flip.translate_y)
                            .with_scale_xy(flip.scale_x, flip.scale_y),
                    );
                }
                if animates_radius {
                    s = s.border_radius(flip.border_radius);
                }
                return s;
            }
            base_style.clone()
        });

        let st_tag = tag.clone();
        let shared_transition_mod = ReactiveSharedTransition(move || {
            if mode == HeroTransitionMode::CrossPlatform {
                return None;
            }
            if role == SharedTransitionRole::ZoomDestination {
                return Some((st_tag.clone(), mode, role));
            }
            let _ = mount_rev.get();
            // On Web (hydrated SPA), omit `view-transition-name` strictly while an in-page
            // client-side FLIP flight is actively running so it never conflicts with `Transform2D`,
            // keeping the name present at rest for cross-document View Transitions.
            let in_client_flight = !host_supports_native_zoom()
                && registry
                    .sample_style_overlay_for_mount(st_tag.as_ref(), mount_id)
                    .is_some_and(|(flip, anim_r)| !flip.is_identity() || anim_r);
            if in_client_flight {
                None
            } else {
                Some((st_tag.clone(), mode, role))
            }
        });

        let layout_tag = tag;
        let mut node = Node::new()
            .style(animated_style)
            .with(shared_transition_mod)
            .on_layout(move |ev_cx| {
                let ev = ev_cx.event();
                registry.on_layout(
                    layout_tag.as_ref(),
                    mount_id,
                    HeroRect::new(ev.x(), ev.y(), ev.width(), ev.height(), radius_dp),
                    spring,
                );
            })
            .child(self.child);

        if let Some(tid) = self.test_id {
            node = node.test_id(tid);
        }
        node.mount(cx, target);
    }
}
