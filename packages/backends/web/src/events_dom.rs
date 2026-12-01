//! Lazy refcounted `wasm32` DOM root event delegation driven by [`SurfaceEventTracker`]
//! (`nve_store::SurfaceEventTracker`), plus the DOM side of the [`EventSinks`] every live
//! listener pushes into.

use std::cell::RefCell;
use std::rc::Rc;

use nve_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NodeId, ScrollEvent, SurfaceId, TextInputEvent,
    TimestampUs,
};
use nve_tables::tables::{Interaction, Scroll, TextInput};
use nve_store::NveTable;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use crate::events::{
    collect_ancestors, is_hard_nav_anchor, is_same_origin_http_href, is_same_page_hash_href,
    notify_event, now_us, read_dom_input_value, should_intercept_anchor_click, target_to_element,
    DomListenerGuard, WebEventState,
};
use crate::input_attrs::{
    web_composition_cancel_on_blur, web_composition_end, web_composition_start,
    web_composition_update, ImeCompositionGuard, InputSyncTracker,
};
use crate::key_events::{parse_dom_node_id, WebKeyHooks};
use crate::pointer_dom::ActivePointerCapture;

pub(crate) use crate::events::EventSinks;

impl EventSinks {
    /// Pushes events through `push(queue, surface, now)`, then notifies the host. The queue
    /// borrow ends before the (possibly re-entrant, commit-pumping) host callback runs.
    pub(crate) fn emit(&self, push: impl FnOnce(&mut EventBatchBuf, SurfaceId, TimestampUs)) {
        push(&mut self.events.borrow_mut(), self.surface_id.get(), now_us());
        notify_event(&self.on_event);
    }

    /// Delivers the native changes the browser already applied but has not fired the bridged
    /// DOM event for yet ([`crate::NativeEventSweep`]), in their own host dispatch and render, so
    /// the key down or focus change about to be handled sees them: a key down's
    /// `preventDefault()` decisions read the committed `Shortcuts`, and a focus change reopening
    /// a light-dismissed `[popover]` (whose `toggle` Chromium fires in a later task) must not be
    /// undone by that late close. A change seen at a key down always happened in an earlier task
    /// (close watchers act after it); one seen at a focus change happened before it (the
    /// pointer's focus comes at `mousedown`, before `pointerup`'s light dismiss; a hidden
    /// popover restores focus after closing). Never at pointer input: a pointer's light dismiss
    /// and its `click` share one task and must reach the app in DOM order (a trigger press that
    /// also light-dismissed its popover closes it, never reopens it), and pointer input is
    /// hit-tested against the live DOM anyway. Allocation-free when nothing changed.
    pub(crate) fn flush_native_changes(&self) {
        let mut queued = false;
        {
            let sweeps = self.native_sweeps.borrow();
            let Some(root) = sweeps.root.as_ref() else {
                return;
            };
            for sweep in &sweeps.sweeps {
                sweep(root, &mut |el, name, bubbles| {
                    queued |= self.queue_bridged(el, name, bubbles);
                });
            }
        }
        if queued {
            notify_event(&self.on_event);
        }
    }

    /// Queues the bridged custom event `name` at `el`'s own node (target-only unless
    /// `bubbles`), when `el` IS an NVE node: a non-NVE element's change never reaches an
    /// ancestor. Returns whether it queued.
    pub(crate) fn queue_bridged(&self, el: &web_sys::Element, name: &str, bubbles: bool) -> bool {
        let Some(node) = el
            .get_attribute("data-nve-id")
            .and_then(|raw| parse_dom_node_id(&raw))
        else {
            return false;
        };
        let (surface, flags) = (self.surface_id.get(), EventFlags::EMPTY.with_bubbles(bubbles));
        self.events
            .borrow_mut()
            .push_custom_with_flags(surface, node, now_us(), name, &[], flags);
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
    input_sync: Rc<RefCell<InputSyncTracker>>,
    ime: Rc<ImeCompositionGuard>,
    key_hooks: Rc<WebKeyHooks>,
    programmatic_scroll_guard: Rc<RefCell<nve_abi::hash::HashMap<NodeId, (i32, i32)>>>,
    active_capture: Rc<RefCell<Option<ActivePointerCapture>>>,
    entered_chain: Rc<RefCell<Vec<NodeId>>>,
    /// `click` delegate plus the `mousedown` keep-focus guard (`data-nve-keep-focus` press
    /// targets are pressable, so both live exactly while any `Press` listener does).
    click: Option<[DomListenerGuard; 2]>,
    /// `input` + `compositionstart` / `compositionupdate` / `compositionend`.
    input: Option<[DomListenerGuard; 4]>,
    focusin: Option<DomListenerGuard>,
    focusout: Option<DomListenerGuard>,
    scroll: Option<DomListenerGuard>,
    /// Registration with the document's child-first `keydown` dispatcher.
    keydown: Option<crate::document_host::KeySurfaceRegistration>,
    submit: Option<DomListenerGuard>,
    /// `pointerdown`, `pointerup`, `pointercancel`, `lostpointercapture`.
    pointer_core: Option<[DomListenerGuard; 4]>,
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
macro_rules! toggle_slot {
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
            input_sync: Rc::clone(&backend.input_sync),
            ime: Rc::clone(&backend.ime_guard),
            key_hooks: Rc::clone(&backend.key_hooks),
            programmatic_scroll_guard: Rc::clone(&backend.programmatic_scroll_guard),
            active_capture: Rc::new(RefCell::new(None)),
            entered_chain: Rc::new(RefCell::new(Vec::new())),
            click: None,
            input: None,
            focusin: None,
            focusout: None,
            scroll: None,
            keydown: None,
            submit: None,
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
        live_elements: &nve_abi::hash::HashMap<NodeId, web_sys::Element>,
    ) {
        if self.suspended == suspended {
            return;
        }
        self.suspended = suspended;
        self.sync_listeners(st, live_elements);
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
        *self.active_capture.borrow_mut() = None;
        self.entered_chain.borrow_mut().clear();
        self.drag_state.clear_all();
    }

    /// Prunes removed or capture-ineligible nodes from `active_capture` and `entered_chain`.
    /// Returns `(pointer_id, node_id)` if an active capture was invalidated so the caller can
    /// release browser pointer capture before detaching the element.
    pub(crate) fn prune_pointer_state(
        &mut self,
        store: &nve_store::NodeStore,
        st: &WebEventState,
    ) -> Option<(i32, NodeId)> {
        self.entered_chain.borrow_mut().retain(|&id| store.is_live(id));
        self.drag_state.prune_removed(store);
        let mut cap = self.active_capture.borrow_mut();
        let should_clear = cap.as_ref().is_some_and(|c| {
            !store.is_live(c.node_id)
                || !st.has_capture_primary(c.node_id)
                || crate::events::is_ancestor_disabled(store, c.node_id)
        });
        if should_clear && let Some(stale) = cap.take() {
            return Some((stale.pointer_id, stale.node_id));
        }
        None
    }

    /// Synchronizes DOM listener attachment against the tracker's refcounts and the registered
    /// interceptors (`0 -> 1` attach, `1 -> 0` detach).
    pub(crate) fn sync_listeners(
        &mut self,
        st: &WebEventState,
        live_elements: &nve_abi::hash::HashMap<NodeId, web_sys::Element>,
    ) {
        let want_click = st.tracker.has_active_of::<Interaction>(InteractionEvent::Press);
        let want_input = st.input_count > 0 || st.tracker.active_mask(TextInput::slot()) != 0;
        let want_focusin = st.tracker.has_active_of::<Interaction>(InteractionEvent::Focus);
        let want_focusout =
            st.tracker.has_active_of::<Interaction>(InteractionEvent::Blur) || want_input;
        let want_scroll = st.tracker.has_active_of::<Scroll>(ScrollEvent::Scroll);
        let want_submit =
            st.tracker.has_active_of::<TextInput>(TextInputEvent::Submit) || st.input_count > 0;
        let want_keydown = !self.suspended
            && (st.tracker.has_active_of::<Interaction>(InteractionEvent::KeyDown)
                || !st.active_shortcuts.is_empty()
                || want_submit
                || !self.key_hooks.is_empty());
        let want_pointer_core = st.capture_count > 0
            || st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerDown)
            || st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerUp)
            || st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerCancel);
        let want_pointer_move =
            st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerMove);
        let want_pointer_hover =
            st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerEnter)
                || st.tracker.has_active_of::<Interaction>(InteractionEvent::PointerLeave);

        toggle_slot!(
            self.click,
            want_click,
            [self.attach_click(), self.attach_keep_focus_mousedown()]
        );
        toggle_slot!(
            self.input,
            want_input,
            [
                self.attach_input(),
                self.attach_comp_start(),
                self.attach_comp_update(),
                self.attach_comp_end(),
            ]
        );
        toggle_slot!(self.focusin, want_focusin, self.attach_focusin());
        toggle_slot!(self.focusout, want_focusout, self.attach_focusout());
        toggle_slot!(self.scroll, want_scroll, self.attach_scroll());
        if !want_keydown {
            self.keydown = None;
        } else if self.keydown.is_none() {
            self.keydown = crate::key_events::attach_keydown(
                &self.root,
                &self.sinks,
                &self.ime,
                &self.key_hooks,
            );
        }
        toggle_slot!(self.submit, want_submit, self.attach_submit());
        if !want_pointer_core {
            let active = self.active_capture.borrow_mut().take();
            self.pointer_core = None;
            if let Some(c) = active {
                let target = live_elements.get(&c.node_id).unwrap_or(&c.element);
                let _ = target.release_pointer_capture(c.pointer_id);
            }
        }
        toggle_slot!(
            self.pointer_core,
            want_pointer_core,
            crate::pointer_dom::attach_pointer_core(&self.root, &self.sinks, &self.active_capture)
        );
        toggle_slot!(
            self.pointer_move,
            want_pointer_move,
            crate::pointer_dom::attach_pointer_move(&self.root, &self.sinks, &self.active_capture)
        );
        if !want_pointer_hover {
            self.entered_chain.borrow_mut().clear();
        }
        toggle_slot!(
            self.pointer_hover,
            want_pointer_hover,
            crate::pointer_dom::attach_pointer_hover(&self.root, &self.sinks, &self.entered_chain)
        );
        let want_drag_source = st.draggable_count > 0
            || st.tracker.has_active_of::<nve_tables::tables::DragDrop>(nve_abi::DragDropEvent::DragStart)
            || st.tracker.has_active_of::<nve_tables::tables::DragDrop>(nve_abi::DragDropEvent::DragEnd);
        let want_drag_move =
            st.tracker.has_active_of::<nve_tables::tables::DragDrop>(nve_abi::DragDropEvent::DragMove);
        let want_drop_target = st.drop_target_count > 0;
        if !want_drag_source {
            *self.drag_state.active.borrow_mut() = None;
        }
        if !want_drop_target {
            self.drag_state.clear_entered_attrs();
        }
        toggle_slot!(
            self.drag_source,
            want_drag_source,
            crate::drag_dom::attach_drag_source(&self.root, &self.sinks, &self.drag_state)
        );
        toggle_slot!(
            self.drag_move,
            want_drag_move,
            crate::drag_dom::attach_drag_move(&self.root, &self.sinks, &self.drag_state)
        );
        toggle_slot!(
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
    /// (`pointerdown` cannot), mirroring `nve_engine::press_focus_target` on native hosts.
    fn attach_keep_focus_mousedown(&self) -> DomListenerGuard {
        let r = self.root.clone();
        self.on_root("mousedown", false, move |ev| {
            if let Some(el) = target_to_element(ev.target())
                && crate::events::owned_target(&el, &r)
                && let Ok(Some(keeper)) = el.closest("[data-nve-keep-focus]")
                && r.contains(Some(&keeper))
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
            // `collect_ancestors` stops at any nested `[data-nve-root]` and returns empty for
            // unowned targets, so one walk handles both surface ownership and ancestor collection.
            let chain = collect_ancestors(&el, &r);
            let Some((id, press_el)) =
                sinks.find(&chain, |st, id| st.listens::<Interaction>(id, InteractionEvent::Press))
            else {
                return;
            };
            let id = *id;
            if let Ok(Some(anchor)) = el.closest("a[href]")
                && r.contains(Some(&anchor))
                && !is_hard_nav_anchor(anchor.get_attribute("data-nve-hard-nav").as_deref())
                && should_intercept_anchor_click(
                    me.button(),
                    me.meta_key(),
                    me.ctrl_key(),
                    me.shift_key(),
                    me.alt_key(),
                    anchor.get_attribute("target").as_deref(),
                    anchor.has_attribute("download"),
                )
            {
                let href = anchor.get_attribute("href");
                let page_origin = web_sys::window().and_then(|w| w.location().origin().ok());
                let same_origin = is_same_origin_http_href(href.as_deref(), page_origin.as_deref());
                let same_page_hash = is_same_page_hash_href(href.as_deref());
                // Only prevent default for same-origin HTTP(S) anchors (cross-origin and `mailto:`/
                // `tel:` keep native browser navigation). Non-Press `#hash` anchors nested inside
                // Press-listening ancestors retain native hash scrolling.
                if same_origin && (!same_page_hash || anchor.contains(Some(press_el))) {
                    ev.prevent_default();
                }
            }
            // A `Press`-listening `<summary>` (e.g. `nve_ui::Disclosure`) owns `<details open>`
            // via Rust state; only prevent Chromium's default `<summary>` toggle when the click
            // targets the `<summary>` itself (never nested `<a href>`/`<button>`/`<input>`).
            if let Ok(Some(nearest)) = el.closest("a[href],button,input,select,textarea,summary")
                && nearest.tag_name().eq_ignore_ascii_case("SUMMARY")
                && r.contains(Some(&nearest))
                && press_el.is_same_node(Some(&nearest))
            {
                ev.prevent_default();
            }
            let (x, y) = (me.client_x() as f32, me.client_y() as f32);
            sinks.emit(|q, sid, ts| q.push_press(sid, id, ts, x, y));
        })
    }

    fn attach_input(&self) -> DomListenerGuard {
        let r = self.root.clone();
        let sinks = self.sinks.clone();
        let sync = Rc::clone(&self.input_sync);
        let ime = Rc::clone(&self.ime);
        self.on_root("input", false, move |ev| {
            if ime.should_suppress_input() {
                return;
            }
            let Some(el) = target_to_element(ev.target()) else { return };
            let chain = collect_ancestors(&el, &r);
            let Some((id, target_el)) = sinks.find(&chain, |st, id| {
                st.is_input(id) || st.listens::<TextInput>(id, TextInputEvent::Change)
            }) else {
                return;
            };
            let value = read_dom_input_value(target_el);
            // Bind first: the tracker borrow must end before the host callback runs.
            let changed = sync.borrow_mut().on_input_event(*id, value, false);
            if let Some(changed) = changed {
                sinks.emit(|q, sid, ts| q.push_text_change(sid, *id, ts, &changed));
            }
        })
    }

    fn attach_comp_start(&self) -> DomListenerGuard {
        let r = self.root.clone();
        let sinks = self.sinks.clone();
        let ime = Rc::clone(&self.ime);
        self.on_root("compositionstart", false, move |ev| {
            let Some(el) = target_to_element(ev.target()) else { return };
            if let Some(&(id, _)) = collect_ancestors(&el, &r).first() {
                sinks.emit(|q, sid, ts| web_composition_start(&ime, sid, id, ts, q));
            }
        })
    }

    fn attach_comp_update(&self) -> DomListenerGuard {
        let r = self.root.clone();
        let sinks = self.sinks.clone();
        let ime = Rc::clone(&self.ime);
        self.on_root("compositionupdate", false, move |ev| {
            let Some(el) = target_to_element(ev.target()) else { return };
            if let Some(&(id, _)) = collect_ancestors(&el, &r).first() {
                let data = composition_data(&ev);
                sinks.emit(|q, sid, ts| web_composition_update(&ime, sid, id, ts, &data, q));
            }
        })
    }

    fn attach_comp_end(&self) -> DomListenerGuard {
        let r = self.root.clone();
        let sinks = self.sinks.clone();
        let sync = Rc::clone(&self.input_sync);
        let ime = Rc::clone(&self.ime);
        self.on_root("compositionend", false, move |ev| {
            let Some(el) = target_to_element(ev.target()) else { return };
            if let Some((id, target_el)) = collect_ancestors(&el, &r).first() {
                let committed = composition_data(&ev);
                let full = read_dom_input_value(target_el);
                sinks.emit(|q, sid, ts| {
                    web_composition_end(
                        &ime,
                        &mut sync.borrow_mut(),
                        sid,
                        *id,
                        ts,
                        &committed,
                        full,
                        q,
                    );
                });
            }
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
            if let Some(&(id, _)) =
                sinks.find(&chain, |st, id| st.listens::<Interaction>(id, InteractionEvent::Focus))
            {
                let fv = el.matches(":focus-visible").unwrap_or(false);
                let flags = if fv {
                    nve_abi::EventFlags::FOCUS_VISIBLE
                } else {
                    nve_abi::EventFlags::EMPTY
                };
                sinks.emit(|q, sid, ts| q.push_focus_with_flags(sid, id, ts, flags));
            }
        })
    }

    fn attach_focusout(&self) -> DomListenerGuard {
        let r = self.root.clone();
        let sinks = self.sinks.clone();
        let ime = Rc::clone(&self.ime);
        self.on_root("focusout", false, move |ev| {
            let Some(el) = target_to_element(ev.target()) else { return };
            if !crate::events::owned_target(&el, &r) {
                return;
            }
            sinks.flush_native_changes();
            let chain = collect_ancestors(&el, &r);
            let blur_id = sinks
                .find(&chain, |st, id| st.listens::<Interaction>(id, InteractionEvent::Blur))
                .map(|&(id, _)| id);
            let composing = chain.first().map(|&(id, _)| id).filter(|_| ime.is_composing());
            if composing.is_none() && blur_id.is_none() {
                return;
            }
            sinks.emit(|q, sid, ts| {
                if let Some(id) = composing {
                    web_composition_cancel_on_blur(&ime, sid, id, ts, q);
                }
                if let Some(id) = blur_id {
                    q.push_blur(sid, id, ts);
                }
            });
        })
    }

    /// Scroll (capture phase: `scroll` does not bubble in the DOM), suppressing echo feedback
    /// loops from programmatic `requested_scroll_seq` writes.
    fn attach_scroll(&self) -> DomListenerGuard {
        let r = self.root.clone();
        let sinks = self.sinks.clone();
        let prog_scroll = Rc::clone(&self.programmatic_scroll_guard);
        self.on_root("scroll", true, move |ev| {
            let Some(el) = target_to_element(ev.target()) else { return };
            let chain = collect_ancestors(&el, &r);
            if let Some((id, t)) =
                sinks.find(&chain, |st, id| st.listens::<Scroll>(id, ScrollEvent::Scroll))
            {
                let (lx, ly) = (t.scroll_left(), t.scroll_top());
                if let Ok(mut guard) = prog_scroll.try_borrow_mut() {
                    if guard.get(id).copied() == Some((lx, ly)) {
                        guard.remove(id);
                        return;
                    }
                    guard.remove(id);
                }
                let (x, y) = (lx as f32, ly as f32);
                let (w, h) = (t.scroll_width() as f32, t.scroll_height() as f32);
                sinks.emit(|q, sid, ts| q.push_scroll(sid, *id, ts, x, y, w, h));
            }
        })
    }

    fn attach_submit(&self) -> DomListenerGuard {
        let r = self.root.clone();
        let sinks = self.sinks.clone();
        self.on_root("submit", false, move |ev| {
            let Some(el) = target_to_element(ev.target()) else { return };
            let chain = collect_ancestors(&el, &r);
            let Some(&(id, _)) = sinks
                .find(&chain, |st, id| st.listens::<TextInput>(id, TextInputEvent::Submit))
            else {
                return;
            };
            ev.prevent_default();
            let val = el
                .query_selector("input,textarea,select")
                .ok()
                .flatten()
                .map_or_else(|| read_dom_input_value(&el), |ctrl| read_dom_input_value(&ctrl));
            sinks.emit(|q, sid, ts| q.push_submit(sid, id, ts, &val));
        })
    }
}

fn composition_data(ev: &web_sys::Event) -> String {
    ev.dyn_ref::<web_sys::CompositionEvent>()
        .and_then(web_sys::CompositionEvent::data)
        .unwrap_or_default()
}
