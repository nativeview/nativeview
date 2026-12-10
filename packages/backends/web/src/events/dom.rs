//! Lazy refcounted `wasm32` DOM root event delegation driven by [`SurfaceEventTracker`]
//! (`nativeview_store::SurfaceEventTracker`), plus the DOM side of the [`EventSinks`] every live
//! listener pushes into.

use std::cell::RefCell;
use std::rc::Rc;

use std::sync::Arc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NodeId, ScrollEvent, SurfaceId, TimestampUs,
};
use nativeview_store::TableSlot;
use nativeview_tables::tables::{Interaction, Scroll};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use crate::events::scroll_snap::{
    attach_scroll_listener, attach_scroll_snap_listener, ScrollSnapListenerGuard,
};
use crate::events::{
    collect_ancestors, notify_event, now_us, resolve_anchor_click, target_to_element,
    AnchorClickDisposition, DomListenerGuard, ProgrammaticScrollGuard, WebEventState,
};
use crate::key_events::{parse_dom_node_id, WebKeyDown, WebKeyHooks};
use crate::pointer_dom::{PointerCaptures, SharedCaptures};
use crate::table_system::{WebTableRegistry, WebTableSystem};

pub(crate) use crate::events::EventSinks;

/// Public handle handed to [`WebTableSystem::sync_root_listeners`] and
/// [`WebTableSystem::handle_key_before_app`] to emit events and inspect event state.
#[derive(Clone)]
pub struct WebRootEventSinks {
    pub(crate) inner: EventSinks,
}

impl WebRootEventSinks {
    /// Pushes events into the surface queue via `push(buf, surface_id, now)`.
    #[inline]
    pub fn emit(&self, push: impl FnOnce(&mut EventBatchBuf, SurfaceId, TimestampUs)) {
        self.inner.emit(push);
    }

    /// Innermost `(id, element)` of an ancestor `chain` (from `collect_ancestors`) matching `pred`.
    #[inline]
    pub fn find<'c>(
        &self,
        chain: &'c [(NodeId, web_sys::Element)],
        pred: impl Fn(&WebEventState, NodeId) -> bool,
    ) -> Option<&'c (NodeId, web_sys::Element)> {
        self.inner.find(chain, pred)
    }

    /// Shared listener-subscription state of the surface.
    #[inline]
    pub fn state(&self) -> &Rc<RefCell<WebEventState>> {
        &self.inner.state
    }
}

/// Context passed into [`WebTableSystem::sync_root_listeners`] so capability plugins attach and
/// detach lazy root DOM listeners on `0 -> 1` / `1 -> 0` subscriber transitions.
pub struct WebRootEventsCtx<'a> {
    /// Surface mount root the listeners attach to.
    pub root: &'a web_sys::Element,
    /// Event emission handle captured by listener closures.
    pub sinks: WebRootEventSinks,
    /// Current listener-subscription state (decides whether listeners are wanted at all).
    pub state: &'a WebEventState,
    /// `true` while the surface is suspended (e.g. inactive Island), so keyboard listeners must
    /// stay detached to route keys cleanly to enclosing hosts.
    pub suspended: bool,
    guards: &'a mut Vec<DomListenerGuard>,
}

impl<'a> WebRootEventsCtx<'a> {
    /// Whether this plugin's listeners are currently attached.
    #[inline]
    pub fn is_attached(&self) -> bool {
        !self.guards.is_empty()
    }

    /// Removes every listener this plugin attached.
    #[inline]
    pub fn detach(&mut self) {
        self.guards.clear();
    }

    /// Attaches `cb` for `name` on the mount root until [`Self::detach`] or surface drop.
    pub fn on_root(
        &mut self,
        name: &'static str,
        capture: bool,
        cb: impl Fn(web_sys::Event) + 'static,
    ) {
        let cb = Closure::<dyn Fn(web_sys::Event)>::new(cb);
        self.guards
            .push(DomListenerGuard::attach(self.root.clone().into(), name, capture, cb));
    }

    /// [`Self::on_root`] as an active (`passive: false`) listener, for handlers that call
    /// `preventDefault()` on events browsers may default to passive (`wheel`, `touchmove`).
    pub fn on_root_active(&mut self, name: &'static str, cb: impl Fn(web_sys::Event) + 'static) {
        let cb = Closure::<dyn Fn(web_sys::Event)>::new(cb);
        self.guards.push(DomListenerGuard::attach_active(self.root.clone().into(), name, cb));
    }

    /// [`Self::on_root`] on the root's `Window`, for events only the window receives (`blur`).
    pub fn on_window(&mut self, name: &'static str, capture: bool, cb: impl Fn(web_sys::Event) + 'static) {
        let Some(win) = self.root.owner_document().and_then(|d| d.default_view()) else { return };
        let cb = Closure::<dyn Fn(web_sys::Event)>::new(cb);
        self.guards.push(DomListenerGuard::attach(win.into(), name, capture, cb));
    }

    /// [`Self::on_root`] on the root's owner `Document`, for events that never reach the root
    /// (WebKit fires text-control `selectionchange` only at the document).
    pub fn on_document(&mut self, name: &'static str, capture: bool, cb: impl Fn(web_sys::Event) + 'static) {
        let Some(doc) = self.root.owner_document() else { return };
        let cb = Closure::<dyn Fn(web_sys::Event)>::new(cb);
        self.guards
            .push(DomListenerGuard::attach(doc.into(), name, capture, cb));
    }
}

/// Context passed into [`WebTableSystem::handle_key_before_app`] for pre-`KeyDown` control actions
/// (such as single-line Enter submit).
pub struct WebKeyBeforeAppCtx<'a> {
    /// The live `keydown` DOM event.
    pub ev: &'a web_sys::Event,
    /// Innermost owned element the key targets.
    pub target: Option<&'a web_sys::Element>,
    /// `(id, element)` ancestor chain of `target`, innermost first.
    pub chain: &'a [(NodeId, web_sys::Element)],
    /// Event emission handle.
    pub sinks: WebRootEventSinks,
    /// Decoded key, modifiers, and composition state.
    pub down: &'a WebKeyDown<'a>,
}

impl EventSinks {
    /// Pushes events through `push(queue, surface, now)`, then notifies the host. The queue
    /// borrow ends before the (possibly re-entrant, commit-pumping) host callback runs.
    pub(crate) fn emit(&self, push: impl FnOnce(&mut EventBatchBuf, SurfaceId, TimestampUs)) {
        push(&mut self.events.borrow_mut(), self.surface_id.get(), now_us());
        notify_event(&self.on_event);
    }

    /// Delivers native changes the browser already applied before firing bridged DOM events
    /// ([`crate::NativeEventSweep`]), in their own host dispatch/render so keydowns and focus
    /// changes see committed state (never called on pointer input so light-dismiss + click stay in
    /// DOM order). Allocation-free when nothing changed.
    pub(crate) fn flush_native_changes(&self) {
        let mut queued = false;
        {
            let sweeps = self.native_sweeps.borrow();
            let Some(root) = sweeps.root.as_ref() else {
                return;
            };
            for sweep in &sweeps.sweeps {
                sweep(root, &mut |el, name, bubbles| {
                    queued |= self.queue_bridged(el, name, &[], bubbles);
                });
            }
        }
        if queued {
            notify_event(&self.on_event);
        }
    }

    /// Queues the bridged custom event `name` (payload `data`) at `el`'s own node (target-only
    /// unless `bubbles`), when `el` IS an NV node: a non-NV element's change never reaches an
    /// ancestor. Returns whether it queued.
    pub(crate) fn queue_bridged(&self, el: &web_sys::Element, name: &str, data: &[u8], bubbles: bool) -> bool {
        let Some(node) = el
            .get_attribute("data-nv-id")
            .and_then(|raw| parse_dom_node_id(&raw))
        else {
            return false;
        };
        let (surface, flags) = (self.surface_id.get(), EventFlags::EMPTY.with_bubbles(bubbles));
        self.events
            .borrow_mut()
            .push_custom_with_flags(surface, node, now_us(), name, data, flags);
        true
    }

    /// First node of `chain` (innermost first) satisfying `pred`; the state borrow ends on return.
    pub(crate) fn find<'c>(
        &self,
        chain: &'c [(NodeId, web_sys::Element)],
        pred: impl Fn(&WebEventState, NodeId) -> bool,
    ) -> Option<&'c (NodeId, web_sys::Element)> {
        let state = self.state.borrow();
        chain.iter().find(|(id, _)| pred(&state, *id))
    }
}

/// Owns lazy refcounted delegated DOM event listeners on the single mount root (`wasm32`).
///
/// Each DOM event category attaches strictly on `0 -> 1` active subscribers (or registered
/// key interceptors) and detaches on `1 -> 0` via [`Self::sync_listeners`].
pub(crate) struct RootEventDelegator {
    root: web_sys::Element,
    sinks: EventSinks,
    key_hooks: Rc<WebKeyHooks>,
    control_systems: Rc<RefCell<Vec<Arc<dyn WebTableSystem>>>>,
    synced_registry_rev: u32,
    plugin_listeners: HashMap<TableSlot, Vec<DomListenerGuard>>,
    programmatic_scroll_guard: Rc<RefCell<ProgrammaticScrollGuard>>,
    programmatic_snap_guard: Rc<RefCell<ProgrammaticScrollGuard>>,
    /// One browser pointer capture per `pointerId`.
    captures: SharedCaptures,
    entered_chain: crate::pointer_dom::SharedHover,
    click: Option<DomListenerGuard>,
    /// `mousedown` keep-focus guard (attached whenever any live `keep_focus_on_press` node exists).
    keep_focus: Option<DomListenerGuard>,
    contextmenu: Option<DomListenerGuard>,
    focusin: Option<DomListenerGuard>,
    focusout: Option<DomListenerGuard>,
    scroll: Option<DomListenerGuard>,
    scrollsnapchange: Option<ScrollSnapListenerGuard>,
    /// Registration with the document's child-first `keydown` dispatcher.
    keydown: Option<crate::document_host::KeySurfaceRegistration>,
    /// Lazy `keyup` listener attached only while a `KeyUp` subscriber exists.
    keyup: Option<DomListenerGuard>,
    /// `pointerdown`, `pointerup`, `pointercancel`, `got/lostpointercapture`, window
    /// `scroll` / `resize` (capture-owner rect invalidation).
    pointer_core: Option<[DomListenerGuard; 7]>,
    /// Lazy `pointermove` listener attached only while a `PointerMove` subscriber exists.
    pointer_move: Option<DomListenerGuard>,
    /// `pointerover` + `pointerout` synthesizing non-bubbling `PointerLeave`/`PointerEnter`.
    pointer_hover: Option<[DomListenerGuard; 2]>,
    drag_state: crate::drag_dom::DragDomState,
    /// Lazy `dragstart` + `dragend` (attached iff draggable or DragStart/DragEnd listeners exist).
    drag_source: Option<[DomListenerGuard; 2]>,
    /// Lazy `drag` listener (attached iff a DragMove listener exists).
    drag_move: Option<DomListenerGuard>,
    /// Lazy `dragenter` + `dragover` + `dragleave` + `drop` (attached iff drop zones/listeners exist).
    drop_target: Option<[DomListenerGuard; 4]>,
    /// When suspended, key surface registration is detached so keys route cleanly to enclosing hosts.
    suspended: bool,
}

/// Attaches `$make` on `false -> true` of `$want`, drops (detaches) it on `true -> false`.
macro_rules! sync_listener_slot {
    ($slot:expr, $want:expr, $make:expr) => {
        if !$want {
            $slot = None;
        } else if $slot.is_none() {
            $slot = Some($make);
        }
    };
}

impl RootEventDelegator {
    pub(crate) fn attach(root: web_sys::Element, backend: &crate::WebBackend) -> Self {
        Self {
            root,
            sinks: backend.event_sinks(),
            key_hooks: Rc::clone(&backend.key_hooks),
            control_systems: Rc::new(RefCell::new(Vec::new())),
            synced_registry_rev: u32::MAX,
            plugin_listeners: HashMap::default(),
            programmatic_scroll_guard: Rc::clone(&backend.programmatic_scroll_guard),
            programmatic_snap_guard: Rc::clone(&backend.programmatic_snap_guard),
            captures: Rc::new(RefCell::new(PointerCaptures::default())),
            entered_chain: crate::pointer_dom::SharedHover::default(),
            click: None,
            keep_focus: None,
            contextmenu: None,
            focusin: None,
            focusout: None,
            scroll: None,
            scrollsnapchange: None,
            keydown: None,
            keyup: None,
            pointer_core: None,
            pointer_move: None,
            pointer_hover: None,
            drag_state: crate::drag_dom::DragDomState::new(Rc::clone(&backend.dropped_files)),
            drag_source: None,
            drag_move: None,
            drop_target: None,
            suspended: false,
        }
    }

    pub(crate) fn set_suspended(
        &mut self,
        suspended: bool,
        st: &WebEventState,
        registry: &WebTableRegistry,
    ) {
        if self.suspended == suspended {
            return;
        }
        self.suspended = suspended;
        self.sync_listeners(st, registry);
    }

    #[inline]
    pub(crate) fn has_drag_source_listeners(&self) -> bool {
        self.drag_source.is_some() || self.drag_move.is_some()
    }

    #[inline]
    pub(crate) fn has_drop_target_listeners(&self) -> bool {
        self.drop_target.is_some()
    }

    pub(crate) fn clear_pointer_state(&mut self) {
        self.captures.borrow_mut().retain(|_| false, |_| {});
        self.entered_chain.borrow_mut().clear();
        self.drag_state.clear_all();
    }

    /// Prunes removed or capture-ineligible nodes from the capture slots (releasing their browser
    /// capture before the elements detach) and from `entered_chain`.
    pub(crate) fn prune_pointer_state(&mut self, store: &nativeview_store::NodeStore) {
        self.entered_chain.borrow_mut().retain(|id| store.is_connected(id));
        self.drag_state.prune_removed(store);
        self.captures.borrow_mut().retain(
            |c| store.is_connected(c.node_id) && !crate::events::is_ancestor_disabled(store, c.node_id),
            |c| {
                let _ = c.element.release_pointer_capture(c.pointer_id);
            },
        );
    }

    /// Applies an app `set/releasePointerCapture` request (`EventCx::set_pointer_capture`).
    pub(crate) fn request_pointer_capture(
        &self,
        st: &WebEventState,
        el: Option<&web_sys::Element>,
        req: nativeview_engine::tracker::PointerCaptureRequest,
    ) {
        if self.pointer_core.is_some() {
            crate::pointer_dom::apply_capture_request(&self.captures, &self.root, st, el, req);
        }
    }

    /// Synchronizes DOM listener attachment against the tracker's refcounts and the registered
    /// interceptors (`0 -> 1` attach, `1 -> 0` detach).
    pub(crate) fn sync_listeners(&mut self, st: &WebEventState, registry: &WebTableRegistry) {
        if self.synced_registry_rev != registry.revision() {
            let mut list = self.control_systems.borrow_mut();
            list.clear();
            let mask = registry.value_control_mask();
            if mask != 0 {
                registry.for_each_in_mask(mask, |sys| list.push(Arc::clone(sys)));
            }
            self.synced_registry_rev = registry.revision();
        }
        let mut any_control_active = st.value_control_count > 0;
        let control_mask = registry.value_control_mask();
        let root_listener_mask = control_mask | registry.submit_target_mask() | registry.tracked_events_mask() | registry.root_listeners_mask();
        if root_listener_mask != 0 {
            registry.for_each_in_mask(root_listener_mask, |sys| {
                let slot = sys.slot();
                if (control_mask & slot.bit()) != 0 && st.has_active_slot(slot) {
                    any_control_active = true;
                }
                let guards = self.plugin_listeners.entry(slot).or_default();
                let mut ctx = WebRootEventsCtx { root: &self.root, sinks: WebRootEventSinks { inner: self.sinks.clone() }, state: st, suspended: self.suspended, guards };
                sys.sync_root_listeners(&mut ctx);
            });
        }

        let want_click = st.tracker.has_active_of::<Interaction>(InteractionEvent::Press);
        let want_contextmenu = st.tracker.has_active_of::<Interaction>(InteractionEvent::ContextMenu);
        let want_focusin = st.tracker.has_active_of::<Interaction>(InteractionEvent::Focus);
        let want_focusout =
            st.tracker.has_active_of::<Interaction>(InteractionEvent::Blur) || any_control_active;
        let want_scroll = st.tracker.has_active_of::<Scroll>(ScrollEvent::Scroll);
        let want_scroll_snap = st.want_scroll_snap_listener();
        let want_keydown = !self.suspended
            && (st.tracker.has_active_of::<Interaction>(InteractionEvent::KeyDown)
                || st.global_key_target_count > 0
                || any_control_active
                || self.key_hooks.has_active_interceptors());
        let want_keyup = !self.suspended
            && st.tracker.has_active_of::<Interaction>(InteractionEvent::KeyUp);
        let want_pointer_core = st.capture_count > 0
            || st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerDown)
            || st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerUp)
            || st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerCancel);
        let want_pointer_move =
            st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerMove);
        let want_pointer_hover =
            st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerEnter)
                || st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerLeave);

        sync_listener_slot!(self.click, want_click, self.attach_click());
        sync_listener_slot!(self.keep_focus, st.keep_focus_count > 0, self.attach_keep_focus_mousedown());
        sync_listener_slot!(self.contextmenu, want_contextmenu, crate::pointer_dom::attach_contextmenu(&self.root, &self.sinks));
        sync_listener_slot!(self.focusin, want_focusin, self.attach_focusin());
        sync_listener_slot!(self.focusout, want_focusout, self.attach_focusout());
        sync_listener_slot!(
            self.scroll,
            want_scroll,
            attach_scroll_listener(&self.root, &self.sinks, &self.programmatic_scroll_guard)
        );
        sync_listener_slot!(
            self.scrollsnapchange,
            want_scroll_snap,
            attach_scroll_snap_listener(&self.root, &self.sinks, &self.programmatic_snap_guard)
        );
        if !want_keydown {
            self.keydown = None;
        } else if self.keydown.is_none() {
            self.keydown = crate::key_events::attach_keydown(
                &self.root,
                &self.sinks,
                &self.control_systems,
                &self.key_hooks,
            );
        }
        sync_listener_slot!(self.keyup, want_keyup, self.attach_keyup());
        if !want_pointer_core {
            self.pointer_core = None;
            self.captures.borrow_mut().retain(
                |_| false,
                |c| {
                    let _ = c.element.release_pointer_capture(c.pointer_id);
                },
            );
        }
        sync_listener_slot!(
            self.pointer_core,
            want_pointer_core,
            crate::pointer_dom::attach_pointer_core(&self.root, &self.sinks, &self.captures)
        );
        sync_listener_slot!(
            self.pointer_move,
            want_pointer_move,
            crate::pointer_dom::attach_pointer_move(&self.root, &self.sinks, &self.captures)
        );
        if !want_pointer_hover {
            self.entered_chain.borrow_mut().clear();
        }
        sync_listener_slot!(
            self.pointer_hover,
            want_pointer_hover,
            crate::pointer_dom::attach_pointer_hover(&self.root, &self.sinks, &self.entered_chain)
        );
        let want_drag_source = st.want_drag_source_listeners();
        let want_drag_move = st.want_drag_move_listener();
        let want_drop_target = st.want_drop_target_listeners();
        if !want_drag_source {
            *self.drag_state.active.borrow_mut() = None;
        }
        if !want_drop_target {
            self.drag_state.clear_entered_attrs();
        }
        sync_listener_slot!(
            self.drag_source,
            want_drag_source,
            crate::drag_dom::attach_drag_source(&self.root, &self.sinks, &self.drag_state)
        );
        sync_listener_slot!(
            self.drag_move,
            want_drag_move,
            crate::drag_dom::attach_drag_move(&self.root, &self.sinks, &self.drag_state)
        );
        sync_listener_slot!(
            self.drop_target,
            want_drop_target,
            crate::drag_dom::attach_drop_targets(&self.root, &self.sinks, &self.drag_state)
        );
    }

    /// Attaches `cb` on the mount root. Uses `Fn` (not `FnMut`) so re-entry from a synchronous
    /// synthetic event dispatched by app code never hits wasm-bindgen's recursive-borrow abort.
    fn on_root(
        &self,
        name: &'static str,
        capture: bool,
        cb: impl Fn(web_sys::Event) + 'static,
    ) -> DomListenerGuard {
        let cb = Closure::<dyn Fn(web_sys::Event)>::new(cb);
        DomListenerGuard::attach(self.root.clone().into(), name, capture, cb)
    }

    /// A primary press inside an `Interaction::keep_focus_on_press` node keeps focus where it is:
    /// `mousedown` `preventDefault` is the only way to stop the browser's press-focus
    /// (`pointerdown` cannot), mirroring `nativeview_engine::press_focus_target` on native hosts.
    fn attach_keep_focus_mousedown(&self) -> DomListenerGuard {
        let r = self.root.clone();
        self.on_root("mousedown", false, move |ev| {
            let Some(me) = ev.dyn_ref::<web_sys::MouseEvent>() else { return };
            if me.button() != 0 {
                return;
            }
            if let Some(el) = target_to_element(ev.target())
                && crate::events::owned_target(&el, &r)
                && let Ok(Some(keeper)) = el.closest("[data-nv-keep-focus]")
                && r.contains(Some(&keeper))
                && !crate::wasm::focus_recovery::has_focusable_inside(&el, &keeper)
            {
                ev.prevent_default();
            }
        })
    }

    fn attach_click(&self) -> DomListenerGuard {
        let r = self.root.clone();
        let sinks = self.sinks.clone();
        self.on_root("click", false, move |ev| {
            let Some(me) = ev.dyn_ref::<web_sys::MouseEvent>() else { return };
            let Some(el) = target_to_element(ev.target()) else { return };
            // `collect_ancestors` stops at any nested `[data-nv-root]` and returns empty for
            // unowned targets, so one walk handles both surface ownership and ancestor collection.
            let chain = collect_ancestors(&el, &r);
            let Some((id, press_el)) =
                Self::find_enabled_listener(&sinks, &chain, InteractionEvent::Press)
            else {
                return;
            };
            let id = *id;
            if let Ok(Some(anchor)) = el.closest("a[href]") && r.contains(Some(&anchor)) {
                let origin = web_sys::window().and_then(|w| w.location().origin().ok());
                match resolve_anchor_click(
                    me.button(), me.meta_key(), me.ctrl_key(), me.shift_key(), me.alt_key(),
                    anchor.get_attribute("data-nv-hard-nav").as_deref(),
                    anchor.get_attribute("target").as_deref(), anchor.has_attribute("download"),
                    anchor.get_attribute("href").as_deref(), origin.as_deref(),
                    anchor.contains(Some(press_el)),
                ) {
                    AnchorClickDisposition::BrowserOnly => return,
                    AnchorClickDisposition::InterceptAndPress => ev.prevent_default(),
                    AnchorClickDisposition::BrowserAndPress => {}
                }
            }
            // A `Press`-listening `<summary>` (e.g. `nativeview_ui::Disclosure`) owns `<details open>`
            // via Rust state; only prevent Chromium's default `<summary>` toggle when the click
            // targets the `<summary>` itself (never nested `<a href>`/`<button>`/`<input>`).
            if let Ok(Some(nearest)) = el.closest("a[href],button,input,select,textarea,summary")
                && nearest.tag_name().eq_ignore_ascii_case("SUMMARY")
                && r.contains(Some(&nearest))
                && press_el.is_same_node(Some(&nearest))
            {
                ev.prevent_default();
            }
            let (x, y, detail) = (me.client_x() as f32, me.client_y() as f32, me.detail().max(1) as u32);
            sinks.emit(|q, sid, ts| q.push_press_with_detail(sid, id, ts, x, y, detail));
        })
    }

    fn find_enabled_listener<'c>(
        sinks: &EventSinks,
        chain: &'c [(NodeId, web_sys::Element)],
        event: InteractionEvent,
    ) -> Option<&'c (NodeId, web_sys::Element)> {
        let st = sinks.state.borrow();
        if chain.iter().any(|(cid, cel)| {
            st.is_disabled(*cid)
                || cel.has_attribute("disabled")
                || cel.get_attribute("aria-disabled").as_deref() == Some("true")
        }) {
            return None;
        }
        chain.iter().find(|(cid, _)| st.listens::<Interaction>(*cid, event))
    }

    fn attach_keyup(&self) -> DomListenerGuard {
        let r = self.root.clone();
        let sinks = self.sinks.clone();
        self.on_root("keyup", false, move |ev| {
            let Some(ke) = ev.dyn_ref::<web_sys::KeyboardEvent>() else { return };
            if ke.is_composing() {
                return;
            }
            let Some(el) = target_to_element(ev.target()) else { return };
            let chain = collect_ancestors(&el, &r);
            let Some(&(id, _)) =
                Self::find_enabled_listener(&sinks, &chain, InteractionEvent::KeyUp)
            else {
                return;
            };
            let (key, code) = (ke.key(), ke.code());
            let flags = EventFlags::from_modifiers(
                ke.meta_key(),
                ke.ctrl_key(),
                ke.shift_key(),
                ke.alt_key(),
                false,
            );
            sinks.emit(|q, sid, ts| q.push_key_up(nativeview_abi::KeyEventInput { surface: sid, node: id, timestamp: ts, key: &key, code: &code, flags, key_code: ke.key_code() }));
        })
    }


    fn attach_focusin(&self) -> DomListenerGuard {
        let r = self.root.clone();
        let sinks = self.sinks.clone();
        self.on_root("focusin", false, move |ev| {
            let Some(el) = target_to_element(ev.target()) else { return };
            if !crate::events::owned_target(&el, &r) {
                return;
            }
            // Before the listener lookup below: a swept close may unmount listeners.
            sinks.flush_native_changes();
            let chain = collect_ancestors(&el, &r);
            let focus_id = crate::events::resolve_focus_dispatch(
                &sinks.state.borrow(),
                chain.iter().map(|&(id, _)| id),
                InteractionEvent::Focus,
            );
            if let Some(id) = focus_id {
                let fv = el.matches(":focus-visible").unwrap_or(false);
                let flags = if fv {
                    nativeview_abi::EventFlags::FOCUS_VISIBLE
                } else {
                    nativeview_abi::EventFlags::EMPTY
                };
                sinks.emit(|q, sid, ts| q.push_focus_with_flags(sid, id, ts, flags));
            }
        })
    }

    fn attach_focusout(&self) -> DomListenerGuard {
        let r = self.root.clone();
        let sinks = self.sinks.clone();
        let controls = Rc::clone(&self.control_systems);
        self.on_root("focusout", false, move |ev| {
            let Some(el) = target_to_element(ev.target()) else { return };
            if !crate::events::owned_target(&el, &r) {
                return;
            }
            sinks.flush_native_changes();
            let chain = collect_ancestors(&el, &r);
            let blur_id = crate::events::resolve_focus_dispatch(
                &sinks.state.borrow(),
                chain.iter().map(|&(id, _)| id),
                InteractionEvent::Blur,
            );
            let any_composing = controls.borrow().iter().any(|s| s.is_composing());
            let composing = chain.first().filter(|_| any_composing);
            if composing.is_none() && blur_id.is_none() {
                return;
            }
            sinks.emit(|q, sid, ts| {
                if let Some((id, target)) = composing {
                    for sys in controls.borrow().iter() {
                        sys.on_focusout_cancel(*id, target, sid, ts, q);
                    }
                }
                if let Some(id) = blur_id {
                    q.push_blur(sid, id, ts);
                }
            });
        })
    }
}
