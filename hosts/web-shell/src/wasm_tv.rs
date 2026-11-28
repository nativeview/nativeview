//! Opt-in Web TV D-Pad, remote, and gamepad controller wiring for `KitchenSinkApp`
//! (`?tv=1`, auto-enabled on TV browsers, or live-toggled via `#nve-tv-toggle` / `set_tv_mode`).

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::{Rc, Weak};

use nve_example_kitchen_sink::state::next_theme_mode;
use nve_example_kitchen_sink::{GallerySection, KitchenSinkState};
use nve_tv::{RemoteAction, WebTvPlatform};
use nve_tv_web::{WeakWebTvController, WebTvConfig, WebTvController};
use wasm_bindgen::prelude::*;

use crate::session::WebAppSession;
use crate::wasm_api::WebAppController;
use crate::wasm_snapshot::{window_search, SnapshotTrigger};

const MAX_ACTION_LOG: usize = 64;

/// Fixed-capacity ring buffer of recent [`RemoteAction`]s (zero per-press heap allocation).
struct ActionRing {
    buf: [Option<RemoteAction>; MAX_ACTION_LOG],
    head: usize,
    len: usize,
}

impl ActionRing {
    const fn new() -> Self {
        Self {
            buf: [None; MAX_ACTION_LOG],
            head: 0,
            len: 0,
        }
    }

    fn push(&mut self, action: RemoteAction) {
        let idx = if self.len < MAX_ACTION_LOG {
            let i = (self.head + self.len) % MAX_ACTION_LOG;
            self.len += 1;
            i
        } else {
            let i = self.head;
            self.head = (self.head + 1) % MAX_ACTION_LOG;
            i
        };
        self.buf[idx] = Some(action);
    }

    fn last(&self) -> Option<RemoteAction> {
        if self.len == 0 {
            None
        } else {
            self.buf[(self.head + self.len - 1) % MAX_ACTION_LOG]
        }
    }

    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    fn format_csv(&self) -> String {
        let mut out = String::new();
        for offset in 0..self.len {
            if let Some(action) = self.buf[(self.head + offset) % MAX_ACTION_LOG] {
                if !out.is_empty() {
                    out.push(',');
                }
                let _ = write!(&mut out, "{action:?}");
            }
        }
        out
    }
}

struct TvInner {
    container: web_sys::Element,
    session: Weak<RefCell<WebAppSession>>,
    snapshot_trigger: Option<SnapshotTrigger>,
    controller: Option<WebTvController>,
    last_released: Option<WeakWebTvController>,
    platform: WebTvPlatform,
    action_log: ActionRing,
}

/// Shared handle to a mounted surface's optional [`WebTvController`].
#[derive(Clone)]
pub(crate) struct TvHandle(Rc<RefCell<TvInner>>);

/// Explicit `?tv=1`/`?tv=true` or `?tv=0`/`?tv=false` URL query override.
fn query_tv_override(window: &web_sys::Window) -> Option<bool> {
    let search = window_search(window);
    for pair in search.trim_start_matches('?').split('&') {
        if pair == "tv" {
            return Some(true);
        }
        if let Some((k, v)) = pair.split_once('=')
            && k == "tv"
        {
            let val = v.trim();
            if val == "1"
                || val.eq_ignore_ascii_case("true")
                || val.eq_ignore_ascii_case("on")
            {
                return Some(true);
            }
            if val == "0"
                || val.eq_ignore_ascii_case("false")
                || val.eq_ignore_ascii_case("off")
            {
                return Some(false);
            }
            return None;
        }
    }
    None
}

fn should_auto_enable_tv(window: &web_sys::Window, platform: WebTvPlatform) -> bool {
    query_tv_override(window).unwrap_or(platform != WebTvPlatform::Standard)
}

fn sync_dom_tv_attrs(container: &web_sys::Element, enabled: bool, platform: WebTvPlatform) {
    if enabled {
        let _ = container.set_attribute("data-nve-tv-mode", "1");
        let _ = container.set_attribute("data-nve-tv-platform", &format!("{platform:?}"));
    } else {
        let _ = container.remove_attribute("data-nve-tv-mode");
    }
    if let Some(btn) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("nve-tv-toggle"))
    {
        let _ = btn.set_attribute("data-active", if enabled { "true" } else { "false" });
    }
}

/// Defers removing the TV key interceptor from `WebBackend` when teardown runs re-entrantly
/// while `session` is mutably borrowed on the call stack.
fn defer_tv_uninstall(
    session: Rc<RefCell<WebAppSession>>,
    tv: WebTvController,
    owner_key: usize,
    attempt: u8,
) {
    const MAX_ATTEMPTS: u8 = 16;
    if attempt >= MAX_ATTEMPTS {
        return;
    }
    let task = move || {
        let uninstalled = if let Ok(mut guard) = session.try_borrow_mut() {
            tv.uninstall(guard.backend_mut());
            true
        } else {
            false
        };
        if !uninstalled {
            defer_tv_uninstall(session, tv, owner_key, attempt.saturating_add(1));
        }
    };
    if attempt < 4 {
        nve_backend_web::microtask::enqueue_microtask(owner_key, task);
    } else {
        nve_backend_web::microtask::enqueue_macrotask(owner_key, task);
    }
}

fn mutate_kitchen_sink(
    session: &Weak<RefCell<WebAppSession>>,
    trigger: &Option<SnapshotTrigger>,
    f: impl FnOnce(&mut KitchenSinkState) -> bool,
) -> bool {
    let Some(session) = session.upgrade() else {
        return false;
    };
    let Ok(mut guard) = session.try_borrow_mut() else {
        return false;
    };
    match guard.update_kitchen_sink_state(f) {
        Ok(true) => {
            if let Some(t) = trigger.as_ref() {
                t.schedule_debounced();
            }
            true
        }
        Ok(false) => false,
        Err(err) => {
            web_sys::console::error_1(&JsValue::from_str(&format!("[NVE Web TV] {err}")));
            false
        }
    }
}

impl TvHandle {
    fn set_enabled(&self, enabled: bool) -> bool {
        if !enabled {
            let (taken, session_opt, container, platform) = {
                let Ok(mut st) = self.0.try_borrow_mut() else {
                    return false;
                };
                (
                    st.controller.take(),
                    st.session.upgrade(),
                    st.container.clone(),
                    st.platform,
                )
            };
            if let Some(tv) = taken {
                let probe = tv.downgrade();
                // Always halt gamepad rAF polling and release action handler captures immediately,
                // even if `session` is dropped or re-entrantly borrowed.
                tv.disable_gamepad();
                tv.clear_action_handler();
                if let Some(session) = session_opt {
                    if let Ok(mut guard) = session.try_borrow_mut() {
                        tv.uninstall(guard.backend_mut());
                    } else {
                        let owner_key = Rc::as_ptr(&self.0) as usize;
                        defer_tv_uninstall(session, tv.clone(), owner_key, 0);
                    }
                }
                drop(tv);
                if let Ok(mut st) = self.0.try_borrow_mut() {
                    st.last_released = Some(probe);
                }
            }
            sync_dom_tv_attrs(&container, false, platform);
            return false;
        }

        let (session_opt, platform, container, snapshot_trigger) = {
            let Ok(st) = self.0.try_borrow() else {
                return false;
            };
            if st.controller.is_some() {
                return true;
            }
            (
                st.session.upgrade(),
                st.platform,
                st.container.clone(),
                st.snapshot_trigger.clone(),
            )
        };
        let Some(session) = session_opt else {
            return false;
        };

        let config = WebTvConfig {
            gamepad: true,
            register_platform_keys: true,
            ..WebTvConfig::for_platform(platform)
        };
        let tv = {
            let Ok(mut guard) = session.try_borrow_mut() else {
                return false;
            };
            WebTvController::install(guard.backend_mut(), config)
        };
        let handle_weak = Rc::downgrade(&self.0);
        let session_weak = Rc::downgrade(&session);
        tv.set_action_handler(move |action, _node| {
            if let Some(inner_rc) = handle_weak.upgrade()
                && let Ok(mut inner) = inner_rc.try_borrow_mut()
            {
                inner.action_log.push(action);
            }
            match action {
                RemoteAction::ChannelUp => {
                    mutate_kitchen_sink(&session_weak, &snapshot_trigger, |st| {
                        st.active_section = st.active_section.next();
                        true
                    });
                    true
                }
                RemoteAction::ChannelDown => {
                    mutate_kitchen_sink(&session_weak, &snapshot_trigger, |st| {
                        st.active_section = st.active_section.prev();
                        true
                    });
                    true
                }
                RemoteAction::ColorRed => {
                    mutate_kitchen_sink(&session_weak, &snapshot_trigger, |st| {
                        st.theme_mode = next_theme_mode(st.theme_mode);
                        true
                    });
                    true
                }
                RemoteAction::ColorGreen => {
                    mutate_kitchen_sink(&session_weak, &snapshot_trigger, |st| {
                        st.density = st.density.next();
                        true
                    });
                    true
                }
                RemoteAction::ColorYellow => {
                    mutate_kitchen_sink(&session_weak, &snapshot_trigger, |st| {
                        st.locale = st.locale.next();
                        true
                    });
                    true
                }
                RemoteAction::ColorBlue => {
                    mutate_kitchen_sink(&session_weak, &snapshot_trigger, |st| {
                        st.reduced_motion = !st.reduced_motion;
                        true
                    });
                    true
                }
                RemoteAction::Back => {
                    let popped = mutate_kitchen_sink(&session_weak, &snapshot_trigger, |st| {
                        if st.active_section == GallerySection::Overview {
                            return false;
                        }
                        st.active_section = GallerySection::Overview;
                        true
                    });
                    popped || nve_tv_web::platform::exit_to_platform(platform)
                }
                RemoteAction::Play
                | RemoteAction::Pause
                | RemoteAction::PlayPause
                | RemoteAction::Stop
                | RemoteAction::Rewind
                | RemoteAction::FastForward
                | RemoteAction::TrackNext
                | RemoteAction::TrackPrevious
                | RemoteAction::Info
                | RemoteAction::Guide
                | RemoteAction::Menu
                | RemoteAction::ContextMenu => true,
                // Delegate `Exit` to `nve-tv-web`'s default platform-exit fallback.
                RemoteAction::Exit
                | RemoteAction::Select
                | RemoteAction::Digit(_)
                | RemoteAction::Move(_) => false,
            }
        });
        if let Ok(mut st) = self.0.try_borrow_mut() {
            st.controller = Some(tv);
            st.last_released = None;
        }
        sync_dom_tv_attrs(&container, true, platform);
        true
    }
}

/// Attaches a TV handle for `KitchenSinkApp` surfaces (auto-enabling when `?tv=1` or running on a
/// Smart TV browser). Returns `None` for non-Kitchen-Sink apps.
pub(crate) fn maybe_attach_tv(
    window: &web_sys::Window,
    container: &web_sys::Element,
    session: &Rc<RefCell<WebAppSession>>,
    snapshot_trigger: Option<SnapshotTrigger>,
) -> Option<TvHandle> {
    if session.borrow().app_slug() != Some("kitchen-sink") {
        return None;
    }
    let platform = nve_tv_web::platform::detect_platform();
    let handle = TvHandle(Rc::new(RefCell::new(TvInner {
        container: container.clone(),
        session: Rc::downgrade(session),
        snapshot_trigger,
        controller: None,
        last_released: None,
        platform,
        action_log: ActionRing::new(),
    })));
    if should_auto_enable_tv(window, platform) {
        handle.set_enabled(true);
    } else {
        sync_dom_tv_attrs(container, false, platform);
    }
    Some(handle)
}

/// Cleanly uninstalls any active [`WebTvController`] during surface teardown/unmount.
pub(crate) fn teardown_tv(tv_state: &Option<TvHandle>) {
    if let Some(handle) = tv_state {
        handle.set_enabled(false);
    }
}

#[wasm_bindgen]
impl WebAppController {
    pub fn set_tv_mode(&self, enabled: bool) -> bool {
        self.tv_state
            .as_ref()
            .is_some_and(|tv| tv.set_enabled(enabled))
    }

    pub fn tv_mode_enabled(&self) -> bool {
        self.tv_state.as_ref().is_some_and(|tv| {
            tv.0.try_borrow()
                .ok()
                .is_some_and(|st| st.controller.is_some())
        })
    }

    pub fn tv_platform(&self) -> String {
        self.tv_state
            .as_ref()
            .and_then(|tv| tv.0.try_borrow().ok().map(|st| format!("{:?}", st.platform)))
            .unwrap_or_else(|| "Standard".to_owned())
    }

    pub fn tv_last_action(&self) -> String {
        self.tv_state
            .as_ref()
            .and_then(|tv| {
                tv.0.try_borrow()
                    .ok()
                    .and_then(|st| st.action_log.last().map(|a| format!("{a:?}")))
            })
            .unwrap_or_default()
    }

    pub fn tv_action_log(&self) -> String {
        self.tv_state
            .as_ref()
            .and_then(|tv| tv.0.try_borrow().ok().map(|st| st.action_log.format_csv()))
            .unwrap_or_default()
    }

    pub fn tv_clear_action_log(&self) {
        if let Some(tv) = self.tv_state.as_ref()
            && let Ok(mut st) = tv.0.try_borrow_mut()
        {
            st.action_log.clear();
        }
    }

    pub fn tv_controller_released(&self) -> bool {
        self.tv_state.as_ref().is_none_or(|tv| {
            tv.0.try_borrow().ok().is_some_and(|st| {
                st.controller.is_none()
                    && st
                        .last_released
                        .as_ref()
                        .is_none_or(|w| w.upgrade().is_none())
            })
        })
    }
}
