//! Slice 3 wire types for Reactivity causality, Accessibility audit, and Animation/Frame Timeline.

use nativeview_abi::NodeId;
use serde::{Deserialize, Serialize};

use crate::LayoutRect;

/// Zero-cost `#[repr(transparent)]` reactive flush duration in microseconds (`#[serde(transparent)]`).
#[repr(transparent)]
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct FlushDurationUs(pub u32);

impl FlushDurationUs {
    /// Zero microseconds (`0`).
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u32` microsecond duration.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl From<u32> for FlushDurationUs {
    #[inline(always)]
    fn from(v: u32) -> Self {
        Self(v)
    }
}

impl core::fmt::Display for FlushDurationUs {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Zero-cost `#[repr(transparent)]` elapsed timeline position in milliseconds (`#[serde(transparent)]`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TimelineMs(pub f64);

impl TimelineMs {
    /// Zero milliseconds (`0.0`).
    pub const ZERO: Self = Self(0.0);

    /// Returns the raw `f64` milliseconds value.
    #[inline(always)]
    pub const fn raw(self) -> f64 {
        self.0
    }
}

impl From<f64> for TimelineMs {
    #[inline(always)]
    fn from(v: f64) -> Self {
        Self(v)
    }
}

impl core::fmt::Display for TimelineMs {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Zero-cost `#[repr(transparent)]` single-frame scrub step in milliseconds (`#[serde(transparent)]`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StepMs(pub f32);

impl StepMs {
    /// Zero milliseconds (`0.0`).
    pub const ZERO: Self = Self(0.0);

    /// Returns the raw `f32` milliseconds value.
    #[inline(always)]
    pub const fn raw(self) -> f32 {
        self.0
    }
}

impl From<f32> for StepMs {
    #[inline(always)]
    fn from(v: f32) -> Self {
        Self(v)
    }
}

impl core::fmt::Display for StepMs {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Wire reference to a reactive dependency (`kind`: `0=Signal, 1=LocalSignal, 2=Trigger, 3=Memo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReactiveDepRefWire {
    /// Dependency kind discriminant (`0=Signal, 1=LocalSignal, 2=Trigger, 3=Memo`).
    pub kind: u8,
    /// Dense slot index within its runtime table.
    pub index: u32,
}

impl ReactiveDepRefWire {
    /// Concise display label (e.g. `"Signal #0"`, `"Local #3"`, `"Memo #1"`).
    pub fn display_label(self) -> String {
        let prefix = match self.kind {
            0 => "Signal",
            1 => "Local",
            2 => "Trigger",
            3 => "Memo",
            _ => "Dep",
        };
        format!("{prefix} #{}", self.index)
    }
}

/// Wire reference to a reactive observer (`Memo` or `Effect`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReactiveSubRefWire {
    /// `true` for a subscriber `Memo`, `false` for an `Effect`.
    pub is_memo: bool,
    /// Dense slot index.
    pub index: u32,
}

/// Wire snapshot of one live signal/trigger source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactiveSignalWire {
    /// Signal kind discriminant (`0=Signal, 1=LocalSignal, 2=Trigger`).
    pub kind: u8,
    /// Dense slot index.
    pub index: u32,
    /// Monotonic write version counter.
    pub version: u64,
    /// Owning scope index.
    pub owner_scope: u32,
    /// Direct subscribers (`Memo`s and `Effect`s).
    pub subscribers: Vec<ReactiveSubRefWire>,
}

/// Wire snapshot of one live Push-Pull `Memo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactiveMemoWire {
    /// Dense memo slot index.
    pub index: u32,
    /// Evaluation state (`0=Clean, 1=Check, 2=Dirty, 3=Evaluating`).
    pub state: u8,
    /// Monotonic value-change version counter.
    pub version: u64,
    /// Owning scope index.
    pub owner_scope: u32,
    /// Upstream dependencies.
    pub deps: Vec<ReactiveDepRefWire>,
    /// Downstream subscribers.
    pub subscribers: Vec<ReactiveSubRefWire>,
}

/// Wire snapshot of one live `Effect` and its optional bound target `NodeId`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactiveEffectWire {
    /// Dense effect slot index.
    pub index: u32,
    /// Owning scope index.
    pub owner_scope: u32,
    /// Scope nesting depth.
    pub scope_depth: u32,
    /// Whether this effect is currently dirty.
    pub dirty: bool,
    /// Cumulative execution count.
    pub run_count: u32,
    /// Optional target `NodeId` raw value mutated by this effect.
    pub target_node: Option<u32>,
    /// Upstream dependencies read during last execution.
    pub deps: Vec<ReactiveDepRefWire>,
}

/// Wire snapshot of one recorded reactive flush in the recomposition timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlushTraceWire {
    /// Monotonic 1-based flush sequence number.
    pub seq: u64,
    /// Synchronous wave passes executed.
    pub passes: u16,
    /// Total effect runs in this flush.
    pub effects_run: u32,
    /// True if something started over more than `MAX_FLUSH_ROUNDS` times and was stopped.
    pub cycle_detected: bool,
    /// Wall-clock duration in microseconds (`0` on `wasm32`).
    pub duration_us: FlushDurationUs,
    /// Signal/trigger writes that initiated this flush.
    pub triggered_by: Vec<ReactiveDepRefWire>,
    /// Effect indices executed during this flush.
    pub ran_effects: Vec<u32>,
}

/// Complete live reactivity causality graph (`Signal -> Memo -> Effect -> Node`) and flush history.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactiveGraphWire {
    /// Live signal/trigger sources.
    pub signals: Vec<ReactiveSignalWire>,
    /// Live memos.
    pub memos: Vec<ReactiveMemoWire>,
    /// Live effects.
    pub effects: Vec<ReactiveEffectWire>,
    /// Recent flush timeline entries (oldest to newest).
    pub flushes: Vec<FlushTraceWire>,
    /// Cumulative flush count observed by the runtime.
    pub total_flushes: u64,
}

/// Severity of an automated accessibility audit finding.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, nativeview_abi::ReprEnum,
)]
#[repr(u8)]
pub enum A11ySeverity {
    /// WCAG conformance violation (e.g. missing accessible name on control, hidden focusable).
    Error = 1,
    /// Accessibility/ergonomics warning (e.g. small touch target, heading level skip).
    Warning = 2,
}

impl A11ySeverity {
    /// Concise display label (`"ERROR"` or `"WARN"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warning => "WARN",
        }
    }
}

/// One live accessibility audit issue pinned to a `NodeId`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct A11yIssueWire {
    /// Target `NodeId`.
    pub node_id: NodeId,
    /// Finding severity (`Error` or `Warning`).
    pub severity: A11ySeverity,
    /// Stable rule code (e.g. `"MISSING_NAME"`, `"LOW_CONTRAST"`, `"SMALL_TOUCH_TARGET"`).
    pub code: String,
    /// Human-readable diagnostic message with measured values.
    pub message: String,
}

/// Semantic Accessibility tree node projection for DevTools inspection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct A11yNodeWire {
    /// Semantic target `NodeId`.
    pub node_id: NodeId,
    /// Semantic tree depth (`0` for root).
    pub depth: u16,
    /// Effective WAI-ARIA role string (explicit or inferred from realizing table).
    pub role: String,
    /// Computed accessible name (`aria-label` or descendant text).
    pub name: String,
    /// Whether this node can receive keyboard focus.
    pub focusable: bool,
    /// Whether this node is disabled.
    pub disabled: bool,
    /// Optional heading level (`1..=6`).
    pub level: Option<u8>,
    /// Compact state tags (e.g. `["checked", "expanded", "invalid"]`).
    pub states: Vec<String>,
    /// Laid-out border box in logical coordinates, if available.
    pub rect: Option<LayoutRect>,
}

/// Complete live Accessibility tree projection + WCAG audit findings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct A11yAuditSnapshot {
    /// Semantic accessibility tree nodes (excluding `aria-hidden` subtrees).
    pub nodes: Vec<A11yNodeWire>,
    /// Automated WCAG / A11y findings.
    pub issues: Vec<A11yIssueWire>,
    /// Number of `A11ySeverity::Error` findings.
    pub error_count: u32,
    /// Number of `A11ySeverity::Warning` findings.
    pub warning_count: u32,
}

/// Host animation/frame clock control state (`Pause`, slow-motion `time_scale`, and step scrub).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TimeControlState {
    /// `true` when animation playback is paused for inspection/scrubbing.
    pub paused: bool,
    /// Playback speed multiplier (`0.1`, `0.25`, `0.5`, `1.0`, `2.0`).
    pub time_scale: f32,
    /// Cumulative scrubbed/elapsed timeline position in milliseconds.
    pub elapsed_ms: TimelineMs,
}

impl Default for TimeControlState {
    fn default() -> Self {
        Self {
            paused: false,
            time_scale: 1.0,
            elapsed_ms: TimelineMs::ZERO,
        }
    }
}

/// Active animation/transition entry shown in the Timeline scrubber.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveAnimationInfo {
    /// Target `NodeId` (`NodeId::NULL` for named/detached motion tracks).
    pub node_id: NodeId,
    /// Human-readable track/property label (e.g. `"opacity"`, `"spring:card_y"`).
    pub label: String,
    /// Normalized progress in `0.0..=1.0`.
    pub progress: f32,
    /// Current animated scalar value.
    pub current_value: f32,
    /// Target scalar value.
    pub target_value: f32,
    /// `true` if the animation has settled.
    pub settled: bool,
}

/// Combined Animation & Reactive Recomposition Timeline snapshot.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TimelineSnapshot {
    /// Current animation/frame clock state.
    pub time_control: TimeControlState,
    /// Active animations/transitions reported by the host.
    pub animations: Vec<ActiveAnimationInfo>,
    /// Recent reactive recomposition flush entries.
    pub flushes: Vec<FlushTraceWire>,
}
