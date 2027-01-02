//! Trait-object lazy subsystem hook slots for `wasm32` [`crate::events::RootEventDelegator`].
//!
//! Each optional event family (`drag`, `scroll` / `scroll_snap`, `keydown` / `keyup`, and
//! `pointer` / `contextmenu`) sits behind `Option<Box<dyn *Hook>>` initialized to `None`, so
//! apps that do not use those capabilities dead-strip 100% of their DOM listeners, closures,
//! and supporting state at link time with zero manual Cargo feature flags.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{EventFlags, InteractionEvent, NodeId, ScrollEvent};
use nativeview_engine::drag::DroppedFileLru;
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_store::NodeStore;
use nativeview_tables::tables::{Interaction, Scroll};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::events::scroll_snap::{
    ScrollSnapListenerGuard, attach_keyboard_dismiss_scroll, attach_scroll_listener,
    attach_scroll_prepare_listener, attach_scroll_snap_listener,
};
use crate::events::{
    DomListenerGuard, EventSinks, ListenedNodes, ProgrammaticScrollGuard, WebEventState,
    collect_ancestors, target_to_element,
};
use crate::key_events::WebKeyHooks;
use crate::pointer_dom::{PointerCaptures, SharedCaptures, SharedHover, TouchClaims};
use crate::table_system::WebTableEntry;

macro_rules! sync_slot {
    ($slot:expr, $want:expr, $make:expr) => {
        if !$want {
            $slot = None;
        } else if $slot.is_none() {
            $slot = Some($make);
        }
    };
}

/// Lazy hook slot for drag-and-drop DOM listeners (`dragstart`/`dragend`/`drag`/drop targets).
pub(crate) trait DragEventsHook {
    fn sync(&mut self, root: &web_sys::Element, sinks: &EventSinks, st: &WebEventState);
    fn clear_all(&mut self);
    fn prune_removed(&mut self, store: &NodeStore);
    fn has_drag_source_listeners(&self) -> bool;
    fn has_drop_target_listeners(&self) -> bool;
}

struct DragEventsState {
    drag_state: crate::drag_dom::DragDomState,
    drag_source: Option<[DomListenerGuard; 2]>,
    drag_move: Option<DomListenerGuard>,
    drop_target: Option<[DomListenerGuard; 4]>,
}

impl DragEventsHook for DragEventsState {
    fn sync(&mut self, root: &web_sys::Element, sinks: &EventSinks, st: &WebEventState) {
        let want_drag_source = st.want_drag_source_listeners();
        let want_drag_move = st.want_drag_move_listener();
        let want_drop_target = st.want_drop_target_listeners();
        if !want_drag_source {
            *self.drag_state.active.borrow_mut() = None;
        }
        if !want_drop_target {
            self.drag_state.clear_entered_attrs();
        }
        sync_slot!(
            self.drag_source,
            want_drag_source,
            crate::drag_dom::attach_drag_source(root, sinks, &self.drag_state)
        );
        sync_slot!(
            self.drag_move,
            want_drag_move,
            crate::drag_dom::attach_drag_move(root, sinks, &self.drag_state)
        );
        sync_slot!(
            self.drop_target,
            want_drop_target,
            crate::drag_dom::attach_drop_targets(root, sinks, &self.drag_state)
        );
    }

    fn clear_all(&mut self) {
        self.drag_state.clear_all();
    }

    fn prune_removed(&mut self, store: &NodeStore) {
        self.drag_state.prune_removed(store);
    }

    fn has_drag_source_listeners(&self) -> bool {
        self.drag_source.is_some() || self.drag_move.is_some()
    }

    fn has_drop_target_listeners(&self) -> bool {
        self.drop_target.is_some()
    }
}

#[inline(always)]
pub(crate) fn ensure_drag_events<'a>(
    slot: &'a mut Option<Box<dyn DragEventsHook>>,
    dropped_files: &Rc<RefCell<DroppedFileLru<web_sys::File>>>,
) -> Option<&'a mut dyn DragEventsHook> {
    if !nativeview_tables::usage::drag_drop_used() {
        return None;
    }
    Some(&mut **slot.get_or_insert_with(|| {
        Box::new(DragEventsState {
            drag_state: crate::drag_dom::DragDomState::new(Rc::clone(dropped_files)),
            drag_source: None,
            drag_move: None,
            drop_target: None,
        })
    }))
}

/// Lazy hook slot for scroll, scroll-prepare, scroll-snap, and keyboard-dismiss-on-drag listeners.
pub(crate) trait ScrollEventsHook {
    fn sync(
        &mut self,
        root: &web_sys::Element,
        sinks: &EventSinks,
        st: &WebEventState,
        scroll_guard: &Rc<RefCell<ProgrammaticScrollGuard>>,
        snap_guard: &Rc<RefCell<ProgrammaticScrollGuard>>,
    );
}

#[derive(Default)]
struct ScrollEventsState {
    scroll: Option<DomListenerGuard>,
    scroll_prepare: Option<[DomListenerGuard; 2]>,
    scrollsnapchange: Option<ScrollSnapListenerGuard>,
    keyboard_dismiss_scroll: Option<[DomListenerGuard; 2]>,
}

impl ScrollEventsHook for ScrollEventsState {
    fn sync(
        &mut self,
        root: &web_sys::Element,
        sinks: &EventSinks,
        st: &WebEventState,
        scroll_guard: &Rc<RefCell<ProgrammaticScrollGuard>>,
        snap_guard: &Rc<RefCell<ProgrammaticScrollGuard>>,
    ) {
        let want_scroll = st.tracker.has_active_of::<Scroll>(ScrollEvent::Scroll);
        let want_scroll_prepare = st.want_scroll_prepare_listener();
        let want_scroll_snap = st.want_scroll_snap_listener();
        // Before the scroll listener, so that the app hears in one batch where a scroll is and where it goes next. The scroll
        // listener may have been there for another container already, so it gets behind this one again.
        if want_scroll_prepare && self.scroll_prepare.is_none() {
            self.scroll = None;
        }
        sync_slot!(self.scroll_prepare, want_scroll_prepare, attach_scroll_prepare_listener(root, sinks));
        sync_slot!(self.scroll, want_scroll, attach_scroll_listener(root, sinks, scroll_guard));
        sync_slot!(self.scrollsnapchange, want_scroll_snap, attach_scroll_snap_listener(root, sinks, snap_guard));
        sync_slot!(
            self.keyboard_dismiss_scroll,
            st.keyboard_dismiss_scroll_count > 0,
            attach_keyboard_dismiss_scroll(root, sinks, scroll_guard)
        );
    }
}

#[inline(always)]
pub(crate) fn ensure_scroll_events(
    slot: &mut Option<Box<dyn ScrollEventsHook>>,
) -> Option<&mut dyn ScrollEventsHook> {
    if !nativeview_tables::usage::scroll_used() {
        return None;
    }
    Some(&mut **slot.get_or_insert_with(|| Box::new(ScrollEventsState::default())))
}

/// Who takes keys next to the listeners of the app.
#[derive(Clone, Copy)]
pub(crate) struct KeyTakers<'a> {
    pub(crate) any_control_active: bool,
    pub(crate) control_systems: &'a Rc<RefCell<Vec<Arc<dyn WebTableEntry>>>>,
    pub(crate) hooks: &'a Rc<WebKeyHooks>,
}

/// Lazy hook slot for surface-scoped `keydown` (including WAI-ARIA arrow ownership & key hooks)
/// and `keyup` delegation.
pub(crate) trait KeyEventsHook {
    fn sync(
        &mut self,
        root: &web_sys::Element,
        sinks: &EventSinks,
        st: &WebEventState,
        suspended: bool,
        takers: KeyTakers<'_>,
    );
}

#[derive(Default)]
struct KeyEventsState {
    keydown: Option<crate::document_host::KeySurfaceRegistration>,
    keyup: Option<DomListenerGuard>,
}

impl KeyEventsHook for KeyEventsState {
    fn sync(
        &mut self,
        root: &web_sys::Element,
        sinks: &EventSinks,
        st: &WebEventState,
        suspended: bool,
        takers: KeyTakers<'_>,
    ) {
        let want_keydown = !suspended
            && (st.tracker.has_active_of::<Interaction>(InteractionEvent::KeyDown)
                || st.global_key_target_count > 0
                || takers.any_control_active
                || takers.hooks.has_active_interceptors());
        let want_keyup = !suspended
            && (st.tracker.has_active_of::<Interaction>(InteractionEvent::KeyUp)
                || st.global_key_target_count > 0);
        if !want_keydown {
            self.keydown = None;
        } else if self.keydown.is_none() {
            self.keydown = crate::key_events::attach_keydown(root, sinks, takers.control_systems, takers.hooks);
        }
        sync_slot!(self.keyup, want_keyup, attach_keyup(root, sinks));
    }
}

fn attach_keyup(root: &web_sys::Element, sinks: &EventSinks) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
        let Some(ke) = ev.dyn_ref::<web_sys::KeyboardEvent>() else { return };
        if ke.is_composing() {
            return;
        }
        let el = target_to_element(ev.target());
        if !crate::document_host::is_surface_key_recipient(&r, el.as_ref()) {
            return;
        }
        let chain = el
            .as_ref()
            .filter(|e| crate::events::owned_target(e, &r))
            .map(|e| collect_ancestors(e, &r))
            .unwrap_or_default();
        let has_listener = !chain.is_empty()
            && crate::events::dom::find_enabled_listener(&sinks, &chain, InteractionEvent::KeyUp)
                .is_some();
        let has_global = sinks.state.borrow().global_key_target_count > 0;
        if !has_listener && !has_global {
            return;
        }
        // Dispatch to the actual focused node inside `root` (or `NodeId::ROOT` when unfocused on
        // `document.body`) so `EventRegistry::dispatch` bubbles to listeners and `global_key_targets`.
        let id = chain.first().map_or(NodeId::ROOT, |&(nid, _)| nid);
        let (key, code) = (ke.key(), ke.code());
        let flags = EventFlags::from_modifiers(
            ke.meta_key(),
            ke.ctrl_key(),
            ke.shift_key(),
            ke.alt_key(),
            false,
        );
        sinks.emit(|q, sid, ts| {
            q.push_key_up(nativeview_abi::KeyEventInput {
                surface: sid,
                node: id,
                timestamp: ts,
                key: &key,
                code: &code,
                flags,
                key_code: ke.key_code(),
            })
        });
    });
    let target: web_sys::EventTarget = web_sys::window()
        .and_then(|w| w.document())
        .map(Into::into)
        .unwrap_or_else(|| root.clone().into());
    DomListenerGuard::attach(target, "keyup", false, cb)
}

#[inline(always)]
pub(crate) fn ensure_key_events(
    slot: &mut Option<Box<dyn KeyEventsHook>>,
) -> Option<&mut dyn KeyEventsHook> {
    if !nativeview_tables::usage::key_events_used() {
        return None;
    }
    Some(&mut **slot.get_or_insert_with(|| Box::new(KeyEventsState::default())))
}

/// Lazy hook slot for pointer capture, pointer move/hover, and context-menu delegation.
pub(crate) trait PointerEventsHook {
    fn sync(
        &mut self,
        root: &web_sys::Element,
        sinks: &EventSinks,
        st: &WebEventState,
        live_elements: &nativeview_abi::hash::HashMap<nativeview_abi::NodeId, web_sys::Element>,
    );
    fn clear(&mut self);
    fn prune(&mut self, store: &NodeStore);
    fn request_capture(
        &self,
        root: &web_sys::Element,
        st: &WebEventState,
        el: Option<&web_sys::Element>,
        req: PointerCaptureRequest,
    );
}

/// Listeners on single elements, for events that a browser only waits for where somebody listens.
pub(crate) struct ElementGuards<G = DomListenerGuard> {
    guards: nativeview_abi::hash::HashMap<nativeview_abi::NodeId, (web_sys::Element, G)>,
    /// The [`ListenedNodes::version`] that `guards` has a listener for each node of.
    synced: Option<u32>,
}

impl<G> Default for ElementGuards<G> {
    fn default() -> Self {
        Self { guards: Default::default(), synced: None }
    }
}

impl<G> ElementGuards<G> {
    pub(crate) fn get(&self, id: NodeId) -> Option<&(web_sys::Element, G)> {
        self.guards.get(&id)
    }

    /// Keeps one for every node of `nodes`, on the element that it has now.
    pub(crate) fn sync(
        &mut self,
        nodes: &ListenedNodes,
        live_elements: &nativeview_abi::hash::HashMap<nativeview_abi::NodeId, web_sys::Element>,
        attach: impl Fn(&web_sys::Element) -> G,
    ) {
        if self.synced == Some(nodes.version()) {
            return;
        }
        self.guards.retain(|&id, (el, _)| {
            nodes.contains(id) && live_elements.get(&id).is_some_and(|live| live.is_same_node(Some(el)))
        });
        let mut has_all = true;
        for id in nodes.iter() {
            if self.guards.contains_key(&id) {
                continue;
            }
            match live_elements.get(&id) {
                Some(el) => {
                    self.guards.insert(id, (el.clone(), attach(el)));
                }
                None => has_all = false,
            }
        }
        self.synced = has_all.then(|| nodes.version());
    }
}

struct PointerEventsState {
    captures: SharedCaptures,
    entered_chain: SharedHover,
    contextmenu: Option<Vec<DomListenerGuard>>,
    pointer_core: Option<[DomListenerGuard; 10]>,
    pointer_move: Option<DomListenerGuard>,
    pointer_hover: Option<[DomListenerGuard; 2]>,
    wheel: ElementGuards,
    touch_claims: TouchClaims,
}

impl Default for PointerEventsState {
    fn default() -> Self {
        Self {
            captures: Rc::new(RefCell::new(PointerCaptures::default())),
            entered_chain: SharedHover::default(),
            contextmenu: None,
            pointer_core: None,
            pointer_move: None,
            pointer_hover: None,
            wheel: ElementGuards::default(),
            touch_claims: TouchClaims::default(),
        }
    }
}

impl PointerEventsHook for PointerEventsState {
    fn sync(
        &mut self,
        root: &web_sys::Element,
        sinks: &EventSinks,
        st: &WebEventState,
        live_elements: &nativeview_abi::hash::HashMap<nativeview_abi::NodeId, web_sys::Element>,
    ) {
        let want_vis = st.want_visibility_observer();
        let want_contextmenu = st.tracker.has_active_of::<Interaction>(InteractionEvent::ContextMenu);
        let want_pointer_core = st.capture_count > 0
            || want_vis
            || st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerDown)
            || st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerUp)
            || st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerCancel);
        let want_pointer_move = st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerMove);
        let want_pointer_hover = want_vis
            || st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerEnter)
            || st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerLeave);

        sync_slot!(
            self.contextmenu,
            want_contextmenu,
            crate::pointer_dom::attach_contextmenu(root, sinks, &self.entered_chain)
        );
        if !want_pointer_core {
            self.touch_claims.end_all();
            sinks.interaction.borrow_mut().sync_active_chain(&[]);
            self.captures.borrow_mut().retain(|_| false, |c| {
                let _ = c.element.release_pointer_capture(c.pointer_id);
            });
        }
        sync_slot!(
            self.pointer_core,
            want_pointer_core,
            crate::pointer_dom::attach_pointer_core(root, sinks, &self.captures, &self.touch_claims)
        );
        sync_slot!(
            self.pointer_move,
            want_pointer_move,
            crate::pointer_dom::attach_pointer_move(root, sinks, &self.captures)
        );
        if !want_pointer_hover {
            self.entered_chain.borrow_mut().clear();
            sinks.interaction.borrow_mut().sync_hover_chain(&[]);
        }
        sync_slot!(
            self.pointer_hover,
            want_pointer_hover,
            crate::pointer_dom::attach_pointer_hover(root, sinks, &self.entered_chain)
        );
        self.wheel.sync(&st.wheel_nodes, live_elements, |el| {
            crate::pointer_dom::attach_wheel_on_element(el, root, sinks)
        });
        self.touch_claims.sync(&st.claiming_nodes, live_elements, &self.captures);
    }

    fn clear(&mut self) {
        self.wheel = ElementGuards::default();
        self.touch_claims.clear();
        self.captures.borrow_mut().retain(|_| false, |_| {});
        self.entered_chain.borrow_mut().clear();
    }

    fn prune(&mut self, store: &NodeStore) {
        self.entered_chain.borrow_mut().retain(|id| store.is_connected(id));
        self.captures.borrow_mut().retain(
            |c| store.is_connected(c.node_id) && !crate::events::is_ancestor_disabled(store, c.node_id),
            |c| {
                let _ = c.element.release_pointer_capture(c.pointer_id);
            },
        );
    }

    fn request_capture(
        &self,
        root: &web_sys::Element,
        st: &WebEventState,
        el: Option<&web_sys::Element>,
        req: PointerCaptureRequest,
    ) {
        if self.pointer_core.is_some() {
            crate::pointer_dom::apply_capture_request(&self.captures, root, st, el, req);
        }
    }
}

#[inline(always)]
pub(crate) fn ensure_pointer_events(
    slot: &mut Option<Box<dyn PointerEventsHook>>,
) -> Option<&mut dyn PointerEventsHook> {
    if !nativeview_tables::usage::pointer_events_used()
        && !nativeview_tables::usage::layout_events_used()
    {
        return None;
    }
    Some(&mut **slot.get_or_insert_with(|| Box::new(PointerEventsState::default())))
}
