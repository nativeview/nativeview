//! Public types, contexts, focus/scroll controllers, and pure state/text helpers for standard
//! `nativeview-ui` controls (`Skeleton`, `Spinner`, `AlertDialog`, `Toggle`/`ToggleGroup`,
//! `HoldToConfirm`, `Breadcrumb`, `SkipLink`, and `LinkifiedText`).

mod action;
mod focus_scroll;
mod focus_within;
mod linkify;
mod roving_focus;

pub(crate) use action::action_button;
pub(crate) use focus_within::FocusWithin;
pub use focus_scroll::{
    FocusScrollController, FocusTargetRegistration, ReactiveFocusTargetRegistration,
    collect_tabbable_nodes_in_subtree, focus_skip_target, node_focus_identifier,
    normalize_skip_target, use_focus_and_scroll_controller,
};
pub use linkify::{
    LinkifiedKind, LinkifiedSegment, split_linkified_segments, split_linkified_segments_with_steps,
};
pub use roving_focus::{RovingFocusRequest, request_host_focus};

use nativeview_reactive::{CopyProp, provide_context, try_use_context};
use nativeview_view::{ModifierList, Prop};

#[cfg(feature = "button")]
use crate::components::inputs::actions::PressHapticProp;

/// Whether `nativeview-ui` was compiled with native `linking` capability (`nv.link` / external URL).
pub const HAS_LINKING_FEATURE: bool = cfg!(feature = "linking");

/// Returns `true` for WAI-ARIA APG link keyboard activation (`Enter` only, unmodified, non-repeat,
/// outside IME composition). `Space` is excluded so `role="link"` controls do not hijack scrolling.
#[inline]
pub fn is_link_activation_key(ev: &nativeview_abi::ValidatedEvent<'_>) -> bool {
    !ev.repeat()
        && !ev.is_composing()
        && !ev.meta()
        && !ev.ctrl()
        && !ev.alt()
        && !ev.shift()
        && ev.key() == "Enter"
}

/// Attaches a reactive `nv.link` table row when `feature = "linking"` is enabled, keeping
/// copyable `nv add` components free of internal `cfg!(feature = "linking")` gates.
pub fn link_value_modifier(href: Prop<String>, blank: Prop<bool>) -> ModifierList {
    #[cfg(feature = "linking")]
    {
        let (href_copy, blank_copy) = (href.into_copy(), blank.into_copy());
        let link_prop = Prop::Derived(Box::new(move || {
            let b = blank_copy.get();
            crate::LinkValue {
                href: href_copy.get(),
                target: if b {
                    crate::LinkTarget::Blank
                } else {
                    crate::LinkTarget::Default
                },
                rel: if b {
                    crate::LinkRel::NOOPENER | crate::LinkRel::NOREFERRER
                } else {
                    crate::LinkRel::EMPTY
                },
            }
        }));
        let mut mods = ModifierList::new();
        mods.push(nativeview_view::table_value::<crate::LinkValue, _>(
            link_prop,
        ));
        mods
    }
    #[cfg(not(feature = "linking"))]
    {
        let _ = (href, blank);
        ModifierList::new()
    }
}

/// Opens `href` through the active linking backend when `feature = "linking"` is enabled.
pub fn try_open_external_url(href: &str) -> bool {
    #[cfg(feature = "linking")]
    {
        crate::open_external_url(href)
    }
    #[cfg(not(feature = "linking"))]
    {
        let _ = href;
        false
    }
}

/// Visual shape preset for [`crate::Skeleton`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SkeletonVariant {
    /// Rectangular placeholder block (cards, thumbnails, panels).
    #[default]
    Rect,
    /// Single- or multi-line text placeholder bar.
    Text,
    /// Circular placeholder (avatars, icon badges).
    Circle,
}
nativeview_abi::impl_variant_cases!(SkeletonVariant => Rect, Text, Circle);

/// Visual diameter preset for [`crate::Spinner`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SpinnerSize {
    /// Compact inline spinner (`16px` base, Dynamic-Type scaled).
    Sm,
    /// Standard control spinner (`20px` base, Dynamic-Type scaled).
    #[default]
    Md,
    /// Prominent loading spinner (`28px` base, Dynamic-Type scaled).
    Lg,
}
nativeview_abi::impl_variant_cases!(SpinnerSize => Sm, Md, Lg);

impl SpinnerSize {
    /// Base logical diameter before Dynamic Type scaling.
    #[inline]
    pub const fn base_px(self) -> f32 {
        match self {
            Self::Sm => 16.0,
            Self::Md => 20.0,
            Self::Lg => 28.0,
        }
    }
}

/// Which action receives initial focus when [`crate::AlertDialog`] opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AlertDialogInitialFocus {
    /// Focus the cancel / safe action (recommended default for destructive alerts per WAI-ARIA APG).
    #[default]
    Cancel,
    /// Focus the confirm action (appropriate for non-destructive confirmations).
    Confirm,
}

/// Visual chrome variant for [`crate::Toggle`] and [`crate::ToggleGroup`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ToggleVariant {
    /// Subtle surface toggle that highlights when pressed.
    #[default]
    Default,
    /// Bordered outline toggle with crisp frame in both unpressed and pressed states.
    Outline,
}
nativeview_abi::impl_variant_cases!(ToggleVariant => Default, Outline);

/// Density / padding size for [`crate::Toggle`] and [`crate::ToggleGroup`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ToggleSize {
    /// Compact toggle (`min-h-8`).
    Sm,
    /// Standard toggle (`min-h-9`).
    #[default]
    Md,
    /// Large touch-friendly toggle (`min-h-11`).
    Lg,
}
nativeview_abi::impl_variant_cases!(ToggleSize => Sm, Md, Lg);

/// Reactive context provided by `ToggleGroup` so `ToggleGroupItem` inherits group `variant` and `size`.
#[derive(Clone, Copy)]
pub struct ToggleGroupContext {
    /// Inherited visual variant.
    pub variant: CopyProp<ToggleVariant>,
    /// Inherited size preset.
    pub size: CopyProp<ToggleSize>,
}

impl ToggleGroupContext {
    /// Installs this context into the current reactive scope.
    pub fn provide(variant: CopyProp<ToggleVariant>, size: CopyProp<ToggleSize>) {
        provide_context(Self { variant, size });
    }
    /// Reads the enclosing [`ToggleGroupContext`], if mounted.
    #[inline]
    pub fn try_use() -> Option<Self> {
        try_use_context::<Self>()
    }
}

/// Visual tone preset for [`crate::HoldToConfirm`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HoldToConfirmVariant {
    /// High-consequence destructive action (default for hold-to-confirm).
    #[default]
    Destructive,
    /// Primary accent action.
    Primary,
    /// Secondary neutral surface action.
    Secondary,
    /// Outlined surface action.
    Outline,
}
nativeview_abi::impl_variant_cases!(HoldToConfirmVariant => Destructive, Primary, Secondary, Outline);

/// Size preset for [`crate::HoldToConfirm`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HoldToConfirmSize {
    /// Compact hold button (`min-h-8`).
    Sm,
    /// Standard hold button (`min-h-9`).
    #[default]
    Md,
    /// Large hold button (`min-h-11`).
    Lg,
}
nativeview_abi::impl_variant_cases!(HoldToConfirmSize => Sm, Md, Lg);

/// Key that initiated a keyboard [`crate::HoldToConfirm`] gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HoldKey {
    /// Initiated by `Space` (`" "` or `code == "Space"`).
    Space,
    /// Initiated by `Enter` (`"Enter"` or `code == "Enter" | "NumpadEnter"`).
    Enter,
}

impl HoldKey {
    /// Parses a `KeyDown` / `KeyUp` `(key, code)` pair regardless of active modifier keys.
    #[inline]
    pub fn from_key_code(key: &str, code: &str) -> Option<Self> {
        if key == " " || key == "Spacebar" || code == "Space" {
            Some(Self::Space)
        } else if key == "Enter" || code == "Enter" || code == "NumpadEnter" {
            Some(Self::Enter)
        } else {
            None
        }
    }
}

/// Input modality and contact/key identity that initiated an active [`crate::HoldToConfirm`] gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HoldSource {
    /// Initiated via primary pointer press with its `pointer_id`.
    Pointer(u32),
    /// Initiated via `Space` or `Enter` key hold.
    Keyboard(HoldKey),
}

/// Result of releasing the active pointer or key on [`HoldToConfirmState::finish_or_cancel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HoldReleaseOutcome {
    /// Elapsed time reached `duration_ms` right on release; fire confirmation (rearms to `Idle`).
    Completed,
    /// Released before `duration_ms`; hold cancelled and reset to `Idle`.
    Cancelled,
    /// Hold was already `Confirmed` by timer/repeat; matching release rearmed back to `Idle`.
    Rearmed,
    /// Release did not match the initiating gesture owner.
    Ignored,
}

/// Attaches the optional declarative haptic modifier for [`crate::HoldToConfirm`] when
/// `feature = "haptics"` is enabled, keeping `hold_to_confirm.rs` free of internal cfg gates.
#[cfg(feature = "button")]
pub fn hold_to_confirm_haptic_mod(haptic: CopyProp<Option<PressHapticProp>>) -> ModifierList {
    #[cfg(feature = "haptics")]
    {
        let mut mods = ModifierList::new();
        if let Some(m) = nativeview_haptics::opt_press_haptic_modifier(haptic) {
            mods.push(m);
        }
        mods
    }
    #[cfg(not(feature = "haptics"))]
    {
        let _ = haptic;
        ModifierList::new()
    }
}

/// Lifecycle phase of [`HoldToConfirmState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HoldPhase {
    /// Resting idle state (`progress == 0.0`).
    #[default]
    Idle,
    /// Actively holding toward confirmation threshold.
    Holding(HoldSource),
    /// Threshold reached while the initiating source is still held down.
    Confirmed,
}

/// Deterministic, clock-injected state machine for [`crate::HoldToConfirm`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoldToConfirmState {
    phase: HoldPhase,
    owner: Option<HoldSource>,
    started_ms: f64,
    progress: f32,
    announced_bucket: u8,
}

impl Default for HoldToConfirmState {
    fn default() -> Self {
        Self::new()
    }
}

impl HoldToConfirmState {
    /// Minimum safe hold duration in milliseconds.
    pub const MIN_DURATION_MS: u32 = 100;

    /// Creates a new idle hold state.
    #[inline]
    pub const fn new() -> Self {
        Self {
            phase: HoldPhase::Idle,
            owner: None,
            started_ms: 0.0,
            progress: 0.0,
            announced_bucket: 0,
        }
    }
    /// Current lifecycle phase.
    #[inline]
    pub const fn phase(&self) -> HoldPhase {
        self.phase
    }
    /// Initiating gesture owner across both `Holding` and un-released `Confirmed` phases.
    #[inline]
    pub const fn owner(&self) -> Option<HoldSource> {
        self.owner
    }
    /// Normalized progress in `0.0..=1.0`.
    #[inline]
    pub const fn progress(&self) -> f32 {
        self.progress
    }
    /// Current 25%-step announcement bucket (`0`, `25`, `50`, `75`, `100`) for throttled live regions.
    #[inline]
    pub const fn announced_bucket(&self) -> u8 {
        self.announced_bucket
    }
    /// Returns the active [`HoldSource`] when in [`HoldPhase::Holding`].
    #[inline]
    pub const fn active_source(&self) -> Option<HoldSource> {
        match self.phase {
            HoldPhase::Holding(src) => Some(src),
            _ => None,
        }
    }

    /// Begins a hold from `source` at `now_ms`. Rejects until the prior gesture returns to `Idle`.
    pub fn start(&mut self, now_ms: f64, source: HoldSource) -> bool {
        if self.phase != HoldPhase::Idle {
            return false;
        }
        self.phase = HoldPhase::Holding(source);
        self.owner = Some(source);
        self.started_ms = if now_ms.is_finite() { now_ms } else { 0.0 };
        self.progress = 0.0;
        self.announced_bucket = 0;
        true
    }

    /// Advances progress at `now_ms` against `duration_ms`. Returns `true` on completion.
    pub fn tick(&mut self, now_ms: f64, duration_ms: u32) -> bool {
        if !matches!(self.phase, HoldPhase::Holding(_)) {
            return false;
        }
        let dur = f64::from(duration_ms.max(Self::MIN_DURATION_MS));
        let elapsed = if now_ms.is_finite() {
            (now_ms - self.started_ms).max(0.0)
        } else {
            0.0
        };
        let next = (elapsed / dur).clamp(0.0, 1.0) as f32;
        self.progress = next;
        self.announced_bucket = if next >= 1.0 {
            100
        } else if next >= 0.75 {
            75
        } else if next >= 0.50 {
            50
        } else if next >= 0.25 {
            25
        } else {
            0
        };
        if next >= 1.0 {
            self.phase = HoldPhase::Confirmed;
            self.progress = 1.0;
            true
        } else {
            false
        }
    }

    /// Evaluates release of `source` at `now_ms`. Both timer-first and release-first completion
    /// end in `Idle` after one matching release; foreign sources are always ignored.
    pub fn finish_or_cancel(
        &mut self,
        source: HoldSource,
        now_ms: f64,
        duration_ms: u32,
    ) -> HoldReleaseOutcome {
        match self.phase {
            HoldPhase::Holding(active) if active == source => {
                let done = self.tick(now_ms, duration_ms);
                self.reset();
                if done {
                    HoldReleaseOutcome::Completed
                } else {
                    HoldReleaseOutcome::Cancelled
                }
            }
            HoldPhase::Confirmed if self.owner == Some(source) => {
                self.reset();
                HoldReleaseOutcome::Rearmed
            }
            _ => HoldReleaseOutcome::Ignored,
        }
    }

    /// Handles an involuntary interruption (`PointerCancel`, `LostPointerCapture`) for `source`.
    ///
    /// - If `Holding(source)`: resets to `Idle` and returns `true` (caller emits `on_cancel`).
    /// - If `Confirmed` owned by `source`: silently resets to `Idle` and returns `false` so the
    ///   control never gets wedged in `Confirmed` after a lost capture or cancel.
    /// - Foreign sources are ignored and return `false`.
    pub fn interrupt_source(&mut self, source: HoldSource) -> bool {
        match self.phase {
            HoldPhase::Holding(active) if active == source => {
                self.reset();
                true
            }
            HoldPhase::Confirmed if self.owner == Some(source) => {
                self.reset();
                false
            }
            _ => false,
        }
    }

    /// Handles a whole-control interruption (e.g. blur/modality loss): cancels `Holding` (returning
    /// `true`), silently resets `Confirmed` back to `Idle` (returning `false`), or no-ops on `Idle`.
    pub fn interrupt_any(&mut self) -> bool {
        match self.phase {
            HoldPhase::Holding(_) => {
                self.reset();
                true
            }
            HoldPhase::Confirmed => {
                self.reset();
                false
            }
            HoldPhase::Idle => false,
        }
    }

    /// Cancels an active hold before threshold. Returns `true` if a hold was active and cancelled.
    pub fn cancel(&mut self) -> bool {
        if !matches!(self.phase, HoldPhase::Holding(_)) {
            return false;
        }
        self.reset();
        true
    }

    /// Resets any state (`Holding` or `Confirmed`) back to `Idle`.
    pub fn reset(&mut self) {
        self.phase = HoldPhase::Idle;
        self.owner = None;
        self.progress = 0.0;
        self.announced_bucket = 0;
    }
}

/// One crumb entry in [`crate::Breadcrumb`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BreadcrumbItem {
    /// Visible crumb label.
    pub label: String,
    /// Optional hyperlink destination (`href`).
    pub href: Option<String>,
    /// Optional stable item identifier.
    pub id: Option<String>,
    /// Whether this crumb is disabled (non-interactive).
    pub disabled: bool,
}

impl BreadcrumbItem {
    /// Creates an enabled breadcrumb entry with `label`.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            href: None,
            id: None,
            disabled: false,
        }
    }
    /// Attaches a link destination (`href`).
    pub fn href(mut self, href: impl Into<String>) -> Self {
        self.href = Some(href.into());
        self
    }
    /// Attaches a stable identifier.
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }
    /// Marks this crumb disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// One rendered slot in a collapsed or expanded [`crate::Breadcrumb`] trail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BreadcrumbEntry {
    /// Visible item at the given original 0-based index.
    Item(usize),
    /// Collapsed middle range containing `hidden_count` items.
    Ellipsis(usize),
}

/// Computes visible breadcrumb entries given `total` items, optional `max_items` (>= 3), and `expanded`.
pub fn breadcrumb_visible_entries(
    total: usize,
    max_items: Option<usize>,
    expanded: bool,
) -> Vec<BreadcrumbEntry> {
    if total == 0 {
        return Vec::new();
    }
    let Some(limit) = max_items else {
        return (0..total).map(BreadcrumbEntry::Item).collect();
    };
    if expanded || limit < 3 || total <= limit {
        return (0..total).map(BreadcrumbEntry::Item).collect();
    }
    let tail_start = total.saturating_sub(limit.saturating_sub(2).max(1));
    let hidden = tail_start.saturating_sub(1);
    let mut out = Vec::with_capacity(limit);
    out.push(BreadcrumbEntry::Item(0));
    if hidden > 0 {
        out.push(BreadcrumbEntry::Ellipsis(hidden));
    }
    for idx in tail_start..total {
        out.push(BreadcrumbEntry::Item(idx));
    }
    out
}
