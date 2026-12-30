//! Reactive state, native spec/deferred synthesis, roving focus, focus restoration, and keyboard
//! dispatch for [`super`] (`context_menu`).

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::NodeId;
use nativeview_context_menu::{
    AccessoryAlignment, AccessoryEdge, AccessoryLocation, AccessoryTransition,
    CONTEXT_MENU_MAX_ACCESSORIES, ContextMenuDeferred, ContextMenuItem, ContextMenuSpec,
    DeferredResolution, MenuAccessory, MenuElementSize, PreviewConfig, PreviewSize,
};
use nativeview_engine::LayoutRect;
use nativeview_interop::traits::{ContainerSize, Locale, PointerKind, try_use_trait};
use nativeview_reactive::{Callback, CopyProp, LocalSignal, ReadSignal, try_use_context, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_view::{ChildrenFn, ControlledSignal, NodeRef};

use crate::focus::{FocusScope, current_focused_id, notify_focus_scope_restored, use_focus_scope};
use crate::overlay::CloseLatch;
use crate::presentation::PresentationMode;

use super::layout::{
    AccessoryLayoutInput, CustomStackInput, CustomStackLayout, DEFAULT_ACCESSORY_SIZE,
    DEFAULT_MENU_SIZE, DEFAULT_PREVIEW_SIZE, compute_custom_stack,
};
pub(super) use super::level::{MenuEntry, MenuLevelContext, SubmenuContext, handle_menu_keydown};

/// Lifecycle state for a [`super::Deferred`] async menu element (`UIDeferredMenuElement`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeferredState {
    /// Not yet requested (menu has not opened).
    #[default]
    Idle,
    /// Menu opened; asynchronous provider is loading items.
    Loading,
    /// Items resolved and ready to display.
    Ready,
    /// Provider failed to load items.
    Error,
}

#[derive(Clone)]
pub(super) struct RegisteredPreview {
    pub target_node_id: CopyProp<Option<NodeId>>,
    pub background_color: CopyProp<Option<u32>>,
    pub size_mode: CopyProp<Option<PreviewSize>>,
    pub class: CopyProp<StyleSpec>,
    pub nv_style: CopyProp<Option<TypedStyle>>,
    pub children: ChildrenFn,
}

#[derive(Clone)]
pub(super) struct RegisteredAccessory {
    pub key: usize,
    pub node_ref: NodeRef,
    pub rect: ReadSignal<Option<LayoutRect>>,
    pub location: CopyProp<AccessoryLocation>,
    pub edge: CopyProp<AccessoryEdge>,
    pub alignment: CopyProp<AccessoryAlignment>,
    pub offset_x: CopyProp<f32>,
    pub offset_y: CopyProp<f32>,
    pub interactive: CopyProp<bool>,
    pub transition: CopyProp<AccessoryTransition>,
    pub transition_delay_ms: CopyProp<u16>,
    pub class: CopyProp<StyleSpec>,
    pub nv_style: CopyProp<Option<TypedStyle>>,
    pub children: ChildrenFn,
}

/// Handlers of entries that resolved later, by the generation of their menu.
type DeferredHandlers = Rc<RefCell<Vec<(u32, Callback<()>)>>>;

#[derive(Clone)]
pub(super) struct ContextMenuContext {
    pub open: ControlledSignal<bool>,
    pub latch: CloseLatch,
    pub disabled: CopyProp<bool>,
    pub presentation: LocalSignal<PresentationMode>,
    pub anchor_point: LocalSignal<Option<(f32, f32)>>,
    /// Bounds of the trigger when the menu was requested, in the space of `anchor_point`.
    pub pressed_rect: LocalSignal<Option<LayoutRect>>,
    pub spec: CopyProp<Option<ContextMenuSpec>>,
    pub deferred_prop: CopyProp<Option<ContextMenuDeferred>>,
    pub deferred_entries: LocalSignal<(u32, Vec<DeferredResolution>)>,
    pub deferred_handlers: DeferredHandlers,
    pub preview_config: CopyProp<Option<PreviewConfig>>,
    pub preferred_element_size: CopyProp<Option<MenuElementSize>>,
    pub trigger_ref: NodeRef,
    pub trigger_rect: ReadSignal<Option<LayoutRect>>,
    pub preview_node: NodeRef,
    pub preview_rect: ReadSignal<Option<LayoutRect>>,
    pub preview_count: LocalSignal<usize>,
    /// The layer behind the stack: it spans what `position: fixed` is laid out in.
    pub backdrop_node: NodeRef,
    pub backdrop_rect: ReadSignal<Option<LayoutRect>>,
    pub preview_slot: LocalSignal<Option<RegisteredPreview>>,
    pub content_ref: NodeRef,
    pub content_rect: ReadSignal<Option<LayoutRect>>,
    pub content_overlay_size: LocalSignal<Option<(f32, f32)>>,
    pub content_viewport: LocalSignal<Option<(f32, f32)>>,
    pub next_accessory_key: Rc<Cell<usize>>,
    pub accessories: LocalSignal<Vec<RegisteredAccessory>>,
    pub dismiss_revision: LocalSignal<u32>,
    /// Tracks whether a native OS context menu presentation is active (`WillOpen`..`DidClose`) so
    /// off-screen native `Preview` / interactive `Accessory` subtrees become opaque and hittable
    /// while mounted without disturbing the public `open` signal contract.
    pub native_presenting: LocalSignal<bool>,
    pub content_id: String,
    pub trigger_id: LocalSignal<String>,
    pub return_focus_id: LocalSignal<Option<String>>,
    pub focus_scope: Option<LocalSignal<FocusScope>>,
    pub label: CopyProp<Option<Cow<'static, str>>>,
    pub on_action: Option<Callback<u32>>,
    pub on_deferred_request: Option<Callback<u32>>,
    pub on_will_open: Option<Callback<()>>,
    pub on_did_open: Option<Callback<()>>,
    pub on_will_close: Option<Callback<()>>,
    pub on_did_close: Option<Callback<()>>,
    pub on_preview_press: Option<Callback<()>>,
}

impl ContextMenuContext {
    #[inline]
    pub fn is_native(&self) -> bool {
        matches!(
            self.presentation.get(),
            PresentationMode::Native | PresentationMode::NativePopup
        )
    }

    pub fn dismiss(&self) {
        if untrack(|| self.is_native()) {
            let _ = self.dismiss_revision.try_write(|rev| {
                *rev = rev.wrapping_add(1).max(1);
            });
        } else {
            self.set_open(false);
        }
    }

    pub fn register_preview(&self, entry: RegisteredPreview) {
        let _ = self.preview_count.try_write(|c| *c = c.saturating_add(1));
        let _ = self.preview_slot.try_set(Some(entry));
    }

    pub fn unregister_preview(&self) {
        let _ = self.preview_count.try_write(|c| {
            *c = c.saturating_sub(1);
            if *c == 0 {
                let _ = self.preview_slot.try_set(None);
            }
        });
    }

    #[inline]
    pub fn has_custom_extras(&self) -> bool {
        self.lifts_preview() || !self.accessories.with(Vec::is_empty)
    }

    pub fn register_accessory(&self, entry: RegisteredAccessory) {
        let _ = self.accessories.try_write(|list| {
            if let Some(existing) = list.iter_mut().find(|a| a.key == entry.key) {
                *existing = entry;
            } else {
                list.push(entry);
            }
        });
    }

    pub fn unregister_accessory(&self, key: usize) {
        let _ = self.accessories.try_write(|list| {
            list.retain(|a| a.key != key);
        });
    }

    pub fn alloc_accessory_key(&self) -> usize {
        let next = self.next_accessory_key.get().wrapping_add(1);
        self.next_accessory_key.set(next);
        next
    }

    /// Whether Custom mode shows the `Preview`. A finger covers what it presses, so a touch menu
    /// lifts it into view; with any other pointer the trigger is still in plain sight.
    pub fn lifts_preview(&self) -> bool {
        self.preview_count.get() > 0
            && try_use_trait::<PointerKind>().is_some_and(|kind| kind == PointerKind::Coarse)
    }

    /// Whether the lifted preview stands in for the trigger, which is then hidden: the stack moves
    /// away from it where the screen ends, and the page must not show it twice.
    pub fn replaces_trigger(&self) -> bool {
        !self.is_native()
            && self.open.get()
            && self.lifts_preview()
            && self.preview_rect.get().is_some()
    }

    pub fn compute_custom_layout(&self) -> CustomStackLayout {
        let menu_size = self
            .content_rect
            .get()
            .filter(|r| r.width > 0.0 && r.height > 0.0)
            .map(|r| (r.width, r.height))
            .or_else(|| self.content_overlay_size.get())
            .unwrap_or(DEFAULT_MENU_SIZE);

        let has_preview = self.lifts_preview();
        let preview_size = if has_preview {
            let measured = self
                .preview_rect
                .get()
                .filter(|r| r.width > 0.0 && r.height > 0.0)
                .map(|r| (r.width, r.height));
            let configured = self
                .preview_config
                .get()
                .or_else(|| self.spec.get().and_then(|s| s.preview))
                .and_then(|p| (p.width > 0.0 && p.height > 0.0).then_some((p.width, p.height)));
            Some(measured.or(configured).unwrap_or(DEFAULT_PREVIEW_SIZE))
        } else {
            None
        };

        // The container is smaller than the window in an embedded surface or a split view, where a
        // fixed stack still has the whole window.
        let usable = |(w, h): &(f32, f32)| *w > 0.0 && *h > 0.0;
        let viewport = self
            .content_viewport
            .get()
            .or_else(|| {
                self.backdrop_rect
                    .get()
                    .map(|r| (r.width, r.height))
                    .filter(usable)
            })
            .or_else(|| {
                try_use_trait::<ContainerSize>()
                    .map(|cs| (cs.width, cs.height))
                    .filter(usable)
            });

        let registered = self.accessories.get();
        let acc_inputs: Vec<AccessoryLayoutInput> = registered
            .iter()
            .map(|a| {
                let sz = a
                    .rect
                    .get()
                    .filter(|r| r.width > 0.0 && r.height > 0.0)
                    .map(|r| (r.width, r.height))
                    .unwrap_or(DEFAULT_ACCESSORY_SIZE);
                AccessoryLayoutInput {
                    key: a.key,
                    location: a.location.get(),
                    edge: a.edge.get(),
                    alignment: a.alignment.get(),
                    offset_x: a.offset_x.get(),
                    offset_y: a.offset_y.get(),
                    size: sz,
                }
            })
            .collect();

        let is_rtl = try_use_trait::<Locale>().is_some_and(|l| l.is_rtl());

        compute_custom_stack(&CustomStackInput {
            // The lifted preview grows out of the trigger, not out of the finger.
            anchor_point: self.anchor_point.get().filter(|_| !has_preview),
            trigger_rect: self.pressed_rect.get().or_else(|| self.trigger_rect.get()),
            viewport,
            menu_size,
            preview_size,
            accessories: &acc_inputs,
            is_rtl,
        })
    }

    /// Remembers where the menu was requested: the pointer position, and the trigger's bounds when
    /// the host reports the position inside the trigger as well.
    pub fn set_anchor(&self, point: (f32, f32), norm: Option<(f32, f32)>) {
        let _ = self.anchor_point.try_set(Some(point));
        let rect = norm
            .zip(untrack(|| self.trigger_rect.get()))
            .map(|((nx, ny), r)| LayoutRect {
                x: point.0 - nx * r.width,
                y: point.1 - ny * r.height,
                ..r
            });
        let _ = self.pressed_rect.try_set(rect);
    }

    /// Clears the pointer anchor once exit motion finishes unmounting (preserving pointer
    /// coordinates during fade-out so the menu never jumps back to trigger geometry).
    pub fn clear_anchor(&self) {
        let _ = self.anchor_point.try_set(None);
        let _ = self.pressed_rect.try_set(None);
    }

    pub fn restore_focus(&self) {
        let prev = untrack(|| self.return_focus_id.get());
        let _ = self.return_focus_id.try_set(None);
        if let Some(prev_id) = prev {
            if let Some(scope_sig) = self.focus_scope {
                let _ = scope_sig.try_write(|scope| {
                    scope.register(&prev_id);
                    let _ = scope.focus(&prev_id);
                });
            }
            notify_focus_scope_restored(&prev_id);
        }
    }

    pub fn set_open(&self, next: bool) {
        if next {
            if !untrack(|| self.open.get()) {
                let prev = current_focused_id().or_else(|| Some(untrack(|| self.trigger_id.get())));
                let _ = self.return_focus_id.try_set(prev);
                if let Some(cb) = self.on_will_open {
                    let _ = cb.try_call(());
                }
                self.open.set(true);
                if untrack(|| self.open.get()) {
                    if let Some(cb) = self.on_did_open {
                        let _ = cb.try_call(());
                    }
                } else {
                    let _ = self.return_focus_id.try_set(None);
                    self.clear_anchor();
                }
            }
        } else {
            let s = self.open;
            let will_close = self.on_will_close;
            let did_close = self.on_did_close;
            let ctx_close = self.clone();
            let _ = self.latch.close(move || {
                if let Some(cb) = will_close {
                    let _ = cb.try_call(());
                }
                s.set(false);
                #[cfg(not(feature = "overlays"))]
                ctx_close.clear_anchor();
                ctx_close.clear_local_deferred();
                ctx_close.restore_focus();
                if let Some(cb) = did_close {
                    let _ = cb.try_call(());
                }
            });
        }
    }

    fn next_monotonic_rev(&self, current_local: u32) -> u32 {
        let prop_rev = untrack(|| self.deferred_prop.get()).map_or(0, |d| d.revision);
        current_local.max(prop_rev).wrapping_add(1).max(1)
    }

    pub fn resolve_deferred(&self, deferred_id: u32, items: Vec<ContextMenuItem>) {
        let next_rev = self.next_monotonic_rev(untrack(|| self.deferred_entries.with(|(r, _)| *r)));
        let _ = self.deferred_entries.try_write(|(rev, entries)| {
            *rev = next_rev;
            if let Some(slot) = entries.iter_mut().find(|e| e.deferred_id.raw() == deferred_id) {
                slot.items = items;
            } else {
                entries.push(DeferredResolution::new(deferred_id, items));
            }
        });
    }

    pub fn remove_deferred_entry(&self, deferred_id: u32) {
        let present = untrack(|| {
            self.deferred_entries
                .with(|(_, entries)| entries.iter().any(|e| e.deferred_id.raw() == deferred_id))
        });
        if !present {
            return;
        }
        let next_rev = self.next_monotonic_rev(untrack(|| self.deferred_entries.with(|(r, _)| *r)));
        let _ = self.deferred_entries.try_write(|(rev, entries)| {
            *rev = next_rev;
            entries.retain(|e| e.deferred_id.raw() != deferred_id);
        });
    }

    pub fn clear_local_deferred(&self) {
        let non_empty = untrack(|| {
            self.deferred_entries
                .with(|(_, entries)| !entries.is_empty())
        });
        if !non_empty {
            return;
        }
        let next_rev = self.next_monotonic_rev(untrack(|| self.deferred_entries.with(|(r, _)| *r)));
        let _ = self.deferred_entries.try_write(|(rev, entries)| {
            *rev = next_rev;
            entries.clear();
        });
    }

    pub fn register_deferred_handler(&self, deferred_id: u32, cb: Callback<()>) {
        let mut list = self.deferred_handlers.borrow_mut();
        if let Some(slot) = list.iter_mut().find(|(id, _)| *id == deferred_id) {
            slot.1 = cb;
        } else {
            list.push((deferred_id, cb));
        }
    }

    pub fn unregister_deferred_handler(&self, deferred_id: u32) {
        self.deferred_handlers
            .borrow_mut()
            .retain(|(id, _)| *id != deferred_id);
    }

    pub fn dispatch_action(&self, item_id: u32) {
        if let Some(cb) = self.on_action {
            let _ = cb.try_call(item_id);
        }
    }

    pub fn dispatch_will_open(&self) {
        let _ = self.native_presenting.try_set(true);
        if let Some(cb) = self.on_will_open {
            let _ = cb.try_call(());
        }
    }

    pub fn dispatch_did_open(&self) {
        let _ = self.native_presenting.try_set(true);
        if !untrack(|| self.open.get()) {
            self.open.set(true);
        }
        if let Some(cb) = self.on_did_open {
            let _ = cb.try_call(());
        }
    }

    pub fn dispatch_will_close(&self) {
        if let Some(cb) = self.on_will_close {
            let _ = cb.try_call(());
        }
    }

    pub fn dispatch_did_close(&self) {
        let _ = self.native_presenting.try_set(false);
        let s = self.open;
        let _ = self.latch.close(move || s.set(false));
        self.clear_anchor();
        self.clear_local_deferred();
        if let Some(cb) = self.on_did_close {
            let _ = cb.try_call(());
        }
    }

    pub fn dispatch_deferred_request(&self, deferred_id: u32) {
        if let Some(cb) = self.on_deferred_request {
            let _ = cb.try_call(deferred_id);
        }
        let handler = {
            let list = self.deferred_handlers.borrow();
            list.iter()
                .find(|(id, _)| *id == deferred_id)
                .map(|(_, cb)| *cb)
        };
        if let Some(cb) = handler {
            let _ = cb.try_call(());
        }
    }

    pub fn dispatch_preview_commit(&self) {
        if let Some(cb) = self.on_preview_press {
            let _ = cb.try_call(());
        }
    }

    pub fn build_effective_spec(&self) -> ContextMenuSpec {
        let mut spec = self.spec.get().unwrap_or_default();
        if let Some(size) = self.preferred_element_size.get() {
            spec.preferred_element_size = size;
        }
        let preview_node_id = self.preview_node.get();
        let pv_slot = self.preview_slot.get();
        let slot_target = pv_slot.as_ref().and_then(|s| s.target_node_id.get());
        let slot_bg = pv_slot.as_ref().and_then(|s| s.background_color.get());
        let slot_size_mode = pv_slot.as_ref().and_then(|s| s.size_mode.get());
        let mut pv_opt = spec.preview.or_else(|| self.preview_config.get());
        if pv_opt.is_none()
            && (preview_node_id.is_some()
                || slot_target.is_some()
                || slot_bg.is_some()
                || slot_size_mode.is_some())
        {
            pv_opt = Some(PreviewConfig::default());
        }
        if let Some(mut pv) = pv_opt {
            if pv.custom_node_id.is_none() {
                pv.custom_node_id = preview_node_id;
            }
            if let Some(tid) = slot_target {
                pv.target_node_id = Some(tid);
            }
            if let Some(bg) = slot_bg {
                pv.background_color = Some(bg);
            }
            if let Some(sm) = slot_size_mode {
                pv.size_mode = sm;
            }
            spec.preview = Some(pv);
        }
        for acc in self.accessories.get() {
            if spec.accessories.len() >= CONTEXT_MENU_MAX_ACCESSORIES {
                break;
            }
            if let Some(nid) = acc.node_ref.get()
                && !spec
                    .accessories
                    .iter()
                    .any(|existing| existing.node_id == nid)
            {
                spec.accessories.push(
                    MenuAccessory::new(nid)
                        .location(acc.location.get())
                        .edge(acc.edge.get())
                        .alignment(acc.alignment.get())
                        .offset(acc.offset_x.get(), acc.offset_y.get())
                        .interactive(acc.interactive.get())
                        .transition(acc.transition.get())
                        .transition_delay_ms(acc.transition_delay_ms.get()),
                );
            }
        }
        spec
    }

    pub fn build_effective_deferred(&self) -> Option<ContextMenuDeferred> {
        let prop_def = self.deferred_prop.get();
        let (local_rev, local_entries) = self.deferred_entries.get();
        match (prop_def, local_entries.is_empty()) {
            (Some(mut base), false) => {
                base.revision = if local_rev > base.revision {
                    local_rev
                } else {
                    base.revision.wrapping_add(1).max(1)
                };
                for entry in local_entries {
                    if let Some(slot) = base
                        .entries
                        .iter_mut()
                        .find(|e| e.deferred_id == entry.deferred_id)
                    {
                        slot.items = entry.items;
                    } else {
                        base.entries.push(entry);
                    }
                }
                Some(base)
            }
            (Some(base), true) => Some(base),
            (None, false) => Some(ContextMenuDeferred::new(local_rev, local_entries)),
            (None, true) => None,
        }
    }
}

/// Captures the active [`FocusScope`] once inside `Root`.
#[inline]
pub(super) fn capture_focus_scope() -> Option<LocalSignal<FocusScope>> {
    use_focus_scope()
}

/// Returns the resolved [`PresentationMode`] for the enclosing [`super::Root`] context menu.
#[inline]
pub fn use_context_menu_presentation() -> PresentationMode {
    try_use_context::<ContextMenuContext>()
        .map_or(PresentationMode::Custom, |c| c.presentation.get())
}

/// Returns the active [`PreviewConfig`] for the enclosing [`super::Root`] context menu, falling
/// back to `spec.preview` when `Root::preview` is unset (matching native spec synthesis).
#[inline]
pub fn use_context_menu_preview_config() -> PreviewConfig {
    try_use_context::<ContextMenuContext>()
        .map(|c| {
            let mut pv = c
                .preview_config
                .get()
                .or_else(|| c.spec.get().and_then(|s| s.preview))
                .unwrap_or_default();
            if let Some(slot) = c.preview_slot.get() {
                if let Some(tid) = slot.target_node_id.get() {
                    pv.target_node_id = Some(tid);
                }
                if let Some(bg) = slot.background_color.get() {
                    pv.background_color = Some(bg);
                }
                if let Some(sm) = slot.size_mode.get() {
                    pv.size_mode = sm;
                }
            }
            pv
        })
        .unwrap_or_default()
}

/// Returns `true` when `item_id` is the active roving-focus item in the enclosing
/// [`super::Content`] or [`super::SubContent`].
#[inline]
pub fn use_context_menu_item_active(item_id: &str) -> bool {
    try_use_context::<MenuLevelContext>()
        .is_some_and(|lvl| lvl.roving.with(|r| r.active_id() == Some(item_id)))
}

/// Resolves a [`nativeview_context_menu::ContextMenuItem::Deferred`] placeholder on the enclosing
/// [`super::Root`] context menu, publishing the updated `nv.res.context_menu_deferred` resource
/// immediately to the native host leaf.
#[inline]
pub fn resolve_context_menu_deferred(deferred_id: u32, items: Vec<ContextMenuItem>) {
    if let Some(ctx) = try_use_context::<ContextMenuContext>() {
        ctx.resolve_deferred(deferred_id, items);
    }
}

/// Returns a [`Callback<()>`] that programmatically dismisses the enclosing [`super::Root`]
/// context menu (bumping `dismiss_revision` in native mode or closing `open` in custom mode).
///
/// Intended for interactive [`super::Accessory`] children such as quick-reaction bars.
#[inline]
pub fn use_context_menu_dismiss() -> Callback<()> {
    let ctx = try_use_context::<ContextMenuContext>();
    Callback::new(move |()| {
        if let Some(c) = ctx.as_ref() {
            c.dismiss();
        }
    })
}
