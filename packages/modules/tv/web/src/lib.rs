//! Web TV D-Pad / remote / gamepad controller for `nativeview-backend-web` (`nativeview-tv-web`).
//!
//! [`WebTvController::install`] registers the controller on a [`WebBackend`] as a key
//! interceptor and a key default action (`nativeview_engine::ext::input`). Each TV key is normalized
//! by [`nativeview_tv::map_web_tv_key`]; directional keys collect `[data-nv-id]` focusable rects just
//! in time (no per-frame DOM polling), move spatial focus, focus + scroll the target into view,
//! and `preventDefault()`. Other actions go to the app's [`TvActionHandler`]; an unhandled
//! Select activates the focused element. Back runs after the app's `KeyDown` and only when the
//! app did not consume it (HTML CloseWatcher order): it dismisses the topmost open overlay
//! first. Every Back key is a close request ([`WebKeyContext::close_request`]): one the app
//! consumed suppresses the browser default (history navigation), like `Escape`. A gamepad's `B`
//! takes the same path as a synthetic `KeyDown("GoBack")`
//! ([`WebTvController::press_back_button`]).
//!
//! DOM attributes understood on `wasm32` (all inside the surface's mount root):
//! - `data-nv-focus-group="<name>"` on a container: per-group focus memory (shelves, rails).
//! - `data-nv-next-{up,down,left,right}="<element id>"` on a focusable: explicit neighbor.
//! - Focus traps confine navigation: a modal `<dialog>` (`:modal`, or open with
//!   `aria-modal="true"`), an ARIA modal (`role="dialog"` / `"alertdialog"` with
//!   `aria-modal="true"`), or `[data-nv-focus-trap]`. The trap holding DOM focus wins, then a
//!   top-layer modal, then the last in document order; hidden / inert / `visibility: hidden`
//!   traps never count. A foreign modal outside the surface keeps the browser's own keyboard
//!   handling (its keys never reach this surface).
//! - `[inert]`, `[hidden]`, `aria-disabled="true"`, `:disabled`, `visibility: hidden`, and
//!   unrendered elements are neither navigated to nor activated.
//! - Keyboard arrows a focused widget owns reach it ([`nativeview_backend_web::ArrowAxes`]):
//!   tablists, sliders, list boxes, grids, radio groups, open comboboxes, ... and
//!   `data-nv-spatial-nav="off"` subtrees. Collapsed pickers (drop-down `<select>`, closed
//!   combobox) and spinbuttons own none: Select opens them, so a form column never dead-ends.
//!
//! Re-entrancy: no `RefCell` borrow is held while DOM focus / scroll / click run or while app
//! code (the action handler) runs, so `focusin` listeners and handlers may use the controller.
//!
//! Off `wasm32` the DOM steps are no-ops, so the decision logic is natively testable: register
//! nodes through [`WebTvController::with_engine`] and run keys with
//! [`WebBackend::run_key_down`].


pub mod back_guard;
#[cfg(test)]
mod dispatch_tests;
#[cfg(target_arch = "wasm32")]
mod dom;
#[cfg(target_arch = "wasm32")]
mod gamepad_poller;
pub mod platform;
pub mod rules;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use nativeview_abi::ValidatedEvent;
use nativeview_backend_web::{WebBackend, WebKeyContext, WebKeyDispatcher, WebKeyDown};
use nativeview_engine::ext::input::{DefaultAction, Disposition, InputHookId, InputInterceptor};
use nativeview_tv::{
    DEFAULT_REPEAT_INTERVAL_US, FocusOutcome, NodeId, RemoteAction, RemoteInput, RemoteTimestampUs,
    SpatialFocusEngine, TextInputContext, WebKeyInput, WebTvPlatform, map_web_tv_key,
};

pub use rules::{DomFocus, SelectActivation};

/// App callback for non-directional actions; return `true` when handled (consumes the key).
/// Capture a [`WeakWebTvController`], never a [`WebTvController`], to avoid an `Rc` cycle.
pub type TvActionHandler = Box<dyn FnMut(RemoteAction, Option<NodeId>) -> bool>;

/// Controller configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebTvConfig {
    pub platform: WebTvPlatform,
    pub wrap_axis: bool,
    /// Minimum spacing of accepted auto-repeats per action (`0` disables rate limiting).
    pub repeat_interval_us: u64,
    /// Poll the W3C Gamepad API while a gamepad is connected.
    pub gamepad: bool,
    /// Register vendor remote keys (Tizen `tvinputdevice.registerKeyBatch`).
    pub register_platform_keys: bool,
}

impl WebTvConfig {
    pub const fn for_platform(platform: WebTvPlatform) -> Self {
        Self {
            platform,
            wrap_axis: false,
            repeat_interval_us: DEFAULT_REPEAT_INTERVAL_US,
            gamepad: false,
            register_platform_keys: true,
        }
    }

    /// Configuration for the running browser (`navigator.userAgent`; `Standard` off `wasm32`).
    pub fn detect() -> Self {
        Self::for_platform(platform::detect_platform())
    }
}

struct TvState {
    engine: SpatialFocusEngine,
    #[cfg(target_arch = "wasm32")]
    dom: dom::DomFocusables,
}

#[derive(Default)]
struct HandlerSlot {
    /// `None` while the handler runs.
    handler: Option<TvActionHandler>,
    /// Bumped by every set / clear, so a handler replaced while running is not restored.
    generation: u64,
}

struct Inner {
    platform: WebTvPlatform,
    state: RefCell<TvState>,
    handler: RefCell<HandlerSlot>,
    /// Bit per [`RemoteAction::code`]: the last dispatched press of that action was consumed,
    /// so its dropped auto-repeats are consumed too (unhandled keys' repeats pass through).
    owned_actions: Cell<u64>,
    /// The key interceptor and default action registered by [`WebTvController::install`].
    pub(crate) hooks: Cell<Option<(InputHookId, InputHookId)>>,
    /// The backend's key path for synthetic key downs (gamepad `B`), set by `install`.
    pub(crate) keys: RefCell<Option<WebKeyDispatcher>>,
    #[cfg(target_arch = "wasm32")]
    gamepad: RefCell<Option<gamepad_poller::GamepadPoller>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) back_guard: RefCell<back_guard::BackHistoryGuard>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) self_weak: RefCell<Weak<Inner>>,
}

/// Shared handle to one surface's TV focus controller (cheap to clone).
#[derive(Clone)]
pub struct WebTvController {
    inner: Rc<Inner>,
}

/// Non-owning controller handle for action handlers and other callbacks.
#[derive(Clone)]
pub struct WeakWebTvController(Weak<Inner>);

impl WeakWebTvController {
    pub fn upgrade(&self) -> Option<WebTvController> {
        self.0.upgrade().map(|inner| WebTvController { inner })
    }
}

impl WebTvController {
    pub fn new(config: WebTvConfig) -> Self {
        let mut engine = SpatialFocusEngine::new().with_wrap_axis(config.wrap_axis);
        engine
            .throttle_mut()
            .set_interval_us(config.repeat_interval_us);
        let inner = Rc::new(Inner {
            platform: config.platform,
            state: RefCell::new(TvState {
                engine,
                #[cfg(target_arch = "wasm32")]
                dom: dom::DomFocusables::default(),
            }),
            handler: RefCell::default(),
            owned_actions: Cell::new(0),
            hooks: Cell::new(None),
            keys: RefCell::new(None),
            #[cfg(target_arch = "wasm32")]
            gamepad: RefCell::new(None),
            #[cfg(target_arch = "wasm32")]
            back_guard: RefCell::default(),
            #[cfg(target_arch = "wasm32")]
            self_weak: RefCell::new(Weak::new()),
        });
        #[cfg(target_arch = "wasm32")]
        {
            *inner.self_weak.borrow_mut() = Rc::downgrade(&inner);
        }
        Self { inner }
    }

    /// Creates a controller, registers it as `backend`'s key interceptor, and (on `wasm32`)
    /// registers platform keys and the gamepad poller as configured. The backend keeps the
    /// controller alive until [`Self::uninstall`]. On `wasm32` the backend should be mounted:
    /// its mount root scopes every DOM query, also for gamepad-only sessions that never see a
    /// keydown.
    pub fn install(backend: &mut WebBackend, config: WebTvConfig) -> Self {
        let controller = Self::new(config);
        #[cfg(target_arch = "wasm32")]
        if let (Some(root), Ok(mut st)) = (
            backend.mount_root(),
            controller.inner.state.try_borrow_mut(),
        ) {
            st.dom.set_root(root);
        }
        let interceptor = backend.add_key_interceptor(controller.clone());
        let default_action = backend.add_key_default_action(controller.clone());
        controller.inner.hooks.set(Some((interceptor, default_action)));
        *controller.inner.keys.borrow_mut() = Some(backend.key_dispatcher());
        if config.register_platform_keys {
            platform::register_platform_keys(config.platform);
        }
        if config.gamepad {
            controller.enable_gamepad();
        }
        controller.sync_back_history_guard();
        controller
    }

    /// Reconciles the Chrome 120–125 Android `popstate` history sentinel against currently open
    /// overlays (no-op off `wasm32`, on desktop browsers, when `CloseWatcher` exists, or when
    /// `nativeview-web-html-web` already owns the sentinel).
    pub fn sync_back_history_guard(&self) {
        #[cfg(target_arch = "wasm32")]
        self.inner.sync_back_history_guard();
    }

    /// Removes the key interceptor from `backend` and releases the gamepad poller and action
    /// handler (breaking every reference the controller holds).
    pub fn uninstall(&self, backend: &mut WebBackend) {
        if let Some((interceptor, default_action)) = self.inner.hooks.take() {
            backend.remove_key_interceptor(interceptor);
            backend.remove_key_default_action(default_action);
        }
        let keys = self.inner.keys.try_borrow_mut().ok().and_then(|mut k| k.take());
        drop(keys);
        self.disable_gamepad();
        #[cfg(target_arch = "wasm32")]
        self.inner.uninstall_back_history_guard();
        self.clear_action_handler();
    }

    /// A Back button without a `keydown` (gamepad `B`): a synthetic `KeyDown("GoBack")` through
    /// the backend's key path, so the app sees it first and overlays / the action handler only
    /// get it unconsumed, exactly like a remote's Back (inside a text control it blurs it).
    /// [`Disposition::PassThrough`] before [`Self::install`] / after [`Self::uninstall`].
    pub fn press_back_button(&self, repeat: bool, timestamp_us: u64) -> Disposition {
        self.inner.press_back_button(repeat, timestamp_us)
    }

    pub fn downgrade(&self) -> WeakWebTvController {
        WeakWebTvController(Rc::downgrade(&self.inner))
    }

    #[inline]
    pub fn platform(&self) -> WebTvPlatform {
        self.inner.platform
    }

    /// Sets the handler for non-directional actions (Back, media, digits, colors, Select).
    /// Callable from inside the running handler (the new one applies to the next action).
    pub fn set_action_handler<F>(&self, handler: F)
    where
        F: FnMut(RemoteAction, Option<NodeId>) -> bool + 'static,
    {
        self.replace_handler(Some(Box::new(handler)));
    }

    pub fn clear_action_handler(&self) {
        self.replace_handler(None);
    }

    fn replace_handler(&self, handler: Option<TvActionHandler>) {
        let previous = self.inner.handler.try_borrow_mut().ok().map(|mut slot| {
            slot.generation += 1;
            std::mem::replace(&mut slot.handler, handler)
        });
        // The old handler (and what it captured) drops outside the borrow.
        drop(previous);
    }

    /// Direct engine access (tests, native hosts, programmatic focus). `None` when called
    /// re-entrantly while the controller is dispatching.
    pub fn with_engine<R>(&self, f: impl FnOnce(&mut SpatialFocusEngine) -> R) -> Option<R> {
        let mut st = self.inner.state.try_borrow_mut().ok()?;
        Some(f(&mut st.engine))
    }

    /// Starts the W3C Gamepad poller (runs only while a standard-mapping gamepad is connected).
    /// On Xbox switches Edge's gamepad-as-keyboard emulation off while active. No-op off `wasm32`.
    pub fn enable_gamepad(&self) {
        #[cfg(target_arch = "wasm32")]
        {
            self.disable_gamepad();
            let poller = gamepad_poller::GamepadPoller::attach(Rc::downgrade(&self.inner), self.inner.platform);
            if let Ok(mut slot) = self.inner.gamepad.try_borrow_mut() { *slot = poller; }
        }
    }

    /// Stops the gamepad poller, removes its window listeners, and restores Xbox emulation mode.
    pub fn disable_gamepad(&self) {
        #[cfg(target_arch = "wasm32")]
        drop(self.inner.gamepad.try_borrow_mut().ok().and_then(|mut p| p.take()));
    }

    /// The TV action of a key down (`None`: not a TV key); binds the key's surface root.
    fn action_of(&self, ev: &ValidatedEvent<'_>, cx: &WebKeyContext) -> Option<(RemoteAction, TextInputContext)> {
        let text_input = TextInputContext::from_flags(ev.in_text_input(), cx.is_multiline_input);
        let input = WebKeyInput {
            key: ev.key(),
            code: ev.code(),
            key_code: ev.key_code(),
            is_composing: ev.is_composing(),
            command_modifier: ev.meta() || ev.ctrl() || ev.alt(),
            text_input,
        };
        let action = map_web_tv_key(self.inner.platform, &input)?;
        #[cfg(target_arch = "wasm32")]
        if let (Some(root), Ok(mut st)) = (cx.surface_root.as_ref(), self.inner.state.try_borrow_mut()) {
            st.dom.set_root(root);
        }
        Some((action, text_input))
    }

    /// Routes `action` through spatial focus, overlays and the action handler.
    fn route(&self, action: RemoteAction, ev: &ValidatedEvent<'_>) -> Disposition {
        let input = RemoteInput {
            action,
            repeat: ev.repeat(),
            timestamp_us: RemoteTimestampUs(ev.timestamp().0),
        };
        let node = ev.node();
        self.inner.dispatch(input, (!node.is_null()).then_some(node), ev.key())
    }
}

/// Before the app's `KeyDown`: directional keys move spatial focus (arrows a focused widget owns
/// pass through), Back / Escape first releases a focused text control, and Select, media,
/// digit, color and exit keys reach the action handler. Back waits for the app
/// ([`DefaultAction`]).
impl InputInterceptor<WebKeyContext> for WebTvController {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut WebKeyContext) -> Disposition {
        // A key the page already took never moves focus.
        if cx.page_prevented {
            return Disposition::PassThrough;
        }
        let Some((action, text_input)) = self.action_of(ev, cx) else {
            return Disposition::PassThrough;
        };
        if let Some(direction) = action.direction() {
            let owned = if direction.is_horizontal() {
                cx.owned_arrows.owns_horizontal()
            } else {
                cx.owned_arrows.owns_vertical()
            };
            if owned {
                return self.inner.settle(action, Disposition::PassThrough);
            }
        }
        if text_input.blurs_on(action) && !ev.repeat() {
            // Back / Escape first releases the text control (closing the on-screen keyboard).
            // DOM focus falls to `<body>`: remember the field so the next move starts from it.
            let node = ev.node();
            self.inner.remember_focus((!node.is_null()).then_some(node));
            #[cfg(target_arch = "wasm32")]
            dom::blur_active();
            return self.inner.settle(action, Disposition::ConsumedPreventDefault);
        }
        if action == RemoteAction::Back {
            // The app goes first: a vendor Back it consumes must not also navigate history.
            cx.close_request = true;
            return Disposition::PassThrough;
        }
        self.route(action, ev)
    }
}

/// A Back the app's `KeyDown` did not consume (HTML CloseWatcher order): it dismisses the
/// topmost open overlay, else reaches the action handler, else exits to the platform.
impl DefaultAction<WebKeyContext> for WebTvController {
    fn run(&mut self, ev: &ValidatedEvent<'_>, cx: &mut WebKeyContext) -> Disposition {
        match self.action_of(ev, cx) {
            Some((RemoteAction::Back, _)) => self.route(RemoteAction::Back, ev),
            _ => Disposition::PassThrough,
        }
    }
}

impl Inner {
    pub(crate) fn press_back_button(&self, repeat: bool, timestamp_us: u64) -> Disposition {
        let Some(keys) = self.keys.try_borrow().ok().and_then(|k| k.clone()) else {
            return Disposition::PassThrough;
        };
        #[cfg(target_arch = "wasm32")]
        let (text_input, target_node) = (dom::active_text_input(), dom::active_node());
        #[cfg(not(target_arch = "wasm32"))]
        let (text_input, target_node) = (TextInputContext::None, None);
        keys.key_down(&WebKeyDown {
            repeat,
            in_text_input: text_input != TextInputContext::None,
            target_node,
            timestamp_us,
            cx: WebKeyContext {
                is_multiline_input: text_input == TextInputContext::MultiLine,
                ..WebKeyContext::default()
            },
            ..WebKeyDown::new(nativeview_abi::CLOSE_KEY_GO_BACK, "", 0)
        })
    }

    /// Routes one normalized input. `hint` is the node holding DOM focus; `key` the originating
    /// `KeyboardEvent.key` (`""` for gamepads).
    fn dispatch(&self, input: RemoteInput, hint: Option<NodeId>, key: &str) -> Disposition {
        let action = input.action;
        let Ok(mut guard) = self.state.try_borrow_mut() else {
            return Disposition::PassThrough;
        };
        let st = &mut *guard;
        if !st.engine.would_admit(&input) {
            // A dropped repeat (checked before any layout read) mirrors its fresh press.
            return if self.owned_actions.get() & action_bit(action) != 0 {
                Disposition::ConsumedPreventDefault
            } else {
                Disposition::PassThrough
            };
        }
        if action.direction().is_some() {
            // `data-nv-next-*` are read for the node focus actually leaves (DOM focus first).
            #[cfg(target_arch = "wasm32")]
            {
                let leaving = hint.or(st.engine.focused());
                st.dom.collect(&mut st.engine, leaving);
            }
            if st.engine.is_empty() {
                drop(guard);
                return self.settle(action, Disposition::PassThrough);
            }
        }
        if let Some(node) = hint
            && st.engine.focused() != Some(node)
        {
            st.engine.set_focus(node);
        }
        let previous = st.engine.focused();
        let focused = hint.or(previous);
        let outcome = st.engine.handle_input(input);
        #[cfg(target_arch = "wasm32")]
        let target = match outcome {
            FocusOutcome::Moved(node) => st.dom.element(node),
            FocusOutcome::Action(RemoteAction::Select) => {
                focused.and_then(|node| st.dom.activation_target(node))
            }
            _ => None,
        };
        #[cfg(not(target_arch = "wasm32"))]
        let target: Option<NoDom> = None;
        // Never hold the state borrow across DOM focus / click events or app code.
        drop(guard);
        let disposition = match outcome {
            FocusOutcome::Moved(_) => {
                if let Some(el) = target
                    && !el.focus_and_reveal()
                {
                    // Focus did not stick (element became inert / hidden, or a `focusin`
                    // listener redirected it): follow DOM focus, else keep the old node.
                    #[cfg(target_arch = "wasm32")]
                    let redirected = dom::active_node();
                    #[cfg(not(target_arch = "wasm32"))]
                    let redirected: Option<NodeId> = None;
                    self.restore_focus(redirected.or(previous));
                }
                Disposition::ConsumedPreventDefault
            }
            FocusOutcome::Blocked | FocusOutcome::Throttled => {
                Disposition::ConsumedPreventDefault
            }
            FocusOutcome::Action(action) => self.dispatch_action(action, focused, key, target),
        };
        let res = self.settle(action, disposition);
        #[cfg(target_arch = "wasm32")]
        self.sync_back_history_guard();
        res
    }

    /// Syncs the engine to `node` (a text field Back is about to blur), so the next move starts
    /// from it although DOM focus falls to `<body>`.
    fn remember_focus(&self, node: Option<NodeId>) {
        let (Some(node), Ok(mut guard)) = (node, self.state.try_borrow_mut()) else {
            return;
        };
        let st = &mut *guard;
        #[cfg(target_arch = "wasm32")]
        st.dom.collect(&mut st.engine, Some(node));
        st.engine.set_focus(node);
    }

    fn restore_focus(&self, previous: Option<NodeId>) {
        if let Ok(mut st) = self.state.try_borrow_mut() {
            match previous {
                Some(node) => {
                    st.engine.set_focus(node);
                }
                None => st.engine.clear_focus(),
            }
        }
    }

    /// Records whether `action` was consumed (its dropped repeats follow suit).
    fn settle(&self, action: RemoteAction, disposition: Disposition) -> Disposition {
        let bit = action_bit(action);
        let owned = self.owned_actions.get();
        self.owned_actions
            .set(if disposition == Disposition::PassThrough {
                owned & !bit
            } else {
                owned | bit
            });
        disposition
    }

    fn dispatch_action<E: ActivationTarget>(
        &self,
        action: RemoteAction,
        focused: Option<NodeId>,
        key: &str,
        target: Option<E>,
    ) -> Disposition {
        #[cfg(target_arch = "wasm32")]
        let on_back_overlay = dom::handle_back_overlay;
        #[cfg(not(target_arch = "wasm32"))]
        let on_back_overlay = |_: &str| rules::BackOverlayOutcome::NoOverlay;
        self.dispatch_action_with(
            action,
            focused,
            key,
            target,
            on_back_overlay,
            platform::exit_to_platform,
        )
    }

    fn dispatch_action_with<E: ActivationTarget>(
        &self,
        action: RemoteAction,
        focused: Option<NodeId>,
        key: &str,
        target: Option<E>,
        on_back_overlay: impl FnOnce(&str) -> rules::BackOverlayOutcome,
        on_exit_platform: impl FnOnce(WebTvPlatform) -> bool,
    ) -> Disposition {
        if action == RemoteAction::Back {
            match on_back_overlay(key) {
                rules::BackOverlayOutcome::NoOverlay => {}
                rules::BackOverlayOutcome::Dismissed => {
                    return Disposition::ConsumedPreventDefault;
                }
                rules::BackOverlayOutcome::DeferNativeEscape => {
                    return Disposition::PassThrough;
                }
                rules::BackOverlayOutcome::BlockedByModal => {
                    return if rules::should_synthetically_dismiss_back(key) {
                        Disposition::ConsumedPreventDefault
                    } else {
                        Disposition::PassThrough
                    };
                }
            }
        }
        let target = target.filter(|_| action == RemoteAction::Select);
        // A Select with nothing focused (stale engine memory) only restores focus: neither the
        // app nor a click sees a node the user cannot see as focused.
        if let Some(el) = &target
            && el.activation(key) == SelectActivation::Refocus
        {
            el.focus_and_reveal();
            return Disposition::ConsumedPreventDefault;
        }
        if self.call_handler(action, focused) {
            return Disposition::ConsumedPreventDefault;
        }
        if action == RemoteAction::Exit {
            return if on_exit_platform(self.platform) {
                Disposition::ConsumedPreventDefault
            } else {
                Disposition::PassThrough
            };
        }
        let Some(el) = target else {
            return Disposition::PassThrough;
        };
        match el.activation(key) {
            SelectActivation::Native => Disposition::Consumed,
            SelectActivation::PassThrough => Disposition::PassThrough,
            SelectActivation::SyntheticClick => {
                el.click();
                Disposition::ConsumedPreventDefault
            }
            SelectActivation::ShowPicker if el.show_picker() => {
                Disposition::ConsumedPreventDefault
            }
            SelectActivation::ShowPicker => Disposition::PassThrough,
            SelectActivation::Refocus => {
                el.focus_and_reveal();
                Disposition::ConsumedPreventDefault
            }
        }
    }

    /// Runs the action handler with its slot emptied (re-entrant dispatches see no handler);
    /// it is put back only when nobody replaced or cleared it meanwhile.
    fn call_handler(&self, action: RemoteAction, focused: Option<NodeId>) -> bool {
        let taken = self
            .handler
            .try_borrow_mut()
            .ok()
            .and_then(|mut slot| Some((slot.handler.take()?, slot.generation)));
        let Some((mut handler, generation)) = taken else {
            return false;
        };
        let handled = handler(action, focused);
        let replaced = match self.handler.try_borrow_mut() {
            Ok(mut slot) if slot.generation == generation && slot.handler.is_none() => {
                slot.handler = Some(handler);
                None
            }
            _ => Some(handler),
        };
        drop(replaced);
        handled
    }
}

#[inline]
const fn action_bit(action: RemoteAction) -> u64 {
    1u64 << action.code()
}

const _: () = assert!(RemoteAction::CODE_COUNT <= u64::BITS as usize);

/// A DOM element a move focuses or a Select activates.
trait ActivationTarget {
    fn activation(&self, key: &str) -> SelectActivation;
    fn click(&self);
    /// Opens a native picker; `false` when unsupported or refused.
    fn show_picker(&self) -> bool;
    /// Focuses without the browser's jump-scroll, then reveals it; `false` when focus did not
    /// land on it.
    fn focus_and_reveal(&self) -> bool;
}

#[cfg(not(target_arch = "wasm32"))]
enum NoDom {}

#[cfg(not(target_arch = "wasm32"))]
impl ActivationTarget for NoDom {
    fn activation(&self, _key: &str) -> SelectActivation { match *self {} }
    fn click(&self) { match *self {} }
    fn show_picker(&self) -> bool { match *self {} }
    fn focus_and_reveal(&self) -> bool { match *self {} }
}
