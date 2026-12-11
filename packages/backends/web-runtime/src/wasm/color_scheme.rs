//! Browser `(prefers-color-scheme: dark)` media-query listener pushing live [`ColorScheme`]
//! updates into [`WebAppSession`](crate::session::WebAppSession) on mount and OS appearance change.

#[cfg(target_arch = "wasm32")]
use std::cell::{Cell, RefCell};
#[cfg(target_arch = "wasm32")]
use std::rc::Rc;

use nativeview_abi::ColorScheme;
#[cfg(target_arch = "wasm32")]
use nativeview_abi::FrameId;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::closure::Closure;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

#[cfg(target_arch = "wasm32")]
use crate::session::WebAppSession;
#[cfg(target_arch = "wasm32")]
use crate::wasm_wake::AsyncWakeHandle;

/// Canonical CSS media query for OS/browser dark appearance preference.
pub const PREFERS_DARK_MEDIA_QUERY: &str = "(prefers-color-scheme: dark)";

/// Maps a `(prefers-color-scheme: dark)` match boolean to [`ColorScheme`].
#[inline]
pub const fn color_scheme_from_dark_match(matches_dark: bool) -> ColorScheme {
    if matches_dark {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    }
}

#[cfg(target_arch = "wasm32")]
fn deliver_color_scheme(session: &mut WebAppSession, scheme: ColorScheme) {
    if session.frame_id() == FrameId::ZERO {
        let _ = session.seed_color_scheme(scheme);
    } else {
        let _ = session.set_color_scheme(scheme);
    }
}

/// Cloneable handle for flushing deferred color-scheme updates when `session` was borrowed
/// re-entrantly during a browser `MediaQueryList` `"change"` callback.
#[cfg(target_arch = "wasm32")]
#[derive(Clone)]
pub(crate) struct ColorSchemeProbeHandle {
    media_query: web_sys::MediaQueryList,
    last: Rc<Cell<ColorScheme>>,
    active: Rc<Cell<bool>>,
    pending_reprobe: Rc<Cell<bool>>,
}

#[cfg(target_arch = "wasm32")]
impl ColorSchemeProbeHandle {
    /// Re-reads `media_query.matches()` and delivers a [`ColorScheme`] update if it changed.
    pub(crate) fn reprobe(&self, session: &mut WebAppSession) {
        self.pending_reprobe.set(false);
        if !self.active.get() {
            return;
        }
        let next = color_scheme_from_dark_match(self.media_query.matches());
        if next == self.last.get() {
            return;
        }
        self.last.set(next);
        deliver_color_scheme(session, next);
    }

    /// Runs a deferred color-scheme sync if one was queued during borrow contention.
    #[inline]
    pub(crate) fn flush_pending_reprobe(&self, session: &mut WebAppSession) {
        if self.pending_reprobe.get() {
            self.reprobe(session);
        }
    }
}

/// Owns a browser `MediaQueryList` listener for `(prefers-color-scheme: dark)` and forwards
/// deduplicated [`ColorScheme`] updates into `session`.
#[cfg(target_arch = "wasm32")]
pub(crate) struct ColorSchemeGuard {
    media_query: web_sys::MediaQueryList,
    last: Rc<Cell<ColorScheme>>,
    active: Rc<Cell<bool>>,
    pending_reprobe: Rc<Cell<bool>>,
    on_change: Option<Closure<dyn FnMut(web_sys::Event)>>,
}

#[cfg(target_arch = "wasm32")]
impl ColorSchemeGuard {
    #[inline]
    pub(crate) fn handle(&self) -> ColorSchemeProbeHandle {
        ColorSchemeProbeHandle {
            media_query: self.media_query.clone(),
            last: Rc::clone(&self.last),
            active: Rc::clone(&self.active),
            pending_reprobe: Rc::clone(&self.pending_reprobe),
        }
    }

    /// Installs the `(prefers-color-scheme: dark)` listener and delivers the initial scheme.
    pub(crate) fn install(
        window: &web_sys::Window,
        session: &Rc<RefCell<WebAppSession>>,
        suspended: Rc<Cell<bool>>,
        async_wake: AsyncWakeHandle,
    ) -> Option<Self> {
        let media_query = window.match_media(PREFERS_DARK_MEDIA_QUERY).ok().flatten()?;
        let initial = color_scheme_from_dark_match(media_query.matches());
        let last = Rc::new(Cell::new(initial));
        let active = Rc::new(Cell::new(true));
        let pending_reprobe = Rc::new(Cell::new(false));

        if let Ok(mut guard) = session.try_borrow_mut() {
            deliver_color_scheme(&mut guard, initial);
        } else {
            pending_reprobe.set(true);
            async_wake.wake();
        }

        let mql_cb = media_query.clone();
        let session_weak = Rc::downgrade(session);
        let last_cb = Rc::clone(&last);
        let active_cb = Rc::clone(&active);
        let pending_cb = Rc::clone(&pending_reprobe);
        let on_change = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
            if !active_cb.get() || suspended.get() {
                return;
            }
            let Some(session_rc) = session_weak.upgrade() else {
                return;
            };
            let next = color_scheme_from_dark_match(mql_cb.matches());
            if next == last_cb.get() {
                return;
            }
            if let Ok(mut guard) = session_rc.try_borrow_mut() {
                pending_cb.set(false);
                last_cb.set(next);
                deliver_color_scheme(&mut guard, next);
            } else {
                pending_cb.set(true);
                async_wake.wake();
            }
        });

        let _ = media_query
            .add_event_listener_with_callback("change", on_change.as_ref().unchecked_ref());

        Some(Self {
            media_query,
            last,
            active,
            pending_reprobe,
            on_change: Some(on_change),
        })
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for ColorSchemeGuard {
    fn drop(&mut self) {
        self.active.set(false);
        self.pending_reprobe.set(false);
        if let Some(cb) = self.on_change.take() {
            let _ = self
                .media_query
                .remove_event_listener_with_callback("change", cb.as_ref().unchecked_ref());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::SurfaceId;
    use nativeview_app::ReactiveRuntimeApp;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::Viewport;
    use nativeview_interop::traits::use_trait;
    use nativeview_view::{Text, View};

    use crate::session::WebAppSession;

    #[test]
    fn dark_match_maps_to_expected_color_scheme() {
        assert_eq!(color_scheme_from_dark_match(false), ColorScheme::Light);
        assert_eq!(color_scheme_from_dark_match(true), ColorScheme::Dark);
    }

    #[test]
    fn session_seed_and_set_color_scheme_updates_reactive_trait() {
        fn app_view() -> impl View {
            Text(move || match use_trait::<ColorScheme>() {
                ColorScheme::Dark => "dark-mode",
                ColorScheme::Light => "light-mode",
            })
        }

        let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, app_view);
        let mut session = WebAppSession::new_reactive(
            SurfaceId::ROOT,
            app,
            |_| {},
            WebBackend::new(),
            Viewport::default(),
        );

        // Pre-boot seed applies before Frame 1 with zero light flash.
        assert!(session.seed_color_scheme(ColorScheme::Dark));
        session.render_and_submit().expect("frame 1");
        assert!(
            session.render_html().contains("dark-mode"),
            "expected seeded dark mode in Frame 1 HTML: {}",
            session.render_html()
        );

        // Idempotent update returns Ok(None).
        assert!(session.set_color_scheme(ColorScheme::Dark).unwrap().is_none());

        // Live toggle to Light commits an incremental frame and updates rendered text.
        assert!(session.set_color_scheme(ColorScheme::Light).unwrap().is_some());
        assert!(
            session.render_html().contains("light-mode"),
            "expected live light mode after toggle: {}",
            session.render_html()
        );
    }
}
