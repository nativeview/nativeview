//! Reactive `nativeview-view` integration for native launch screen handoff
//! (`feature = "view"`).
//!
//! Provides reactive context hooks ([`provide_splash`], [`provide_splash_backend`],
//! [`try_use_splash`], [`use_splash`]) and the composable [`SplashHandoff`] view helper for both:
//!
//! 1. **In-app custom splash handoff** ([`SplashHandoff::new`]): holds the OS launch screen via
//!    `prevent_auto_hide()`, renders `splash_view(metrics)` on frame 1 using the live OS icon
//!    geometry, drops the OS splash via `hide(SplashExit::instant())` once frame 1 mounts, and
//!    swaps to `content_view()` when `ready` becomes `true` so `nativeview-motion` `.layout_id`
//!    shared elements transition cleanly.
//! 2. **Native fade / scale-fade dismissal** ([`SplashHandoff::fade`],
//!    [`SplashHandoff::scale_fade`]): keeps the OS launch screen visible while `!ready`, then
//!    mounts `content_view()` and dismisses the OS launch screen with the chosen exit transition.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_reactive::{provide_context, try_use_context};
use nativeview_view::{AnyView, ChildTarget, IntoProp, MountCx, Prop, Show, View};

use crate::spec::{SplashBackend, SplashExit, SplashMetrics};
use crate::SplashHandle;

/// Publishes `handle` into the current reactive scope so descendant views can resolve it via
/// [`use_splash`] or [`try_use_splash`].
#[inline]
pub fn provide_splash(handle: SplashHandle) {
    provide_context(handle);
}

/// Wraps `backend` in a [`SplashHandle`], publishes it into the current reactive scope, and
/// returns the handle.
#[inline]
pub fn provide_splash_backend<B: SplashBackend + 'static>(backend: Arc<B>) -> SplashHandle {
    let handle = SplashHandle::new(backend);
    provide_splash(handle.clone());
    handle
}

/// Resolves the nearest [`SplashHandle`] provided in the reactive scope chain, if any.
#[must_use]
#[inline]
pub fn try_use_splash() -> Option<SplashHandle> {
    try_use_context::<SplashHandle>()
}

/// Resolves the nearest [`SplashHandle`] in reactive context, falling back to a no-op
/// already-hidden handle ([`SplashHandle::noop`]) when no host splash provider is installed.
#[must_use]
#[inline]
pub fn use_splash() -> SplashHandle {
    try_use_splash().unwrap_or_else(SplashHandle::noop)
}

type SplashViewFn = Box<dyn Fn(SplashMetrics) -> AnyView>;
type ContentViewFn = Box<dyn Fn() -> AnyView>;

/// Composable reactive view helper orchestrating the handoff from the native OS launch screen
/// to an in-app splash view (for shared-element morphs) or directly to app content with a native
/// fade / scale-fade exit.
pub struct SplashHandoff {
    ready: Prop<bool>,
    prevent_auto_hide: bool,
    exit: SplashExit,
    splash: Option<SplashHandle>,
    splash_view: Option<SplashViewFn>,
    content_view: ContentViewFn,
}

impl SplashHandoff {
    /// Creates an in-app splash handoff view.
    ///
    /// - Calls `prevent_auto_hide()` on mount (configurable via [`Self::prevent_auto_hide`]).
    /// - Queries [`SplashMetrics`] before dismissing the OS splash and passes them to
    ///   `splash_view(metrics)` while `!ready`.
    /// - Dismisses the OS splash with [`SplashExit::instant()`] once the first frame mounts
    ///   (idempotent, fires at most once).
    /// - Swaps to `content_view()` when `ready` becomes `true`, enabling shared-element
    ///   transitions (e.g. `nativeview-motion` `.layout_id(...)`) between `splash_view` and
    ///   `content_view`.
    /// - When `ready` is already `true` on initial mount, mounts `content_view()` directly and
    ///   dismisses the OS splash once post-mount.
    pub fn new<M, SV, SF, CV, CF>(
        ready: impl IntoProp<bool, M>,
        splash_view: SF,
        content_view: CF,
    ) -> Self
    where
        SV: View + 'static,
        SF: Fn(SplashMetrics) -> SV + 'static,
        CV: View + 'static,
        CF: Fn() -> CV + 'static,
    {
        Self {
            ready: ready.into_prop(),
            prevent_auto_hide: true,
            exit: SplashExit::instant(),
            splash: None,
            splash_view: Some(Box::new(move |metrics| AnyView::new(splash_view(metrics)))),
            content_view: Box::new(move || AnyView::new(content_view())),
        }
    }

    /// Creates a native-splash fade handoff view for apps without a custom in-app splash screen.
    ///
    /// Keeps the native OS launch screen visible while `!ready`; once `ready` becomes `true`,
    /// mounts `content_view()` and calls `hide(SplashExit::fade(duration_ms))` post-mount
    /// (idempotent, fires at most once).
    pub fn fade<M, CV, CF>(
        ready: impl IntoProp<bool, M>,
        duration_ms: u32,
        content_view: CF,
    ) -> Self
    where
        CV: View + 'static,
        CF: Fn() -> CV + 'static,
    {
        Self {
            ready: ready.into_prop(),
            prevent_auto_hide: true,
            exit: SplashExit::fade(duration_ms),
            splash: None,
            splash_view: None,
            content_view: Box::new(move || AnyView::new(content_view())),
        }
    }

    /// Creates a native-splash scale-and-fade handoff view for apps without a custom in-app
    /// splash screen.
    ///
    /// Keeps the native OS launch screen visible while `!ready`; once `ready` becomes `true`,
    /// mounts `content_view()` and calls `hide(SplashExit::scale_fade(duration_ms, scale))`
    /// post-mount (idempotent, fires at most once).
    pub fn scale_fade<M, CV, CF>(
        ready: impl IntoProp<bool, M>,
        duration_ms: u32,
        scale: f32,
        content_view: CF,
    ) -> Self
    where
        CV: View + 'static,
        CF: Fn() -> CV + 'static,
    {
        Self {
            ready: ready.into_prop(),
            prevent_auto_hide: true,
            exit: SplashExit::scale_fade(duration_ms, scale),
            splash: None,
            splash_view: None,
            content_view: Box::new(move || AnyView::new(content_view())),
        }
    }

    /// Controls whether `prevent_auto_hide()` is called automatically on mount (default `true`).
    #[must_use]
    #[inline]
    pub const fn prevent_auto_hide(mut self, enabled: bool) -> Self {
        self.prevent_auto_hide = enabled;
        self
    }

    /// Overrides the [`SplashHandle`] instead of resolving it from reactive context
    /// ([`use_splash`]).
    #[must_use]
    #[inline]
    pub fn with_splash(mut self, handle: SplashHandle) -> Self {
        self.splash = Some(handle);
        self
    }

    /// Overrides the [`SplashExit`] transition passed to `hide(...)`.
    #[must_use]
    #[inline]
    pub const fn with_exit(mut self, exit: SplashExit) -> Self {
        self.exit = exit;
        self
    }
}

/// Mounts `inner` and registers a once-only `on_post_mount` hook dismissing the OS splash.
struct HideAfterMount {
    inner: AnyView,
    hide_fired: Rc<Cell<bool>>,
    splash: SplashHandle,
    exit: SplashExit,
}

impl View for HideAfterMount {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        self.inner.mount(cx, target);
        if self.hide_fired.get() {
            return;
        }
        let fired = Rc::clone(&self.hide_fired);
        let handle = self.splash;
        let exit = self.exit;
        cx.on_post_mount(move |_tx| {
            if !fired.replace(true) {
                let _ = handle.hide(exit);
            }
        });
    }
}

impl View for SplashHandoff {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let splash = self.splash.unwrap_or_else(use_splash);
        if self.prevent_auto_hide {
            let _ = splash.prevent_auto_hide();
        }
        let initial_metrics = splash.metrics().unwrap_or_else(|_| SplashMetrics::empty());
        let hide_fired = Rc::new(Cell::new(false));
        let exit = self.exit;

        let content_view = self.content_view;
        let content_fired = Rc::clone(&hide_fired);
        let content_splash = splash.clone();

        let show_content = Show::new(self.ready, move || HideAfterMount {
            inner: (content_view)(),
            hide_fired: Rc::clone(&content_fired),
            splash: content_splash.clone(),
            exit,
        });

        match self.splash_view {
            Some(splash_view) => show_content
                .fallback(move || HideAfterMount {
                    inner: (splash_view)(initial_metrics),
                    hide_fired: Rc::clone(&hide_fired),
                    splash: splash.clone(),
                    exit,
                })
                .mount(cx, target),
            None => show_content.mount(cx, target),
        }
    }
}
