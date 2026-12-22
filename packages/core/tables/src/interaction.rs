//! First-class, zero-serialization interactive, semantic, and ancestor-group pseudo-state styling
//! (`:hover`, `:focus`, `:focus-visible`, `:focus-within`, `:active`, `:disabled`, `open:`,
//! `checked:`, `selected:`, `invalid:`, `read-only:`, `group-*`), [`CursorKind`], and
//! deterministic cascade resolution.

use nativeview_abi::define_bitflags;
use nativeview_store::{NodeId, NodeStore, RowPatch, RowPatchView};

use crate::tables::{
    ContainerRules, Display, Interaction, Layout, Responsive, ResponsiveRules, StateRules,
    StateRulesView,
};

/// Returns the authored state rules for a node without matching any pseudo-state.
#[inline]
pub fn state_rules_of(store: &NodeStore, id: NodeId) -> Option<StateRulesView<'_>> {
    let rules = store.try_row::<Interaction>(id)?.state_rules();
    store.resource::<StateRules>(rules)
}

/// Iterates over all authored conditional patches, independent of which rules currently match.
///
/// Use this for stylesheet emission and candidate indexing. Resolve values with the scene
/// cascade or the browser's computed style.
pub fn conditional_patches(store: &NodeStore, id: NodeId) -> impl Iterator<Item = RowPatchView<'_>> {
    let responsive = store.try_row::<Responsive>(id);
    let media = responsive.and_then(|row| store.resource::<ResponsiveRules>(row.rules()));
    let containers =
        responsive.and_then(|row| store.resource::<ContainerRules>(row.container_rules()));
    media
        .into_iter()
        .flat_map(|rules| rules.iter().map(|(_, patch)| patch))
        .chain(
            containers
                .into_iter()
                .flat_map(|rules| rules.iter_named().map(|rule| rule.patch)),
        )
        .chain(
            state_rules_of(store, id)
                .into_iter()
                .flat_map(|rules| rules.iter().map(|(_, patch)| patch)),
        )
}

/// Returns `true` when `id` has any authored responsive (`show_on`, `@media`, `@container`) or
/// pseudo-state rule that can resolve `display` to [`Display::None`].
#[inline]
pub fn has_conditional_display_none(store: &NodeStore, id: NodeId) -> bool {
    if store
        .try_row::<Responsive>(id)
        .is_some_and(|r| r.show_on_widths() != 0 || r.show_on_env() != 0)
    {
        return true;
    }
    conditional_patches(store, id).any(|pv| pv.get_prop(Layout::DISPLAY) == Some(Display::None))
}

const STACK_RULE_CAP: usize = 16;

define_bitflags! {
    /// Compact 4-byte interactive, semantic, and ancestor-group pseudo-state bitflags with
    /// built-in deterministic cascade priority:
    ///
    /// - **Tier 0 — Group ancestor states** (`GROUP_OPEN < GROUP_HOVER < GROUP_FOCUS_WITHIN < GROUP_FOCUS < GROUP_FOCUS_VISIBLE < GROUP_ACTIVE < GROUP_DISABLED`)
    /// - **Tier 1 — Semantic UI states** (`READ_ONLY < CHECKED < INDETERMINATE < SELECTED < OPEN < INVALID`)
    /// - **Tier 2 — Live self-interactive states** (`FOCUS_WITHIN < HOVER < FOCUS < FOCUS_VISIBLE < ACTIVE < DRAG_OVER < DISABLED`)
    ///
    /// Because bit positions ascend strictly in cascade order, `self.cascade_order()` places every
    /// single state in exact priority order and places any compound selector (e.g.
    /// `HOVER | FOCUS_VISIBLE`) strictly above every constituent subset while remaining below
    /// higher-priority tiers (`ACTIVE`, `DRAG_OVER`, `DISABLED`).
    #[derive(Default)]
    pub struct InteractionState(u32) {
        /// Nearest `group` ancestor is expanded/open (`group-open:`).
        const GROUP_OPEN = 1 << 0;
        /// Nearest `group` ancestor is hovered (`group-hover:`).
        const GROUP_HOVER = 1 << 1;
        /// Nearest `group` ancestor contains keyboard/accessibility focus (`group-focus-within:`).
        const GROUP_FOCUS_WITHIN = 1 << 2;
        /// Nearest `group` ancestor holds focus (`group-focus:`).
        const GROUP_FOCUS = 1 << 3;
        /// Nearest `group` ancestor holds visible focus (`group-focus-visible:`).
        const GROUP_FOCUS_VISIBLE = 1 << 4;
        /// Nearest `group` ancestor is active/pressed (`group-active:`).
        const GROUP_ACTIVE = 1 << 5;
        /// Nearest `group` ancestor is disabled (`group-disabled:`).
        const GROUP_DISABLED = 1 << 6;

        /// Node is marked read-only (`read-only:` / `aria-readonly="true"`).
        const READ_ONLY = 1 << 8;
        /// Node requires user input (`required:` / `aria-required="true"`).
        const REQUIRED = 1 << 9;
        /// Node is busy (`aria-busy="true"`).
        const BUSY = 1 << 10;
        /// Node triggers a popup (`aria-haspopup` != `false`/unset).
        const HAS_POPUP = 1 << 11;
        /// Node marks the current item in a set (`aria-current`).
        const CURRENT = 1 << 12;
        /// Node is pressed (`aria-pressed="true"`).
        const PRESSED = 1 << 13;
        /// Node is checked (`checked:` / `aria-checked="true"`).
        const CHECKED = 1 << 14;
        /// Node is in mixed/indeterminate state (`indeterminate:` / `aria-checked="mixed"`).
        const INDETERMINATE = 1 << 15;
        /// Node is selected (`selected:` / `aria-selected="true"`).
        const SELECTED = 1 << 16;
        /// Node is expanded/open (`open:` / `aria-expanded="true"`).
        const OPEN = 1 << 17;
        /// Node failed validation (`invalid:` / `aria-invalid="true"`).
        const INVALID = 1 << 18;

        /// Node or any descendant holds focus (`:focus-within`).
        const FOCUS_WITHIN = 1 << 20;
        /// Pointer is hovering over the node (`:hover`).
        const HOVER = 1 << 21;
        /// Node holds keyboard/accessibility focus (`:focus`).
        const FOCUS = 1 << 22;
        /// Node holds visible focus ring (`:focus-visible`).
        const FOCUS_VISIBLE = 1 << 23;
        /// Primary pointer or activation key is pressed (`:active`).
        const ACTIVE = 1 << 24;
        /// Active drag session is hovering over this drop target (`:drag-over`).
        const DRAG_OVER = 1 << 25;
        /// Node or an ancestor is disabled (`:disabled`).
        const DISABLED = 1 << 26;
    }
}

impl InteractionState {
    /// Bitmask covering all ancestor `group-*` states.
    pub const GROUP_MASK: Self = Self::from_bits_truncate(
        Self::GROUP_OPEN.bits()
            | Self::GROUP_HOVER.bits()
            | Self::GROUP_FOCUS_WITHIN.bits()
            | Self::GROUP_FOCUS.bits()
            | Self::GROUP_FOCUS_VISIBLE.bits()
            | Self::GROUP_ACTIVE.bits()
            | Self::GROUP_DISABLED.bits(),
    );

    /// Bitmask covering all semantic UI states driven by `Accessibility` attributes.
    pub const SEMANTIC_MASK: Self = Self::from_bits_truncate(
        Self::READ_ONLY.bits()
            | Self::REQUIRED.bits()
            | Self::BUSY.bits()
            | Self::HAS_POPUP.bits()
            | Self::CURRENT.bits()
            | Self::PRESSED.bits()
            | Self::CHECKED.bits()
            | Self::INDETERMINATE.bits()
            | Self::SELECTED.bits()
            | Self::OPEN.bits()
            | Self::INVALID.bits(),
    );

    /// Bitmask covering all live pointer/focus/disabled states.
    pub const LIVE_MASK: Self = Self::from_bits_truncate(
        Self::FOCUS_WITHIN.bits()
            | Self::HOVER.bits()
            | Self::FOCUS.bits()
            | Self::FOCUS_VISIBLE.bits()
            | Self::ACTIVE.bits()
            | Self::DRAG_OVER.bits()
            | Self::DISABLED.bits(),
    );

    /// Returns `true` if any `group-*` bit is set in `self`.
    #[inline]
    pub const fn has_group(self) -> bool {
        self.intersects(Self::GROUP_MASK)
    }

    /// Returns `true` if any semantic UI state bit is set in `self`.
    #[inline]
    pub const fn has_semantic(self) -> bool {
        self.intersects(Self::SEMANTIC_MASK)
    }

    /// Projects a `group` ancestor's active states into the corresponding `GROUP_*` child bits.
    #[inline]
    pub const fn from_group_ancestor(ancestor: Self) -> Self {
        let mut bits = 0u32;
        if ancestor.contains(Self::OPEN) {
            bits |= Self::GROUP_OPEN.bits();
        }
        if ancestor.contains(Self::HOVER) {
            bits |= Self::GROUP_HOVER.bits();
        }
        if ancestor.contains(Self::FOCUS_WITHIN) {
            bits |= Self::GROUP_FOCUS_WITHIN.bits();
        }
        if ancestor.contains(Self::FOCUS) {
            bits |= Self::GROUP_FOCUS.bits();
        }
        if ancestor.contains(Self::FOCUS_VISIBLE) {
            bits |= Self::GROUP_FOCUS_VISIBLE.bits();
        }
        if ancestor.contains(Self::ACTIVE) {
            bits |= Self::GROUP_ACTIVE.bits();
        }
        if ancestor.contains(Self::DISABLED) {
            bits |= Self::GROUP_DISABLED.bits();
        }
        Self::from_bits_truncate(bits)
    }

    /// Returns `true` when a rule guarded by `self` matches `current`:
    /// requires a non-empty rule mask and `(current & self) == self`.
    #[inline]
    pub const fn matches(self, current: Self) -> bool {
        !self.is_empty() && current.contains(self)
    }

    /// Deterministic cascade sort key (`Group < Semantic < FocusWithin < Hover < Focus <
    /// FocusVisible < Active < DragOver < Disabled`, with compound combinations strictly after
    /// every constituent subset).
    #[inline]
    pub const fn cascade_order(self) -> u32 {
        self.bits()
    }

    /// Returns the highest-priority cascade tier index of `self`, or `None` for [`Self::NONE`]:
    ///
    /// - `0`: `GROUP_*`
    /// - `1`: semantic states (`READ_ONLY`, `CHECKED`, `INDETERMINATE`, `SELECTED`, `OPEN`, `INVALID`)
    /// - `2`: `FOCUS_WITHIN`
    /// - `3`: `HOVER`
    /// - `4`: `FOCUS`
    /// - `5`: `FOCUS_VISIBLE`
    /// - `6`: `ACTIVE`
    /// - `7`: `DRAG_OVER`
    /// - `8`: `DISABLED`
    #[inline]
    pub const fn cascade_tier(self) -> Option<usize> {
        if self.is_empty() {
            None
        } else if self.intersects(Self::DISABLED) {
            Some(8)
        } else if self.intersects(Self::DRAG_OVER) {
            Some(7)
        } else if self.intersects(Self::ACTIVE) {
            Some(6)
        } else if self.intersects(Self::FOCUS_VISIBLE) {
            Some(5)
        } else if self.intersects(Self::FOCUS) {
            Some(4)
        } else if self.intersects(Self::HOVER) {
            Some(3)
        } else if self.intersects(Self::FOCUS_WITHIN) {
            Some(2)
        } else if self.has_semantic() {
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
    let mut stack = [(0u32, RowPatchView::EMPTY); STACK_RULE_CAP];
    let mut count = 0usize;
    let mut overflow: Option<Vec<(u32, RowPatchView<'a>)>> = None;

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
