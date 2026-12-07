//! HTML `<form>` container and form-associated control schemas (`nv.html.form`,
//! `nv.html.form_control`).

use nativeview_abi::{
    EventBatchBuf, EventEnum, EventFlags, NodeId, SurfaceId, TimestampUs, ValidatedEvent,
};
use nativeview_store::{NvTable, Str, WordEnum};

/// HTML `<form method="...">` / `formmethod` value; wrap in `Option<FormMethod>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum FormMethod {
    /// HTTP GET submission (`"get"`).
    Get = 0,
    /// HTTP POST submission (`"post"`).
    Post = 1,
    /// Closes an enclosing `<dialog>` without network submission (`"dialog"`).
    Dialog = 2,
}

impl FormMethod {
    /// Canonical HTML `method` / `formmethod` attribute value.
    #[inline]
    pub const fn as_html_attr(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Post => "post",
            Self::Dialog => "dialog",
        }
    }
}

/// HTML `<form enctype="...">` value; wrap in `Option<FormEnctype>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum FormEnctype {
    /// URL-encoded key/value pairs (`"application/x-www-form-urlencoded"`).
    UrlEncoded = 0,
    /// Multipart MIME encoding for file uploads (`"multipart/form-data"`).
    Multipart = 1,
    /// Unencoded plain text (`"text/plain"`).
    Plain = 2,
}

impl FormEnctype {
    /// Canonical HTML `enctype` attribute value.
    #[inline]
    pub const fn as_html_attr(self) -> &'static str {
        match self {
            Self::UrlEncoded => "application/x-www-form-urlencoded",
            Self::Multipart => "multipart/form-data",
            Self::Plain => "text/plain",
        }
    }
}

/// Events emitted by the [`HtmlForm`] table (`nv.html.form`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum)]
pub enum HtmlFormEvent {
    /// Form submission triggered by user activation or Enter key.
    Submit = 0,
}

/// HTML `<form>` container metadata (`nv.html.form`).
///
/// # Examples
///
/// ```rust
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
/// use nativeview_web_html::{FormMethod, HtmlForm};
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let form = tx.create();
/// tx.set_children(NodeId::ROOT, &[form]);
/// tx.edit::<HtmlForm>(form)
///     .action("/api/subscribe")
///     .method(Some(FormMethod::Post));
/// tx.commit_into(&mut ChangeSet::default());
///
/// let row = store.try_row::<HtmlForm>(form).unwrap();
/// assert_eq!(row.action(), "/api/subscribe");
/// assert_eq!(row.method(), Some(FormMethod::Post));
/// ```
#[derive(NvTable)]
#[nv_table(
    name = "nv.html.form",
    storage = "sparse",
    flags = "publish",
    events = HtmlFormEvent
)]
pub struct HtmlForm {
    /// Submission target URL (`action` attribute).
    #[effect(semantics)]
    pub action: Str,
    /// Browsing context name (`target` attribute, e.g. `"_blank"`).
    #[effect(semantics)]
    pub target: Str,
    /// Form identifier name (`name` attribute).
    #[effect(semantics)]
    pub name: Str,
    /// Submission HTTP or dialog method (`method` attribute).
    #[effect(semantics)]
    pub method: Option<FormMethod>,
    /// Payload encoding MIME type (`enctype` attribute).
    #[effect(semantics)]
    pub enctype: Option<FormEnctype>,
    /// Skips native browser constraint validation when `true` (`novalidate`).
    #[effect(semantics)]
    pub novalidate: bool,
}

/// Extension helpers for emitting [`HtmlFormEvent`] records into an [`EventBatchBuf`].
pub trait HtmlFormEventBufExt {
    /// Appends an [`HtmlFormEvent::Submit`] record for `node` carrying serialized payload `text`.
    fn push_form_submit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
    );
}

impl HtmlFormEventBufExt for EventBatchBuf {
    #[inline]
    fn push_form_submit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
    ) {
        self.push_event_text(
            HtmlForm::KEY,
            surface,
            node,
            timestamp,
            HtmlFormEvent::Submit,
            EventFlags::EMPTY,
            [0; 6],
            text,
        );
    }
}

/// Decodes a [`ValidatedEvent`] as an [`HtmlFormEvent`] when its table key is [`HtmlForm::KEY`].
#[inline(always)]
pub fn html_form_event(ev: &ValidatedEvent<'_>) -> Option<HtmlFormEvent> {
    ev.as_event(HtmlForm::KEY)
}

/// HTML `<button type="...">` value; wrap in `Option<ButtonType>` for unset.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum ButtonType {
    /// Plain clickable button with no default form behavior (`"button"`).
    Button = 0,
    /// Submits the associated `<form>` (`"submit"`).
    Submit = 1,
    /// Resets controls in the associated `<form>` to their initial values (`"reset"`).
    Reset = 2,
}

impl ButtonType {
    /// Canonical HTML button `type` attribute value.
    #[inline]
    pub const fn as_html_attr(self) -> &'static str {
        match self {
            Self::Button => "button",
            Self::Submit => "submit",
            Self::Reset => "reset",
        }
    }
}

/// HTML form-associated button/control attributes (`name`, `form`, `type`, `value`, `formaction`, `formmethod`).
#[derive(NvTable)]
#[nv_table(name = "nv.html.form_control", storage = "sparse", flags = "publish")]
pub struct HtmlFormControl {
    /// Form field key emitted during submission (`name` attribute).
    #[effect(semantics)]
    pub name: Str,
    /// Associated `<form>` element ID (`form` attribute).
    #[effect(semantics)]
    pub form: Str,
    /// Control value submitted with the form (`value` attribute).
    #[effect(semantics)]
    pub value: Str,
    /// Override submission URL for submit buttons (`formaction` attribute).
    #[effect(semantics)]
    pub form_action: Str,
    /// Native button type (`button`, `submit`, or `reset`).
    #[effect(semantics)]
    pub button_type: Option<ButtonType>,
    /// Override submission method for submit buttons (`formmethod` attribute).
    #[effect(semantics)]
    pub form_method: Option<FormMethod>,
}
