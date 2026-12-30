//! One conditional global Back listener per navigation tree. Targets register once,
//! so enabling an ancestor later cannot reorder it ahead of its descendants.
use nativeview_abi::{CLOSE_KEY_GO_BACK, InteractionEvent};
use nativeview_app::use_direct_host;
use nativeview_reactive::{
    Callback, LocalSignal, Memo, ReadSignal, ScopeId, Signal, StoredValue, catch_boundary_panic,
    create_child_scope, current_scope_id, dispose_scope_with_payload, in_scope, on_cleanup,
    on_node_cleanup, parent_scope_of, provide_context, throw_error, try_use_context, use_is_active,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Display;
use nativeview_view::{ChildTarget, Modifier, MountCx, Node, Show, View, on_reconcile_end};

use super::BackGestureState;
use crate::{EdgeSwipeOutcome, NavigationError, Navigator, Routable, try_use_is_focused};
use crate::view_ui::closing::quit;
use crate::view_ui::contact::Recognizer;
use crate::view_ui::navigation::BackLayers;

#[derive(Clone, Copy)]
struct Target {
    gesture: BackGestureState,
    system: bool,
    active: ReadSignal<bool>,
    can_go_back: Memo<bool>,
    owner: Option<Signal<u64>>,
    invoke: Callback<bool, bool>,
}

impl Target {
    fn available(self) -> bool {
        self.system && self.active.try_read().unwrap_or(false)
            && self.can_go_back.try_read().unwrap_or(false)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Handlers {
    root: ScopeId,
    targets: LocalSignal<Vec<Target>>,
    layers: StoredValue<BackLayers>,
}

impl Handlers {
    pub(super) fn new(root: ScopeId) -> Self {
        Self {
            root,
            targets: LocalSignal::new_in_scope(root, Vec::new()),
            layers: StoredValue::new_in_scope(root, BackLayers::default()),
        }
    }

    pub(super) fn allows_pointer(
        self, scope: ScopeId, store: &NodeStore, viewport: NodeId,
    ) -> bool {
        self.layers.with(|layers| {
            layers.allows_pointer(scope) && !layers.overlays(store).blocks_pointer(viewport)
        })
    }

    fn current(self) -> Option<Target> {
        let layers = self.layers.try_read().ok()?;
        self.targets.try_with(|targets| {
            targets.iter().rev().copied().find(|t| {
                t.available() && layers.allows_back(t.gesture.scope, t.owner)
                    && t.gesture.tracking.try_with(|state| !state.back_blocked).unwrap_or(false)
            })
        }).ok().flatten()
    }

    fn observe(self, store: &NodeStore) {
        // A predictive sample has no event context. Cache the same top-layer
        // decision for each viewport after the store settles, including reparenting.
        let layers = self.layers.read();
        let overlays = layers.overlays(store);
        let _ = self.targets.try_with_untracked(|targets| {
            for target in targets {
                let gesture = target.gesture;
                let covered = gesture.tracking.try_write(|state| {
                    state.back_blocked = overlays.blocks_back(state.viewport);
                    overlays.blocks_pointer(state.viewport)
                });
                // Losing the page to a new overlay ends the whole contact,
                // even if the overlay disappears again before the lift.
                if (covered.unwrap_or(false) || !layers.allows_pointer(gesture.scope))
                    && gesture.dragging().is_some()
                {
                    gesture.reset();
                }
            }
        });
        if let Some(old) = self.previewing()
            && self.current().is_none_or(|t| t.gesture.active != old.active)
        {
            old.reset();
        }
    }

    fn remove(self, gesture: BackGestureState) {
        let _ = self.targets.try_write(|items| {
            items.retain(|t| t.gesture.active != gesture.active);
        });
    }

    fn previewing(self) -> Option<BackGestureState> {
        self.targets.try_with_untracked(|targets| {
            targets.iter().map(|t| t.gesture).find(|g| g.is_external())
        }).ok().flatten()
    }

    pub(super) fn cancel_preview(self) -> bool {
        if let Some(gesture) = self.previewing() {
            gesture.reset();
            return true;
        }
        false
    }

    pub(super) fn progress(self, progress: f32, allowed: bool) -> EdgeSwipeOutcome {
        let target = self.current().filter(|_| allowed && progress.is_finite());
        let Some(target) = target else {
            return if self.cancel_preview() {
                EdgeSwipeOutcome::Cancelled
            } else {
                EdgeSwipeOutcome::Ignored
            };
        };
        if let Some(old) = self.previewing()
            && old.active != target.gesture.active
        {
            old.reset();
        }
        // A start and cancellation may arrive without a render between them.
        // Settle an earlier commit before the new gesture can take its place.
        if !target.gesture.is_external()
            && let Some(start) = target.gesture.tracking.with(|s| s.before_preview)
        {
            let _ = start.try_call(());
            if !target.available() {
                return EdgeSwipeOutcome::Ignored;
            }
        }
        target.gesture.preview(progress)
    }
}

impl BackGestureState {
    /// The listener and frame clock can outlive a page or run in a different
    /// scope. Deliver failures to the same boundary as a local page event.
    pub(in crate::view_ui) fn dispatch_back(self, invoke: impl FnOnce() -> bool) -> bool {
        if !self.tracking.is_alive() {
            return false;
        }
        in_scope(self.scope, || match catch_boundary_panic(invoke) {
            Ok(handled) => handled,
            Err(error) => {
                self.reset();
                self.handlers.remove(self);
                throw_error(error);
                true
            }
        })
    }
}

/// A preview is scenery. A navigation boundary inside it can never take Back.
#[derive(Clone, Copy)]
pub(in crate::view_ui) struct Preview;

#[derive(Clone, Copy)]
pub(in crate::view_ui) struct SystemBackBridge {
    gesture: BackGestureState,
    enabled: bool,
    owner: Option<Signal<u64>>,
    can_go_back: Memo<bool>,
    invoke: Callback<bool, bool>,
}

impl SystemBackBridge {
    pub(in crate::view_ui) fn new(
        gesture: BackGestureState,
        enabled: bool,
        can_go_back: impl Fn() -> bool + 'static,
        invoke: impl Fn(bool) -> bool + 'static,
    ) -> Self {
        let focus = parent_scope_of(current_scope_id())
            .and_then(|parent| in_scope(parent, try_use_is_focused));
        Self {
            gesture,
            enabled: enabled && try_use_context::<Preview>().is_none(),
            owner: None,
            can_go_back: Memo::new(move || {
                focus.is_none_or(|f| f.try_read().unwrap_or(false)) && can_go_back()
            }),
            invoke: Callback::new(invoke),
        }
    }

    pub(in crate::view_ui) fn router<R: Routable>(
        nav: Navigator<R>, gesture: BackGestureState, enabled: bool,
    ) -> Self {
        let host = use_direct_host();
        let mut bridge = Self::new(
            gesture,
            enabled,
            move || {
                let _ = nav.rev.get();
                let unsaved = nav.has_unsaved();
                nav.can_pop_sync() || unsaved
            },
            move |_| match nav.pop_or_dismiss() {
                Ok(_) | Err(NavigationError::Held) => true,
                Err(NavigationError::CannotPopRoot) if nav.has_unsaved() => {
                    let host = host.clone();
                    nav.end_app(move || quit(&host));
                    true
                }
                Err(_) => false,
            },
        );
        bridge.owner = Some(nav.rev);
        bridge
    }

    /// The nested outlet previews its own page but commits through the same
    /// router (including its leave guards, modal ordering and system opt-out).
    pub(in crate::view_ui) fn nested(
        gesture: BackGestureState,
        available: impl Fn() -> bool + 'static,
    ) -> Option<Self> {
        let parent = try_use_context::<Self>()?;
        let mut nested = Self::new(gesture, parent.enabled, available, move |interactive| {
            parent.invoke.try_call(interactive).unwrap_or(false)
        });
        nested.owner = parent.owner;
        Some(nested)
    }
}

impl View for SystemBackBridge {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        provide_context(self);
        let gesture = self.gesture;
        let handlers = gesture.handlers;
        if self.enabled || gesture.edge_swipe_enabled {
            // A custom shell can handle Back even without mounting an outlet.
            gesture.tracking.with_mut(|state| state.viewport = target.parent(cx));
            let item = Target {
                gesture,
                system: self.enabled,
                active: use_is_active(),
                owner: self.owner,
                can_go_back: self.can_go_back,
                invoke: self.invoke,
            };
            let _ = handlers.targets.try_write(|items| items.push(item));
            on_cleanup(move || handlers.remove(gesture));
        }
        if current_scope_id() != handlers.root {
            return;
        }
        handlers.layers.set(BackLayers::for_surface(cx));
        // A sleeping root cannot unmount its own listener. The surface owns
        // this observer until the navigation tree goes away.
        let Some(observer) = create_child_scope(ScopeId::ROOT) else { return };
        on_node_cleanup(observer, move |payload, disposing| {
            if !disposing {
                dispose_scope_with_payload(observer, payload);
            }
        });
        in_scope(observer, || {
            // Pointer-only boundaries also yield to layers opened mid-drag.
            on_reconcile_end(move |tx, _| handlers.observe(tx.store())).apply(cx, NodeId::ROOT);
            handlers.listener().mount(cx, target);
        });
    }
}

impl Handlers {
    fn listener(self) -> impl View {
        let enabled = Memo::new(move || {
            self.targets.try_with(|targets| targets.iter().copied().any(Target::available))
                .unwrap_or(false)
        });
        Show::new(enabled, move || {
            Node::new()
                .style(TypedStyle::new().display(Display::None))
                .global_key_target(true)
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let e = cx.event();
                    if e.key() != CLOSE_KEY_GO_BACK || e.repeat() || e.is_composing()
                        || e.meta() || e.ctrl() || e.alt() || e.shift()
                    {
                        return;
                    }
                    let Some(t) = self.current() else { return };
                    t.gesture.cancel_ancestors();
                    let interactive = t.gesture.is_external();
                    t.gesture.cancel();
                    if t.gesture.dispatch_back(|| t.invoke.try_render(interactive).unwrap_or(false)) {
                        cx.prevent_default();
                        cx.stop_propagation();
                    }
                })
        })
    }
}
