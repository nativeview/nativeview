//! One conditional global Back listener per navigation tree. Targets register once,
//! so enabling an ancestor later cannot reorder it ahead of its descendants.
use nativeview_abi::{CLOSE_KEY_GO_BACK, InteractionEvent};
use nativeview_app::use_direct_host;
use nativeview_reactive::{
    Callback, LocalSignal, Memo, ReadSignal, ScopeId, Signal, StoredValue, create_child_scope,
    current_scope_id, dispose_scope_with_payload, in_scope, on_cleanup, on_node_cleanup,
    parent_scope_of, provide_context, try_use_context, use_is_active,
};
use nativeview_store::{NodeStore, NvTable};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, Overlay, OverlayFlags, OverlayLayer};
use nativeview_view::{ChildTarget, MountCx, Node, Show, View, on_reconcile_end};

use super::BackGestureState;
use crate::{EdgeSwipeOutcome, NavigationError, Navigator, Routable, try_use_is_focused};
use crate::view_ui::closing::quit;
use crate::view_ui::navigation::BackLayers;

/// Returns `true` when any live, connected top-layer [`Overlay`] currently owns close requests
/// (`Escape` / `GoBack`), so the router yields Back to static `#0 CloseRequestAction` first.
pub(in crate::view_ui) fn store_has_close_owning_overlay(store: &NodeStore) -> bool {
    let Some(storage) = store.table_storage(Overlay::slot()) else {
        return false;
    };
    storage.owners.iter().any(|&id| {
        if !store.is_live(id) || !store.is_connected(id) {
            return false;
        }
        store.try_row::<Overlay>(id).is_some_and(|ov| {
            let flags = ov.options();
            flags.contains(OverlayFlags::OPEN)
                && (flags.closes_on_escape() || ov.layer() == OverlayLayer::Modal
                    || (ov.layer() == OverlayLayer::Menu && !flags.contains(OverlayFlags::MANUAL)))
                && !nativeview_engine::semantics::is_subtree_inert(store, id)
        })
    })
}

#[derive(Clone, Copy)]
struct Target {
    gesture: BackGestureState,
    active: ReadSignal<bool>,
    can_go_back: Memo<bool>,
    owner: Option<Signal<u64>>,
    invoke: Callback<bool, bool>,
}

impl Target {
    fn available(self) -> bool {
        self.active.try_read().unwrap_or(false) && self.can_go_back.try_read().unwrap_or(false)
    }
}

/// Predictive callbacks have no event context. Keep the last reconciled
/// overlay decision next to the surface's live modal/drawer ordering.
#[derive(Default)]
struct Surface {
    layers: BackLayers,
    overlay: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Handlers {
    root: ScopeId,
    targets: LocalSignal<Vec<Target>>,
    surface: StoredValue<Surface>,
}

impl Handlers {
    pub(super) fn new(root: ScopeId) -> Self {
        Self {
            root,
            targets: LocalSignal::new_in_scope(root, Vec::new()),
            surface: StoredValue::new_in_scope(root, Surface::default()),
        }
    }

    fn current(self) -> Option<Target> {
        let surface = self.surface.try_read().ok()?;
        self.targets.try_with(|targets| {
            targets.iter().rev().copied().find(|t| {
                t.available() && surface.layers.allows(t.gesture.scope, t.owner)
            })
        }).ok().flatten()
    }

    fn observe(self, store: &NodeStore) {
        let overlay = store_has_close_owning_overlay(store);
        let _ = self.surface.try_write(|s| s.overlay = overlay);
        if let Some(old) = self.previewing()
            && (overlay || self.current().is_none_or(|t| t.gesture.active != old.active))
        {
            old.reset();
        }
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
        let blocked = self.surface.try_with(|s| s.overlay).unwrap_or(true);
        let target = self.current().filter(|_| !blocked && allowed && progress.is_finite());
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
        target.gesture.preview(progress)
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
        if self.enabled {
            let item = Target {
                gesture,
                active: use_is_active(),
                owner: self.owner,
                can_go_back: self.can_go_back,
                invoke: self.invoke,
            };
            let _ = handlers.targets.try_write(|items| items.push(item));
            on_cleanup(move || {
                let _ = handlers.targets.try_write(|items| {
                    items.retain(|t| t.gesture.active != gesture.active);
                });
            });
        }
        if current_scope_id() != handlers.root {
            return;
        }
        handlers.surface.with_mut(|s| s.layers = BackLayers::for_surface(cx));
        // A sleeping root cannot unmount its own listener. The surface owns
        // this observer until the navigation tree goes away.
        let Some(observer) = create_child_scope(ScopeId::ROOT) else { return };
        on_node_cleanup(observer, move |payload, disposing| {
            if !disposing {
                dispose_scope_with_payload(observer, payload);
            }
        });
        in_scope(observer, || handlers.listener().mount(cx, target));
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
                .with(on_reconcile_end(move |tx, _| self.observe(tx.store())))
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let e = cx.event();
                    if e.key() != CLOSE_KEY_GO_BACK || e.repeat() || e.is_composing()
                        || e.meta() || e.ctrl() || e.alt() || e.shift()
                        || store_has_close_owning_overlay(cx.store())
                    {
                        return;
                    }
                    let Some(t) = self.current() else { return };
                    t.gesture.cancel_ancestors();
                    let interactive = t.gesture.is_external();
                    t.gesture.cancel();
                    if t.invoke.try_call(interactive).unwrap_or(false) {
                        cx.prevent_default();
                        cx.stop_propagation();
                    }
                })
        })
    }
}
