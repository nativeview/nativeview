//! First-class, zero-serialization interactive pseudo-state styling (`:hover`, `:focus`,
//! `:focus-visible`, `:active`, `:disabled`), [`CursorKind`], and deterministic cascade resolution.

use nativeview_abi::define_bitflags;
use nativeview_store::{RowPatch, RowPatchView};

use crate::tables::StateRulesView;

const STACK_RULE_CAP: usize = 16;

define_bitflags! {
    /// Compact 1-byte interactive pseudo-state bitflags with built-in deterministic cascade priority:
    /// `Hover (bit 0) < Focus (bit 1) < FocusVisible (bit 2) < Active (bit 3) < DragOver (bit 4) < Disabled (bit 5)`.
    ///
    /// Because bit positions ascend strictly in cascade order, `self.cascade_order()` places every
    /// single state in exact priority order (`Hover < Focus < FocusVisible < Active < DragOver < Disabled`) and
    /// places any compound selector (e.g. `HOVER | FOCUS_VISIBLE`) strictly above every constituent
    /// subset while remaining below higher-priority tiers (`ACTIVE`, `DRAG_OVER`, `DISABLED`).
    #[derive(Default)]
    pub struct InteractionState(u8) {
        /// Pointer is hovering over the node (`:hover`).
        const HOVER = 1 << 0;
        /// Node holds keyboard/accessibility focus (`:focus`).
        const FOCUS = 1 << 1;
        /// Node holds visible focus ring (`:focus-visible`).
        const FOCUS_VISIBLE = 1 << 2;
        /// Primary pointer or activation key is pressed (`:active`).
        const ACTIVE = 1 << 3;
        /// Active drag session is hovering over this drop target (`:drag-over`).
        const DRAG_OVER = 1 << 4;
        /// Node or an ancestor is disabled (`:disabled`).
        const DISABLED = 1 << 5;
    }
}

impl InteractionState {
    /// Returns `true` when a rule guarded by `self` matches `current`:
    /// requires a non-empty rule mask and `(current & self) == self`.
    #[inline]
    pub const fn matches(self, current: Self) -> bool {
        !self.is_empty() && current.contains(self)
    }

    /// Deterministic cascade sort key (`Hover < Focus < FocusVisible < Active < DragOver < Disabled`,
    /// with compound combinations strictly after every constituent subset).
    #[inline]
    pub const fn cascade_order(self) -> u8 {
        self.bits()
    }

    /// Returns the 0..=5 cascade tier index (`0=Hover`, `1=Focus`, `2=FocusVisible`,
    /// `3=Active`, `4=DragOver`, `5=Disabled`), or `None` for [`Self::NONE`].
    #[inline]
    pub const fn cascade_tier(self) -> Option<usize> {
        if self.is_empty() {
            None
        } else if self.intersects(Self::DISABLED) {
            Some(5)
        } else if self.intersects(Self::DRAG_OVER) {
            Some(4)
        } else if self.intersects(Self::ACTIVE) {
            Some(3)
        } else if self.intersects(Self::FOCUS_VISIBLE) {
            Some(2)
        } else if self.intersects(Self::FOCUS) {
            Some(1)
        } else {
            Some(0)
        }
    }
}

/// Strictly typed cross-platform pointer cursor icon (`#[repr(u8)]`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, nativeview_store::WordEnum)]
pub enum CursorKind {
    /// Host determines cursor automatically based on element role (`auto`).
    #[default]
    Auto = 0,
    /// Platform default arrow pointer (`default`).
    Default = 1,
    /// Interactive hand/link pointer (`pointer`).
    Pointer = 2,
    /// Text selection I-beam (`text`).
    Text = 3,
    /// Open hand indicating draggable surface (`grab`).
    Grab = 4,
    /// Closed hand during active drag (`grabbing`).
    Grabbing = 5,
    /// Prohibited action indicator (`not-allowed`).
    NotAllowed = 6,
    /// Horizontal column resize indicator (`col-resize`).
    ColResize = 7,
    /// Vertical row resize indicator (`row-resize`).
    RowResize = 8,
    /// Four-way move/pan indicator (`move`).
    Move = 9,
    /// Precision crosshair (`crosshair`).
    Crosshair = 10,
    /// Background activity arrow+spinner (`progress`).
    Progress = 11,
    /// Blocking busy spinner (`wait`).
    Wait = 12,
    /// Drag-and-drop copy indicator (`copy`).
    Copy = 13,
    /// Drag-and-drop alias/shortcut indicator (`alias`).
    Alias = 14,
}

impl CursorKind {

    /// Parses a CSS `cursor` keyword into [`CursorKind`] with zero allocations.
    pub fn parse_css(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("auto") {
            Some(Self::Auto)
        } else if s.eq_ignore_ascii_case("default") {
            Some(Self::Default)
        } else if s.eq_ignore_ascii_case("pointer") {
            Some(Self::Pointer)
        } else if s.eq_ignore_ascii_case("text") {
            Some(Self::Text)
        } else if s.eq_ignore_ascii_case("grab") {
            Some(Self::Grab)
        } else if s.eq_ignore_ascii_case("grabbing") {
            Some(Self::Grabbing)
        } else if s.eq_ignore_ascii_case("not-allowed") {
            Some(Self::NotAllowed)
        } else if s.eq_ignore_ascii_case("col-resize") {
            Some(Self::ColResize)
        } else if s.eq_ignore_ascii_case("row-resize") {
            Some(Self::RowResize)
        } else if s.eq_ignore_ascii_case("move") {
            Some(Self::Move)
        } else if s.eq_ignore_ascii_case("crosshair") {
            Some(Self::Crosshair)
        } else if s.eq_ignore_ascii_case("progress") {
            Some(Self::Progress)
        } else if s.eq_ignore_ascii_case("wait") {
            Some(Self::Wait)
        } else if s.eq_ignore_ascii_case("copy") {
            Some(Self::Copy)
        } else if s.eq_ignore_ascii_case("alias") {
            Some(Self::Alias)
        } else {
            None
        }
    }
}

/// Input modality that produced the current focus, driving `:focus` vs `:focus-visible`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum FocusModality {
    /// Focus moved via mouse, touch, or pen click/tap.
    #[default]
    Pointer = 0,
    /// Focus moved via keyboard navigation (`Tab`, arrows, shortcuts).
    Keyboard = 1,
    /// Focus moved programmatically (e.g. `autofocus`, unmount focus recovery, modal focus return).
    Programmatic = 2,
}

/// Resolves W3C `:focus-visible` modality deterministically across all platforms:
///
/// - Editable text inputs (`is_text_entry == true`) ALWAYS display `:focus-visible`, even on pointer click.
/// - Keyboard-driven focus ALWAYS displays `:focus-visible`.
/// - Pointer-driven focus on non-text controls suppresses `:focus-visible`.
/// - Programmatic focus (unmount recovery, modal close return, `autofocus`) inherits `last_input`,
///   showing `:focus-visible` when the user was last navigating by keyboard.
#[inline]
pub const fn resolve_focus_visible(
    requested: FocusModality,
    last_input: FocusModality,
    is_text_entry: bool,
) -> bool {
    if is_text_entry {
        return true;
    }
    match requested {
        FocusModality::Keyboard => true,
        FocusModality::Pointer => false,
        FocusModality::Programmatic => matches!(last_input, FocusModality::Keyboard),
    }
}

/// One conditional interactive pseudo-state style rule pairing an [`InteractionState`] bitmask
/// with a table-generic [`RowPatch`].
#[derive(Debug, Clone, PartialEq)]
pub struct StateStyleRule {
    /// Required [`InteractionState`] bitmask that must all be active for this rule to match.
    pub state: InteractionState,
    /// Table-generic style patch applied when [`Self::state`] matches.
    pub patch: RowPatch,
}

impl StateStyleRule {
    /// Creates a new pseudo-state rule pairing `state` with `patch`.
    #[inline]
    pub const fn new(state: InteractionState, patch: RowPatch) -> Self {
        Self { state, patch }
    }
}

/// Visits every matching [`RowPatchView`] in `rules` in deterministic cascade order
/// (`Hover < Focus < FocusVisible < Active < Disabled`, preserving declaration order for ties)
/// with zero heap allocations for up to 16 matching rules.
pub fn visit_state_rules_in_cascade<'a>(
    rules: StateRulesView<'a>,
    state: InteractionState,
    mut f: impl FnMut(RowPatchView<'a>),
) {
    if rules.is_empty() || state.is_empty() {
        return;
    }
    let mut stack = [(0u8, RowPatchView::EMPTY); STACK_RULE_CAP];
    let mut count = 0usize;
    let mut overflow: Option<Vec<(u8, RowPatchView<'a>)>> = None;

    for (rule_state, patch) in rules.iter() {
        if patch.is_empty() || !rule_state.matches(state) {
            continue;
        }
        let item = (rule_state.cascade_order(), patch);
        if let Some(ref mut vec) = overflow {
            vec.push(item);
        } else if count < STACK_RULE_CAP {
            stack[count] = item;
            count += 1;
        } else {
            let mut vec = Vec::with_capacity(STACK_RULE_CAP * 2);
            vec.extend_from_slice(&stack);
            vec.push(item);
            overflow = Some(vec);
        }
    }

    if let Some(mut vec) = overflow {
        vec.sort_by_key(|&(ord, _)| ord);
        for (_, patch) in vec {
            f(patch);
        }
    } else {
        let matched = &mut stack[..count];
        for i in 1..matched.len() {
            let cur = matched[i];
            let mut j = i;
            while j > 0 && matched[j - 1].0 > cur.0 {
                matched[j] = matched[j - 1];
                j -= 1;
            }
            matched[j] = cur;
        }
        for &(_, patch) in matched.iter() {
            f(patch);
        }
    }
}
