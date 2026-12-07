//! `Interaction`, `Accessibility`, and `DebugId` sparse tables.

use nativeview_store::{word_flags, NvTable, Res, Str, WordEnum};

pub use crate::interaction::CursorKind;

use super::resources::{AriaRelations, StateRules};

/// Declarative synchronous pointer-capture policy honored on `pointerdown` without an async round-trip.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum PointerCaptureMode {
    #[default]
    None = 0,
    /// Automatically capture the pointer on primary button press (slider thumb, splitter, scrubber).
    OnPrimaryDown = 1,
}

/// Controls whether a node participates in pointer hit-testing and occlusion (CSS `pointer-events`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, WordEnum)]
pub enum PointerEvents {
    #[default]
    Auto = 0,
    None = 1,
}

word_flags! {
    /// CSS `touch-action`: the touch / pen gestures the core gesture arena may take over from a
    /// contact that starts on this node. The effective value of a contact intersects the values
    /// from its hit up to the scroll container it would pan (CSS), so a `pan-y` carousel slide
    /// never scrolls horizontally. A `capture_on_primary_down` owner behaves as `NONE`.
    pub struct TouchAction(u8) {
        const PAN_X = 1 << 0;
        const PAN_Y = 1 << 1;
        const PINCH_ZOOM = 1 << 2;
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

/// Interactive subscriptions, pointer cursor, focusability, capture policy, and pseudo-state style rules.
#[derive(NvTable)]
#[nv_table(
    name = "nv.interaction",
    storage = "sparse",
    flags = "publish",
    events = nativeview_abi::InteractionEvent
)]
pub struct Interaction {
    #[effect(paint)]
    pub cursor: CursorKind,
    #[effect(semantics, events, paint)]
    pub disabled: bool,
    #[effect(semantics, events)]
    pub focusable: bool,
    /// Optional explicit tab index (`None` = natural tab order).
    #[effect(semantics, events)]
    pub tab_index: Option<i16>,
    #[effect(semantics, events)]
    pub capture_mode: PointerCaptureMode,
    /// CSS `touch-action` ([`TouchAction`], `auto` by default).
    #[effect(semantics, events)]
    #[default(TouchAction::AUTO)]
    pub touch_action: TouchAction,
    /// Requests initial keyboard focus when connected or entering an open modal dialog.
    #[effect(semantics, events)]
    pub autofocus: bool,
    /// A primary press inside this node keeps focus where it is (HTML `mousedown`
    /// `preventDefault`): listbox options and other popup items that must never steal focus
    /// from their combobox / trigger.
    #[effect(semantics, events)]
    pub keep_focus_on_press: bool,
    /// Explicit pointer hit-test participation (`None` = inherit from ancestor, defaulting to `Auto`).
    #[effect(semantics, events)]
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
    pub global_key_target: bool,
    #[effect(paint)]
    pub state_rules: Res<StateRules>,
}

const _: () = {
    // `capture_mode` (1 bit), `touch_action` (4 bits), `autofocus` (1 bit),
    // `keep_focus_on_press` (1 bit), `pointer_events` (2 bits), `captures_text_keys` (1 bit),
    // `roving_focus_group` (1 bit), and `global_key_target` (1 bit) pack into the existing
    // `semantics|events` word alongside `focusable` (1 bit) and `tab_index` (17 bits) — 30/32
    // bits, 0 extra words (5 words total).
    assert!(Interaction::DESC.defaults.len() == 5);
};

/// Closed cross-platform accessibility role enum covering WAI-ARIA, Apple NSAccessibility,
/// Android AccessibilityNodeInfo, GTK4, and Flutter Semantics; wrap in `Option<AriaRole>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum AriaRole {
    Button = 0,
    Link = 1,
    Heading = 2,
    Text = 3,
    Image = 4,
    TextBox = 5,
    SearchBox = 6,
    ScrollArea = 7,
    Checkbox = 8,
    Switch = 9,
    Radio = 10,
    Slider = 11,
    Tab = 12,
    TabList = 13,
    TabPanel = 14,
    Dialog = 15,
    AlertDialog = 16,
    Alert = 17,
    Status = 18,
    Tooltip = 19,
    Navigation = 20,
    Main = 21,
    Article = 22,
    Complementary = 23,
    Banner = 24,
    ContentInfo = 25,
    Form = 26,
    Region = 27,
    Group = 28,
    List = 29,
    ListItem = 30,
    ListBox = 31,
    Option = 32,
    Menu = 33,
    MenuItem = 34,
    Separator = 35,
    Presentation = 36,
    Table = 37,
    Row = 38,
    Cell = 39,
    ColumnHeader = 40,
    RowHeader = 41,
    Code = 42,
    CodeBlock = 43,
    ProgressBar = 44,
    ComboBox = 45,
    Grid = 46,
    GridCell = 47,
    RadioGroup = 48,
    Meter = 49,
}

impl AriaRole {
    const ARIA_STRS: [&'static str; 50] = [
        "button", "link", "heading", "text", "img", "textbox", "searchbox", "region", "checkbox",
        "switch", "radio", "slider", "tab", "tablist", "tabpanel", "dialog", "alertdialog",
        "alert", "status", "tooltip", "navigation", "main", "article", "complementary", "banner",
        "contentinfo", "form", "region", "group", "list", "listitem", "listbox", "option", "menu",
        "menuitem", "separator", "presentation", "table", "row", "cell", "columnheader",
        "rowheader", "code", "codeblock", "progressbar", "combobox", "grid", "gridcell",
        "radiogroup", "meter",
    ];

    /// Canonical WAI-ARIA role token.
    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        Self::ARIA_STRS[self as usize]
    }

    /// Parses a WAI-ARIA / RN accessibility role string without allocating.
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        const TABLE: &[(&str, AriaRole)] = &[
            ("button", AriaRole::Button),
            ("link", AriaRole::Link),
            ("heading", AriaRole::Heading),
            ("header", AriaRole::Heading),
            ("text", AriaRole::Text),
            ("statictext", AriaRole::Text),
            ("label", AriaRole::Text),
            ("img", AriaRole::Image),
            ("image", AriaRole::Image),
            ("textbox", AriaRole::TextBox),
            ("textinput", AriaRole::TextBox),
            ("searchbox", AriaRole::SearchBox),
            ("search", AriaRole::SearchBox),
            ("scrollarea", AriaRole::ScrollArea),
            ("scrollview", AriaRole::ScrollArea),
            ("checkbox", AriaRole::Checkbox),
            ("switch", AriaRole::Switch),
            ("radio", AriaRole::Radio),
            ("slider", AriaRole::Slider),
            ("tab", AriaRole::Tab),
            ("tablist", AriaRole::TabList),
            ("tabpanel", AriaRole::TabPanel),
            ("dialog", AriaRole::Dialog),
            ("alertdialog", AriaRole::AlertDialog),
            ("alert", AriaRole::Alert),
            ("status", AriaRole::Status),
            ("tooltip", AriaRole::Tooltip),
            ("navigation", AriaRole::Navigation),
            ("nav", AriaRole::Navigation),
            ("main", AriaRole::Main),
            ("article", AriaRole::Article),
            ("complementary", AriaRole::Complementary),
            ("banner", AriaRole::Banner),
            ("contentinfo", AriaRole::ContentInfo),
            ("form", AriaRole::Form),
            ("region", AriaRole::Region),
            ("group", AriaRole::Group),
            ("list", AriaRole::List),
            ("listitem", AriaRole::ListItem),
            ("listbox", AriaRole::ListBox),
            ("option", AriaRole::Option),
            ("menu", AriaRole::Menu),
            ("menuitem", AriaRole::MenuItem),
            ("separator", AriaRole::Separator),
            ("presentation", AriaRole::Presentation),
            ("table", AriaRole::Table),
            ("row", AriaRole::Row),
            ("cell", AriaRole::Cell),
            ("columnheader", AriaRole::ColumnHeader),
            ("rowheader", AriaRole::RowHeader),
            ("code", AriaRole::Code),
            ("codeblock", AriaRole::CodeBlock),
            ("progressbar", AriaRole::ProgressBar),
            ("combobox", AriaRole::ComboBox),
            ("grid", AriaRole::Grid),
            ("gridcell", AriaRole::GridCell),
            ("radiogroup", AriaRole::RadioGroup),
            ("meter", AriaRole::Meter),
        ];
        TABLE
            .iter()
            .find_map(|&(name, role)| s.eq_ignore_ascii_case(name).then_some(role))
    }
}

/// Tri-state ARIA boolean value (`False` / `True` / `Mixed`); wrap in `Option<AriaTriState>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum AriaTriState {
    False = 0,
    True = 1,
    Mixed = 2,
}

impl AriaTriState {
    /// Canonical WAI-ARIA tri-state attribute token.
    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        ["false", "true", "mixed"][self as usize]
    }
}

/// WAI-ARIA `aria-live` politeness level; wrap in `Option<AriaLive>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum AriaLive {
    Off = 0,
    Polite = 1,
    Assertive = 2,
}

impl AriaLive {
    /// Canonical WAI-ARIA `aria-live` attribute token.
    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        ["off", "polite", "assertive"][self as usize]
    }
}

/// WAI-ARIA `aria-orientation`; wrap in `Option<AriaOrientation>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum AriaOrientation {
    Horizontal = 0,
    Vertical = 1,
}

impl AriaOrientation {
    /// Canonical WAI-ARIA `aria-orientation` attribute token.
    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }
}

/// WAI-ARIA `aria-autocomplete`; wrap in `Option<AriaAutoComplete>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum AriaAutoComplete {
    None = 0,
    Inline = 1,
    List = 2,
}

impl AriaAutoComplete {
    /// Canonical WAI-ARIA `aria-autocomplete` attribute token.
    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        ["none", "inline", "list"][self as usize]
    }
}

/// WAI-ARIA `aria-haspopup`; wrap in `Option<AriaHasPopup>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum AriaHasPopup {
    None = 0,
    True = 1,
    Menu = 2,
    Listbox = 3,
    Tree = 4,
    Grid = 5,
    Dialog = 6,
}

impl AriaHasPopup {
    /// Canonical WAI-ARIA `aria-haspopup` attribute token.
    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        ["false", "true", "menu", "listbox", "tree", "grid", "dialog"][self as usize]
    }

    /// Parses a WAI-ARIA `aria-haspopup` attribute string without allocating.
    #[inline]
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        const TABLE: &[(&str, AriaHasPopup)] = &[
            ("false", AriaHasPopup::None),
            ("none", AriaHasPopup::None),
            ("true", AriaHasPopup::True),
            ("menu", AriaHasPopup::Menu),
            ("listbox", AriaHasPopup::Listbox),
            ("tree", AriaHasPopup::Tree),
            ("grid", AriaHasPopup::Grid),
            ("dialog", AriaHasPopup::Dialog),
        ];
        TABLE
            .iter()
            .find_map(|&(name, val)| s.eq_ignore_ascii_case(name).then_some(val))
    }
}

/// WAI-ARIA `aria-current`; wrap in `Option<AriaCurrent>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum AriaCurrent {
    Page = 0,
    Step = 1,
    Location = 2,
    Date = 3,
    Time = 4,
    True = 5,
}

impl AriaCurrent {
    /// Canonical WAI-ARIA `aria-current` attribute token.
    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        ["page", "step", "location", "date", "time", "true"][self as usize]
    }

    /// Parses a WAI-ARIA `aria-current` attribute string without allocating.
    #[inline]
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        const TABLE: &[(&str, AriaCurrent)] = &[
            ("page", AriaCurrent::Page),
            ("step", AriaCurrent::Step),
            ("location", AriaCurrent::Location),
            ("date", AriaCurrent::Date),
            ("time", AriaCurrent::Time),
            ("true", AriaCurrent::True),
        ];
        TABLE
            .iter()
            .find_map(|&(name, val)| s.eq_ignore_ascii_case(name).then_some(val))
    }
}

/// Cross-platform accessibility semantics (WAI-ARIA + Apple/Android/GTK/Flutter).
#[derive(NvTable)]
#[nv_table(name = "nv.accessibility", storage = "sparse", flags = "publish")]
pub struct Accessibility {
    /// Drives semantic tag / native role realization (`None` = default container role).
    #[effect(semantics, realize)]
    pub role: Option<AriaRole>,
    /// Optional `aria-level` (`1..=6`; `None` = unset).
    #[effect(semantics, realize)]
    pub level: Option<u8>,
    #[effect(semantics, realize)]
    pub modal: bool,
    #[effect(semantics)]
    pub live: Option<AriaLive>,
    #[effect(semantics)]
    pub orientation: Option<AriaOrientation>,
    #[effect(semantics)]
    pub autocomplete: Option<AriaAutoComplete>,
    #[effect(semantics)]
    pub has_popup: Option<AriaHasPopup>,
    #[effect(semantics)]
    pub current: Option<AriaCurrent>,
    #[effect(semantics)]
    pub checked: Option<AriaTriState>,
    #[effect(semantics)]
    pub selected: Option<AriaTriState>,
    #[effect(semantics)]
    pub expanded: Option<AriaTriState>,
    #[effect(semantics)]
    pub pressed: Option<AriaTriState>,
    #[effect(semantics)]
    pub hidden: bool,
    #[effect(semantics)]
    pub invalid: bool,
    #[effect(semantics)]
    pub multiselectable: bool,
    #[effect(semantics)]
    pub busy: bool,
    #[effect(semantics)]
    pub label: Str,
    #[effect(semantics)]
    pub hint: Str,
    #[effect(semantics)]
    pub value_text: Str,
    /// Optional `aria-valuenow`.
    #[effect(semantics)]
    pub value_now: Option<f32>,
    /// Optional `aria-valuemin`.
    #[effect(semantics)]
    pub value_min: Option<f32>,
    /// Optional `aria-valuemax`.
    #[effect(semantics)]
    pub value_max: Option<f32>,
    #[effect(semantics)]
    pub relations: Res<AriaRelations>,
}

const _: () = {
    // `has_popup` (3 bits) and `current` (3 bits in OptWord encoding: 0=None, 1..=6=variants)
    // pack into the existing `semantics` bitfield word alongside the other ARIA flags/enums and
    // `Option<f32>` presence bits (27 <= 32 bits) — 0 extra words (12 words total).
    assert!(Accessibility::DESC.defaults.len() == 12);
};

/// Element identity & test automation handles (`testID`, DOM `id`, `slot`).
/// Kept separate from `Accessibility` so test-tagged nodes do not materialize a full a11y row.
#[derive(NvTable)]
#[nv_table(name = "nv.debug_id", storage = "sparse", flags = "publish")]
pub struct DebugId {
    #[effect(semantics)]
    pub test_id: Str,
    #[effect(semantics)]
    pub id: Str,
    #[effect(semantics)]
    pub slot: Str,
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
            "Interaction must stay 5 words (0 extra words for capability flags)"
        );
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Interaction>(n)
            .captures_text_keys(true)
            .roving_focus_group(true)
            .global_key_target(true);
        tx.commit_into(&mut changes);

        let row = store.row::<Interaction>(n);
        assert!(row.captures_text_keys());
        assert!(row.roving_focus_group());
        assert!(row.global_key_target());
        assert!(!row.focusable());
        assert!(!row.disabled());

        let mut tx = store.tx();
        tx.edit::<Interaction>(n).roving_focus_group(false);
        tx.commit_into(&mut changes);
        let row = store.row::<Interaction>(n);
        assert!(row.captures_text_keys());
        assert!(!row.roving_focus_group());
        assert!(row.global_key_target());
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
}
