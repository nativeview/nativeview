//! The surface-scoped `wasm32` keydown listener: DOM facts in, one `KeyDown` out, around the
//! generic key hooks of `nativeview_engine::ext::input` that capability modules register
//! ([`crate::WebBackend::add_key_interceptor`] before the app's `KeyDown`,
//! [`crate::WebBackend::add_key_default_action`] after one the app did not consume), plus the
//! widget / `Escape` `preventDefault()` rules. Every key down (live, synthetic through
//! [`WebKeyDispatcher`], replayed through [`crate::WebBackend::run_key_down`]) takes the one
//! order of `WebKeyHooks::run`.

use std::cell::RefCell;
use std::rc::Weak;

use nativeview_abi::{EventBatchBuf, EventFlags, KeyOutcome, SurfaceId, TimestampUs};
use nativeview_engine::ext::input::{
    DefaultAction, DefaultActionChain, Disposition, InputChain, InputHookId, InputInterceptor,
    InterceptorChain, KEY_DOWN,
};
use nativeview_store::NodeId;

use crate::events::EventSinks;

/// Standard W3C UI Events `keyCode` for IME composition keystrokes (`Process` key).
pub const IME_PROCESS_KEY_CODE: u32 = 229;

pub use super::arrow_owner::{
    ARROW_OWNER_SELECTOR, ArrowAxes, ArrowOwner, ArrowOwnerFacts, ArrowOwnership,
    ControlArrowOwner, SpatialNavBoundary,
};

/// Pure decision determining whether the Web host should call synchronous `ev.prevent_default()`
/// for an ARIA widget navigation / activation key (`Space`, `Enter` on `<summary>`, `Arrow*`,
/// `Home`, `End`, `PageUp`, `PageDown`) to prevent unwanted page scrolling or duplicate synthetic clicks.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn should_prevent_default_widget_key(
    key: &str,
    modifiers: EventFlags,
    in_text_input: bool,
    target_tag: &str,
    target_role: Option<&str>,
    nearest_summary_matches_key_el: bool,
    owned_arrows: ArrowAxes,
    has_keydown_listener: bool,
) -> bool {
    if !has_keydown_listener {
        return false;
    }
    if modifiers.meta() || modifiers.ctrl() || modifiers.alt() {
        return false;
    }
    if in_text_input {
        return target_role == Some("combobox") && matches!(key, "ArrowUp" | "ArrowDown");
    }
    let is_native_button = target_tag.eq_ignore_ascii_case("BUTTON");
    let is_override_role = matches!(target_role, Some("checkbox" | "radio" | "tab" | "menuitem"));
    match key {
        " " if modifiers.shift() || (is_native_button && !is_override_role) => false,
        " " => {
            nearest_summary_matches_key_el
                || is_override_role
                || matches!(
                    target_role,
                    Some("switch" | "option" | "slider" | "combobox" | "button")
                )
        }
        "Enter" => {
            nearest_summary_matches_key_el
                || (is_native_button && is_override_role)
                || (target_tag.eq_ignore_ascii_case("INPUT") && target_role == Some("switch"))
        }
        "ArrowLeft" | "ArrowRight" => owned_arrows.owns_horizontal(),
        "ArrowUp" | "ArrowDown" => owned_arrows.owns_vertical(),
        "Home" | "End" => owned_arrows != ArrowAxes::NONE,
        "PageUp" | "PageDown" => target_role == Some("slider"),
        _ => false,
    }
}

/// Pure decision determining whether a close key calls `ev.prevent_default()`: exactly when the
/// app dispatched the keydown and consumed it ([INV:close-request-single-path]: an unconsumed
/// close key is the close request), i.e. a handler closed its own popup (a nested `Select` /
/// `Combobox` / `Tooltip`), so Chromium's post-`keydown` `CloseWatcher` does not ALSO dismiss an
/// enclosing `<dialog closedby="any">`, and a TV remote's Back does not ALSO navigate browser
/// history. A close key is `Escape` / `GoBack`, or one a key hook marked
/// ([`WebKeyContext::close_request`]). An unconsumed one, an undispatched one (`None`) and an
/// IME-composing one keep their native default action.
#[inline]
pub fn should_prevent_default_close_key(
    key: &str,
    marked_close_request: bool,
    modifiers: EventFlags,
    app_key: Option<KeyOutcome>,
) -> bool {
    (marked_close_request || nativeview_abi::is_close_request_key(key))
        && !modifiers.meta()
        && !modifiers.ctrl()
        && !modifiers.alt()
        && !modifiers.is_composing()
        && app_consumed_key(app_key)
}

/// Whether the app dispatched the key down and a listener consumed it.
#[inline]
fn app_consumed_key(app_key: Option<KeyOutcome>) -> bool {
    app_key.is_some_and(|k| !k.is_unconsumed())
}

/// Returns `true` when an app-consumed `KeyDown` on `<button>` must prevent browser `click` synthesis.
#[inline]
pub fn should_prevent_default_consumed_button_key(
    key: &str,
    modifiers: EventFlags,
    is_native_button: bool,
    app_key: Option<KeyOutcome>,
) -> bool {
    is_native_button
        && app_consumed_key(app_key)
        && !(modifiers.meta() || modifiers.ctrl() || modifiers.alt() || modifiers.is_composing())
        && (key == "Enter" || (key == " " && !modifiers.shift()))
}

/// Host facts about one surface-scoped DOM `keydown` that its `ValidatedEvent` (key, code,
/// modifiers, repeat, composing, `in_text_input`, target node, timestamp) does not carry.
#[derive(Debug, Clone, Default)]
pub struct WebKeyContext {
    /// Target is a native HTML `<button>` element.
    pub is_native_button: bool,
    /// Target is a multi-line text control (`<textarea>`, contenteditable).
    pub is_multiline_input: bool,
    /// Arrow axes TV spatial navigation must leave alone (`ArrowOwnership::tv`: custom ARIA
    /// widgets, native HTML controls like `<input type=radio>`/`<input type=range>`/`<select>`,
    /// and `data-nv-spatial-nav="off"` subtrees).
    pub owned_arrows: ArrowAxes,
    /// Custom ARIA widget arrow axes (`ArrowOwnership::widget`) eligible for
    /// [`should_prevent_default_widget_key`]; excludes native HTML controls so browser-native
    /// radio / range / select arrow handling is never `preventDefault()`ed.
    pub widget_arrows: ArrowAxes,
    /// Set by an interceptor that passes on a key its platform uses as a close request (a TV
    /// remote's vendor Back): the app consuming it then suppresses the browser default, like
    /// `Escape` ([`should_prevent_default_close_key`]).
    pub close_request: bool,
    /// A page handler already `preventDefault()`ed this key before the surface saw it: navigation
    /// interceptors (TV spatial focus) stand back instead of fighting the page.
    pub page_prevented: bool,
    /// Set by a pass-through interceptor (e.g. `nativeview-shortcuts-web`) that wants the browser's
    /// default action suppressed synchronously (`ev.prevent_default()`) while still dispatching
    /// `KeyDown` to the app.
    pub prevent_default: bool,
    /// Mount root of the surface this key is scoped to (shared with the listener: no JS handle
    /// is cloned per key).
    #[cfg(target_arch = "wasm32")]
    pub surface_root: Option<std::rc::Rc<web_sys::Element>>,
}

/// One key down as the key hooks see it: the facts the live listener gathers from the DOM, or a
/// synthetic key down (a gamepad's Back button, tests, benches, recorded input).
#[derive(Debug, Clone, Default)]
pub struct WebKeyDown<'a> {
    /// W3C UI Events `KeyboardEvent.key` string (e.g. `"Enter"`, `"ArrowDown"`, `"a"`).
    pub key: &'a str,
    /// W3C UI Events physical `KeyboardEvent.code` string (e.g. `"KeyA"`, `"Escape"`).
    pub code: &'a str,
    /// Legacy DOM `KeyboardEvent.keyCode` integer (e.g. `229` for IME composition).
    pub key_code: u32,
    /// Modifier bits (`EventFlags::MOD_*`).
    pub modifiers: EventFlags,
    /// Whether this event is an auto-repeat from a held key.
    pub repeat: bool,
    /// Whether the keydown occurred during an active IME composition session.
    pub is_composing: bool,
    /// Target is a text-editing control (`<input>` text-like, `<textarea>`, contenteditable).
    pub in_text_input: bool,
    /// Nearest `data-nv-id` ancestor of the target (the focused node).
    pub target_node: Option<NodeId>,
    /// Monotonic event timestamp in microseconds.
    pub timestamp_us: u64,
    /// Host-gathered DOM context flags accompanying this keydown.
    pub cx: WebKeyContext,
}

impl<'a> WebKeyDown<'a> {
    /// A plain, untargeted press (set the rest with struct-update syntax).
    pub fn new(key: &'a str, code: &'a str, key_code: u32) -> Self {
        Self { key, code, key_code, ..Self::default() }
    }

    /// The key down's event flags: modifiers plus repeat, composing and in-text-input.
    pub fn flags(&self) -> EventFlags {
        let mut flags = self.modifiers;
        for (on, flag) in [
            (self.repeat, EventFlags::MOD_REPEAT),
            (self.is_composing, EventFlags::COMPOSING),
            (self.in_text_input, EventFlags::IN_TEXT_INPUT),
        ] {
            if on {
                flags |= flag;
            }
        }
        flags
    }

    /// Writes the key down the hooks see into `out` (cleared first).
    pub fn write(&self, surface: SurfaceId, out: &mut EventBatchBuf) {
        let (target, ts) = (self.target_node.unwrap_or(NodeId::NULL), TimestampUs(self.timestamp_us));
        out.clear();
        out.push_key_down(nativeview_abi::KeyEventInput { surface, node: target, timestamp: ts, key: self.key, code: self.code, flags: self.flags(), key_code: self.key_code });
    }
}

/// The surface's key hooks (`nativeview_engine::ext::input`): interceptors run before the app's
/// `KeyDown`, default actions after one the app did not consume. Registration order is priority.
pub(crate) struct WebKeyHooks {
    pub(crate) interceptors: RefCell<InterceptorChain<WebKeyContext>>,
    pub(crate) default_actions: RefCell<DefaultActionChain<WebKeyContext>>,
    /// The reused one-key batch the hooks read, sized for W3C key and code names so a warm key
    /// down never allocates (a key down nested in a hook writes a batch of its own).
    batch: RefCell<EventBatchBuf>,
}

impl Default for WebKeyHooks {
    fn default() -> Self {
        Self {
            interceptors: RefCell::default(),
            default_actions: RefCell::default(),
            batch: RefCell::new(EventBatchBuf::with_capacity(1, 64)),
        }
    }
}

impl WebKeyHooks {
    /// Whether no hook is registered (a chain borrowed by a running hook counts as non-empty).
    pub(crate) fn is_empty(&self) -> bool {
        let empty = |chain: Result<bool, _>| chain.unwrap_or(false);
        empty(self.interceptors.try_borrow().map(|c| c.is_empty()))
            && empty(self.default_actions.try_borrow().map(|c| c.is_empty()))
    }

    /// Whether any registered interceptor is currently active (`InputInterceptor::is_active`) or
    /// any default action is registered (chains borrowed by a running hook count as active).
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn has_active_interceptors(&self) -> bool {
        self.interceptors.try_borrow().map_or(true, |c| c.has_active())
            || self.default_actions.try_borrow().map_or(true, |c| !c.is_empty())
    }

    /// The one order of every key down: interceptors; unless one consumed it, `app` (dispatches
    /// it to the app: its [`KeyOutcome`], `None` when nothing was reported); then the app's
    /// outcome ([`Self::app_consumed`]) when it consumed the key, else default actions. No
    /// borrow is held while a hook or `app` runs; zero allocations once warm, one branch when no
    /// hook is registered.
    pub(crate) fn run(&self, surface: SurfaceId, key: &WebKeyDown<'_>, app: impl FnOnce() -> Option<KeyOutcome>) -> Disposition {
        if self.is_empty() {
            let outcome = Self::app_consumed(key, &key.cx, app());
            return if key.cx.prevent_default && !outcome.prevents_default() {
                Disposition::ConsumedPreventDefault
            } else {
                outcome
            };
        }
        let mut batch = std::mem::take(&mut *self.batch.borrow_mut());
        key.write(surface, &mut batch);
        let mut cx = key.cx.clone();
        let ev = batch.as_validated().get(0).expect("one key down was written");
        let mut outcome = InterceptorChain::intercept_shared(&self.interceptors, &ev, &mut cx);
        if !outcome.is_consumed() {
            outcome = match app() {
                Some(KeyOutcome::Unconsumed) | None => {
                    DefaultActionChain::run_default_shared(&self.default_actions, &ev, &mut cx)
                }
                consumed => Self::app_consumed(key, &cx, consumed),
            };
        }
        if cx.prevent_default && !outcome.prevents_default() {
            outcome = Disposition::ConsumedPreventDefault;
        }
        *self.batch.borrow_mut() = batch;
        outcome
    }

    /// The outcome of a key down the app consumed: [`Disposition::ConsumedPreventDefault`] when a
    /// `KeyDown` listener called `prevent_default()` ([`KeyOutcome::DefaultPrevented`], text
    /// controls included: no focus move, native edit / undo or browser shortcut), for a close key
    /// ([`should_prevent_default_close_key`]), or when a pass-through interceptor marked
    /// [`WebKeyContext::prevent_default`], else [`Disposition::Consumed`] (the browser default
    /// still runs); [`Disposition::PassThrough`] when it did not consume it.
    fn app_consumed(key: &WebKeyDown<'_>, cx: &WebKeyContext, app_key: Option<KeyOutcome>) -> Disposition {
        if !app_consumed_key(app_key) {
            Disposition::PassThrough
        } else if cx.prevent_default
            || app_key == Some(KeyOutcome::DefaultPrevented)
            || should_prevent_default_close_key(key.key, cx.close_request, key.flags(), app_key)
            || should_prevent_default_consumed_button_key(key.key, key.flags(), cx.is_native_button, app_key)
        {
            Disposition::ConsumedPreventDefault
        } else {
            Disposition::Consumed
        }
    }
}

/// Sends synthetic key downs (a gamepad's Back button) through a surface's key path in the live
/// listener's order (`WebKeyHooks::run`): interceptors, the app's `KeyDown`, default actions.
/// It does not keep the hooks (and the hooks' owners) alive.
#[derive(Clone)]
pub struct WebKeyDispatcher {
    pub(crate) hooks: Weak<WebKeyHooks>,
    pub(crate) sinks: EventSinks,
}

impl WebKeyDispatcher {
    /// Runs `key` through the hooks and the app (targeting `key.target_node`, else the root).
    /// [`Disposition::PassThrough`] once the backend is gone.
    pub fn key_down(&self, key: &WebKeyDown<'_>) -> Disposition {
        let Some(hooks) = self.hooks.upgrade() else {
            return Disposition::PassThrough;
        };
        let target = key.target_node.unwrap_or(NodeId::ROOT);
        let ts = TimestampUs(key.timestamp_us);
        hooks.run(self.sinks.surface_id.get(), key, || {
            self.sinks.dispatch_key_down(ts, target, key.key, key.code, key.flags(), key.key_code)
        })
    }
}

/// Disposition a surface reports to the document key dispatcher for one routed key:
/// [`crate::document_host::KEY_CONSUMED`] when a hook or the app consumed it, or when anything on
/// the way (a shortcut, a widget key rule, Enter-submit) called `preventDefault()`; the route then
/// stops and enclosing surfaces never see the key. Otherwise it bubbles
/// ([`crate::document_host::KEY_UNCONSUMED`]) ([INV:web-key-arbitration-child-first]).
#[inline]
pub fn routed_key_disposition(disposition: Disposition, default_prevented: bool) -> u8 {
    if disposition.is_consumed() || default_prevented {
        crate::document_host::KEY_CONSUMED
    } else {
        crate::document_host::KEY_UNCONSUMED
    }
}

/// Unregisters `id` from `chain`; the hook drops after the borrow ends.
pub(crate) fn remove_hook<T: ?Sized>(chain: &RefCell<InputChain<T>>, id: InputHookId) -> bool {
    let removed = chain.borrow_mut().remove(id);
    removed.is_some()
}

/// Returns `true` for `<input type>` values that edit text with a caret (excluding non-text
/// controls such as `checkbox`, `radio`, `range`, buttons, `file`, `color`, `hidden`).
#[inline]
pub fn is_text_like_input_type(input_type: &str) -> bool {
    ![
        "checkbox", "radio", "range", "button", "submit", "reset", "image", "file", "color",
        "hidden",
    ]
    .iter()
    .any(|t| input_type.eq_ignore_ascii_case(t))
}

/// Parses a `data-nv-id` attribute value; the null node (index `0`) and garbage yield `None`.
pub fn parse_dom_node_id(attr: &str) -> Option<NodeId> {
    attr.parse::<u32>().ok().and_then(NodeId::from_raw)
}

#[cfg(target_arch = "wasm32")]
pub(crate) use wasm::attach_keydown;

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use nativeview_abi::{EventFlags, InteractionEvent, KeyOutcome, NodeId, TimestampUs};
    use nativeview_tables::tables::Interaction;
    use wasm_bindgen::JsCast;

    use super::{
        ARROW_OWNER_SELECTOR, ArrowOwner, ArrowOwnerFacts, ArrowOwnership, WebKeyContext,
        WebKeyDown, WebKeyHooks, is_text_like_input_type, routed_key_disposition,
        should_prevent_default_widget_key,
    };
    use crate::document_host::{KeySurfaceRegistration, register_key_surface};
    use crate::events::{collect_ancestors, now_us};
    use crate::events_dom::{EventSinks, WebKeyBeforeAppCtx, WebRootEventSinks};
    use crate::table_system::WebTableEntry;

    /// `(in_text_input, is_multiline_input)` for a keydown target.
    fn editable_control_kind(el: &web_sys::Element) -> (bool, bool) {
        if el.dyn_ref::<web_sys::HtmlTextAreaElement>().is_some() {
            return (true, true);
        }
        if let Some(input) = el.dyn_ref::<web_sys::HtmlInputElement>() {
            return (is_text_like_input_type(&input.type_()), false);
        }
        let editable = el
            .dyn_ref::<web_sys::HtmlElement>()
            .is_some_and(|h| h.is_content_editable());
        (editable, editable)
    }

    fn closest_owner(el: &web_sys::Element) -> Option<web_sys::Element> {
        el.closest(ARROW_OWNER_SELECTOR).ok().flatten()
    }

    fn classify(el: &web_sys::Element) -> ArrowOwner {
        let attr = |name| el.get_attribute(name);
        let (role, orientation, expanded, spatial_nav) = (
            attr("role"),
            attr("aria-orientation"),
            attr("aria-expanded"),
            attr("data-nv-spatial-nav"),
        );
        let input_type = el
            .dyn_ref::<web_sys::HtmlInputElement>()
            .map(web_sys::HtmlInputElement::type_);
        ArrowOwner::of(&ArrowOwnerFacts {
            tag: &el.tag_name(),
            input_type: input_type.as_deref().unwrap_or_default(),
            role: role.as_deref(),
            orientation: orientation.as_deref(),
            expanded: expanded.as_deref(),
            list_box: el
                .dyn_ref::<web_sys::HtmlSelectElement>()
                .is_some_and(|s| s.multiple() || s.size() > 1),
            spatial_nav: spatial_nav.as_deref(),
        })
    }

    /// Arrow ownership of the controls around `el` (the key target), split into TV-owned axes and
    /// ARIA widget `preventDefault()` axes ([`ArrowOwnership::of_ancestors`]).
    fn arrow_ownership(el: &web_sys::Element) -> ArrowOwnership {
        let owners =
            std::iter::successors(closest_owner(el), |w| closest_owner(&w.parent_element()?));
        ArrowOwnership::of_ancestors(owners.map(|w| classify(&w)))
    }

    /// Registers this surface with its document's child-first key dispatcher
    /// ([`crate::document_host`]): global shortcuts like Cmd+K / Escape reach ROOT even with
    /// nothing focused. Per routed key: [`WebKeyHooks::run`] (interceptors, then Enter-submit /
    /// `app_key_down`, then default actions). Returns whether this surface consumed the key; an
    /// unconsumed key bubbles to the enclosing surface.
    pub(crate) fn attach_keydown(
        root: &web_sys::Element,
        sinks: &EventSinks,
        controls: &Rc<RefCell<Vec<Arc<dyn WebTableEntry>>>>,
        hooks: &Rc<WebKeyHooks>,
    ) -> Option<KeySurfaceRegistration> {
        let sinks = sinks.clone();
        let controls = Rc::clone(controls);
        let hooks = Rc::clone(hooks);
        let surface = Rc::new(root.clone());
        register_key_surface(root, move |ke, target, _bubbled| {
            handle_routed_key(&surface, &sinks, &controls, &hooks, &ke, target.dyn_into().ok())
        })
    }

    fn handle_routed_key(
        surface: &Rc<web_sys::Element>,
        sinks: &EventSinks,
        controls: &Rc<RefCell<Vec<Arc<dyn WebTableEntry>>>>,
        hooks: &Rc<WebKeyHooks>,
        ke: &web_sys::KeyboardEvent,
        el: Option<web_sys::Element>,
    ) -> u8 {
        if ke.is_composing()
            || ke.key_code() == super::IME_PROCESS_KEY_CODE
            || controls.borrow().iter().any(|s| s.is_composing())
        {
            return crate::document_host::KEY_CONSUMED;
        }
        sinks.flush_native_changes();
        let r: &web_sys::Element = surface;
        let chain = el.as_ref().map(|e| collect_ancestors(e, r)).unwrap_or_default();
        let (key, code) = (ke.key(), ke.code());
        let (in_text_input, is_multiline_input) =
            el.as_ref().map_or((false, false), editable_control_kind);
        let ownership = el.as_ref().map_or(ArrowOwnership::default(), arrow_ownership);
        let down = WebKeyDown {
            key: &key,
            code: &code,
            key_code: ke.key_code(),
            modifiers: EventFlags::from_modifiers(
                ke.meta_key(),
                ke.ctrl_key(),
                ke.shift_key(),
                ke.alt_key(),
                false,
            ),
            repeat: ke.repeat(),
            is_composing: ke.is_composing(),
            in_text_input,
            target_node: chain.first().map(|&(id, _)| id),
            timestamp_us: now_us().0,
            cx: WebKeyContext {
                is_native_button: el.as_ref().is_some_and(|e| e.tag_name().eq_ignore_ascii_case("BUTTON")),
                is_multiline_input,
                owned_arrows: ownership.tv,
                widget_arrows: ownership.widget,
                page_prevented: ke.default_prevented(),
                close_request: false,
                prevent_default: false,
                surface_root: Some(Rc::clone(surface)),
            },
        };
        let ev: &web_sys::Event = ke.as_ref();
        let disposition = hooks.run(sinks.surface_id.get(), &down, || {
            app_key_down(ev, el.as_ref(), r, &chain, sinks, controls, &down)
        });
        if disposition.prevents_default() {
            ke.prevent_default();
        }
        routed_key_disposition(disposition, ke.default_prevented())
    }

    /// The app's part of a live key down: pre-app control hooks, widget `preventDefault()` rules,
    /// and the app's `KeyDown`. Returns the app's [`KeyOutcome`] (`None`: not reported).
    fn app_key_down(
        ev: &web_sys::Event,
        el: Option<&web_sys::Element>,
        root: &web_sys::Element,
        chain: &[(NodeId, web_sys::Element)],
        sinks: &EventSinks,
        controls: &Rc<RefCell<Vec<Arc<dyn WebTableEntry>>>>,
        down: &WebKeyDown<'_>,
    ) -> Option<KeyOutcome> {
        let flags = down.flags();
        let plugins: Vec<Arc<dyn WebTableEntry>> = controls.borrow().clone();
        if !plugins.is_empty() {
            let mut ctx = WebKeyBeforeAppCtx {
                ev,
                target: el,
                chain,
                sinks: WebRootEventSinks {
                    inner: sinks.clone(),
                },
                down,
            };
            for sys in &plugins {
                if sys.handle_key_before_app(&mut ctx) {
                    return Some(KeyOutcome::Consumed);
                }
            }
        }

        let key_hit =
            sinks.find(chain, |st, id| st.listens::<Interaction>(id, InteractionEvent::KeyDown));
        let nearest_summary_matches = key_hit.is_some_and(|(_, key_el)| {
            el.and_then(|target_el| {
                target_el.closest("a[href],button,input,select,textarea,summary").ok().flatten()
            })
            .is_some_and(|nearest| {
                nearest.tag_name().eq_ignore_ascii_case("SUMMARY")
                    && root.contains(Some(&nearest))
                    && key_el.is_same_node(Some(&nearest))
            })
        });
        let target_tag = el.map(|e| e.tag_name()).unwrap_or_default();
        let target_role = el.and_then(|e| e.get_attribute("role"));
        let widget_prevent = should_prevent_default_widget_key(
            down.key,
            flags,
            down.in_text_input,
            &target_tag,
            target_role.as_deref(),
            nearest_summary_matches,
            down.cx.widget_arrows,
            key_hit.is_some(),
        );
        if widget_prevent {
            ev.prevent_default();
        }
        let target_id = key_hit.or_else(|| chain.first()).map_or(NodeId::ROOT, |&(id, _)| id);
        sinks.dispatch_key_down(TimestampUs(down.timestamp_us), target_id, down.key, down.code, flags, down.key_code)
    }
}

impl crate::WebBackend {
    /// Reports the app's [`KeyOutcome`] for the key down of the batch just dispatched
    /// (`ReactiveSurface::take_key_outcome`). Hosts call it right after dispatching the events
    /// drained in the [`Self::set_on_event`] callback, so the still running DOM `keydown`
    /// listener decides `preventDefault()` (the app's `prevent_default()`, a consumed `Escape`)
    /// and runs the key default actions from it; the browser itself raises the native close
    /// request.
    pub fn report_key_outcome(&self, outcome: KeyOutcome) {
        self.event_state.borrow_mut().app_key_outcome = Some(outcome);
    }

    /// Registers a `keydown` interceptor. Interceptors run in registration order after IME
    /// suppression and surface scoping, before Enter-submit and the app's `KeyDown`; the first
    /// consuming one stops dispatch.
    pub fn add_key_interceptor(
        &mut self,
        interceptor: impl InputInterceptor<WebKeyContext> + 'static,
    ) -> InputHookId {
        nativeview_tables::usage::KEY_EVENTS.mark();
        let id = self.key_hooks.interceptors.borrow_mut().push(KEY_DOWN, Box::new(interceptor));
        self.sync_dom_listeners();
        id
    }

    /// Registers a `keydown` default action: they run in registration order on a key down the
    /// app did not consume (HTML CloseWatcher order); the first consuming one stops.
    pub fn add_key_default_action(
        &mut self,
        action: impl DefaultAction<WebKeyContext> + 'static,
    ) -> InputHookId {
        nativeview_tables::usage::KEY_EVENTS.mark();
        let id = self.key_hooks.default_actions.borrow_mut().push(KEY_DOWN, Box::new(action));
        self.sync_dom_listeners();
        id
    }

    /// Unregisters an interceptor (also from inside a running one); `false` when unknown.
    pub fn remove_key_interceptor(&mut self, id: InputHookId) -> bool {
        let removed = remove_hook(&self.key_hooks.interceptors, id);
        self.sync_dom_listeners();
        removed
    }

    /// Unregisters a default action (also from inside a running one); `false` when unknown.
    pub fn remove_key_default_action(&mut self, id: InputHookId) -> bool {
        let removed = remove_hook(&self.key_hooks.default_actions, id);
        self.sync_dom_listeners();
        removed
    }

    /// Runs one key down through the key hooks in the live listener's order (the same code):
    /// interceptors, then `app` unless one consumed it (its [`KeyOutcome`], `None`: unreported),
    /// then default actions unless the app consumed it (`prevent_default()` or a consumed close
    /// key prevents the default). Zero allocations once warm.
    pub fn run_key_down(&self, key: &WebKeyDown<'_>, app: impl FnOnce() -> Option<KeyOutcome>) -> Disposition {
        nativeview_tables::usage::KEY_EVENTS.mark();
        self.key_hooks.run(self.surface_id.get(), key, app)
    }

    /// A handle that sends synthetic key downs through the hooks and the app (see
    /// [`WebKeyDispatcher`]); it does not keep this backend's hooks alive.
    pub fn key_dispatcher(&self) -> WebKeyDispatcher {
        WebKeyDispatcher { hooks: std::rc::Rc::downgrade(&self.key_hooks), sinks: self.event_sinks() }
    }
}
