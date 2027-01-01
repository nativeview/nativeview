//! [`KeepAliveSwitch`]: shows the view of one active key and retains the views of the others.

use core::panic::Location;
use std::hash::Hash;
use std::marker::PhantomData;
use std::rc::Rc;

use nativeview_reactive::{
    LocalSignal, ScopeId, create_child_scope, create_child_scope_at,
    create_effect_with_payload_in_scope, create_keyed_child_scope, current_scope_id, in_scope,
    untrack, with_scope_snapshot,
};
use nativeview_store::{Length, NodeId};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    Display, Interaction, Layout, PointerEvents, Position, Visibility, Visual,
};

use super::{KeepAlive, RetainPolicy, RetainSet, RetainSlot, SuspendedHideMode};
use crate::context::{ChildTarget, MountCx, with_mount_cx};
use crate::control::hash_scope_key;
use crate::modifier::AriaProps;
use crate::node::Node;
use crate::origins::WrittenBy;
use crate::prop::{IntoProp, Prop};
use crate::region::{RegionChild, RegionId};
use crate::view::{AnyView, View};

type KeepAliveFn<K> = Rc<dyn Fn(&K) -> KeepAlive>;

/// Keyed view switcher that keeps views of inactive keys mounted but hidden.
///
/// Each key's view is mounted once into a wrapper node. Switching `active_key` hides the
/// outgoing wrapper ([`SuspendedHideMode`], `aria-hidden`) and suspends its scope, so its effects
/// do no work; switching back shows the same nodes and runs effects that became dirty while
/// hidden once. Hidden views are bounded by a [`RetainPolicy`]; an evicted view is disposed after
/// saving its `StateSlab` state and resumes from it when its key becomes active again.
///
/// ```rust
/// use nativeview_reactive::Signal;
/// use nativeview_view::{KeepAliveSwitch, Node, RetainPolicy, Text};
///
/// # nativeview_tables::tables::register_core_tables();
/// # let mut surface = nativeview_view::ReactiveSurface::new(
/// #     nativeview_abi::SurfaceId::from_raw_or_null(1), || {
/// let tab = Signal::new(0u32);
/// KeepAliveSwitch::new(tab, |&t: &u32| Node::new().child(Text(format!("Tab {t}"))))
///     .retain(RetainPolicy::new(3))
/// # });
/// # surface.reconcile(nativeview_abi::FrameId(1));
/// ```
pub struct KeepAliveSwitch<K: 'static, V, F> {
    active_key: Prop<K>,
    render: F,
    policy: RetainPolicy,
    hide_mode: SuspendedHideMode,
    keep_alive_for: Option<KeepAliveFn<K>>,
    place: &'static Location<'static>,
    _marker: PhantomData<fn() -> V>,
}

impl<K, V, F> KeepAliveSwitch<K, V, F>
where
    K: Clone + Eq + Hash + 'static,
    V: View + 'static,
    F: Fn(&K) -> V + 'static,
{
    /// Creates a switch showing `render(&key)` for the reactive `active_key`.
    #[track_caller]
    #[inline]
    pub fn new<M>(active_key: impl IntoProp<K, M>, render: F) -> Self {
        Self {
            active_key: active_key.into_prop(),
            render,
            policy: RetainPolicy::default(),
            hide_mode: SuspendedHideMode::default(),
            keep_alive_for: None,
            place: Location::caller(),
            _marker: PhantomData,
        }
    }

    /// Bounds the hidden views ([`RetainPolicy::default`] keeps 7).
    #[inline]
    pub fn retain(mut self, policy: RetainPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Sets how hidden views are hidden.
    #[inline]
    pub fn hide_mode(mut self, hide_mode: SuspendedHideMode) -> Self {
        self.hide_mode = hide_mode;
        self
    }

    /// Classifies keys leaving the screen (e.g. pin one tab, unmount another).
    #[inline]
    pub fn keep_alive_for(mut self, f: impl Fn(&K) -> KeepAlive + 'static) -> Self {
        self.keep_alive_for = Some(Rc::new(f));
        self
    }
}

struct SwitchSlot {
    wrapper_scope: ScopeId,
    content_scope: ScopeId,
    region: RegionId,
    active: LocalSignal<bool>,
}

impl RetainSlot for SwitchSlot {
    fn scope(&self) -> ScopeId {
        self.content_scope
    }

    fn owner_scope(&self) -> ScopeId {
        self.wrapper_scope
    }

    fn region(&self) -> RegionId {
        self.region
    }

    fn set_hidden(&self, hidden: bool) {
        self.active.set(!hidden);
    }
}

impl<K, V, F> View for KeepAliveSwitch<K, V, F>
where
    K: Clone + Eq + Hash + 'static,
    V: View + 'static,
    F: Fn(&K) -> V + 'static,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let palette = target.token_palette();
        let container = target.push_group(cx);
        let owner = current_scope_id();
        let Some(switch_scope) = create_child_scope_at(owner, self.place) else {
            return;
        };
        let active_key = self.active_key;
        let render = Rc::new(self.render);
        let hide_mode = self.hide_mode;
        let keep_alive_for = self.keep_alive_for;

        let mut hidden = RetainSet::<K, SwitchSlot>::new(switch_scope, self.policy);
        let mut shown: Option<(K, SwitchSlot)> = None;
        let mut order: Vec<RegionChild> = Vec::new();

        create_effect_with_payload_in_scope(switch_scope, move |payload| {
            let pressure = hidden.track_pressure();
            let next = active_key.with(Clone::clone);
            untrack(|| {
                let _ = with_mount_cx(payload, |cx| {
                    if shown.as_ref().is_none_or(|(key, _)| *key != next) {
                        // What goes, goes before the next view is built: it takes the place of the
                        // old one, and both never need memory at the same time.
                        let returning = hidden.show(&next);
                        if let Some((key, slot)) = shown.take() {
                            let keep = keep_alive_for
                                .as_ref()
                                .map_or(KeepAlive::Inherit, |f| f(&key));
                            hidden.hide(cx, key, slot, keep);
                        }
                        hidden.trim(cx, pressure);
                        let slot = returning.or_else(|| {
                            let snapshot = hidden.take_snapshot(&next);
                            mount_slot(
                                cx,
                                palette,
                                container,
                                switch_scope,
                                &next,
                                hide_mode,
                                snapshot,
                                &render,
                            )
                        });
                        shown = slot.map(|slot| (next, slot));
                    } else {
                        hidden.trim(cx, pressure);
                    }

                    order.clear();
                    order.extend(
                        hidden
                            .iter()
                            .map(|(_, slot)| RegionChild::Group(slot.region)),
                    );
                    order.extend(
                        shown
                            .iter()
                            .map(|(_, slot)| RegionChild::Group(slot.region)),
                    );
                    cx.regions_mut().replace_group_children(container, &order);
                });
            });
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn mount_slot<K, V, F>(
    cx: &mut MountCx<'_>,
    palette: Option<nativeview_store::TokenPaletteId>,
    container: RegionId,
    owner: ScopeId,
    key: &K,
    hide_mode: SuspendedHideMode,
    snapshot: Option<Vec<u8>>,
    render: &Rc<F>,
) -> Option<SwitchSlot>
where
    K: Clone + Hash + 'static,
    V: View + 'static,
    F: Fn(&K) -> V + 'static,
{
    let wrapper_scope = create_keyed_child_scope(owner, hash_scope_key(key))?;
    let content_scope = create_child_scope(wrapper_scope)?;
    let region = cx.regions_mut().create_detached_group(container);
    let active = LocalSignal::new_in_scope(wrapper_scope, true);
    let content = ScopedMount {
        scope: content_scope,
        key: key.clone(),
        snapshot,
        render: Rc::clone(render),
        _marker: PhantomData,
    };
    in_scope(wrapper_scope, || {
        let by = WrittenBy::now();
        let wrapper = Node::added(by)
            .style(by.style(TypedStyle::new(), |s| {
                s.display(Display::Flex)
                    .flex_col()
                    .width_pct(100.0)
                    .flex_grow(1.0)
                    .min_height_px(0.0)
            }))
            .with(SwitchVisibilityModifier { active, hide_mode })
            .aria(AriaProps::new().hidden(move || !active.get()))
            .child_any(AnyView::passed_on(content));
        wrapper.mount(cx, &mut ChildTarget::region(region, palette));
    });
    Some(SwitchSlot {
        wrapper_scope,
        content_scope,
        region,
        active,
    })
}

/// Zero-alloc wrapper modifier that toggles `DisplayNone` / `VisibilityHidden` directly in the
/// `Layout`, `Visual`, and `Interaction` tables without allocating a `TypedStyle` per toggle.
struct SwitchVisibilityModifier {
    active: LocalSignal<bool>,
    hide_mode: SuspendedHideMode,
}

impl crate::modifier::Modifier for SwitchVisibilityModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let active = self.active;
        let hide_mode = self.hide_mode;
        let scope = current_scope_id();
        let _ = cx;
        create_effect_with_payload_in_scope(scope, move |payload| {
            let is_active = active.get();
            let _ = with_mount_cx(payload, |cx| match hide_mode {
                SuspendedHideMode::DisplayNone => {
                    cx.tx.edit::<Layout>(node).display(if is_active {
                        Display::Flex
                    } else {
                        Display::None
                    });
                    cx.tx.edit::<Visual>(node).visibility(Visibility::Visible);
                    cx.tx
                        .edit::<Interaction>(node)
                        .pointer_events(Some(if is_active {
                            PointerEvents::Auto
                        } else {
                            PointerEvents::None
                        }));
                }
                SuspendedHideMode::VisibilityHidden => {
                    let layout = cx.tx.edit::<Layout>(node).display(Display::Flex);
                    if is_active {
                        layout
                            .position(Position::Relative)
                            .inset_top(Length::AUTO)
                            .inset_right(Length::AUTO)
                            .inset_bottom(Length::AUTO)
                            .inset_left(Length::AUTO);
                    } else {
                        layout
                            .position(Position::Absolute)
                            .inset_top(Length::points(0.0))
                            .inset_right(Length::points(0.0))
                            .inset_bottom(Length::points(0.0))
                            .inset_left(Length::points(0.0));
                    }
                    cx.tx.edit::<Visual>(node).visibility(if is_active {
                        Visibility::Visible
                    } else {
                        Visibility::Hidden
                    });
                    cx.tx
                        .edit::<Interaction>(node)
                        .pointer_events(Some(if is_active {
                            PointerEvents::Auto
                        } else {
                            PointerEvents::None
                        }));
                }
            });
        });
    }
}

/// Mounts `render(&key)` inside `scope`, resuming `snapshot` state when present.
struct ScopedMount<K, V, F> {
    scope: ScopeId,
    key: K,
    snapshot: Option<Vec<u8>>,
    render: Rc<F>,
    _marker: PhantomData<fn() -> V>,
}

impl<K: 'static, V: View + 'static, F: Fn(&K) -> V + 'static> View for ScopedMount<K, V, F> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Self {
            scope,
            key,
            snapshot,
            render,
            ..
        } = self;
        match snapshot {
            Some(bytes) => {
                let _ = with_scope_snapshot(scope, &bytes, || render(&key).mount(cx, target));
            }
            None => in_scope(scope, || render(&key).mount(cx, target)),
        }
    }
}
