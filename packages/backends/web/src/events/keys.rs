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

/// Pure decision for whether a close key calls `ev.prevent_default()` ([INV:close-request-single-path]).
/// Consumed `Escape`/`GoBack` or interceptor-marked close requests suppress the browser default
/// (so Chromium's `CloseWatcher` does not dismiss an enclosing `<dialog>` too); unconsumed,
/// undispatched (`None`), or IME-composing keys keep their native action.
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

/// Host facts about one surface-scoped DOM `keydown` beyond `ValidatedEvent`.
#[derive(Debug, Clone, Default)]
pub struct WebKeyContext {
    /// Target is a native HTML `<button>` element.
    pub is_native_button: bool,
    /// Target is a multi-line text control (`<textarea>`, contenteditable).
    pub is_multiline_input: bool,
    /// Arrow axes TV spatial navigation must leave alone (`ArrowOwnership::tv`).
    pub owned_arrows: ArrowAxes,
    /// Custom ARIA widget arrow axes (`ArrowOwnership::widget`) for [`should_prevent_default_widget_key`].
    pub widget_arrows: ArrowAxes,
    /// Set by an interceptor for a platform close key (e.g. TV remote Back).
    pub close_request: bool,
    /// A page handler already `preventDefault()`ed this key before the surface saw it.
    pub page_prevented: bool,
    /// Set by a pass-through interceptor (e.g. shortcuts) to call `ev.prevent_default()` synchronously.
    pub prevent_default: bool,
    /// Mount root of the surface this key is scoped to.
    #[cfg(target_arch = "wasm32")]
    pub surface_root: Option<std::rc::Rc<web_sys::Element>>,
}

/// One key down as the key hooks see it (live DOM listener or synthetic replay).
#[derive(Debug, Clone, Default)]
pub struct WebKeyDown<'a> {
    /// W3C `KeyboardEvent.key` string.
    pub key: &'a str,
    /// W3C physical `KeyboardEvent.code` string.
    pub code: &'a str,
    /// Legacy DOM `KeyboardEvent.keyCode` (`229` during IME composition).
    pub key_code: u32,
    /// Modifier bits (`EventFlags::MOD_*`).
    pub modifiers: EventFlags,
    /// Auto-repeat from a held key.
    pub repeat: bool,
    /// Active IME composition session.
    pub is_composing: bool,
    /// Target is an editable text control (`<input>`, `<textarea>`, contenteditable).
    pub in_text_input: bool,
    /// Target is an interactive activation control (`<button>`, `<a href>`, ARIA widget, etc.).
    pub in_interactive_control: bool,
    /// An element beside every surface has the focus.
    pub outside_surface: bool,
    /// Nearest `data-nv-id` ancestor of the target.
    pub target_node: Option<NodeId>,
    /// Monotonic event timestamp in microseconds.
    pub timestamp_us: u64,
    /// Host-gathered DOM context flags.
    pub cx: WebKeyContext,
}

impl<'a> WebKeyDown<'a> {
    /// A plain, untargeted press (set the rest with struct-update syntax).
    pub fn new(key: &'a str, code: &'a str, key_code: u32) -> Self {
        Self { key, code, key_code, ..Self::default() }
    }

    /// The key down's event flags: modifiers, and what has the key.
    pub fn flags(&self) -> EventFlags {
        let mut flags = self.modifiers;
        for (on, flag) in [
            (self.repeat, EventFlags::MOD_REPEAT),
            (self.is_composing, EventFlags::COMPOSING),
            (self.in_text_input, EventFlags::IN_TEXT_INPUT),
            (self.in_interactive_control, EventFlags::IN_INTERACTIVE_CONTROL),
            (self.outside_surface, EventFlags::OUTSIDE_SURFACE),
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
        let Some(ev) = batch.as_validated().get(0) else {
            *self.batch.borrow_mut() = batch;
            return Self::app_consumed(key, &cx, app());
        };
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

/// Returns `true` when the focused DOM element is an interactive activation control whose own
/// `Enter`/`Space` activation must not be stolen by page-wide shortcuts unless opted in.
#[inline]
pub fn is_interactive_activation_element(
    tag: &str,
    input_type: Option<&str>,
    role: Option<&str>,
    has_href: bool,
) -> bool {
    const INPUT_TYPES: &[&str] = &["button", "submit", "reset", "image", "checkbox", "radio"];
    const ROLES: &[&str] = &[
        "button", "link", "switch", "checkbox", "radio", "tab", "menuitem", "menuitemcheckbox",
        "menuitemradio", "option", "treeitem", "combobox",
    ];
    tag.eq_ignore_ascii_case("BUTTON")
        || tag.eq_ignore_ascii_case("SUMMARY")
        || tag.eq_ignore_ascii_case("SELECT")
        || (tag.eq_ignore_ascii_case("A") && has_href)
        || (tag.eq_ignore_ascii_case("INPUT")
            && input_type.is_some_and(|t| INPUT_TYPES.iter().any(|k| t.eq_ignore_ascii_case(k))))
        || role.is_some_and(|r| ROLES.iter().any(|k| r.eq_ignore_ascii_case(k)))
}

/// Returns `true` for `<input type>` values that edit text with a caret.
#[inline]
pub fn is_text_like_input_type(input_type: &str) -> bool {
    const NON_TEXT: &[&str] = &[
        "checkbox", "radio", "range", "button", "submit", "reset", "image", "file", "color",
        "hidden",
    ];
    !NON_TEXT.iter().any(|t| input_type.eq_ignore_ascii_case(t))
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

    /// The element that has the key, also one in an open shadow root. The target of the event is only
    /// the element around that root.
    fn focused_element(ke: &web_sys::KeyboardEvent) -> Option<web_sys::Element> {
        ke.composed_path().get(0).dyn_into().ok()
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
        // Somebody can type beside the surface, which has no target then.
        let focused = focused_element(ke).or_else(|| el.clone());
        let (in_text_input, is_multiline_input) =
            focused.as_ref().map_or((false, false), editable_control_kind);
        let outside_surface = el.is_none()
            && focused.is_some_and(|e| !matches!(e.tag_name().as_str(), "BODY" | "HTML"));
        let in_interactive_control = el.as_ref().is_some_and(|e| {
            let input_type = e.dyn_ref::<web_sys::HtmlInputElement>().map(web_sys::HtmlInputElement::type_);
            let role = e.get_attribute("role");
            super::is_interactive_activation_element(
                &e.tag_name(), input_type.as_deref(), role.as_deref(), e.has_attribute("href"),
            )
        }) || (!in_text_input
            && !chain.is_empty()
            && sinks
                .find(&chain[..1], |st, id| {
                    !st.is_disabled(id) && st.listens::<Interaction>(id, InteractionEvent::Press)
                })
                .is_some());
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
            in_interactive_control,
            outside_surface,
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

    fn dispatch_key_plugins(
        plugins: &[Arc<dyn WebTableEntry>], ev: &web_sys::Event, target: Option<&web_sys::Element>,
        chain: &[(NodeId, web_sys::Element)], sinks: &EventSinks, down: &WebKeyDown<'_>, after_app: bool,
    ) -> bool {
        if plugins.is_empty() { return false; }
        let mut ctx = WebKeyBeforeAppCtx { ev, target, chain, sinks: WebRootEventSinks { inner: sinks.clone() }, down };
        for sys in plugins {
            let handled = if after_app { sys.handle_key_after_app(&mut ctx) } else { sys.handle_key_before_app(&mut ctx) };
            if handled {
                return true;
            }
        }
        false
    }

    /// The app's part of a live key down: pre-app hooks, widget `preventDefault()`, app `KeyDown`,
    /// and post-app control defaults when not prevented.
    fn app_key_down(
        ev: &web_sys::Event, el: Option<&web_sys::Element>, root: &web_sys::Element,
        chain: &[(NodeId, web_sys::Element)], sinks: &EventSinks,
        controls: &Rc<RefCell<Vec<Arc<dyn WebTableEntry>>>>, down: &WebKeyDown<'_>,
    ) -> Option<KeyOutcome> {
        let flags = down.flags();
        let plugins: Vec<Arc<dyn WebTableEntry>> = controls.borrow().clone();
        if dispatch_key_plugins(&plugins, ev, el, chain, sinks, down, false) { return Some(KeyOutcome::Consumed); }
        let key_hit = sinks.find(chain, |st, id| st.listens::<Interaction>(id, InteractionEvent::KeyDown));
        let nearest_summary_matches = key_hit.is_some_and(|(_, key_el)| {
            el.and_then(|e| e.closest("a[href],button,input,select,textarea,summary").ok().flatten())
                .is_some_and(|n| n.tag_name().eq_ignore_ascii_case("SUMMARY") && root.contains(Some(&n)) && key_el.is_same_node(Some(&n)))
        });
        let target_tag = el.map(|e| e.tag_name()).unwrap_or_default();
        let target_role = el.and_then(|e| e.get_attribute("role"));
        if should_prevent_default_widget_key(down.key, flags, down.in_text_input, &target_tag, target_role.as_deref(), nearest_summary_matches, down.cx.widget_arrows, key_hit.is_some()) {
            ev.prevent_default();
        }
        // Preserve the deepest DOM target (`chain.first()`) so bubbling ancestor `KeyDown`
        // listeners (such as `AlertDialog` Tab traps) observe the actual focused descendant via
        // `cx.target()` even when that descendant has no `KeyDown` listener of its own.
        let target_id = chain.first().or(key_hit).map_or(NodeId::ROOT, |&(id, _)| id);
        let outcome = sinks.dispatch_key_down(TimestampUs(down.timestamp_us), target_id, down.key, down.code, flags, down.key_code);
        if !outcome.is_some_and(KeyOutcome::prevents_default) && dispatch_key_plugins(&plugins, ev, el, chain, sinks, down, true) {
            return Some(KeyOutcome::Consumed);
        }
        outcome
    }
}

impl crate::WebBackend {
    /// Registers a `keydown` interceptor (runs in registration order before the app's `KeyDown`).
    pub fn add_key_interceptor(
        &mut self,
        interceptor: impl InputInterceptor<WebKeyContext> + 'static,
    ) -> InputHookId {
        nativeview_tables::usage::KEY_EVENTS.mark();
        let id = self.key_hooks.interceptors.borrow_mut().push(KEY_DOWN, Box::new(interceptor));
        self.sync_dom_listeners();
        id
    }

    /// Registers a `keydown` default action (runs in registration order when unconsumed).
    pub fn add_key_default_action(
        &mut self,
        action: impl DefaultAction<WebKeyContext> + 'static,
    ) -> InputHookId {
        nativeview_tables::usage::KEY_EVENTS.mark();
        let id = self.key_hooks.default_actions.borrow_mut().push(KEY_DOWN, Box::new(action));
        self.sync_dom_listeners();
        id
    }

    /// Unregisters an interceptor; `false` when unknown.
    pub fn remove_key_interceptor(&mut self, id: InputHookId) -> bool {
        let removed = remove_hook(&self.key_hooks.interceptors, id);
        self.sync_dom_listeners();
        removed
    }

    /// Unregisters a default action; `false` when unknown.
    pub fn remove_key_default_action(&mut self, id: InputHookId) -> bool {
        let removed = remove_hook(&self.key_hooks.default_actions, id);
        self.sync_dom_listeners();
        removed
    }

    /// Runs one key down through interceptors, `app`, and default actions (0-alloc once warm).
    pub fn run_key_down(&self, key: &WebKeyDown<'_>, app: impl FnOnce() -> Option<KeyOutcome>) -> Disposition {
        nativeview_tables::usage::KEY_EVENTS.mark();
        self.key_hooks.run(self.surface_id.get(), key, app)
    }

    /// Handle sending synthetic key downs through this backend's key hooks and app.
    pub fn key_dispatcher(&self) -> WebKeyDispatcher {
        WebKeyDispatcher { hooks: std::rc::Rc::downgrade(&self.key_hooks), sinks: self.event_sinks() }
    }
}
