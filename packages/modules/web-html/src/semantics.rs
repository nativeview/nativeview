//! HTML5 semantic element overrides, `<dialog>`/`<details>` open state, `[popover]`, and
//! Declarative Invoker Commands (`nv.html.semantics`, `nv.html.invoker`).

use nativeview_store::{NvTable, Str, WordEnum};

/// Structural HTML5 element tag override; wrap in `Option<SemanticElement>` (`None` = derive
/// from cross-platform core tables).
///
/// # Examples
///
/// ```rust
/// use nativeview_web_html::SemanticElement;
///
/// assert_eq!(SemanticElement::Dialog.as_html_tag(), "dialog");
/// assert_eq!(SemanticElement::parse("NAV"), Some(SemanticElement::Nav));
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum SemanticElement {
    /// `<dialog>` modal or non-modal dialog box.
    Dialog = 0,
    /// `<details>` disclosure widget.
    Details = 1,
    /// `<summary>` disclosure heading inside `<details>`.
    Summary = 2,
    /// `<form>` interactive form container.
    Form = 3,
    /// `<p>` paragraph block.
    Paragraph = 4,
    /// `<span>` inline phrasing container.
    Span = 5,
    /// `<strong>` strong importance text.
    Strong = 6,
    /// `<em>` emphasized text.
    Em = 7,
    /// `<s>` strikethrough text.
    Strike = 8,
    /// `<code>` inline code fragment.
    Code = 9,
    /// `<kbd>` keyboard input representation.
    Kbd = 10,
    /// `<br>` line break.
    Br = 11,
    /// `<pre>` preformatted text block.
    Pre = 12,
    /// `<table>` data table root.
    Table = 13,
    /// `<thead>` table header row group.
    Thead = 14,
    /// `<tbody>` table body row group.
    Tbody = 15,
    /// `<tr>` table row.
    Tr = 16,
    /// `<th>` table header cell.
    Th = 17,
    /// `<td>` table data cell.
    Td = 18,
    /// `<nav>` navigation landmark.
    Nav = 19,
    /// `<main>` main content landmark.
    Main = 20,
    /// `<article>` self-contained composition.
    Article = 21,
    /// `<aside>` complementary landmark.
    Aside = 22,
    /// `<header>` introductory header landmark.
    Header = 23,
    /// `<footer>` footer landmark.
    Footer = 24,
    /// `<section>` generic thematic section.
    Section = 25,
    /// `<button>` native HTML button element.
    Button = 26,
    /// `<label>` form control label element.
    Label = 27,
    /// `<tfoot>` table footer row group.
    Tfoot = 28,
    /// `<caption>` table title caption.
    Caption = 29,
    /// `<colgroup>` table column group.
    Colgroup = 30,
    /// `<col>` table column metadata element.
    Col = 31,
}

impl SemanticElement {
    /// Canonical HTML tag name.
    #[inline]
    pub const fn as_html_tag(self) -> &'static str {
        match self {
            Self::Dialog => "dialog",
            Self::Details => "details",
            Self::Summary => "summary",
            Self::Form => "form",
            Self::Paragraph => "p",
            Self::Span => "span",
            Self::Strong => "strong",
            Self::Em => "em",
            Self::Strike => "s",
            Self::Code => "code",
            Self::Kbd => "kbd",
            Self::Br => "br",
            Self::Pre => "pre",
            Self::Table => "table",
            Self::Thead => "thead",
            Self::Tbody => "tbody",
            Self::Tr => "tr",
            Self::Th => "th",
            Self::Td => "td",
            Self::Nav => "nav",
            Self::Main => "main",
            Self::Article => "article",
            Self::Aside => "aside",
            Self::Header => "header",
            Self::Footer => "footer",
            Self::Section => "section",
            Self::Button => "button",
            Self::Label => "label",
            Self::Tfoot => "tfoot",
            Self::Caption => "caption",
            Self::Colgroup => "colgroup",
            Self::Col => "col",
        }
    }

    /// Case-insensitive inverse of [`Self::as_html_tag`] (`None` for unknown tags).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        Self::ALL
            .iter()
            .copied()
            .find(|e| s.eq_ignore_ascii_case(e.as_html_tag()))
    }
}

/// HTML `<dialog closedby="...">` attribute value; wrap in `Option<ClosedBy>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum ClosedBy {
    /// Dismisses on light-dismiss outside clicks or close requests (`Esc`).
    Any = 0,
    /// Dismisses on platform close requests (`Esc` / Android Back) only.
    CloseRequest = 1,
    /// Disables automatic browser dismissal; only closed programmatically.
    None = 2,
}

impl ClosedBy {
    /// Canonical HTML `closedby` attribute value.
    #[inline]
    pub const fn as_html_attr(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::CloseRequest => "closerequest",
            Self::None => "none",
        }
    }
}

/// HTML `[popover="..."]` attribute value; wrap in `Option<PopoverMode>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum PopoverMode {
    /// Standard light-dismissing popover (`popover="auto"`).
    Auto = 0,
    /// Manually controlled popover without native light dismiss (`popover="manual"`).
    Manual = 1,
    /// Lightweight tooltip-style hint popover (`popover="hint"`).
    Hint = 2,
}

impl PopoverMode {
    /// Canonical HTML `popover` attribute value.
    #[inline]
    pub const fn as_html_attr(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Manual => "manual",
            Self::Hint => "hint",
        }
    }
}

/// HTML `[popovertargetaction="..."]` attribute value; wrap in `Option<PopoverAction>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum PopoverAction {
    /// Toggles the target popover between open and closed (`"toggle"`).
    Toggle = 0,
    /// Opens the target popover (`"show"`).
    Show = 1,
    /// Closes the target popover (`"hide"`).
    Hide = 2,
}

impl PopoverAction {
    /// Canonical HTML `popovertargetaction` attribute value.
    #[inline]
    pub const fn as_html_attr(self) -> &'static str {
        match self {
            Self::Toggle => "toggle",
            Self::Show => "show",
            Self::Hide => "hide",
        }
    }
}

/// HTML5 structural semantics, `<dialog>`/`<details>` `open` state, and `[popover]`.
///
/// # Examples
///
/// ```rust
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
/// use nativeview_web_html::{ClosedBy, HtmlSemantics, SemanticElement};
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let dlg = tx.create();
/// tx.set_children(NodeId::ROOT, &[dlg]);
/// tx.edit::<HtmlSemantics>(dlg)
///     .element(Some(SemanticElement::Dialog))
///     .closed_by(Some(ClosedBy::Any))
///     .open(true);
/// tx.commit_into(&mut ChangeSet::default());
///
/// let row = store.try_row::<HtmlSemantics>(dlg).unwrap();
/// assert_eq!(row.element(), Some(SemanticElement::Dialog));
/// assert!(row.open());
/// ```
#[derive(NvTable)]
#[nv_table(name = "nv.html.semantics", storage = "sparse", flags = "publish")]
pub struct HtmlSemantics {
    /// Explicit HTML5 tag override (`None` inherits from core tables).
    #[effect(realize, semantics)]
    pub element: Option<SemanticElement>,
    /// Native HTML `open` state for `<dialog>` and `<details>` elements.
    #[effect(semantics)]
    pub open: bool,
    /// `<dialog closedby="...">` dismissal policy.
    #[effect(semantics)]
    pub closed_by: Option<ClosedBy>,
    /// Top-layer `[popover]` behavior (`auto`, `manual`, or `hint`).
    #[effect(semantics, realize)]
    pub popover: Option<PopoverMode>,
    /// Invoker button `[popovertargetaction]` behavior.
    #[effect(semantics)]
    pub popover_action: Option<PopoverAction>,
    /// Controlled open flag mirrored to `data-nv-open` for `[popover]` elements.
    #[effect(semantics)]
    pub data_nv_open: bool,
}

/// HTML5 Declarative Invoker Commands (`command`, `commandfor`, `popovertarget`).
#[derive(NvTable)]
#[nv_table(name = "nv.html.invoker", storage = "sparse", flags = "publish")]
pub struct HtmlInvoker {
    /// Target element ID for the `popovertarget` attribute.
    #[effect(semantics)]
    pub popover_target: Str,
    /// Target element ID for the `commandfor` invoker attribute.
    #[effect(semantics)]
    pub command_for: Str,
    /// Built-in or custom command name for the `command` attribute (e.g. `"show-modal"`).
    #[effect(semantics)]
    pub command: Str,
}
