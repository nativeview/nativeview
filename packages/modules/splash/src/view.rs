//! Reactive `nativeview-view` integration for native launch screen handoff
//! (`feature = "view"`).
//!
//! Provides reactive context hooks ([`provide_splash`], [`provide_splash_backend`],
//! [`try_use_splash`], [`use_splash`]) and the composable [`SplashHandoff`] view helper for both:
//!
//! 1. **In-app custom splash handoff** ([`SplashHandoff::new`]): holds the OS launch screen via
//!    `prevent_auto_hide()`, renders `splash_view(metrics)` on frame 1 using the live OS icon
//!    geometry, schedules `hide(SplashExit::instant())` on the surface's
//!    [`nativeview_view::ViewFrameTick`] so it
//!    fires **after** frame 1 has been laid out and painted, and swaps to `content_view()` when
//!    `ready` becomes `true` so `nativeview-motion` `.layout_id` shared elements transition cleanly.
//! 2. **Native fade / scale-fade dismissal** ([`SplashHandoff::fade`],
//!    [`SplashHandoff::scale_fade`]): keeps the OS launch screen visible while `!ready`, then
//!    mounts `content_view()` and dismisses the OS launch screen post-paint with the chosen exit
//!    transition.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_app::try_use_direct_host;
use nativeview_engine::ext::frame::TickDemand;
use nativeview_store::NodeStore;
use nativeview_hash::xxh64;
use nativeview_reactive::{on_cleanup, provide_context, try_use_context};
use nativeview_view::{AnyView, ChildTarget, IntoProp, MountCx, Prop, Show, View, ViewFrameTick};

use crate::spec::{DirectSplashClient, SplashBackend, SplashExit, SplashMetrics};
use crate::SplashHandle;

const SPLASH_HIDE_TICK_BASE_KEY: u64 = xxh64(b"nativeview.splash.post_paint_hide_tick", 0);
static NEXT_SPLASH_TICK_ID: AtomicU64 = AtomicU64::new(0);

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

/// Resolves the active [`SplashHandle`]:
/// 1. Checks the nearest explicitly provided [`SplashHandle`] in reactive context
///    ([`provide_splash`] / [`provide_splash_backend`]).
/// 2. Falls back to the bound Direct-FFI host (`NV_MOD_SPLASH_SERVICE_ID`) resolved through
///    [`nativeview_app::try_use_direct_host`].
#[must_use]
#[inline]
pub fn try_use_splash() -> Option<SplashHandle> {
    if let Some(handle) = try_use_context::<SplashHandle>() {
        return Some(handle);
    }
    let host = try_use_direct_host()?;
    let env = host.peek_env()?;
    // SAFETY: `DirectHostHandle` guarantees `env` stays live until `bind_direct_host(None)` or
    // surface teardown, which runs strictly before any further view callback on this surface.
    let client = unsafe { DirectSplashClient::from_env(env, Arc::clone(host.local_async())) }?;
    Some(SplashHandle::new(Arc::new(client)))
}

/// Resolves the active [`SplashHandle`] (reactive context override or live Direct-FFI host),
/// falling back to a no-op already-hidden handle ([`SplashHandle::noop`]) when no splash host is
/// installed.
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
    /// - Dismisses the OS splash with [`SplashExit::instant()`] on the post-paint frame tick after
    ///   frame 1 commits (idempotent, fires at most once).
    /// - Swaps to `content_view()` when `ready` becomes `true`, enabling shared-element
    ///   transitions (e.g. `nativeview-motion` `.layout_id(...)`) between `splash_view` and
    ///   `content_view`.
    /// - When `ready` is already `true` on initial mount, mounts `content_view()` directly and
    ///   dismisses the OS splash once post-paint.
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
    /// mounts `content_view()` and calls `hide(SplashExit::fade(duration_ms))` post-paint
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
    /// post-paint (idempotent, fires at most once).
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

    /// Overrides the [`SplashHandle`] instead of resolving it from reactive context / Direct-FFI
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

struct PendingSplashHide {
    splash: SplashHandle,
    exit: SplashExit,
    fired: Rc<Cell<bool>>,
}

struct SplashHideTick {
    pending: Rc<RefCell<Option<PendingSplashHide>>>,
}

impl ViewFrameTick for SplashHideTick {
    fn tick(&mut self, _store: &NodeStore, _surface: SurfaceId, _now_ms: u64) -> bool {
        let Some(job) = self.pending.borrow_mut().take() else {
            return false;
        };
        if !job.fired.replace(true) {
            let _ = job.splash.hide(job.exit);
            return true;
        }
        false
    }

    fn demand(&self, _now_ms: u64) -> TickDemand {
        if self.pending.borrow().is_some() {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }
}

/// Mounts `inner` and arms the surface's [`SplashHideTick`] so `hide(exit)` fires on the next
/// frame tick (after layout and paint of the mounted frame), at most once.
struct HideAfterPaint {
    inner: AnyView,
    hide_fired: Rc<Cell<bool>>,
    pending_slot: Rc<RefCell<Option<PendingSplashHide>>>,
    splash: SplashHandle,
    exit: SplashExit,
}

impl View for HideAfterPaint {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        self.inner.mount(cx, target);
        if self.hide_fired.get() {
            return;
        }
        *self.pending_slot.borrow_mut() = Some(PendingSplashHide {
            splash: self.splash,
            exit: self.exit,
            fired: Rc::clone(&self.hide_fired),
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
        let pending_slot: Rc<RefCell<Option<PendingSplashHide>>> = Rc::new(RefCell::new(None));
        let tick_key =
            SPLASH_HIDE_TICK_BASE_KEY ^ NEXT_SPLASH_TICK_ID.fetch_add(1, Ordering::Relaxed);
        let tick_pending = Rc::clone(&pending_slot);
        cx.ensure_frame_tick(tick_key, move || {
            Box::new(SplashHideTick {
                pending: tick_pending,
            })
        });
        let cleanup_slot = Rc::clone(&pending_slot);
        on_cleanup(move || {
            *cleanup_slot.borrow_mut() = None;
        });

        let exit = self.exit;
        let content_view = self.content_view;
        let content_fired = Rc::clone(&hide_fired);
        let content_pending = Rc::clone(&pending_slot);
        let content_splash = splash.clone();

        let show_content = Show::new(self.ready, move || HideAfterPaint {
            inner: (content_view)(),
            hide_fired: Rc::clone(&content_fired),
            pending_slot: Rc::clone(&content_pending),
            splash: content_splash.clone(),
            exit,
        });

        match self.splash_view {
            Some(splash_view) => show_content
                .fallback(move || HideAfterPaint {
                    inner: (splash_view)(initial_metrics),
                    hide_fired: Rc::clone(&hide_fired),
                    pending_slot: Rc::clone(&pending_slot),
                    splash: splash.clone(),
                    exit,
                })
                .mount(cx, target),
            None => show_content.mount(cx, target),
        }
    }
}
