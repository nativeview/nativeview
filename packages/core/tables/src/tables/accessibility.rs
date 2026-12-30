//! `Accessibility` and `DebugId` sparse tables plus cross-platform WAI-ARIA enums.

use nativeview_store::{NvTable, Res, Str, WordEnum};

use super::resources::AriaRelations;

/// Closed cross-platform accessibility role enum covering WAI-ARIA, Apple NSAccessibility,
/// Android AccessibilityNodeInfo, GTK4, and Flutter Semantics; wrap in `Option<AriaRole>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum AriaRole {
    /// Interactive button control (`role="button"`).
    Button = 0,
    /// Navigational hyperlink (`role="link"`).
    Link = 1,
    /// Section heading (`role="heading"`).
    Heading = 2,
    /// Static text node (`role="text"`).
    Text = 3,
    /// Graphic or image (`role="img"`).
    Image = 4,
    /// Editable text field (`role="textbox"`).
    TextBox = 5,
    /// Search text input (`role="searchbox"`).
    SearchBox = 6,
    /// Scrollable viewport region.
    ScrollArea = 7,
    /// Toggleable checkbox (`role="checkbox"`).
    Checkbox = 8,
    /// On/off toggle switch (`role="switch"`).
    Switch = 9,
    /// Single-select radio option (`role="radio"`).
    Radio = 10,
    /// Range slider input (`role="slider"`).
    Slider = 11,
    /// Tab selector item (`role="tab"`).
    Tab = 12,
    /// Container of [`AriaRole::Tab`] items (`role="tablist"`).
    TabList = 13,
    /// Content panel associated with a tab (`role="tabpanel"`).
    TabPanel = 14,
    /// Dialog window (`role="dialog"`).
    Dialog = 15,
    /// Interruptive confirmation/alert dialog (`role="alertdialog"`).
    AlertDialog = 16,
    /// Time-sensitive live alert (`role="alert"`).
    Alert = 17,
    /// Advisory status live region (`role="status"`).
    Status = 18,
    /// Contextual popup tooltip (`role="tooltip"`).
    Tooltip = 19,
    /// Navigation landmark (`role="navigation"`).
    Navigation = 20,
    /// Primary content landmark (`role="main"`).
    Main = 21,
    /// Self-contained composition (`role="article"`).
    Article = 22,
    /// Supporting landmark region (`role="complementary"`).
    Complementary = 23,
    /// Site-oriented header landmark (`role="banner"`).
    Banner = 24,
    /// Site-oriented footer landmark (`role="contentinfo"`).
    ContentInfo = 25,
    /// Form landmark container (`role="form"`).
    Form = 26,
    /// Named generic landmark (`role="region"`).
    Region = 27,
    /// Logical grouping of related UI elements (`role="group"`).
    Group = 28,
    /// List container (`role="list"`).
    List = 29,
    /// Item inside a [`AriaRole::List`] (`role="listitem"`).
    ListItem = 30,
    /// Selectable list widget (`role="listbox"`).
    ListBox = 31,
    /// Selectable choice inside a [`AriaRole::ListBox`] (`role="option"`).
    Option = 32,
    /// Menu action list (`role="menu"`).
    Menu = 33,
    /// Action item inside a [`AriaRole::Menu`] (`role="menuitem"`).
    MenuItem = 34,
    /// Visual or structural divider (`role="separator"`).
    Separator = 35,
    /// Decorative/structural container omitted from accessibility tree (`role="presentation"`).
    Presentation = 36,
    /// Tabular data container (`role="table"`).
    Table = 37,
    /// Row inside a table or grid (`role="row"`).
    Row = 38,
    /// Data cell inside a table row (`role="cell"`).
    Cell = 39,
    /// Column header cell (`role="columnheader"`).
    ColumnHeader = 40,
    /// Row header cell (`role="rowheader"`).
    RowHeader = 41,
    /// Inline code fragment (`role="code"`).
    Code = 42,
    /// Multi-line code block.
    CodeBlock = 43,
    /// Progress indicator (`role="progressbar"`).
    ProgressBar = 44,
    /// Composite text input with popup selector (`role="combobox"`).
    ComboBox = 45,
    /// Interactive 2D data grid (`role="grid"`).
    Grid = 46,
    /// Interactive cell inside a [`AriaRole::Grid`] (`role="gridcell"`).
    GridCell = 47,
    /// Group of mutually exclusive [`AriaRole::Radio`] controls (`role="radiogroup"`).
    RadioGroup = 48,
    /// Scalar gauge/meter (`role="meter"`).
    Meter = 49,
    /// Hierarchical tree container (`role="tree"`).
    Tree = 50,
    /// Item inside a [`AriaRole::Tree`] (`role="treeitem"`).
    TreeItem = 51,
    /// [`AriaRole::Grid`] whose rows open and close (`role="treegrid"`).
    TreeGrid = 52,
}

impl AriaRole {
    const ARIA_STRS: [&'static str; 53] = [
        "button", "link", "heading", "text", "img", "textbox", "searchbox", "region", "checkbox",
        "switch", "radio", "slider", "tab", "tablist", "tabpanel", "dialog", "alertdialog",
        "alert", "status", "tooltip", "navigation", "main", "article", "complementary", "banner",
        "contentinfo", "form", "region", "group", "list", "listitem", "listbox", "option", "menu",
        "menuitem", "separator", "presentation", "table", "row", "cell", "columnheader",
        "rowheader", "code", "codeblock", "progressbar", "combobox", "grid", "gridcell",
        "radiogroup", "meter", "tree", "treeitem", "treegrid",
    ];

    /// Canonical WAI-ARIA role token.
    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        Self::ARIA_STRS[self as usize]
    }

    /// Whether people use it: it needs a name, and has to be reachable without a pointer.
    #[inline]
    pub const fn is_control(self) -> bool {
        use AriaRole::{Button, Checkbox, ComboBox, Link, MenuItem, Option, Radio, SearchBox, Slider, Switch, Tab, TextBox};
        matches!(
            self,
            Button | Checkbox | ComboBox | Link | MenuItem | Option | Radio | SearchBox | Slider | Switch | Tab | TextBox
        )
    }

    /// Whether everything inside is only part of its name for screen readers (WAI-ARIA 1.2, "Children Presentational").
    /// They do not reach a control in there.
    #[inline]
    pub const fn has_presentational_children(self) -> bool {
        use AriaRole::{Button, Checkbox, Image, Meter, Option, ProgressBar, Radio, Separator, Slider, Switch, Tab};
        matches!(self, Button | Checkbox | Image | Meter | Option | ProgressBar | Radio | Separator | Slider | Switch | Tab)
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
            ("tree", AriaRole::Tree),
            ("treeitem", AriaRole::TreeItem),
            ("treegrid", AriaRole::TreeGrid),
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
    /// Explicitly false (`"false"`).
    False = 0,
    /// Explicitly true (`"true"`).
    True = 1,
    /// Partially checked / indeterminate (`"mixed"`).
    Mixed = 2,
}

impl From<bool> for AriaTriState {
    #[inline]
    fn from(on: bool) -> Self {
        if on { Self::True } else { Self::False }
    }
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
    /// Updates are not automatically announced (`"off"`).
    Off = 0,
    /// Updates are announced at the next graceful pause (`"polite"`).
    Polite = 1,
    /// Updates interrupt current speech immediately (`"assertive"`).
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
    /// Horizontally oriented widget (`"horizontal"`).
    Horizontal = 0,
    /// Vertically oriented widget (`"vertical"`).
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
    /// No automatic completion suggestions (`"none"`).
    None = 0,
    /// Inline completion text inserted into the input (`"inline"`).
    Inline = 1,
    /// Separate popup list of completion options (`"list"`).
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
    /// Element does not trigger a popup (`"false"`).
    None = 0,
    /// Element triggers a generic menu popup (`"true"`).
    True = 1,
    /// Element triggers a menu popup (`"menu"`).
    Menu = 2,
    /// Element triggers a listbox popup (`"listbox"`).
    Listbox = 3,
    /// Element triggers a tree popup (`"tree"`).
    Tree = 4,
    /// Element triggers a grid popup (`"grid"`).
    Grid = 5,
    /// Element triggers a dialog popup (`"dialog"`).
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
    /// Current page within a set of pages (`"page"`).
    Page = 0,
    /// Current step within a process (`"step"`).
    Step = 1,
    /// Current location within an environment or context (`"location"`).
    Location = 2,
    /// Current date within a calendar (`"date"`).
    Date = 3,
    /// Current time within a timetable (`"time"`).
    Time = 4,
    /// Current item within a generic set (`"true"`).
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
    /// Whether a [`AriaRole::List`] is ordered (`<ol>` instead of `<ul>`).
    #[effect(semantics, realize)]
    pub ordered: bool,
    /// Whether a [`AriaRole::List`] counts down (`<ol reversed>`).
    #[effect(semantics)]
    pub reversed: bool,
    /// Counter value of a [`AriaRole::List`]'s first item (`<ol start>`; `None` = `1`, or the
    /// item count when reversed).
    #[effect(semantics)]
    pub list_start: Option<i32>,
    /// Whether this dialog/container is modal (`aria-modal`).
    #[effect(semantics, realize)]
    pub modal: bool,
    /// Live region announcement politeness (`aria-live`).
    #[effect(semantics)]
    pub live: Option<AriaLive>,
    /// Widget orientation (`aria-orientation`).
    #[effect(semantics)]
    pub orientation: Option<AriaOrientation>,
    /// Input autocomplete mode (`aria-autocomplete`).
    #[effect(semantics)]
    pub autocomplete: Option<AriaAutoComplete>,
    /// Type of popup triggered by this node (`aria-haspopup`).
    #[effect(semantics)]
    pub has_popup: Option<AriaHasPopup>,
    /// Current item indicator (`aria-current`).
    #[effect(semantics)]
    pub current: Option<AriaCurrent>,
    /// Tri-state checked value (`aria-checked`).
    #[effect(semantics)]
    pub checked: Option<AriaTriState>,
    /// Tri-state selected value (`aria-selected`).
    #[effect(semantics)]
    pub selected: Option<AriaTriState>,
    /// Tri-state expanded value (`aria-expanded`).
    #[effect(semantics)]
    pub expanded: Option<AriaTriState>,
    /// Tri-state pressed value (`aria-pressed`).
    #[effect(semantics)]
    pub pressed: Option<AriaTriState>,
    /// Excludes this node and its subtree from the accessibility tree (`aria-hidden`).
    #[effect(semantics)]
    pub hidden: bool,
    /// Marks the control's value as failing validation (`aria-invalid`).
    #[effect(semantics)]
    pub invalid: bool,
    /// Indicates multiple descendants may be selected simultaneously (`aria-multiselectable`).
    #[effect(semantics)]
    pub multiselectable: bool,
    /// Indicates an element is being modified and assistive tech should wait (`aria-busy`).
    #[effect(semantics)]
    pub busy: bool,
    /// Indicates a textbox accepts multi-line input (`aria-multiline`).
    #[effect(semantics)]
    pub multiline: bool,
    /// Indicates an editable widget is not currently modifiable (`aria-readonly`).
    #[effect(semantics)]
    pub read_only: bool,
    /// Indicates user input is required on a form control before submission (`aria-required`).
    #[effect(semantics)]
    pub required: bool,
    /// HTML `hidden="until-found"`: visually collapsed & excluded from focus/a11y while closed,
    /// but searchable by browser/host find-in-page (emitting `beforematch` when revealed).
    #[effect(semantics, realize)]
    pub until_found: bool,
    /// Explicit accessible label (`aria-label`).
    #[effect(semantics)]
    pub label: Str,
    /// Supplementary usage hint / description (`aria-description` / platform hint).
    #[effect(semantics)]
    pub hint: Str,
    /// Human-readable text alternative for range values (`aria-valuetext`).
    #[effect(semantics)]
    pub value_text: Str,
    /// Keyboard shortcuts that activate or give focus to this element (`aria-keyshortcuts`).
    #[effect(semantics)]
    pub key_shortcuts: Str,
    /// Optional `aria-valuenow`.
    #[effect(semantics)]
    pub value_now: Option<f32>,
    /// Optional `aria-valuemin`.
    #[effect(semantics)]
    pub value_min: Option<f32>,
    /// Optional `aria-valuemax`.
    #[effect(semantics)]
    pub value_max: Option<f32>,
    /// ID-reference relations (`aria-controls`, `aria-labelledby`, `aria-describedby`, `aria-activedescendant`,
    /// `aria-owns`).
    #[effect(semantics)]
    pub relations: Res<AriaRelations>,
}

const _: () = {
    // ARIA flags/enums, list `ordered` / `reversed`, `until_found` and the `Option` presence bits
    // pack into 2 bitfield words; `list_start` (1) + 4 `Str` (8) + 3 `Option<f32>` (3) + `relations` (1) = 15 words.
    assert!(Accessibility::DESC.defaults.len() == 15);
};

/// Element identity & test automation handles (`testID`, DOM `id`, `slot`).
/// Kept separate from `Accessibility` so test-tagged nodes do not materialize a full a11y row.
#[derive(NvTable)]
#[nv_table(name = "nv.debug_id", storage = "sparse", flags = "publish")]
pub struct DebugId {
    /// Stable test automation identifier (`data-testid` / platform test tag).
    #[effect(semantics)]
    pub test_id: Str,
    /// Document-unique element identifier (used by anchors, `aria-labelledby`, and focus recovery).
    #[effect(semantics)]
    pub id: Str,
    /// Named slot identifier for composition and inspector labeling.
    #[effect(semantics)]
    pub slot: Str,
}
