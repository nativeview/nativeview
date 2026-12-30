//! Route retention policies and the
//! [`RetainedOutlet`] built on `nativeview_view`'s shared [`RetainSet`](nativeview_view::RetainSet).

mod nested;
mod outlet;
mod place;
mod preview;
pub(super) use preview::preview;
mod slide;
mod slot;
mod style;
pub(crate) use style::underlay_scrim;

use std::rc::Rc;

use nativeview_reactive::{ErrorBoundaryReset, UiErrorReport};
use nativeview_view::{
    AnyView, ErrorBoundary, LazyChildren, MemoryPressurePolicy, RetainPolicy, SuspenseBoundary,
};

pub use nested::NestedOutlet;
pub use place::{ScreenPlace, use_screen_place};
pub(crate) use outlet::{OutletSource, RetainedOutlet, TransitionResolver};
pub(crate) use slide::SPLIT_BREAKPOINT_PX;
pub(crate) use slot::ScreenBuilder;

type LoadingFn = Rc<dyn Fn() -> AnyView>;
type ErrorFn = Rc<dyn Fn(UiErrorReport, ErrorBoundaryReset) -> AnyView>;

/// What an outlet shows in place of a screen that loads or failed.
#[derive(Clone, Default)]
pub(crate) struct ScreenBoundaries {
    pub(crate) loading: Option<LoadingFn>,
    pub(crate) error: Option<ErrorFn>,
}

impl ScreenBoundaries {
    /// `screen` with the boundaries around it that were asked for.
    pub(crate) fn wrap(&self, screen: impl Fn() -> AnyView + Clone + 'static) -> AnyView {
        let loading = self.loading.clone();
        let screen = move || match loading.clone() {
            // Built inside of the boundary, so that data the screen asks for suspends it.
            Some(loading) => AnyView::new(SuspenseBoundary::new(
                LazyChildren::new(screen.clone()),
                move || loading(),
            )),
            None => screen(),
        };
        match self.error.clone() {
            Some(error) => AnyView::new(ErrorBoundary::new(screen, move |report, retry| error(report, retry))),
            None => screen(),
        }
    }
}

/// Builder methods of everything that shows screens and holds `boundaries: ScreenBoundaries`.
macro_rules! screen_builders {
    ($($owner:ident)?) => {
        /// Shows `view` in place of a screen while data it asked for loads (anything that suspends
        /// a [`nativeview_view::SuspenseBoundary`]). Everything around the outlet stays.
        pub fn loading<LV: nativeview_view::View + 'static>(
            mut self,
            view: impl Fn() -> LV + 'static,
        ) -> Self {
            self.$($owner.)?boundaries.loading =
                Some(std::rc::Rc::new(move || nativeview_view::AnyView::new(view())));
            self
        }

        /// How much of a wide outlet a [`crate::RoutePresentation::Split`] detail takes beside the view it
        /// belongs to: `0.65` by default, and between `0.2` and `0.8`. A route can ask for another share with
        /// [`crate::Routable::detail_width`].
        pub fn detail_width(mut self, share: f32) -> Self {
            if let Some(pct) = $crate::view_ui::retention::detail_pct(share) {
                self.$($owner.)?detail_pct = pct;
            }
            self
        }

        /// Shows `view` in place of a screen that failed. Everything around the outlet stays;
        /// [`nativeview_reactive::ErrorBoundaryReset::reset`] builds the screen again.
        pub fn on_error<EV: nativeview_view::View + 'static>(
            mut self,
            view: impl Fn(
                nativeview_reactive::UiErrorReport,
                nativeview_reactive::ErrorBoundaryReset,
            ) -> EV
            + 'static,
        ) -> Self {
            self.$($owner.)?boundaries.error = Some(std::rc::Rc::new(move |report, retry| {
                nativeview_view::AnyView::new(view(report, retry))
            }));
            self
        }
    };
}
pub(crate) use screen_builders;

/// How much of the width a [`crate::RoutePresentation::Split`] detail takes, in percent.
pub(crate) const DEFAULT_DETAIL_PCT: u8 = 65;

/// A share of the width in percent, with room for the view beside it.
pub(crate) fn detail_pct(share: f32) -> Option<u8> {
    share.is_finite().then(|| (share.clamp(0.2, 0.8) * 100.0).round() as u8)
}

/// Default number of mounted route entries (active included) for [`RetentionPolicy::KeepStack`].
pub const DEFAULT_KEEP_STACK_MAX_ALIVE: usize = 8;

/// Controls whether route entries the user navigates away from stay mounted (hidden with
/// `display: none`, `aria-hidden`, effects paused except for `Keep`) or are disposed with their `StateSlab` state
/// saved for Back/Forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionPolicy {
    /// Keep recently visited screens mounted with effects running, even while hidden.
    Keep,
    /// Keep recently visited screens mounted and coalesce effect updates until they return.
    Pause,
    /// Dispose inactive route entries immediately, saving their state so Back/Forward resumes
    /// state and scroll position.
    Unmount,
    /// Keep up to `max_alive` most recently active route entries mounted, disposing older ones
    /// with their state saved.
    KeepStack {
        /// Mounted route entries including the active one (`< 1` clamps to `1`).
        max_alive: usize,
    },
    /// Keep every visited tab's top route entry mounted when switching tabs; other entries are
    /// disposed with their state saved.
    KeepTabs,
    /// Retain inactive route entries under a full [`RetainPolicy`].
    KeepAlive(RetainPolicy),
}

impl RetentionPolicy {
    /// Default retention policy for [`super::RouterProvider`]:
    /// `KeepStack { max_alive: 8 }` on native platforms, `Unmount` on `wasm32`.
    #[inline]
    pub const fn default_for_router() -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            Self::Unmount
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self::KeepStack {
                max_alive: DEFAULT_KEEP_STACK_MAX_ALIVE,
            }
        }
    }

    /// Default retention policy for [`super::Tabs`]: [`Self::KeepTabs`] on all platforms.
    #[inline]
    pub const fn default_for_tabs() -> Self {
        Self::KeepTabs
    }

    /// Bounds of the outlet's hidden route entries under this policy.
    #[inline]
    pub(crate) const fn retain_policy(self) -> RetainPolicy {
        match self {
            Self::Unmount => RetainPolicy::new(0).memory_pressure(MemoryPressurePolicy::Ignore),
            Self::Keep | Self::Pause => RetainPolicy::new(DEFAULT_KEEP_STACK_MAX_ALIVE - 1),
            Self::KeepStack { max_alive } => {
                RetainPolicy::new(max_alive.saturating_sub(1))
            }
            Self::KeepTabs => RetainPolicy::new(usize::MAX),
            Self::KeepAlive(policy) => policy,
        }
    }
}
