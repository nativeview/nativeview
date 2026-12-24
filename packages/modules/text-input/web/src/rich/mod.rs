//! Fields with formatted text ([`TextInput::rich`](nativeview_text_input::TextInput)) as an element
//! the browser edits in place, with the real letters in it.
//!
//! `<input>` and `<textarea>` cannot draw bold or monospace letters. Drawn behind an invisible one,
//! such letters are wider than what the browser measures: the caret stands beside the text, and
//! lines break elsewhere. So a rich field is a `<div contenteditable>`:
//!
//! - **The model writes, the browser does not.** What can be canceled is canceled and applied to
//!   the text of the field ([`events`]).
//! - **Text being composed belongs to the browser** until the composition ends; then it is read.
//!   Keyboards on Android compose nearly every word.
//! - **What is canceled stays canceled**, also where a browser goes on regardless ([`guard`]).
//! - **Others write too**: spell checkers, translators, dictation. What they change in the text is
//!   taken over as typing, whatever else they change is put back ([`dom::RichFields::settle`]).
//!
//! Undo is the app's history. The keys always reach it. The menu of the browser does where the
//! browser offers it: Chrome and Firefox gray it out unless they recorded an edit of their own, which
//! only a composition is. Nothing on the page can change that.
//!
//! The server sends the text without `contenteditable`, so nobody types before the field listens.

#[cfg(target_arch = "wasm32")]
pub(crate) mod dom;
#[cfg(target_arch = "wasm32")]
pub(crate) mod events;
#[cfg(target_arch = "wasm32")]
mod guard;
#[cfg(target_arch = "wasm32")]
mod live;
#[cfg(target_arch = "wasm32")]
pub(crate) mod region;
mod runs;

use nativeview_backend_web::ResolvedNodeStyle;
use nativeview_store::NodeStore;
use nativeview_text_input::{
    InputKind, TextInputRef, TextInputSpan, effective_multiline, is_password_input, painted_spans,
};

pub use runs::write_rich_html;
pub(crate) use runs::{change, merge};

/// Key of the stylesheet rules of rich fields.
pub const RICH_STYLE_KEY: &str = "nv-text-input-rich";

/// Rules every rich field needs. A field of one line scrolls sideways and centers its text, as
/// `<input>` does.
pub const RICH_STYLE_RULES: &str = concat!(
    "[data-nv-rich]{display:block;white-space:pre-wrap;overflow-wrap:break-word;overflow:auto;",
    "cursor:text;-webkit-user-select:text;user-select:text}",
    "[data-nv-rich=\"line\"]{white-space:pre;overflow:hidden;align-content:center}",
    "[data-nv-rich][data-nv-empty]::before{content:attr(data-placeholder);",
    "color:var(--nv-placeholder-color,GrayText);float:inline-start;height:0;pointer-events:none}",
    "[data-nv-no-text]{-webkit-user-select:none;user-select:none}",
);

/// Whether the field is an element edited in place instead of an `<input>` or `<textarea>`.
/// Passwords, numbers, addresses, and whatever the browser fills in stay with its own controls.
#[inline]
pub fn is_rich(ti: TextInputRef<'_>) -> bool {
    ti.rich()
        && !is_password_input(ti)
        && matches!(ti.input_kind(), InputKind::Text | InputKind::Search)
        && ti.autofill().is_none()
}

/// `data-nv-rich` of a field: how its text wraps.
pub(crate) fn rich_kind(ti: TextInputRef<'_>) -> &'static str {
    if effective_multiline(ti) {
        "text"
    } else {
        "line"
    }
}

/// The spans the app gave the field.
pub(crate) fn spans_of(store: &NodeStore, ti: TextInputRef<'_>) -> Vec<TextInputSpan> {
    painted_spans(store, ti, false).map_or_else(Vec::new, |view| view.iter().collect())
}

/// Attributes of a rich field; `None` where the field does not have one. In a region, the region is
/// what a screen reader takes for the text box.
pub(crate) fn rich_attrs(
    ti: TextInputRef<'_>,
    in_region: bool,
) -> [(&'static str, Option<&str>); 5] {
    let yes = |on: bool| (on && !in_region).then_some("true");
    [
        ("data-nv-rich", Some(rich_kind(ti))),
        (
            "data-placeholder",
            Some(ti.placeholder()).filter(|p| !p.is_empty()),
        ),
        // Without it, a browser takes every editable element for one of several lines.
        (
            "aria-multiline",
            Some(if effective_multiline(ti) {
                "true"
            } else {
                "false"
            })
            .filter(|_| !in_region),
        ),
        ("aria-readonly", yes(ti.read_only())),
        ("aria-required", yes(ti.required())),
    ]
}

#[cfg(target_arch = "wasm32")]
/// What the user may do in a field.
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Rules {
    pub(crate) editable: bool,
    pub(crate) lines: bool,
    pub(crate) max_units: Option<usize>,
}

#[cfg(target_arch = "wasm32")]
impl Rules {
    pub(crate) fn of(ti: TextInputRef<'_>, disabled: bool) -> Self {
        Self {
            editable: !ti.read_only() && !disabled,
            lines: effective_multiline(ti),
            max_units: ti.max_length().map(usize::from),
        }
    }
}

pub(crate) fn resolve_rich_style(ti: TextInputRef<'_>, out: &mut ResolvedNodeStyle) {
    if is_rich(ti) {
        out.push_at_rule(RICH_STYLE_KEY, RICH_STYLE_RULES);
    }
}

/// Whether the browser holds text of a composition that must not be painted over.
pub(crate) fn owns_text(system: &crate::TextInputWebSystem, node: nativeview_abi::NodeId) -> bool {
    #[cfg(target_arch = "wasm32")]
    if let Some(field) = events::lock(&system.rich_fields).get(node) {
        return field.is_ahead();
    }
    let _ = (system, node);
    true
}
