//! One conditional global Back listener per navigation tree. Targets register once,
//! so enabling an ancestor later cannot reorder it ahead of its descendants.
use nativeview_abi::{CLOSE_KEY_GO_BACK, InteractionEvent};
use nativeview_app::use_direct_host;
use nativeview_reactive::{
    Callback, LocalSignal, Memo, ReadSignal, ScopeId, Signal, create_effect, current_scope_id,
    in_scope, on_cleanup, parent_scope_of, provide_context, try_use_context, use_is_active,
};
use nativeview_store::{NodeStore, NvTable};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, Overlay, OverlayFlags, OverlayLayer};
use nativeview_view::{ChildTarget, MountCx, Node, Show, View};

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
                && (flags.contains(OverlayFlags::CLOSE_ON_ESCAPE)
                    || ov.layer() == OverlayLayer::Modal)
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

#[derive(Clone, Copy)]
pub(super) struct Handlers {
    root: ScopeId,
    targets: LocalSignal<Vec<Target>>,
}

impl Handlers {
    pub(super) fn new(root: ScopeId) -> Self {
        Self { root, targets: LocalSignal::new_in_scope(root, Vec::new()) }
    }

    fn current(self) -> Option<Target> {
        self.targets.try_with(|targets| {
            targets.iter().rev().copied().find(|t| {
                t.active.try_read().unwrap_or(false) && t.can_go_back.try_read().unwrap_or(false)
            })
        }).ok().flatten()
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
        // Keep the listener above retained screens so that suspending a screen
        // also removes its BackHandler fact, even while its own effects sleep.
        let current = Memo::new(move || handlers.current().map(|t| t.gesture.active));
        create_effect(move || {
            let selected = current.get();
            if let Some(old) = handlers.previewing()
                && selected != Some(old.active)
            {
                old.reset();
            }
        });
        let layers = BackLayers::for_surface(cx);
        Show::new(move || current.get().is_some(), move || {
            let layers = layers.clone();
            Node::new()
                .style(TypedStyle::new().display(Display::None))
                .global_key_target(true)
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let e = cx.event();
                    if e.key() != CLOSE_KEY_GO_BACK || e.repeat() || e.is_composing()
                        || e.meta() || e.ctrl() || e.alt() || e.shift()
                        || store_has_close_owning_overlay(cx.store())
                    {
                        return;
                    }
                    let Some(t) = handlers.current() else { return };
                    if layers.precedes_stack(t.owner) {
                        return;
                    }
                    t.gesture.cancel_ancestors();
                    let interactive = t.gesture.is_external();
                    t.gesture.cancel();
                    if t.invoke.try_call(interactive).unwrap_or(false) {
                        cx.prevent_default();
                        cx.stop_propagation();
                    }
                })
        })
        .mount(cx, target);
    }
}
