//! The surface-scoped `wasm32` keydown listener: DOM facts in, one `KeyDown` out, around the
//! generic key hooks of `nve_engine::ext::input` that capability modules register
//! ([`crate::WebBackend::add_key_interceptor`] before the app's `KeyDown`,
//! [`crate::WebBackend::add_key_default_action`] after one the app did not consume), plus the
//! widget / `Escape` `preventDefault()` rules. Every key down (live, synthetic through
//! [`WebKeyDispatcher`], replayed through [`crate::WebBackend::run_key_down`]) takes the one
//! order of [`WebKeyHooks::run`].

use std::cell::RefCell;
use std::rc::Weak;

use nve_abi::{EventBatchBuf, EventFlags, SurfaceId, TimestampUs};
use nve_engine::ext::input::{
    DefaultActionChain, Disposition, InputChain, InputHookId, InterceptorChain,
};
use nve_store::NodeId;

use crate::events::EventSinks;

/// Arrow-key axes a focused composite widget consumes itself (WAI-ARIA keyboard models), so
/// spatial navigation must let them through.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ArrowAxes(u8);

impl ArrowAxes {
    pub const NONE: Self = Self(0);
    /// Left / Right.
    pub const HORIZONTAL: Self = Self(1);
    /// Up / Down.
    pub const VERTICAL: Self = Self(2);
    pub const BOTH: Self = Self(3);

    #[inline]
    pub const fn owns_horizontal(self) -> bool {
        self.0 & Self::HORIZONTAL.0 != 0
    }

    #[inline]
    pub const fn owns_vertical(self) -> bool {
        self.0 & Self::VERTICAL.0 != 0
    }

    /// Axes owned by the nearest element matching [`ARROW_OWNER_SELECTOR`]:
    /// - `data-nve-spatial-nav="off"` owns both; any other value opts a widget back into spatial
    ///   navigation (owns none).
    /// - Native `<select>` owns Up / Down (Left / Right still leave it).
    /// - Roles: `slider`, `tablist`, `menubar` horizontal; `listbox`, `menu`, `combobox`,
    ///   `spinbutton` vertical; `grid`, `treegrid`, `tree` both. `aria-orientation` overrides
    ///   the axis of `slider` / `tablist` / `menubar` / `listbox` / `menu`.
    ///
    /// `tag_name` is the uppercase DOM tag; absent attributes are `None`.
    pub fn of_widget(
        tag_name: &str,
        role: Option<&str>,
        orientation: Option<&str>,
        spatial_nav: Option<&str>,
    ) -> Self {
        if let Some(mode) = spatial_nav {
            return if mode.eq_ignore_ascii_case("off") {
                Self::BOTH
            } else {
                Self::NONE
            };
        }
        if tag_name.eq_ignore_ascii_case("SELECT") {
            return Self::VERTICAL;
        }
        let (axes, oriented) = match role.unwrap_or_default() {
            "slider" | "tablist" | "menubar" => (Self::HORIZONTAL, true),
            "listbox" | "menu" => (Self::VERTICAL, true),
            "radiogroup" | "radio" => (Self::BOTH, true),
            "combobox" | "spinbutton" => (Self::VERTICAL, false),
            "grid" | "treegrid" | "tree" => (Self::BOTH, false),
            _ => return Self::NONE,
        };
        match orientation.filter(|_| oriented) {
            Some("horizontal") => Self::HORIZONTAL,
            Some("vertical") => Self::VERTICAL,
            _ => axes,
        }
    }
}

/// `Element.closest` selector of the elements [`ArrowAxes::of_widget`] classifies.
pub const ARROW_OWNER_SELECTOR: &str = "[data-nve-spatial-nav],select,[role=slider],\
    [role=tablist],[role=menubar],[role=listbox],[role=menu],[role=radiogroup],[role=radio],\
    [role=combobox],[role=spinbutton],[role=grid],[role=treegrid],[role=tree]";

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
    match key {
        " " => {
            if is_native_button {
                return false;
            }
            nearest_summary_matches_key_el
                || matches!(
                    target_role,
                    Some(
                        "checkbox"
                            | "switch"
                            | "radio"
                            | "option"
                            | "tab"
                            | "menuitem"
                            | "slider"
                            | "combobox"
                            | "button"
                    )
                )
        }
        "Enter" => nearest_summary_matches_key_el,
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
/// ([`WebKeyContext::close_request`]). An unconsumed one (`Some(true)`), an undispatched one
/// (`None`) and an IME-composing one keep their native default action.
#[inline]
pub fn should_prevent_default_close_key(
    key: &str,
    marked_close_request: bool,
    modifiers: EventFlags,
    app_key_unconsumed: Option<bool>,
) -> bool {
    (marked_close_request || nve_abi::is_close_request_key(key))
        && !modifiers.meta()
        && !modifiers.ctrl()
        && !modifiers.alt()
        && !modifiers.is_composing()
        && app_key_unconsumed == Some(false)
}

/// Host facts about one surface-scoped DOM `keydown` that its `ValidatedEvent` (key, code,
/// modifiers, repeat, composing, `in_text_input`, target node, timestamp) does not carry.
#[derive(Debug, Clone, Default)]
pub struct WebKeyContext {
    /// Target is a multi-line text control (`<textarea>`, contenteditable).
    pub is_multiline_input: bool,
    /// Arrow axes the focused widget handles itself (see [`ArrowAxes::of_widget`]).
    pub owned_arrows: ArrowAxes,
    /// Set by an interceptor that passes on a key its platform uses as a close request (a TV
    /// remote's vendor Back): the app consuming it then suppresses the browser default, like
    /// `Escape` ([`should_prevent_default_close_key`]).
    pub close_request: bool,
    /// Mount root of the surface this key is scoped to (shared with the listener: no JS handle
    /// is cloned per key).
    #[cfg(target_arch = "wasm32")]
    pub surface_root: Option<std::rc::Rc<web_sys::Element>>,
}

/// One key down as the key hooks see it: the facts the live listener gathers from the DOM, or a
/// synthetic key down (a gamepad's Back button, tests, benches, recorded input).
#[derive(Debug, Clone, Default)]
pub struct WebKeyDown<'a> {
    pub key: &'a str,
    pub code: &'a str,
    pub key_code: u32,
    /// Modifier bits (`EventFlags::MOD_*`).
    pub modifiers: EventFlags,
    pub repeat: bool,
    pub is_composing: bool,
    /// Target is a text-editing control (`<input>` text-like, `<textarea>`, contenteditable).
    pub in_text_input: bool,
    /// Nearest `data-nve-id` ancestor of the target (the focused node).
    pub target_node: Option<NodeId>,
    pub timestamp_us: u64,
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
        out.push_key_down(surface, target, ts, self.key, self.code, self.flags(), self.key_code);
    }
}

/// The surface's key hooks (`nve_engine::ext::input`): interceptors run before the app's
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

    /// The one order of every key down: interceptors; unless one consumed it, `app` (dispatches
    /// it to the app: `Some(unconsumed)`, `None` when nothing was reported); then the app's
    /// outcome ([`Self::app_consumed`]) when it consumed the key, else default actions. No
    /// borrow is held while a hook or `app` runs; zero allocations once warm, one branch when no
    /// hook is registered.
    pub(crate) fn run(&self, surface: SurfaceId, key: &WebKeyDown<'_>, app: impl FnOnce() -> Option<bool>) -> Disposition {
        if self.is_empty() {
            return Self::app_consumed(key, &key.cx, app());
        }
        let mut batch = std::mem::take(&mut *self.batch.borrow_mut());
        key.write(surface, &mut batch);
        let mut cx = key.cx.clone();
        let ev = batch.as_validated().get(0).expect("one key down was written");
        let mut outcome = InterceptorChain::intercept_shared(&self.interceptors, &ev, &mut cx);
        if !outcome.is_consumed() {
            outcome = match app() {
                consumed @ Some(false) => Self::app_consumed(key, &cx, consumed),
                _ => DefaultActionChain::run_default_shared(&self.default_actions, &ev, &mut cx),
            };
        }
        *self.batch.borrow_mut() = batch;
        outcome
    }

    /// The outcome of a key down the app consumed: [`Disposition::ConsumedPreventDefault`] for a
    /// close key ([`should_prevent_default_close_key`]), else [`Disposition::Consumed`];
    /// [`Disposition::PassThrough`] when it did not (`unconsumed != Some(false)`).
    fn app_consumed(key: &WebKeyDown<'_>, cx: &WebKeyContext, unconsumed: Option<bool>) -> Disposition {
        if unconsumed != Some(false) {
            Disposition::PassThrough
        } else if should_prevent_default_close_key(key.key, cx.close_request, key.flags(), unconsumed) {
            Disposition::ConsumedPreventDefault
        } else {
            Disposition::Consumed
        }
    }
}

/// Sends synthetic key downs (a gamepad's Back button) through a surface's key path in the live
/// listener's order ([`WebKeyHooks::run`]): interceptors, the app's `KeyDown`, default actions.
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

/// Unregisters `id` from `chain`; the hook drops after the borrow ends.
pub(crate) fn remove_hook<T: ?Sized>(chain: &RefCell<InputChain<T>>, id: InputHookId) -> bool {
    let removed = chain.borrow_mut().remove(id);
    removed.is_some()
}

/// Returns `true` for `<input type>` values that edit text with a caret (or, for `range`, consume
/// horizontal arrows natively).
#[inline]
pub fn is_text_like_input_type(input_type: &str) -> bool {
    ![
        "checkbox", "radio", "button", "submit", "reset", "image", "file", "color", "hidden",
    ]
    .iter()
    .any(|t| input_type.eq_ignore_ascii_case(t))
}

/// Parses a `data-nve-id` attribute value; the null node (index `0`) and garbage yield `None`.
pub fn parse_dom_node_id(attr: &str) -> Option<NodeId> {
    attr.parse::<u32>().ok().and_then(NodeId::from_raw)
}

/// Routes keys aimed at `<body>` / `<html>` (nothing focused) to one mounted surface: the last
/// one focus entered, else the first one mounted. An unmounted (dropped) or detached owner is
/// replaced by the next surface that asks.
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) struct BodyKeyRoute<T>(Option<std::rc::Weak<T>>);

#[cfg(any(test, target_arch = "wasm32"))]
impl<T> BodyKeyRoute<T> {
    pub(crate) const fn new() -> Self {
        Self(None)
    }

    pub(crate) fn focus_entered(&mut self, surface: &std::rc::Rc<T>) {
        self.0 = Some(std::rc::Rc::downgrade(surface));
    }

    pub(crate) fn accepts(
        &mut self,
        surface: &std::rc::Rc<T>,
        attached: impl Fn(&T) -> bool,
    ) -> bool {
        if let Some(owner) = self.0.as_ref().and_then(std::rc::Weak::upgrade)
            && attached(&owner)
        {
            return std::rc::Rc::ptr_eq(&owner, surface);
        }
        self.focus_entered(surface);
        true
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use wasm::attach_keydown;

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nve_abi::{EventFlags, InteractionEvent, NodeId, TextInputEvent, TimestampUs};
    use nve_tables::tables::{Interaction, TextInput};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;

    use super::{
        ARROW_OWNER_SELECTOR, ArrowAxes, BodyKeyRoute, WebKeyContext, WebKeyDown, WebKeyHooks,
        is_text_like_input_type, should_prevent_default_widget_key,
    };
    use crate::events::{
        DomListenerGuard, collect_ancestors, now_us, read_dom_input_value, target_to_element,
    };
    use crate::events_dom::EventSinks;
    use crate::input_attrs::ImeCompositionGuard;

    thread_local! {
        static BODY_KEYS: RefCell<BodyKeyRoute<web_sys::Element>> =
            const { RefCell::new(BodyKeyRoute::new()) };
    }

    fn body_keys_accept(surface: &Rc<web_sys::Element>) -> bool {
        BODY_KEYS.with(|route| {
            route
                .borrow_mut()
                .accepts(surface, |root: &web_sys::Element| root.is_connected())
        })
    }

    /// `(in_text_input, is_multiline_input)` for a keydown target.
    fn text_input_kind(el: &web_sys::Element) -> (bool, bool) {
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

    fn owned_arrows(el: &web_sys::Element) -> ArrowAxes {
        el.closest(ARROW_OWNER_SELECTOR)
            .ok()
            .flatten()
            .map_or(ArrowAxes::NONE, |w| {
                ArrowAxes::of_widget(
                    &w.tag_name(),
                    w.get_attribute("role").as_deref(),
                    w.get_attribute("aria-orientation").as_deref(),
                    w.get_attribute("data-nve-spatial-nav").as_deref(),
                )
            })
    }

    fn is_document_level(el: &web_sys::Element) -> bool {
        let tag = el.tag_name();
        tag.eq_ignore_ascii_case("BODY") || tag.eq_ignore_ascii_case("HTML")
    }

    /// Keydown on `window` (global shortcuts like Cmd+K / Escape reach ROOT even with nothing
    /// focused), scoped to this surface, through [`WebKeyHooks::run`]: key interceptors, then
    /// Enter-submit / the app's `KeyDown` ([`app_key_down`]), then default actions when the app
    /// did not consume it. Keys aimed at `<body>` go to one surface only ([`BodyKeyRoute`]); the
    /// returned root `focusin` guard claims that routing whenever focus enters this surface.
    pub(crate) fn attach_keydown(
        root: &web_sys::Element,
        sinks: &EventSinks,
        ime: &Rc<ImeCompositionGuard>,
        hooks: &Rc<WebKeyHooks>,
    ) -> [DomListenerGuard; 2] {
        // Owned by these listeners: dropping them (detach / unmount) releases body-key routing.
        let surface = Rc::new(root.clone());
        body_keys_accept(&surface);
        let focus_surface = Rc::clone(&surface);
        let on_focus = Closure::<dyn Fn(web_sys::Event)>::new(move |_: web_sys::Event| {
            BODY_KEYS.with(|route| route.borrow_mut().focus_entered(&focus_surface));
        });
        let focus_guard = DomListenerGuard::attach(root.clone().into(), "focusin", false, on_focus);

        let sinks = sinks.clone();
        let ime = Rc::clone(ime);
        let hooks = Rc::clone(hooks);
        let key_target: web_sys::EventTarget =
            web_sys::window().map_or_else(|| root.clone().into(), Into::into);
        let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
            let Some(ke) = ev.dyn_ref::<web_sys::KeyboardEvent>() else {
                return;
            };
            if ime.should_suppress_keydown(ke.is_composing(), ke.key_code()) {
                return;
            }
            let r: &web_sys::Element = &surface;
            let el = target_to_element(ev.target());
            let inside = el.as_ref().is_some_and(|e| r.contains(Some(e)));
            // Ignore events targeting another mounted NVE surface's subtree.
            if let Some(ref e) = el
                && !inside
                && e.closest("[data-nve-live],[data-nve-id]").ok().flatten().is_some()
            {
                return;
            }
            // Before any decision below reads app state (`Shortcuts`, listeners).
            sinks.flush_native_changes();
            if !inside && !(el.as_ref().is_none_or(is_document_level) && body_keys_accept(&surface)) {
                return;
            }
            let chain = el.as_ref().filter(|_| inside).map(|e| collect_ancestors(e, r)).unwrap_or_default();
            let (key, code) = (ke.key(), ke.code());
            let (in_text_input, is_multiline_input) =
                el.as_ref().map_or((false, false), text_input_kind);
            let owned_arrows = el.as_ref().map_or(ArrowAxes::NONE, owned_arrows);
            let down = WebKeyDown {
                key: &key,
                code: &code,
                key_code: ke.key_code(),
                modifiers: EventFlags::from_modifiers(ke.meta_key(), ke.ctrl_key(), ke.shift_key(), ke.alt_key(), false),
                repeat: ke.repeat(),
                is_composing: ke.is_composing(),
                in_text_input,
                target_node: chain.first().map(|&(id, _)| id),
                timestamp_us: now_us().0,
                cx: WebKeyContext { is_multiline_input, owned_arrows, close_request: false, surface_root: Some(Rc::clone(&surface)) },
            };
            let disposition = hooks.run(sinks.surface_id.get(), &down, || {
                app_key_down(&ev, el.as_ref(), r, &chain, &sinks, &down)
            });
            if disposition.prevents_default() {
                ev.prevent_default();
            }
        });
        [DomListenerGuard::attach(key_target, "keydown", false, cb), focus_guard]
    }

    /// The app's part of a live key down: Enter-submit on a text `<input>`, the shortcut /
    /// widget `preventDefault()` rules and the app's `KeyDown`. Returns whether the app left it
    /// unconsumed (`None`: not reported).
    fn app_key_down(ev: &web_sys::Event, el: Option<&web_sys::Element>, root: &web_sys::Element, chain: &[(NodeId, web_sys::Element)], sinks: &EventSinks, down: &WebKeyDown<'_>) -> Option<bool> {
        let flags = down.flags();
        let command = flags.meta() || flags.ctrl() || flags.alt();
        if down.key == "Enter"
            && !command
            && !down.is_composing
            && let Some(target_el) = el
            && target_el.dyn_ref::<web_sys::HtmlInputElement>().is_some()
            && let Some(&(submit_id, _)) = sinks.find(chain, |st, id| st.listens::<TextInput>(id, TextInputEvent::Submit))
        {
            ev.prevent_default();
            let value = read_dom_input_value(target_el);
            sinks.emit(|q, sid, ts| q.push_submit(sid, submit_id, ts, &value));
            return Some(false);
        }

        let shortcut_input = nve_tables::ShortcutInput {
            key: down.key,
            code: down.code,
            key_code: down.key_code,
            meta: flags.meta(),
            ctrl: flags.ctrl(),
            shift: flags.shift(),
            alt: flags.alt(),
            repeat: down.repeat,
            is_composing: down.is_composing,
            in_text_input: down.in_text_input,
        };
        let shortcut_prevent = {
            let st = sinks.state.borrow();
            st.matches_prevent_default_shortcut(&shortcut_input, st.platform_key_style)
        };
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
            down.cx.owned_arrows,
            key_hit.is_some(),
        );
        if shortcut_prevent || widget_prevent {
            ev.prevent_default();
        }
        let target_id = key_hit.or_else(|| chain.first()).map_or(NodeId::ROOT, |&(id, _)| id);
        sinks.dispatch_key_down(TimestampUs(down.timestamp_us), target_id, down.key, down.code, flags, down.key_code)
    }
}
