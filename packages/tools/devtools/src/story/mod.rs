//! Studio Slice 5: `#[story]` evaluation, unified [`StoryFinding`] model, and pixel-exact
//! [`BreakRuler`] (`docs/design/studio.md` §6).
//!
//! One unified [`StoryFinding`] / [`BreakReport`] data structure powers canvas marks, agent JSON
//! output (`BreakReport::to_json`), and CI assertions (`BreakReport::assert_clean`).

mod audit;
mod geometry;
mod ruler;

use core::fmt;
use std::fmt::Write as _;

use nativeview_abi::NodeId;
use nativeview_engine::devtools::SourcePlace;

pub use nativeview_view::story::{
    STORY_STAGE_TEST_ID, StoryContext, StoryDirection, StoryId, StoryPlatform, StoryPointer,
    StoryPolarity, StoryRegistry, StorySpec, is_story_stage_test_id, list_stories, lookup_story,
    lookup_story_by_id, register_story, stories_in_group,
};
pub use ruler::BreakRuler;

/// Inclusive logical-pixel width range `[start_px..=end_px]` over which a finding occurs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WidthRange {
    /// Narrowest integer pixel width in this contiguous range (inclusive).
    pub start_px: u32,
    /// Widest integer pixel width in this contiguous range (inclusive).
    pub end_px: u32,
}

impl WidthRange {
    /// Creates a new inclusive width range, normalizing reversed bounds.
    #[inline]
    pub const fn new(a: u32, b: u32) -> Self {
        if a <= b {
            Self {
                start_px: a,
                end_px: b,
            }
        } else {
            Self {
                start_px: b,
                end_px: a,
            }
        }
    }

    /// Creates a single-pixel range `[px..=px]`.
    #[inline]
    pub const fn single(px: u32) -> Self {
        Self {
            start_px: px,
            end_px: px,
        }
    }

    /// Returns `true` when `px` lies within `[start_px..=end_px]`.
    #[inline]
    pub const fn contains(self, px: u32) -> bool {
        px >= self.start_px && px <= self.end_px
    }

    /// Number of integer pixel widths covered by this inclusive range.
    #[inline]
    pub const fn span_px(self) -> u32 {
        self.end_px.saturating_sub(self.start_px).saturating_add(1)
    }
}

impl fmt::Display for WidthRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.start_px == self.end_px {
            write!(f, "{}px", self.start_px)
        } else {
            write!(f, "{}..={}px", self.start_px, self.end_px)
        }
    }
}

/// Severity of a unified [`StoryFinding`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FindingSeverity {
    /// Blocking defect (overlap, clipping, missing accessible name, severe contrast failure).
    Error,
    /// Advisory/ergonomic defect (line-wrap jump, small target, heading skip, theme bypass).
    Warning,
}

impl FindingSeverity {
    /// Lowercase wire/JSON label.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// Classification of one unified [`StoryFinding`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FindingKind {
    /// Text node height / line count jumped relative to its wider baseline.
    LineWrapJump,
    /// Two non-positioned sibling boxes overlap beyond epsilon (`> 0.5px`).
    SiblingOverlap,
    /// A node extends past a clipping (`overflow: hidden/clip`) ancestor or the viewport width.
    ContentClipping,
    /// An interactive node's hit box shrank below the minimum target size for the active pointer.
    TouchTargetTooSmall,
    /// Text contrast ratio is below WCAG 2.x AA minimum against its effective background.
    LowContrast,
    /// Interactive or media node lacks an accessible label or visible text.
    MissingA11yName,
    /// Heading hierarchy skipped a level (e.g. `h1` -> `h3`).
    HeadingSkip,
    /// Focusable node sits inside an `aria-hidden` subtree.
    HiddenFocusable,
    /// Two or more live nodes share the same `test_id`.
    DuplicateTestId,
    /// Explicit color value bypasses the active theme's semantic tokens.
    ThemeBypass,
}

impl FindingKind {
    /// Stable machine-readable diagnostic code.
    #[inline]
    pub const fn code(self) -> &'static str {
        match self {
            Self::LineWrapJump => "LINE_WRAP_JUMP",
            Self::SiblingOverlap => "SIBLING_OVERLAP",
            Self::ContentClipping => "CONTENT_CLIPPING",
            Self::TouchTargetTooSmall => "TOUCH_TARGET_TOO_SMALL",
            Self::LowContrast => "LOW_CONTRAST",
            Self::MissingA11yName => "MISSING_A11Y_NAME",
            Self::HeadingSkip => "HEADING_SKIP",
            Self::HiddenFocusable => "HIDDEN_FOCUSABLE",
            Self::DuplicateTestId => "DUPLICATE_TEST_ID",
            Self::ThemeBypass => "THEME_BYPASS",
        }
    }

    /// The kind of an issue the accessibility audit reports, if a story reports it as well.
    pub(crate) fn of_a11y_issue(code: &str) -> Option<Self> {
        if code == "MISSING_NAME" {
            return Some(Self::MissingA11yName);
        }
        [Self::LowContrast, Self::HeadingSkip, Self::HiddenFocusable, Self::DuplicateTestId]
            .into_iter()
            .find(|kind| kind.code() == code)
    }

    /// Returns `true` for geometric layout findings produced directly by the width sweep.
    #[inline]
    pub const fn is_geometry(self) -> bool {
        matches!(
            self,
            Self::LineWrapJump
                | Self::SiblingOverlap
                | Self::ContentClipping
                | Self::TouchTargetTooSmall
        )
    }
}

/// One unified story finding shared across Studio canvas marks, agent JSON output, and CI gates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryFinding {
    /// Finding category.
    pub kind: FindingKind,
    /// Severity level.
    pub severity: FindingSeverity,
    /// Exact contiguous integer width range `[start_px..=end_px]` where this finding occurs.
    pub widths: WidthRange,
    /// Primary offending `NodeId`.
    pub node_id: NodeId,
    /// Secondary node involved (e.g. overlapping sibling or clipping ancestor), if any.
    pub related_node_id: Option<NodeId>,
    /// Optional `DebugId::test_id` of the primary node.
    pub test_id: Option<String>,
    /// Source origin of the offending node when compiled with `origins`.
    pub origin: Option<SourcePlace>,
    /// Human-readable diagnostic detail.
    pub message: String,
}

/// Configuration controlling a [`BreakRuler`] integer-width sweep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BreakRulerConfig {
    /// Narrowest integer width to evaluate (inclusive).
    pub min_width: u32,
    /// Widest integer width to evaluate (inclusive); also provides the line-wrap baseline.
    pub max_width: u32,
    /// Integer pixel step between widths (default `1` — full sweep, never binary search).
    pub step_px: u32,
    /// Minimum intersection on both axes (px) required to report a sibling overlap (default `0.5`).
    pub overlap_epsilon_px: f32,
    /// Minimum protrusion (px) past a clip/viewport edge to report clipping (default `0.5`).
    pub clip_epsilon_px: f32,
    /// Minimum text height increase (px) over baseline to report a line-wrap jump (default `0.5`).
    pub wrap_epsilon_px: f32,
    /// Minimum interactive hit-target extent (px) in [`StoryPointer::Touch`] contexts (default `44.0`).
    pub min_touch_target_px: f32,
    /// Minimum interactive hit-target extent (px) in [`StoryPointer::Mouse`] contexts (default `24.0`).
    pub min_pointer_target_px: f32,
    /// Whether to run DevTools accessibility & contrast checks at each width (default `true`).
    pub check_a11y: bool,
    /// Whether to flag hardcoded colors bypassing active theme tokens (default `true`).
    pub check_theme_bypass: bool,
}

impl Default for BreakRulerConfig {
    fn default() -> Self {
        Self {
            min_width: 320,
            max_width: 1280,
            step_px: 1,
            overlap_epsilon_px: 0.5,
            clip_epsilon_px: 0.5,
            wrap_epsilon_px: 0.5,
            min_touch_target_px: 44.0,
            min_pointer_target_px: 24.0,
            check_a11y: true,
            check_theme_bypass: true,
        }
    }
}

impl BreakRulerConfig {
    /// Creates a pixel-exact (`step_px = 1`) sweep configuration over `min_width..=max_width`.
    pub fn new(min_width: u32, max_width: u32) -> Self {
        let (lo, hi) = if min_width <= max_width {
            (min_width.max(1), max_width.max(1))
        } else {
            (max_width.max(1), min_width.max(1))
        };
        Self {
            min_width: lo,
            max_width: hi,
            ..Self::default()
        }
    }

    /// Sets the integer pixel step (clamped to `>= 1`).
    #[must_use]
    pub const fn with_step(mut self, step_px: u32) -> Self {
        self.step_px = if step_px == 0 { 1 } else { step_px };
        self
    }

    /// Sets the touch-pointer minimum target size in logical points.
    #[must_use]
    pub const fn with_touch_target_min(mut self, min_px: f32) -> Self {
        self.min_touch_target_px = min_px;
        self
    }

    /// Sets the mouse/fine-pointer minimum target size in logical points.
    #[must_use]
    pub const fn with_pointer_target_min(mut self, min_px: f32) -> Self {
        self.min_pointer_target_px = min_px;
        self
    }

    /// Enables or disables accessibility/contrast auditing.
    #[must_use]
    pub const fn with_a11y(mut self, enabled: bool) -> Self {
        self.check_a11y = enabled;
        self
    }

    /// Enables or disables hardcoded theme-bypass detection.
    #[must_use]
    pub const fn with_theme_bypass(mut self, enabled: bool) -> Self {
        self.check_theme_bypass = enabled;
        self
    }

    /// Returns a sanitized copy with normalized bounds, positive step, and finite non-negative epsilons.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        if self.min_width > self.max_width {
            core::mem::swap(&mut self.min_width, &mut self.max_width);
        }
        self.min_width = self.min_width.max(1);
        self.max_width = self.max_width.max(self.min_width);
        self.step_px = self.step_px.max(1);
        let clean_eps = |v: f32, default: f32| {
            if v.is_finite() {
                v.max(0.0)
            } else {
                default
            }
        };
        self.overlap_epsilon_px = clean_eps(self.overlap_epsilon_px, 0.5);
        self.clip_epsilon_px = clean_eps(self.clip_epsilon_px, 0.5);
        self.wrap_epsilon_px = clean_eps(self.wrap_epsilon_px, 0.5);
        self.min_touch_target_px = clean_eps(self.min_touch_target_px, 44.0);
        self.min_pointer_target_px = clean_eps(self.min_pointer_target_px, 24.0);
        self
    }

    /// Returns the effective interactive target floor for `context`.
    #[inline]
    pub const fn target_min_for(&self, context: &StoryContext) -> f32 {
        match context.pointer {
            StoryPointer::Touch => self.min_touch_target_px,
            StoryPointer::Mouse => self.min_pointer_target_px,
        }
    }
}

/// Complete result of sweeping one story in one [`StoryContext`] across `min_width..=max_width`.
#[derive(Debug, Clone, PartialEq)]
pub struct BreakReport {
    /// Story display name.
    pub story_name: String,
    /// Optional deterministic [`StoryId`] (present when run from a [`StorySpec`]).
    pub story_id: Option<StoryId>,
    /// Context under which the story was evaluated.
    pub context: StoryContext,
    /// Narrowest integer width swept.
    pub min_width: u32,
    /// Widest integer width swept.
    pub max_width: u32,
    /// Step increment used (`1` for pixel-exact sweep).
    pub step_px: u32,
    /// Total number of integer widths evaluated.
    pub widths_tested: u32,
    /// Deterministic sorted list of coalesced findings.
    pub findings: Vec<StoryFinding>,
}

impl BreakReport {
    /// Returns `true` when zero findings were reported across all swept widths.
    #[inline]
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }

    /// Iterates over all error-severity findings.
    pub fn errors(&self) -> impl Iterator<Item = &StoryFinding> {
        self.findings
            .iter()
            .filter(|f| f.severity == FindingSeverity::Error)
    }

    /// Iterates over all warning-severity findings.
    pub fn warnings(&self) -> impl Iterator<Item = &StoryFinding> {
        self.findings
            .iter()
            .filter(|f| f.severity == FindingSeverity::Warning)
    }

    /// Returns all findings of a specific [`FindingKind`].
    pub fn findings_of(&self, kind: FindingKind) -> Vec<&StoryFinding> {
        self.findings.iter().filter(|f| f.kind == kind).collect()
    }

    /// Returns all findings active at exact pixel width `px`.
    pub fn findings_at_width(&self, px: u32) -> Vec<&StoryFinding> {
        self.findings
            .iter()
            .filter(|f| f.widths.contains(px))
            .collect()
    }

    /// CI assertion helper returning `Ok(())` when clean or a concise diagnostic summary when not.
    pub fn assert_clean(&self) -> Result<(), String> {
        if self.findings.is_empty() {
            return Ok(());
        }
        let mut msg = format!(
            "story `{}` ({}) failed {} break-ruler check(s) across {}..={}px:",
            self.story_name,
            self.context.name,
            self.findings.len(),
            self.min_width,
            self.max_width
        );
        for f in &self.findings {
            let _ = write!(
                msg,
                "\n  - [{}] {} @ {} node #{}: {}",
                f.severity.as_str(),
                f.kind.code(),
                f.widths,
                f.node_id.raw(),
                f.message
            );
        }
        Err(msg)
    }

    /// Serializes this report to deterministic JSON for coding agents, CLI output, and Studio IPC.
    pub fn to_json(&self) -> String {
        let ctx = self.context.sanitized();
        let mut out = String::with_capacity(256 + self.findings.len() * 160);
        out.push('{');
        push_json_str_field(&mut out, "story_name", &self.story_name, false);
        if let Some(id) = self.story_id {
            let _ = write!(out, ",\"story_id\":\"{:016x}\"", id.raw());
        } else {
            out.push_str(",\"story_id\":null");
        }
        out.push_str(",\"context\":{");
        push_json_str_field(&mut out, "name", &ctx.name, false);
        let _ = write!(out, ",\"width\":{:.2},\"height\":{:.2}", ctx.width, ctx.height);
        push_json_str_field(&mut out, "polarity", ctx.polarity.as_str(), true);
        let _ = write!(out, ",\"high_contrast\":{}", ctx.high_contrast);
        push_json_str_field(&mut out, "locale", &ctx.locale, true);
        push_json_str_field(&mut out, "direction", ctx.direction.as_str(), true);
        let _ = write!(out, ",\"font_scale\":{:.2}", ctx.font_scale);
        push_json_str_field(&mut out, "pointer", ctx.pointer.as_str(), true);
        push_json_str_field(&mut out, "platform", ctx.platform.as_str(), true);
        out.push('}');
        let _ = write!(
            out,
            ",\"min_width\":{},\"max_width\":{},\"step_px\":{},\"widths_tested\":{},\"clean\":{},\"findings\":[",
            self.min_width,
            self.max_width,
            self.step_px,
            self.widths_tested,
            self.is_clean()
        );
        for (idx, f) in self.findings.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            out.push('{');
            push_json_str_field(&mut out, "code", f.kind.code(), false);
            push_json_str_field(&mut out, "severity", f.severity.as_str(), true);
            let _ = write!(
                out,
                ",\"start_px\":{},\"end_px\":{},\"node_id\":{}",
                f.widths.start_px,
                f.widths.end_px,
                f.node_id.raw()
            );
            match f.related_node_id {
                Some(rel) => {
                    let _ = write!(out, ",\"related_node_id\":{}", rel.raw());
                }
                None => out.push_str(",\"related_node_id\":null"),
            }
            match &f.test_id {
                Some(tid) => push_json_str_field(&mut out, "test_id", tid, true),
                None => out.push_str(",\"test_id\":null"),
            }
            match &f.origin {
                Some(place) => {
                    out.push_str(",\"origin\":{");
                    push_json_str_field(&mut out, "file", &place.file, false);
                    let _ = write!(out, ",\"line\":{},\"col\":{}", place.line, place.col);
                    out.push('}');
                }
                None => out.push_str(",\"origin\":null"),
            }
            push_json_str_field(&mut out, "message", &f.message, true);
            out.push('}');
        }
        out.push_str("]}");
        out
    }
}

fn push_json_str_field(out: &mut String, key: &str, value: &str, comma: bool) {
    if comma {
        out.push(',');
    }
    out.push('"');
    push_json_escaped(out, key);
    out.push_str("\":\"");
    push_json_escaped(out, value);
    out.push('"');
}

fn push_json_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
}
