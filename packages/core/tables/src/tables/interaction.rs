//! `Interaction` sparse table, pointer/touch policies, and re-exports of [`Accessibility`] and [`DebugId`].

use nativeview_store::{word_flags, NvTable, WordEnum};

pub use crate::interaction::CursorKind;
pub use super::accessibility::{
    Accessibility, AccessibilityMut, AccessibilityRef, AriaAutoComplete, AriaCurrent, AriaHasPopup,
    AriaLive, AriaOrientation, AriaRole, AriaTriState, DebugId, DebugIdMut, DebugIdRef,
};

/// Declarative synchronous pointer-capture policy honored on `pointerdown` without an async round-trip.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum PointerCaptureMode {
    /// Do not capture the pointer automatically.
    #[default]
    None = 0,
    /// Automatically capture the pointer on primary button press (slider thumb, splitter, scrubber).
    OnPrimaryDown = 1,
}

/// Controls whether a node participates in pointer hit-testing and occlusion (CSS `pointer-events`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, WordEnum)]
pub enum PointerEvents {
    /// Participate normally in pointer hit-testing.
    #[default]
    Auto = 0,
    /// Ignore pointer hit-testing and allow events to pass through to underlying nodes.
    None = 1,
}

/// Edge-triggered 2-bit programmatic focus-request token (`None = 0`, cycling `A -> B -> C -> A`
/// on every request) packing into the last 2 free bits of [`Interaction`] with zero word growth.
///
/// Hosts compare the committed token against the last token consumed for that `NodeId`: any
/// transition to a different non-`None` token focuses the node once without mutating or polluting
/// declarative `autofocus`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, WordEnum)]
pub enum FocusRequestToken {
    /// No programmatic focus request pending.
    #[default]
    None = 0,
    /// Focus request generation 1.
    A = 1,
    /// Focus request generation 2.
    B = 2,
    /// Focus request generation 3.
    C = 3,
}

impl FocusRequestToken {
    /// Advances to the next non-`None` token (`None|C -> A -> B -> C`), guaranteeing a diff on
    /// repeated programmatic focus requests to the same node.
    #[inline]
    pub const fn next(self) -> Self {
        match self {
            Self::None | Self::C => Self::A,
            Self::A => Self::B,
            Self::B => Self::C,
        }
    }

    /// Returns `true` when this token represents an active programmatic focus request.
    #[inline]
    pub const fn is_some(self) -> bool {
        !matches!(self, Self::None)
    }
}

word_flags! {
    /// CSS `touch-action`: the touch / pen gestures the core gesture arena may take over from a
    /// contact that starts on this node. The effective value of a contact intersects the values
    /// from its hit up to the scroll container it would pan (CSS), so a `pan-y` carousel slide
    /// never scrolls horizontally. A `capture_on_primary_down` owner behaves as `NONE`.
    pub struct TouchAction(u8) {
        /// Allow horizontal single-finger panning.
        const PAN_X = 1 << 0;
        /// Allow vertical single-finger panning.
        const PAN_Y = 1 << 1;
        /// Allow multi-touch pinch zooming.
        const PINCH_ZOOM = 1 << 2;
        /// Allow double-tap zooming.
        const DOUBLE_TAP_ZOOM = 1 << 3;
    }
}

impl TouchAction {
    /// `auto`: every gesture (the default).
    pub const AUTO: Self = Self::ALL;
    /// `manipulation`: panning and pinch zoom, no double-tap zoom.
    pub const MANIPULATION: Self = Self::PAN_X.union(Self::PAN_Y).union(Self::PINCH_ZOOM);

    /// The allowed pan axes `(x, y)`.
    #[inline]
    pub const fn pan_axes(self) -> (bool, bool) {
        (self.contains(Self::PAN_X), self.contains(Self::PAN_Y))
    }

    /// The CSS `touch-action` value (`None` for the `auto` default).
    pub const fn css(self) -> Option<&'static str> {
        if self.contains(Self::ALL) {
            return None;
        }
        // CSS spells double-tap zoom only as part of `auto`: every other set drops it.
        Some(match self.bits() & Self::MANIPULATION.bits() {
            0b000 => "none",
            0b001 => "pan-x",
            0b010 => "pan-y",
            0b011 => "pan-x pan-y",
            0b100 => "pinch-zoom",
            0b101 => "pan-x pinch-zoom",
            0b110 => "pan-y pinch-zoom",
            _ => "manipulation",
        })
    }
}

word_flags! {
    /// Modifier keys, in the bits of [`nativeview_abi::EventFlags`].
    pub struct KeyModifiers(u8) {
        /// Command on Apple keyboards, the Windows or Super key on others.
        const META = 1 << 0;
        /// Control.
        const CTRL = 1 << 1;
        /// Shift.
        const SHIFT = 1 << 2;
        /// Alt, or Option on Apple keyboards.
        const ALT = 1 << 3;
    }
}

const _: () = {
    use nativeview_abi::EventFlags;
    assert!(KeyModifiers::META.bits() as u32 == EventFlags::MOD_META.0);
    assert!(KeyModifiers::CTRL.bits() as u32 == EventFlags::MOD_CTRL.0);
    assert!(KeyModifiers::SHIFT.bits() as u32 == EventFlags::MOD_SHIFT.0);
    assert!(KeyModifiers::ALT.bits() as u32 == EventFlags::MOD_ALT.0);
};

impl KeyModifiers {
    /// The modifiers held during an event with `flags`.
    #[inline]
    pub const fn held(flags: nativeview_abi::EventFlags) -> Self {
        Self::from_bits_truncate(flags.modifiers().0 as u8)
    }
}

word_flags! {
    /// The requests for a context menu that a listener takes.
    pub struct MenuInputs(u8) {
        /// With a mouse, or with the context-menu key.
        const POINTER = 1 << 0;
        /// With a long press of a finger or a pen.
        const TOUCH = 1 << 1;
    }
}

impl MenuInputs {
    /// The set with `input`. The context-menu key goes with the mouse.
    #[inline]
    pub const fn of(input: nativeview_abi::MenuInput) -> Self {
        match input {
            nativeview_abi::MenuInput::Touch => Self::TOUCH,
            nativeview_abi::MenuInput::Pointer | nativeview_abi::MenuInput::Keyboard => Self::POINTER,
        }
    }

    /// Whether the set takes `input`.
    #[inline]
    pub const fn take(self, input: nativeview_abi::MenuInput) -> bool {
        self.contains(Self::of(input))
    }
}

impl From<nativeview_abi::MenuInput> for MenuInputs {
    fn from(input: nativeview_abi::MenuInput) -> Self {
        Self::of(input)
    }
}

/// Interactive subscriptions, pointer cursor, focusability, capture policy, and pseudo-state style rules.
#[derive(NvTable)]
#[nv_table(
    name = "nv.interaction",
    storage = "sparse",
    flags = "publish",
    events = nativeview_abi::InteractionEvent,
    events_witness = crate::usage::mark_interaction_events
)]
pub struct Interaction {
    /// Pointer cursor shape displayed while hovering this node.
    #[effect(paint)]
    #[witness(crate::usage::INTERACTION_CSS)]
    pub cursor: CursorKind,
    /// Marks this node as a `group` ancestor for descendant `group-*` state rules (`.group`).
    #[effect(paint)]
    #[witness(crate::usage::INTERACTION_CSS)]
    pub is_group: bool,
    /// Marks this node as a `peer` preceding sibling for sibling `peer-*` state rules (`.peer`).
    #[effect(paint)]
    #[witness(crate::usage::INTERACTION_CSS)]
    pub is_peer: bool,
    /// Disables user interaction and marks the node disabled in semantics/state rules.
    #[effect(semantics, events, paint)]
    pub disabled: bool,
    /// Author-settable HTML `inert`: makes this node and its entire subtree non-interactive,
    /// unfocusable, and hidden from assistive technologies.
    #[effect(semantics, events, paint)]
    pub inert: bool,
    /// Allows this node to receive keyboard/programmatic focus.
    #[effect(semantics, events)]
    pub focusable: bool,
    /// Optional explicit tab index (`None` = natural tab order).
    #[effect(semantics, events)]
    pub tab_index: Option<i16>,
    /// Synchronous pointer-capture policy applied on pointer press.
    #[effect(semantics, events)]
    #[witness(crate::usage::POINTER_EVENTS)]
    pub capture_mode: PointerCaptureMode,
    /// CSS `touch-action` set by the app, independent of temporary gesture ownership.
    #[effect(semantics, events)]
    #[default(TouchAction::AUTO)]
    #[witness(crate::usage::INTERACTION_CSS)]
    pub authored_touch_action: TouchAction,
    /// Requests initial keyboard focus when connected or entering an open modal dialog.
    #[effect(semantics, events)]
    pub autofocus: bool,
    /// Edge-triggered programmatic focus-request token (2 bits, zero word growth).
    #[effect(semantics, events)]
    pub focus_request: FocusRequestToken,
    /// Edge-triggered programmatic blur-request token (2 bits, packed into W1
    /// `semantics|events|paint` with zero word growth): advancing to a different non-`None` token
    /// while this node (or a descendant) holds focus clears focus across layout, web DOM, and
    /// native hosts without disturbing focus if the user moved it elsewhere.
    #[effect(semantics, events, paint)]
    pub blur_request: FocusRequestToken,
    /// A primary press inside this node keeps focus where it is (HTML `mousedown`
    /// `preventDefault`): listbox options and other popup items that must never steal focus
    /// from their combobox / trigger.
    #[effect(semantics, events)]
    pub keep_focus_on_press: bool,
    /// Explicit pointer hit-test participation (`None` = inherit from ancestor, defaulting to `Auto`).
    #[effect(semantics, events)]
    #[witness(crate::usage::INTERACTION_CSS)]
    pub pointer_events: Option<PointerEvents>,
    /// Captures printable/editing keyboard input (e.g. `TextInput`, `WebView`, canvas editors,
    /// terminal widgets) without requiring a core `TextInput` row.
    ///
    /// Implies `is_focusable_self == true` (text-entry nodes are focusable targets and suppress
    /// global shortcuts / set `IN_TEXT_INPUT` without opting into Skia's `TextInput` editor).
    #[effect(semantics, events)]
    pub captures_text_keys: bool,
    /// Marks a composite roving-focus container (e.g. ARIA `tablist`/`menu`/`radiogroup`/
    /// `listbox`/`grid`, toolbars) without requiring a core `Accessibility` role row.
    #[effect(semantics, events)]
    pub roving_focus_group: bool,
    /// Receives fallback global `KeyDown` events when no focused ancestor handles them (e.g.
    /// global shortcut providers, command palettes, media key handlers) without a table-specific fallback.
    #[effect(semantics, events)]
    #[witness(crate::usage::KEY_EVENTS)]
    pub global_key_target: bool,
    /// Pointer hit-area outset past the top border edge in logical px ([`HitOutset`]).
    #[effect(semantics, events)]
    #[witness(crate::usage::INTERACTION_CSS)]
    pub hit_outset_top: u8,
    /// Pointer hit-area outset past the right border edge in logical px ([`HitOutset`]).
    #[effect(semantics, events)]
    #[witness(crate::usage::INTERACTION_CSS)]
    pub hit_outset_right: u8,
    /// Pointer hit-area outset past the bottom border edge in logical px ([`HitOutset`]).
    #[effect(semantics, events)]
    #[witness(crate::usage::INTERACTION_CSS)]
    pub hit_outset_bottom: u8,
    /// Pointer hit-area outset past the left border edge in logical px ([`HitOutset`]).
    #[effect(semantics, events)]
    #[witness(crate::usage::INTERACTION_CSS)]
    pub hit_outset_left: u8,
    /// An active interaction temporarily excludes browser and host touch gestures.
    #[effect(semantics, events, paint)]
    #[witness(crate::usage::INTERACTION_CSS)]
    pub suppress_touch_action: bool,
    /// The modifiers with which a click on this link is for the app. A browser does something of
    /// its own with all others, such as a new tab.
    #[effect(semantics, events, paint)]
    pub press_modifiers: KeyModifiers,
    /// The requests for a context menu that the listeners of this node take. All others go on to
    /// the ancestors, and then to the system or the browser.
    #[effect(semantics, events, paint)]
    #[default(MenuInputs::ALL)]
    pub menu_inputs: MenuInputs,
}

impl Interaction {
    /// Style writes always address the authored policy, including while suppressed.
    pub const TOUCH_ACTION: nativeview_store::Prop<Self, TouchAction> = Self::AUTHORED_TOUCH_ACTION;
}

impl InteractionMut<'_> {
    /// Sets the app's touch policy. Ending a gesture exposes the most recent write.
    #[inline]
    pub fn touch_action(self, action: TouchAction) -> Self {
        self.authored_touch_action(action)
    }
}

impl InteractionRef<'_> {
    /// Touch gestures allowed at this node after resolving temporary suppression.
    #[inline]
    pub fn touch_action(&self) -> TouchAction {
        if self.suppress_touch_action() { TouchAction::NONE } else { self.authored_touch_action() }
    }
}

/// How far a node's pointer hit area extends past its border box on each physical side, in
/// logical px, without changing layout or paint (React Native `hitSlop`, SwiftUI `contentShape`,
/// Android `TouchDelegate`).
///
/// One rule, read by the shared hit walk and every native host:
/// - **Real boxes win.** A point inside the outset ring claims the node only when the exact
///   (outset-free) hit at that point is the node's own ancestor, or nothing. A sibling's or any
///   other non-ancestor's real box always wins over an outset.
/// - **Overlapping outsets** resolve in paint order: the node painted on top wins.
/// - **Clipping**: the outset is clipped wherever the node's own content would be (an
///   `overflow` clip, `clip-path` or scroll viewport on an ancestor). Like an overflowing child,
///   it is not limited to the parent's box.
/// - The ring is a rectangle in the node's local space, so it scales and rotates with the node's
///   transforms; `pointer-events: none`, `visibility: hidden` and disabled hit rules apply as
///   for the box itself. Sides are physical (`left` stays left in right-to-left layouts).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct HitOutset {
    /// Outset past the top edge.
    pub top: u8,
    /// Outset past the right edge.
    pub right: u8,
    /// Outset past the bottom edge.
    pub bottom: u8,
    /// Outset past the left edge.
    pub left: u8,
}

impl HitOutset {
    /// No outset.
    pub const ZERO: Self = Self { top: 0, right: 0, bottom: 0, left: 0 };

    /// The same outset on every side. Negative and non-finite values clamp to `0`, values above
    /// `255` to `255` (`u8` px per side).
    #[inline]
    pub const fn all(px: f32) -> Self {
        let v = Self::clamp_px(px);
        Self { top: v, right: v, bottom: v, left: v }
    }

    /// Horizontal (`left`/`right`) and vertical (`top`/`bottom`) outsets, clamped like [`Self::all`].
    #[inline]
    pub const fn xy(x: f32, y: f32) -> Self {
        let (x, y) = (Self::clamp_px(x), Self::clamp_px(y));
        Self { top: y, right: x, bottom: y, left: x }
    }

    /// Clamps logical px into the stored `0..=255` range (`NaN`, infinities, and negatives become
    /// `0`; fractional values round half-up).
    #[inline]
    pub const fn clamp_px(px: f32) -> u8 {
        if !px.is_finite() || px <= 0.0 {
            0
        } else if px >= 255.0 {
            255
        } else {
            let fl = px as u8;
            if px - (fl as f32) >= 0.5 { fl + 1 } else { fl }
        }
    }

    /// Whether every side is `0`.
    #[inline]
    pub const fn is_zero(self) -> bool {
        self.top == 0 && self.right == 0 && self.bottom == 0 && self.left == 0
    }

    /// The outset stored on `row`.
    #[inline]
    pub fn of(row: InteractionRef<'_>) -> Self {
        Self {
            top: row.hit_outset_top(),
            right: row.hit_outset_right(),
            bottom: row.hit_outset_bottom(),
            left: row.hit_outset_left(),
        }
    }

    /// The outset stored on `id` ([`Self::ZERO`] without an `Interaction` row).
    #[inline]
    pub fn read(store: &nativeview_store::NodeStore, id: nativeview_store::NodeId) -> Self {
        store.try_row::<Interaction>(id).map_or(Self::ZERO, Self::of)
    }
}

const _: () = {
    // `is_peer` (1 bit) packs into W0 (`paint`) alongside `cursor` and `is_group`;
    // `inert` (1 bit) and `blur_request` (2 bits) pack into W1 (`semantics|events|paint`) alongside `disabled`,
    // `suppress_touch_action`, `press_modifiers` and `menu_inputs` (11/32 bits);
    // `capture_mode` (1 bit), `authored_touch_action` (4 bits), `autofocus` (1 bit),
    // `focus_request` (2 bits), `keep_focus_on_press` (1 bit), `pointer_events` (2 bits),
    // `captures_text_keys` (1 bit), `roving_focus_group` (1 bit), and `global_key_target` (1 bit)
    // pack into the existing `semantics|events` word alongside `focusable` (1 bit) and
    // `tab_index` (17 bits) — 32/32 bits, 0 extra words; the four `hit_outset_*` sides fill W4
    // (5 words total, `[INV:interaction-zero-word-growth]`).
    assert!(Interaction::DESC.defaults.len() == 5);
};

/// Typed explicit HTML/focus tab index (`ControlCoreAttrs::tab_index`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabIndex(pub i16);

impl TabIndex {
    /// Returns the raw signed `i16` tab index.
    #[inline(always)]
    pub const fn raw(self) -> i16 {
        self.0
    }

    /// Returns the raw signed `i16` tab index.
    #[inline(always)]
    pub const fn get(self) -> i16 {
        self.0
    }
}

impl From<i16> for TabIndex {
    #[inline(always)]
    fn from(v: i16) -> Self {
        Self(v)
    }
}

/// Which control semantics a node's core [`Accessibility`] / [`Interaction`] rows already own, so a
/// control leaf emits its own fallback (role, label, disabled, focus order) only where they do not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ControlCoreAttrs {
    /// `Accessibility::role` is set (the root never counts).
    pub role: bool,
    /// `Interaction::disabled` is set.
    pub disabled: bool,
    /// The control row or `Interaction` disables the node.
    pub effective_disabled: bool,
    /// `Accessibility::label` is non-empty (the root never counts).
    pub label: bool,
    /// `Interaction::focusable` (`true` without an `Interaction` row).
    pub focusable: bool,
    /// `Interaction::tab_index`.
    pub tab_index: Option<TabIndex>,
}

impl ControlCoreAttrs {
    /// Resolves `node`'s core ownership flags; `row_disabled` is the control row's own `disabled`.
    pub fn resolve(store: &nativeview_store::NodeStore, node: nativeview_store::NodeId, row_disabled: bool) -> Self {
        let a11y = (node != nativeview_store::NodeId::ROOT)
            .then(|| store.try_row::<Accessibility>(node))
            .flatten();
        let inter = store.try_row::<Interaction>(node);
        let disabled = inter.as_ref().is_some_and(|i| i.disabled());
        Self {
            role: a11y.as_ref().and_then(|a| a.role()).is_some(),
            disabled,
            effective_disabled: row_disabled || disabled,
            label: a11y.as_ref().is_some_and(|a| !a.label().is_empty()),
            focusable: inter.as_ref().is_none_or(|i| i.focusable()),
            tab_index: inter.as_ref().and_then(|i| i.tab_index()).map(TabIndex),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeStore, NvTable};

    #[test]
    fn interaction_zero_word_capability_flags_round_trip() {
        assert_eq!(
            Interaction::DESC.defaults.len(),
            5,
            "Interaction must stay 5 words ([INV:interaction-zero-word-growth])"
        );
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Interaction>(n)
            .captures_text_keys(true)
            .roving_focus_group(true)
            .global_key_target(true)
            .inert(true);
        tx.commit_into(&mut changes);

        let row = store.row::<Interaction>(n);
        assert!(row.captures_text_keys());
        assert!(row.roving_focus_group());
        assert!(row.global_key_target());
        assert!(row.inert());
        assert!(!row.focusable());
        assert!(!row.disabled());

        let mut tx = store.tx();
        tx.edit::<Interaction>(n).roving_focus_group(false).inert(false);
        tx.commit_into(&mut changes);
        let row = store.row::<Interaction>(n);
        assert!(row.captures_text_keys());
        assert!(!row.roving_focus_group());
        assert!(row.global_key_target());
        assert!(!row.inert());
    }

    #[test]
    fn focus_request_token_round_trips_wraparound_and_preserves_adjacent_fields() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let n = {
            let mut tx = store.tx();
            let id = tx.create();
            tx.commit_into(&mut changes);
            id
        };
        assert_eq!(store.try_row::<Interaction>(n).map(|r| r.focus_request()), None);

        // Verify next() cycle: None -> A -> B -> C -> A.
        let cycle = [
            FocusRequestToken::None,
            FocusRequestToken::A,
            FocusRequestToken::B,
            FocusRequestToken::C,
        ];
        assert_eq!(FocusRequestToken::None.next(), FocusRequestToken::A);
        assert_eq!(FocusRequestToken::A.next(), FocusRequestToken::B);
        assert_eq!(FocusRequestToken::B.next(), FocusRequestToken::C);
        assert_eq!(FocusRequestToken::C.next(), FocusRequestToken::A);

        for tab_idx in [None, Some(i16::MIN), Some(-1), Some(0), Some(i16::MAX)] {
            for &tok in &cycle {
                let mut tx = store.tx();
                tx.edit::<Interaction>(n)
                    .disabled(true)
                    .inert(true)
                    .focusable(true)
                    .tab_index(tab_idx)
                    .autofocus(true)
                    .keep_focus_on_press(true)
                    .pointer_events(Some(PointerEvents::None))
                    .captures_text_keys(true)
                    .roving_focus_group(true)
                    .global_key_target(true)
                    .focus_request(tok)
                    .blur_request(tok.next());
                tx.commit_into(&mut changes);

                let row = store.row::<Interaction>(n);
                assert_eq!(row.focus_request(), tok);
                assert_eq!(row.focus_request().is_some(), tok != FocusRequestToken::None);
                assert_eq!(row.blur_request(), tok.next());
                assert!(row.blur_request().is_some());
                assert_eq!(row.tab_index(), tab_idx);
                assert!(row.disabled());
                assert!(row.inert());
                assert!(row.focusable());
                assert!(row.autofocus());
                assert!(row.keep_focus_on_press());
                assert_eq!(row.pointer_events(), Some(PointerEvents::None));
                assert!(row.captures_text_keys());
                assert!(row.roving_focus_group());
                assert!(row.global_key_target());
            }
        }
    }

    #[test]
    fn resolve_focus_visible_matrix_matches_w3c_semantics() {
        use crate::{resolve_focus_visible, FocusModality};
        assert!(resolve_focus_visible(FocusModality::Pointer, FocusModality::Pointer, true));
        assert!(resolve_focus_visible(FocusModality::Keyboard, FocusModality::Pointer, true));
        assert!(resolve_focus_visible(FocusModality::Programmatic, FocusModality::Pointer, true));
        assert!(!resolve_focus_visible(FocusModality::Pointer, FocusModality::Keyboard, false));
        assert!(resolve_focus_visible(FocusModality::Keyboard, FocusModality::Pointer, false));
        assert!(resolve_focus_visible(FocusModality::Programmatic, FocusModality::Keyboard, false));
        assert!(!resolve_focus_visible(FocusModality::Programmatic, FocusModality::Pointer, false));
        assert!(!resolve_focus_visible(FocusModality::Programmatic, FocusModality::Programmatic, false));
    }

    #[test]
    fn hit_outset_clamp_px_handles_non_finite_half_up_and_bounds() {
        assert_eq!(HitOutset::clamp_px(f32::NAN), 0);
        assert_eq!(HitOutset::clamp_px(f32::NEG_INFINITY), 0);
        assert_eq!(HitOutset::clamp_px(f32::INFINITY), 0);
        assert_eq!(HitOutset::clamp_px(-4.0), 0);
        assert_eq!(HitOutset::clamp_px(0.5_f32.next_down()), 0);
        assert_eq!(HitOutset::clamp_px(0.5), 1);
        assert_eq!(HitOutset::clamp_px(254.5), 255);
        assert_eq!(HitOutset::clamp_px(300.0), 255);
    }
}
