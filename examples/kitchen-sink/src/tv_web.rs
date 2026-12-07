//! Opt-in Web TV D-Pad, remote, and gamepad controller wiring for `KitchenSinkApp`
//! (`?tv=1`, auto-enabled on TV browsers, or live-toggled via `#nv-tv-toggle` / `set_tv_mode`).

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

use nativeview_backend_web::WebBackend;
use nativeview_tv::{RemoteAction, WebTvPlatform};
use nativeview_tv_web::{WeakWebTvController, WebTvConfig, WebTvController};

use crate::state::{next_density, next_theme_mode};
use crate::{GallerySection, KitchenSinkState};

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

/// Host session adapter decoupling [`KitchenSinkTvHandle`] from any specific web shell.
pub trait KitchenSinkTvHost {
    fn try_with_backend(&self, f: &mut dyn FnMut(&mut WebBackend)) -> bool;
    fn mutate_state(&self, f: &mut dyn FnMut(&mut KitchenSinkState) -> bool) -> bool;
}

struct TvInner {
    container: web_sys::Element,
    host: Rc<dyn KitchenSinkTvHost>,
    controller: Option<WebTvController>,
    last_released: Option<WeakWebTvController>,
    platform: WebTvPlatform,
    action_log: ActionRing,
}

/// Shared handle to a mounted Kitchen Sink surface's optional [`WebTvController`].
#[derive(Clone)]
pub struct KitchenSinkTvHandle(Rc<RefCell<TvInner>>);

fn query_tv_override(window: &web_sys::Window) -> Option<bool> {
    let search = window.location().search().unwrap_or_default();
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
        let _ = container.set_attribute("data-nv-tv-mode", "1");
        let _ = container.set_attribute("data-nv-tv-platform", &format!("{platform:?}"));
    } else {
        let _ = container.remove_attribute("data-nv-tv-mode");
    }
    if let Some(btn) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("nv-tv-toggle"))
    {
        let _ = btn.set_attribute("data-active", if enabled { "true" } else { "false" });
    }
}

fn defer_tv_uninstall(
    host: Rc<dyn KitchenSinkTvHost>,
    tv: WebTvController,
    owner_key: usize,
    attempt: u8,
) {
    const MAX_ATTEMPTS: u8 = 16;
    if attempt >= MAX_ATTEMPTS {
        return;
    }
    let task = move || {
        let uninstalled = host.try_with_backend(&mut |backend| {
            tv.uninstall(backend);
        });
        if !uninstalled {
            defer_tv_uninstall(host, tv, owner_key, attempt.saturating_add(1));
        }
    };
    if attempt < 4 {
        nativeview_backend_web::microtask::enqueue_microtask(owner_key, task);
    } else {
        nativeview_backend_web::microtask::enqueue_macrotask(owner_key, task);
    }
}

impl KitchenSinkTvHandle {
    pub fn attach(
        window: &web_sys::Window,
        container: &web_sys::Element,
        host: Rc<dyn KitchenSinkTvHost>,
    ) -> Self {
        let platform = nativeview_tv_web::platform::detect_platform();
        let handle = Self(Rc::new(RefCell::new(TvInner {
            container: container.clone(),
            host,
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
        handle
    }

    pub fn teardown(&self) {
        self.set_enabled(false);
    }

    pub fn set_enabled(&self, enabled: bool) -> bool {
        if !enabled {
            let (taken, host, container, platform) = {
                let Ok(mut st) = self.0.try_borrow_mut() else {
                    return false;
                };
                (
                    st.controller.take(),
                    Rc::clone(&st.host),
                    st.container.clone(),
                    st.platform,
                )
            };
            if let Some(tv) = taken {
                let probe = tv.downgrade();
                tv.disable_gamepad();
                tv.clear_action_handler();
                let uninstalled = host.try_with_backend(&mut |backend| {
                    tv.uninstall(backend);
                });
                if !uninstalled {
                    let owner_key = Rc::as_ptr(&self.0) as usize;
                    defer_tv_uninstall(host, tv.clone(), owner_key, 0);
                }
                drop(tv);
                if let Ok(mut st) = self.0.try_borrow_mut() {
                    st.last_released = Some(probe);
                }
            }
            sync_dom_tv_attrs(&container, false, platform);
            return false;
        }

        let (host, platform, container) = {
            let Ok(st) = self.0.try_borrow() else {
                return false;
            };
            if st.controller.is_some() {
                return true;
            }
            (Rc::clone(&st.host), st.platform, st.container.clone())
        };

        let config = WebTvConfig {
            gamepad: true,
            register_platform_keys: true,
            ..WebTvConfig::for_platform(platform)
        };
        let mut installed = None;
        let ok = host.try_with_backend(&mut |backend| {
            installed = Some(WebTvController::install(backend, config));
        });
        let Some(tv) = installed.filter(|_| ok) else {
            return false;
        };
        let handle_weak = Rc::downgrade(&self.0);
        let host_for_actions = Rc::clone(&host);
        tv.set_action_handler(move |action, _node| {
            if let Some(inner_rc) = handle_weak.upgrade()
                && let Ok(mut inner) = inner_rc.try_borrow_mut()
            {
                inner.action_log.push(action);
            }
            match action {
                RemoteAction::ChannelUp => {
                    host_for_actions.mutate_state(&mut |st| {
                        st.active_section = st.active_section.next();
                        true
                    });
                    true
                }
                RemoteAction::ChannelDown => {
                    host_for_actions.mutate_state(&mut |st| {
                        st.active_section = st.active_section.prev();
                        true
                    });
                    true
                }
                RemoteAction::ColorRed => {
                    host_for_actions.mutate_state(&mut |st| {
                        st.theme_mode = next_theme_mode(st.theme_mode);
                        true
                    });
                    true
                }
                RemoteAction::ColorGreen => {
                    host_for_actions.mutate_state(&mut |st| {
                        st.density = next_density(st.density);
                        true
                    });
                    true
                }
                RemoteAction::ColorYellow => {
                    host_for_actions.mutate_state(&mut |st| {
                        st.locale = st.locale.next();
                        true
                    });
                    true
                }
                RemoteAction::ColorBlue => {
                    host_for_actions.mutate_state(&mut |st| {
                        st.reduced_motion = !st.reduced_motion;
                        true
                    });
                    true
                }
                RemoteAction::Back => {
                    let popped = host_for_actions.mutate_state(&mut |st| {
                        if st.active_section == GallerySection::Overview {
                            return false;
                        }
                        st.active_section = GallerySection::Overview;
                        true
                    });
                    popped || nativeview_tv_web::platform::exit_to_platform(platform)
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

    pub fn is_enabled(&self) -> bool {
        self.0
            .try_borrow()
            .ok()
            .is_some_and(|st| st.controller.is_some())
    }

    pub fn platform_name(&self) -> String {
        self.0
            .try_borrow()
            .ok()
            .map(|st| format!("{:?}", st.platform))
            .unwrap_or_else(|| "Standard".to_owned())
    }

    pub fn last_action(&self) -> String {
        self.0
            .try_borrow()
            .ok()
            .and_then(|st| st.action_log.last().map(|a| format!("{a:?}")))
            .unwrap_or_default()
    }

    pub fn action_log(&self) -> String {
        self.0
            .try_borrow()
            .ok()
            .map(|st| st.action_log.format_csv())
            .unwrap_or_default()
    }

    pub fn clear_action_log(&self) {
        if let Ok(mut st) = self.0.try_borrow_mut() {
            st.action_log.clear();
        }
    }

    pub fn controller_released(&self) -> bool {
        self.0.try_borrow().ok().is_some_and(|st| {
            st.controller.is_none()
                && st
                    .last_released
                    .as_ref()
                    .is_none_or(|w| w.upgrade().is_none())
        })
    }
}
