//! Shared hover-intent group coordinator ([`HoverIntentGroup`]): tracks the active open peer
//! and warm-window timestamp across sibling triggers so moving between neighboring icons in a
//! toolbar dismisses the previous tooltip and opens the next one immediately (`0ms`, no entrance
//! animation).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{Callback, provide_context, try_use_context};

use super::state::{HoverGroupState, HoverIntentKind, WARM_GROUP_WINDOW_MS, WarmGroupSnapshot};

/// Shared timing configuration for a [`HoverIntentGroup`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HoverIntentGroupConfig {
    /// Default cold-hover open delay (ms) for members that do not specify one.
    pub open_delay_ms: Option<u32>,
    /// Default close grace (ms) for members that do not specify one.
    pub close_delay_ms: Option<u32>,
    /// Warm-group window (ms) after a close during which siblings open instantly (`0` disables).
    pub warm_window_ms: Option<u32>,
}

impl HoverIntentGroupConfig {
    /// Creates an empty config (members use their own defaults and [`WARM_GROUP_WINDOW_MS`]).
    #[inline]
    pub const fn new() -> Self {
        Self {
            open_delay_ms: None,
            close_delay_ms: None,
            warm_window_ms: None,
        }
    }

    /// Sets the group's default cold-hover open delay (ms).
    #[inline]
    pub const fn with_open_delay_ms(mut self, ms: u32) -> Self {
        self.open_delay_ms = Some(ms);
        self
    }

    /// Sets the group's default close grace (ms).
    #[inline]
    pub const fn with_close_delay_ms(mut self, ms: u32) -> Self {
        self.close_delay_ms = Some(ms);
        self
    }

    /// Sets the group's warm-skip window (ms; `0` disables warm skip).
    #[inline]
    pub const fn with_warm_window_ms(mut self, ms: u32) -> Self {
        self.warm_window_ms = Some(ms);
        self
    }
}

#[derive(Default)]
struct HoverGroupRuntime {
    state: HoverGroupState,
    active_close: Option<Callback<()>>,
}

/// Shared reactive group handle for hover-triggered overlays (tooltips, hover cards).
///
/// Provide one via [`provide_hover_intent_group`] (or `tooltip::Group` / `hover_card::Group` /
/// `TooltipGroup`) to scope warm-group handoff and shared delays to a toolbar or subtree; without
/// an explicit provider, each [`HoverIntentKind`] uses its own thread-local default group.
#[derive(Clone)]
pub struct HoverIntentGroup {
    kind: Option<HoverIntentKind>,
    config: HoverIntentGroupConfig,
    runtime: Rc<RefCell<HoverGroupRuntime>>,
}

impl HoverIntentGroup {
    /// Creates a new isolated hover-intent group with `config`.
    #[inline]
    pub fn new(config: HoverIntentGroupConfig) -> Self {
        Self {
            kind: None,
            config,
            runtime: Rc::new(RefCell::new(HoverGroupRuntime::default())),
        }
    }

    /// Creates a new isolated hover-intent group scoped to `kind`.
    #[inline]
    pub fn for_kind(kind: HoverIntentKind, config: HoverIntentGroupConfig) -> Self {
        Self {
            kind: Some(kind),
            config,
            runtime: Rc::new(RefCell::new(HoverGroupRuntime::default())),
        }
    }

    /// Returns the group's timing configuration.
    #[inline]
    pub const fn config(&self) -> HoverIntentGroupConfig {
        self.config
    }

    /// Resolves `(open_delay_ms, close_delay_ms, warm_window_ms)` from explicit per-member
    /// overrides, then group config, then the fallback defaults.
    #[inline]
    pub const fn resolve_timings(
        &self,
        member_open_delay: Option<u32>,
        member_close_delay: Option<u32>,
        default_open_delay: u32,
        default_close_delay: u32,
    ) -> (u32, u32, u32) {
        let open = match member_open_delay {
            Some(ms) => ms,
            None => match self.config.open_delay_ms {
                Some(ms) => ms,
                None => default_open_delay,
            },
        };
        let close = match member_close_delay {
            Some(ms) => ms,
            None => match self.config.close_delay_ms {
                Some(ms) => ms,
                None => default_close_delay,
            },
        };
        let warm = match self.config.warm_window_ms {
            Some(ms) => ms,
            None => WARM_GROUP_WINDOW_MS,
        };
        (open, close, warm)
    }

    /// Returns the current [`WarmGroupSnapshot`] from the perspective of `member_id`.
    #[inline]
    pub fn snapshot(&self, member_id: u64) -> WarmGroupSnapshot {
        self.runtime.borrow().state.snapshot_for(member_id)
    }

    /// Claims active ownership for `member_id` and immediately closes any other active peer in
    /// the same group (dropping the borrow before invoking the peer's close callback).
    pub fn activate(&self, member_id: u64, on_peer_close: Callback<()>) {
        let prev_close = {
            let mut rt = self.runtime.borrow_mut();
            let prev_id = rt.state.activate(member_id);
            let prev_cb = if prev_id.is_some() {
                rt.active_close.take()
            } else {
                None
            };
            rt.active_close = Some(on_peer_close);
            prev_cb
        };
        if let Some(close_cb) = prev_close {
            let _ = close_cb.try_call(());
        }
    }

    /// Records a natural close of `member_id` at `now_ms`, starting the warm-group window.
    #[inline]
    pub fn deactivate(&self, member_id: u64, now_ms: f64) {
        let mut rt = self.runtime.borrow_mut();
        if rt.state.active_member() == Some(member_id) {
            rt.active_close = None;
        }
        rt.state.deactivate(member_id, now_ms);
    }

    /// Records an explicit dismissal (`Escape` / light dismiss) of `member_id`, cooling the group
    /// so the next hover starts with its full open delay.
    #[inline]
    pub fn dismiss(&self, member_id: u64) {
        let mut rt = self.runtime.borrow_mut();
        if rt.state.active_member() == Some(member_id) {
            rt.active_close = None;
        }
        rt.state.dismiss(member_id);
    }

    /// Unregisters `member_id` (e.g. on unmount or external controlled close) without altering
    /// `last_close_ms`.
    #[inline]
    pub fn unregister(&self, member_id: u64) {
        let mut rt = self.runtime.borrow_mut();
        if rt.state.active_member() == Some(member_id) {
            rt.active_close = None;
        }
        rt.state.unregister(member_id);
    }

    /// Resets active peer and warm-window timestamp.
    #[inline]
    pub fn reset(&self) {
        let mut rt = self.runtime.borrow_mut();
        rt.active_close = None;
        rt.state.reset();
    }

    #[inline]
    fn matches_kind(&self, kind: HoverIntentKind) -> bool {
        self.kind.is_none_or(|k| k == kind)
    }
}

thread_local! {
    static NEXT_MEMBER_ID: Cell<u64> = const { Cell::new(1) };
    static DEFAULT_TOOLTIP_GROUP: HoverIntentGroup = HoverIntentGroup::for_kind(
        HoverIntentKind::Tooltip,
        HoverIntentGroupConfig::new(),
    );
    static DEFAULT_HOVER_CARD_GROUP: HoverIntentGroup = HoverIntentGroup::for_kind(
        HoverIntentKind::HoverCard,
        HoverIntentGroupConfig::new(),
    );
}

#[inline]
pub(super) fn next_member_id() -> u64 {
    NEXT_MEMBER_ID.with(|c| {
        let id = c.get();
        c.set(id.wrapping_add(1).max(1));
        id
    })
}

/// Returns the thread-local default [`HoverIntentGroup`] for `kind`.
#[inline]
pub fn default_hover_intent_group(kind: HoverIntentKind) -> HoverIntentGroup {
    match kind {
        HoverIntentKind::Tooltip => DEFAULT_TOOLTIP_GROUP.with(Clone::clone),
        HoverIntentKind::HoverCard => DEFAULT_HOVER_CARD_GROUP.with(Clone::clone),
    }
}

#[derive(Clone)]
struct TooltipGroupCtx(HoverIntentGroup);

#[derive(Clone)]
struct HoverCardGroupCtx(HoverIntentGroup);

/// Provides a scoped [`HoverIntentGroup`] in the current reactive context and returns its handle.
#[inline]
pub fn provide_hover_intent_group(config: HoverIntentGroupConfig) -> HoverIntentGroup {
    let group = HoverIntentGroup::new(config);
    provide_context(group.clone());
    group
}

/// Provides a kind-scoped [`HoverIntentGroup`] in the current reactive context under a
/// kind-specific context key so nested `TooltipGroup` and `HoverCardGroup` providers never shadow
/// each other.
#[inline]
pub fn provide_hover_intent_group_for(
    kind: HoverIntentKind,
    config: HoverIntentGroupConfig,
) -> HoverIntentGroup {
    let group = HoverIntentGroup::for_kind(kind, config);
    match kind {
        HoverIntentKind::Tooltip => provide_context(TooltipGroupCtx(group.clone())),
        HoverIntentKind::HoverCard => provide_context(HoverCardGroupCtx(group.clone())),
    }
    group
}

/// Resolves the nearest matching [`HoverIntentGroup`] from reactive context (checking the
/// kind-specific provider first, then an untyped [`HoverIntentGroup`]), or falls back to the
/// thread-local default group for `kind`.
#[inline]
pub fn use_hover_intent_group(kind: HoverIntentKind) -> HoverIntentGroup {
    let kind_ctx = match kind {
        HoverIntentKind::Tooltip => try_use_context::<TooltipGroupCtx>().map(|c| c.0),
        HoverIntentKind::HoverCard => try_use_context::<HoverCardGroupCtx>().map(|c| c.0),
    };
    if let Some(ctx) = kind_ctx {
        return ctx;
    }
    if let Some(ctx) = try_use_context::<HoverIntentGroup>()
        && ctx.matches_kind(kind)
    {
        return ctx;
    }
    default_hover_intent_group(kind)
}

/// When the default tooltip group on this thread last closed (ms, `nativeview_timer::now_ms`).
#[inline]
pub fn last_close_ms() -> Option<f64> {
    DEFAULT_TOOLTIP_GROUP.with(|g| g.runtime.borrow().state.last_close_ms())
}

/// Records that a tooltip in the default group closed at `now_ms` (starts the warm-group window).
#[inline]
pub fn record_close_ms(now_ms: f64) {
    DEFAULT_TOOLTIP_GROUP.with(|g| g.runtime.borrow_mut().state.record_close_ms(now_ms));
}

/// Resets the thread-local default hover-intent groups (tests that need a cold start).
#[inline]
pub fn reset_warm_group() {
    DEFAULT_TOOLTIP_GROUP.with(HoverIntentGroup::reset);
    DEFAULT_HOVER_CARD_GROUP.with(HoverIntentGroup::reset);
}
