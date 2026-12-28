//! Shared hover-intent group coordinator ([`HoverIntentGroup`]): tracks the active open peer
//! and warm-window timestamp across sibling triggers so moving between neighboring icons in a
//! toolbar dismisses the previous tooltip and opens the next one immediately (`0ms`, no entrance
//! animation).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{
    Callback, ScopeId, provide_context, provide_context_in_scope, try_use_context,
};

use super::state::{
    FOCUS_RETURN_SUPPRESS_MS, HoverGroupState, HoverIntentKind, WARM_GROUP_WINDOW_MS,
    WarmGroupSnapshot,
};
use crate::positioning::Rect;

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
    /// Most recent active trigger geometry (for warm-group shared-geometry morphing).
    last_trigger_rect: Option<Rect>,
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

    /// Claims active ownership for `member_id`, returns the previous sibling's trigger rect (if
    /// switching peers within the warm window) for smooth shared-geometry morphing, and immediately
    /// closes any other active peer in the same group (dropping the borrow before invoking it).
    pub fn activate_with_rect(
        &self,
        member_id: u64,
        trigger_rect: Option<Rect>,
        on_peer_close: Callback<()>,
    ) -> Option<Rect> {
        let (prev_close, prev_rect) = {
            let mut rt = self.runtime.borrow_mut();
            let prev_rect = rt.last_trigger_rect;
            let prev_id = rt.state.activate(member_id);
            let prev_cb = if prev_id.is_some() {
                rt.active_close.take()
            } else {
                None
            };
            rt.active_close = Some(on_peer_close);
            if trigger_rect.is_some() {
                rt.last_trigger_rect = trigger_rect;
            }
            (prev_cb, prev_rect)
        };
        if let Some(close_cb) = prev_close {
            let _ = close_cb.try_call(());
        }
        prev_rect
    }

    /// Claims active ownership for `member_id` and immediately closes any other active peer in
    /// the same group (dropping the borrow before invoking the peer's close callback).
    pub fn activate(&self, member_id: u64, on_peer_close: Callback<()>) {
        let _ = self.activate_with_rect(member_id, None, on_peer_close);
    }

    /// Updates the stored active trigger geometry while `member_id` is open.
    #[inline]
    pub fn update_active_rect(&self, member_id: u64, rect: Rect) {
        let mut rt = self.runtime.borrow_mut();
        if rt.state.active_member() == Some(member_id) {
            rt.last_trigger_rect = Some(rect);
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
            rt.last_trigger_rect = None;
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
        rt.last_trigger_rect = None;
        rt.state.reset();
    }

    #[inline]
    fn matches_kind(&self, kind: HoverIntentKind) -> bool {
        self.kind.is_none_or(|k| k == kind)
    }
}

#[derive(Clone, Default)]
struct FocusReturnSuppression {
    until_ms: f64,
    /// Expected target ID receiving programmatic focus restoration (`None` only for explicit
    /// manual legacy calls; overlay/focus-trap paths always bind a concrete target ID).
    target_id: Option<String>,
}

#[derive(Clone, Default)]
struct SurfaceFocusSuppression {
    slot: Rc<RefCell<Option<FocusReturnSuppression>>>,
}

thread_local! {
    static NEXT_MEMBER_ID: Cell<u64> = const { Cell::new(1) };
    static FALLBACK_SUPPRESSION: RefCell<Option<FocusReturnSuppression>> = const { RefCell::new(None) };
    static DEFAULT_TOOLTIP_GROUP: HoverIntentGroup = HoverIntentGroup::for_kind(
        HoverIntentKind::Tooltip,
        HoverIntentGroupConfig::new(),
    );
    static DEFAULT_HOVER_CARD_GROUP: HoverIntentGroup = HoverIntentGroup::for_kind(
        HoverIntentKind::HoverCard,
        HoverIntentGroupConfig::new(),
    );
}

/// Ensures the active reactive surface owns an isolated `ScopeId::ROOT` focus-return suppression
/// slot so concurrent surfaces on the same thread never interfere.
#[inline]
pub fn ensure_surface_focus_suppression() {
    if try_use_context::<SurfaceFocusSuppression>().is_none() {
        provide_context_in_scope(ScopeId::ROOT, SurfaceFocusSuppression::default());
    }
}

fn with_active_suppression<R>(f: impl FnOnce(&mut Option<FocusReturnSuppression>) -> R) -> R {
    if let Some(surface) = try_use_context::<SurfaceFocusSuppression>() {
        let mut guard = surface.slot.borrow_mut();
        f(&mut guard)
    } else {
        FALLBACK_SUPPRESSION.with(|c| {
            let mut guard = c.borrow_mut();
            f(&mut guard)
        })
    }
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

/// Suppresses one focus-return tooltip open until `now_ms + FOCUS_RETURN_SUPPRESS_MS`,
/// scoped to the active reactive surface (runtime) and `target_id`.
#[inline]
pub fn suppress_focus_return_for(now_ms: f64, target_id: Option<String>) {
    if now_ms.is_finite() {
        with_active_suppression(|slot| {
            *slot = Some(FocusReturnSuppression {
                until_ms: now_ms + FOCUS_RETURN_SUPPRESS_MS,
                target_id: target_id.filter(|s| !s.is_empty()),
            });
        });
    }
}

/// Suppresses one focus-return tooltip open until `now_ms + FOCUS_RETURN_SUPPRESS_MS`.
#[inline]
pub fn suppress_focus_return_ms(now_ms: f64) {
    suppress_focus_return_for(now_ms, None);
}

/// Suppresses one focus-return tooltip open for [`FOCUS_RETURN_SUPPRESS_MS`] using the active
/// timer clock.
#[inline]
pub fn suppress_focus_return() {
    suppress_focus_return_ms(nativeview_timer::now_ms());
}

/// Consumes a matching one-shot focus-return suppression on the active surface if any candidate ID
/// in `candidates` matches the armed target (or if explicitly armed untargeted). Unrelated targets
/// never consume another trigger's suppression.
#[inline]
pub fn consume_focus_return_suppression_any(now_ms: f64, candidates: &[&str]) -> bool {
    with_active_suppression(|slot| {
        let Some(ref active) = *slot else {
            return false;
        };
        if !now_ms.is_finite() || now_ms > active.until_ms {
            *slot = None;
            return false;
        }
        if let Some(ref expected) = active.target_id
            && !candidates.iter().any(|c| *c == expected.as_str())
        {
            return false;
        }
        *slot = None;
        true
    })
}

/// Consumes a matching one-shot focus-return suppression if active at `now_ms` (and matching
/// `target_id` when scoped). Returns `true` if this focus event should be suppressed; unrelated
/// targets never consume another trigger's scoped suppression, and subsequent user keyboard
/// navigation (`Tab`) is never blocked once consumed.
#[inline]
pub fn consume_focus_return_suppression_at(now_ms: f64, target_id: Option<&str>) -> bool {
    match target_id {
        Some(id) => consume_focus_return_suppression_any(now_ms, &[id]),
        None => consume_focus_return_suppression_any(now_ms, &[]),
    }
}

/// Returns `true` when focus arriving at `now_ms` falls inside an active focus-return suppression
/// window on the active surface (non-consuming diagnostic read).
#[inline]
pub fn is_focus_return_suppressed_at(now_ms: f64) -> bool {
    with_active_suppression(|slot| match *slot {
        Some(ref active) if now_ms.is_finite() && now_ms <= active.until_ms => true,
        Some(_) => {
            *slot = None;
            false
        }
        None => false,
    })
}

/// Clears any active focus-return suppression window on the active surface.
#[inline]
pub fn clear_focus_return_suppression() {
    with_active_suppression(|slot| *slot = None);
    FALLBACK_SUPPRESSION.with(|c| *c.borrow_mut() = None);
}

/// Resets the thread-local default hover-intent groups (tests that need a cold start).
#[inline]
pub fn reset_warm_group() {
    clear_focus_return_suppression();
    DEFAULT_TOOLTIP_GROUP.with(HoverIntentGroup::reset);
    DEFAULT_HOVER_CARD_GROUP.with(HoverIntentGroup::reset);
}
