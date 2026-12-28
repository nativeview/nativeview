//! Cross-platform text input schema (`nv.text_input`), keyboard and autofill hints, UTF-8
//! selection coordinates, IME events, and inline styled spans for
//! [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-text-input` defines the published [`TextInput`] table, [`TextInputEvent`] ABI enum,
//! [`InputKind`], [`InputMode`], and [`AutofillHint`] vocabularies, [`TextSelection`] helpers, and
//! [`TextInputSpans`] flat resources consumed by the Web, Skia, Apple (AppKit/UIKit/SwiftUI),
//! Android (Views/Compose), Windows, GTK4, Qt, and Flutter leaves. Centralizing
//! [`is_password_input`] and [`effective_multiline`] keeps masking, multiline layout, and IME
//! semantics identical across every backend.
//!
//! ![nativeview-text-input Editing, IME, and Password Masking](https://nativeview.org/assets/docs/module-text-input.svg)
//!
//! ## Quick Start
//!
//! Populate a [`TextInput`] row inside a `NodeStore`, verify password/multiline rules, and emit
//! [`TextInputEvent`] records into an [`EventBatchBuf`]:
//!
//! ```rust
//! use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//! use nativeview_text_input::{
//!     effective_multiline, is_password_input, AutofillHint, InputKind, InputMode, TextInput,
//!     TextInputEvent, TextInputEventBufExt,
//! };
//!
//! fn main() {
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let node = tx.create();
//!     tx.set_children(NodeId::ROOT, &[node]);
//!     tx.edit::<TextInput>(node)
//!         .placeholder("Passphrase")
//!         .secure(true)
//!         .multiline(true) // Ignored because secure password inputs stay single-line.
//!         .input_kind(InputKind::Password)
//!         .input_mode(InputMode::Text)
//!         .autofill(Some(AutofillHint::CurrentPassword))
//!         .listen(TextInputEvent::Change)
//!         .listen(TextInputEvent::Submit);
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     let row = store.try_row::<TextInput>(node).expect("text input row");
//!     assert!(is_password_input(row));
//!     assert!(!effective_multiline(row));
//!
//!     let mut events = EventBatchBuf::new();
//!     events.push_text_change(SurfaceId::ROOT, node, TimestampUs(100), "secret");
//!     assert!(!events.is_empty());
//! }
//! ```
//!
//! ## Supported Platforms
//!
//! Backed by native controls and custom renderers across Web (`<input>`/`<textarea>`), Skia
//! (`cosmic-text`), Apple (`NSTextField`/`UITextField`/SwiftUI), Android (`EditText`/Compose),
//! Windows (`EDIT`/`RICHEDIT50W`), Linux GTK4 (`GtkEntry`/`GtkTextView`), Qt (`QLineEdit`/`QQuickItem`),
//! Flutter (`EditableText`), and headless Rust/`NodeStore` tests.
//!
//! ## Guides
//!
//! See the full app-developer guides at
//! [nativeview.org/docs/modules/text-input](https://nativeview.org/docs/modules/text-input)
//! (field configuration, password rules, UTF-8/UTF-16 selection, IME composition, styled spans,
//! and headless testing).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod controlled;
pub mod conversation;
#[cfg(feature = "editing")]
pub mod editing;
pub mod hints;
pub mod rect;
pub mod region;
pub mod selection;
pub mod spans;

use nativeview_abi::{
    EventBatchBuf, EventEnum, EventFlags, Key64, NodeId, NvAbi, SurfaceId, TimestampUs,
    ValidatedEvent,
};
use nativeview_store::{NodeStore, NvTable, Res, ResourceId, Rgba, Str};

pub use controlled::{ControlledText, TEXT_INPUT_CONTROLLED_POLICY, TEXT_INPUT_MAX_IN_FLIGHT};
pub use conversation::{
    ConversationContext, ConversationContextView, ConversationEntriesIter, ConversationEntry,
    ConversationEntryRef, ConversationFlags, ConversationKind, ConversationParticipant,
    ConversationParticipantRef, ConversationParticipantsIter, ConversationStrIter, UnixTimestampMs,
    MAX_TEXT_INPUT_CONVERSATION_ENTRIES, MAX_TEXT_INPUT_CONVERSATION_IDS,
    MAX_TEXT_INPUT_CONVERSATION_ID_BYTES, MAX_TEXT_INPUT_CONVERSATION_PARTICIPANTS,
    MAX_TEXT_INPUT_CONVERSATION_TEXT_BYTES, MAX_TEXT_INPUT_CONVERSATION_WORDS,
    TEXT_INPUT_CONVERSATION_FLAG_IS_JUNK,
    TEXT_INPUT_CONVERSATION_FLAG_RESPONSE_HAS_CUSTOM_SIGNATURE,
    TEXT_INPUT_CONVERSATION_HASH_START_WORD, TEXT_INPUT_CONVERSATION_HEADER_WORDS,
    TEXT_INPUT_CONVERSATION_KIND_MAIL, TEXT_INPUT_CONVERSATION_KIND_MESSAGE,
    TEXT_INPUT_CONVERSATION_POLICY,
};
pub use hints::{AutofillHint, InputKind, InputMode};
pub use rect::{
    decode_selection_rect_payload, encode_selection_rect_payload, TextRectQuery, TextSelectionRect,
};
pub use region::{
    RegionCommand, RegionSelection, TextCommand, TextPlace, TextRegion, TextRegionEvent,
    TextRegionEventBufExt, TextRegionRef, TextRegionValue, region_fields, region_of,
};

/// Returns `true` when `region` has a [`TextRegion`] table marked read-only.
#[inline]
pub fn is_region_read_only(store: &NodeStore, region: NodeId) -> bool {
    store
        .try_row::<TextRegion>(region)
        .is_some_and(|row| row.read_only())
}
pub use selection::{
    decode_selection_payload, encode_selection_payload, utf16_offset_to_utf8_byte,
    utf8_byte_to_utf16_offset, TextSelection, TEXT_INPUT_EVENT_SELECTION_PRESENT,
    TEXT_INPUT_RECT_FLAG_CLIPPED, TEXT_INPUT_RECT_FLAG_COMPOSING, TEXT_INPUT_RECT_FLAG_PRESENT,
    TEXT_INPUT_RECT_FLAG_RANGE, TEXT_INPUT_RECT_FLAG_RTL, TEXT_INPUT_RECT_QUERY_LIVE,
};
pub use spans::{
    clamp_span_to_text, painted_spans, TextInputSpan, TextInputSpanFlags, TextInputSpans, TextInputSpansIter,
    TextInputSpansView, MAX_TEXT_INPUT_SPANS, MAX_TEXT_INPUT_SPAN_FONT_WEIGHT,
    TEXT_INPUT_SPANS_HEADER_WORDS, TEXT_INPUT_SPANS_POLICY, TEXT_INPUT_SPAN_ENTRY_WORDS,
    TEXT_INPUT_SPAN_FLAG_ITALIC, TEXT_INPUT_SPAN_FLAG_MONOSPACE,
    TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH, TEXT_INPUT_SPAN_FLAG_UNDERLINE,
};

/// Events emitted by the [`TextInput`] table (`nv.text_input`).
///
/// # Examples
///
/// ```rust
/// use nativeview_abi::EventSet;
/// use nativeview_text_input::TextInputEvent;
///
/// let listening: EventSet<TextInputEvent> = TextInputEvent::Change | TextInputEvent::Submit;
/// assert!(listening.contains(TextInputEvent::Change));
/// assert!(!listening.contains(TextInputEvent::CompositionStart));
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvTextInputEvent", c_prefix = "NV_TEXT_INPUT_EVENT_")]
pub enum TextInputEvent {
    /// Text value changed after user editing or committed IME input.
    Change = 0,
    /// User submitted the input (e.g. pressing Return/Enter on single-line fields).
    Submit = 1,
    /// IME composition session started.
    CompositionStart = 2,
    /// IME pre-edit composition string updated.
    CompositionUpdate = 3,
    /// IME composition session finished and committed text.
    CompositionEnd = 4,
    /// Caret position or text selection range changed (`payload[0..2] = [anchor_utf8, focus_utf8]`).
    SelectionChange = 5,
    /// Caret or selection bounding rectangle in surface logical coordinates
    /// (`payload[0..6] = [x_bits, y_bits, w_bits, h_bits, flags, query_gen]`).
    SelectionRect = 6,
}

/// Text input field (`nv.text_input`).
///
/// # Examples
///
/// ```rust
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
/// use nativeview_text_input::{InputKind, TextInput};
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let node = tx.create();
/// tx.set_children(NodeId::ROOT, &[node]);
/// tx.edit::<TextInput>(node).value("hello@example.com").input_kind(InputKind::Email);
/// tx.commit_into(&mut ChangeSet::default());
///
/// let row = store.try_row::<TextInput>(node).unwrap();
/// assert_eq!(row.value(), "hello@example.com");
/// assert_eq!(row.input_kind(), InputKind::Email);
/// ```
#[derive(NvTable)]
#[nv_table(
    name = "nv.text_input",
    storage = "sparse",
    flags = "publish | no_inline_context | inherits_typography",
    priority = 40,
    events = TextInputEvent
)]
pub struct TextInput {
    /// Current text value displayed in the input field.
    #[effect(measure, paint, semantics)]
    pub value: Str,
    /// Placeholder hint shown when [`Self::value`] is empty.
    #[effect(paint, semantics)]
    pub placeholder: Str,
    /// Optional regular-expression validation pattern.
    #[effect(semantics)]
    pub pattern: Str,
    /// Whether the input accepts multiple lines of text (suppressed for password fields).
    #[effect(realize, measure, semantics)]
    pub multiline: bool,
    /// Whether entered characters are masked as a password field.
    #[effect(realize, paint, semantics)]
    pub secure: bool,
    /// Whether the text can be focused and selected but not edited.
    #[effect(semantics)]
    pub read_only: bool,
    /// Whether the field must be non-empty for form validation.
    #[effect(semantics)]
    pub required: bool,
    /// Semantic field kind (`Text`, `Email`, `Password`, `Search`, etc.).
    #[effect(layout, paint, semantics)]
    pub input_kind: InputKind,
    /// Virtual keyboard layout hint (`Text`, `Numeric`, `Decimal`, `Email`, etc.).
    #[effect(semantics)]
    pub input_mode: InputMode,
    /// Optional platform autofill / password-manager / OTP hint.
    #[effect(semantics)]
    pub autofill: Option<AutofillHint>,
    /// Optional minimum character length (`None` = unconstrained).
    #[effect(semantics)]
    pub min_length: Option<u16>,
    /// Optional maximum character length (`None` = unconstrained).
    #[effect(semantics)]
    pub max_length: Option<u16>,
    /// Explicit controlled-input reset generation counter (`0` = default / normal sync).
    ///
    /// Leave unchanged during normal typing so same-generation publishes absorb delayed in-flight
    /// user-edit echoes without clobbering newer input. Increment (`wrapping_add(1)`) whenever the
    /// application explicitly replaces or resets the field value: any change to `value_gen`
    /// bypasses and clears the in-flight echo queue and writes `value` to the host control even
    /// when `value` matches an earlier local edit or the previous committed value.
    #[effect(paint)]
    pub value_gen: u32,
    /// Optional styled attributed-string spans (`nv.res.text_input_spans`), suppressed on
    /// password fields ([`is_password_input`]).
    #[effect(measure, paint)]
    pub spans: Res<TextInputSpans>,
    /// Programmatic selection anchor (UTF-8 byte offset), applied when [`Self::selection_gen`]
    /// advances to a non-zero value.
    #[effect(paint, semantics)]
    pub selection_start: u32,
    /// Programmatic selection focus / active caret (UTF-8 byte offset), applied when
    /// [`Self::selection_gen`] advances to a non-zero value.
    #[effect(paint, semantics)]
    pub selection_end: u32,
    /// Explicit controlled-selection generation counter (`0` = host-owned; bump to command
    /// native hosts to apply `(selection_start, selection_end)` after any `value`/`value_gen` sync).
    #[effect(paint)]
    pub selection_gen: u32,
    /// Optional conversation context (`nv.res.conversation_context`) for OS keyboard / Smart
    /// Reply / writing-tools suggestions, strictly suppressed on password fields
    /// ([`is_password_input`]).
    #[effect(semantics)]
    pub conversation_context: Res<ConversationContext>,
    /// Optional placeholder ink color (`None` = platform default / muted text ink).
    #[effect(paint)]
    pub placeholder_color: Option<Rgba>,
    /// Whether the field may carry [`Self::spans`], now or later. Say so from the start: on Web a
    /// field with formatted text is another element than a plain one, and a first bold word must
    /// not replace the element that has the focus. Web shows no spans without it, and none in
    /// passwords, numbers, addresses, and fields with an [`Self::autofill`] hint, which stay
    /// `<input>`s.
    #[effect(realize)]
    pub rich: bool,
    /// Start UTF-8 byte offset for an explicit [`TextInputEvent::SelectionRect`] query
    /// (`TEXT_INPUT_RECT_QUERY_LIVE` = live active caret/selection).
    #[effect(paint)]
    pub rect_query_start: u32,
    /// End UTF-8 byte offset for an explicit [`TextInputEvent::SelectionRect`] query.
    #[effect(paint)]
    pub rect_query_end: u32,
    /// Explicit caret/selection bounding-rect query generation counter (`0` = no explicit query;
    /// bump to command the host to answer with [`TextInputEvent::SelectionRect`] echoing this
    /// generation in `payload[5]`).
    #[effect(paint)]
    pub rect_query_gen: u32,
}

/// Extension helpers for emitting [`TextInputEvent`] records into an [`EventBatchBuf`].
///
/// # Examples
///
/// ```rust
/// use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
/// use nativeview_text_input::TextInputEventBufExt;
///
/// let mut buf = EventBatchBuf::new();
/// buf.push_submit(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(42), "query");
/// assert_eq!(buf.len(), 1);
/// ```
pub trait TextInputEventBufExt {
    /// Appends a [`TextInputEvent::Change`] record carrying the updated `text`.
    fn push_text_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
    );
    /// Appends a [`TextInputEvent::Change`] record carrying both `text` and the post-edit
    /// [`TextSelection`] atomically in the inline payload.
    fn push_text_change_with_selection(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
        selection: TextSelection,
    );
    /// Appends a [`TextInputEvent::SelectionChange`] record carrying `selection`.
    fn push_selection_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        selection: TextSelection,
    );
    /// Appends a [`TextInputEvent::SelectionRect`] record carrying `rect`.
    fn push_selection_rect(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        rect: TextSelectionRect,
    );
    /// Appends a [`TextInputEvent::Submit`] record carrying the submitted `text`.
    fn push_submit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
    );
    /// Appends an IME composition event (`CompositionStart`, `CompositionUpdate`, or `CompositionEnd`).
    fn push_composition(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: TextInputEvent,
        text: &str,
    );
}

impl TextInputEventBufExt for EventBatchBuf {
    #[inline]
    fn push_text_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
    ) {
        self.push_event_text(nativeview_abi::TableEventInput { table: TextInput::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [0; 6] }, TextInputEvent::Change, text);
    }

    #[inline]
    fn push_text_change_with_selection(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
        selection: TextSelection,
    ) {
        self.push_event_text(
            nativeview_abi::TableEventInput {
                table: TextInput::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: encode_selection_payload(selection),
            },
            TextInputEvent::Change,
            text,
        );
    }

    #[inline]
    fn push_selection_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        selection: TextSelection,
    ) {
        self.push_event(
            nativeview_abi::TableEventInput {
                table: TextInput::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: encode_selection_payload(selection),
            },
            TextInputEvent::SelectionChange,
            &[],
        );
    }

    #[inline]
    fn push_selection_rect(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        rect: TextSelectionRect,
    ) {
        self.push_event(
            nativeview_abi::TableEventInput {
                table: TextInput::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: encode_selection_rect_payload(rect),
            },
            TextInputEvent::SelectionRect,
            &[],
        );
    }

    #[inline]
    fn push_submit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &str,
    ) {
        self.push_event_text(nativeview_abi::TableEventInput { table: TextInput::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [0; 6] }, TextInputEvent::Submit, text);
    }

    #[inline]
    fn push_composition(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: TextInputEvent,
        text: &str,
    ) {
        self.push_event_text(nativeview_abi::TableEventInput { table: TextInput::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [0; 6] }, event, text);
    }
}

/// Decodes a [`ValidatedEvent`] as a [`TextInputEvent`] when its table key is [`TextInput::KEY`].
#[inline(always)]
pub fn text_input_event(ev: &ValidatedEvent<'_>) -> Option<TextInputEvent> {
    ev.as_event(TextInput::KEY)
}

/// Decodes an explicit [`TextSelection`] carried on a [`TextInputEvent::SelectionChange`] or
/// [`TextInputEvent::Change`] event.
#[inline(always)]
pub fn text_input_selection(ev: &ValidatedEvent<'_>) -> Option<TextSelection> {
    match text_input_event(ev)? {
        TextInputEvent::SelectionChange | TextInputEvent::Change => {
            decode_selection_payload(&ev.payload())
        }
        _ => None,
    }
}

/// Decodes a [`TextSelectionRect`] carried on a [`TextInputEvent::SelectionRect`] event.
#[inline(always)]
pub fn text_input_selection_rect(ev: &ValidatedEvent<'_>) -> Option<TextSelectionRect> {
    match text_input_event(ev)? {
        TextInputEvent::SelectionRect => decode_selection_rect_payload(&ev.payload()),
        _ => None,
    }
}

/// Whether a field may show formatted text: it is [`TextInput::rich`], and no password, number,
/// address, or field with an [`TextInput::autofill`] hint.
#[inline]
pub fn is_rich(row: TextInputRef<'_>) -> bool {
    row.rich()
        && !is_password_input(row)
        && matches!(row.input_kind(), InputKind::Text | InputKind::Search)
        && row.autofill().is_none()
}

/// The single password rule: a [`TextInput`] is a password field when it is `secure` **or** has
/// [`InputKind::Password`] (`secure` can be cleared while `type="password"` stays).
///
/// # Examples
///
/// ```rust
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
/// use nativeview_text_input::{is_password_input, InputKind, TextInput};
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let node = tx.create();
/// tx.set_children(NodeId::ROOT, &[node]);
/// tx.edit::<TextInput>(node).input_kind(InputKind::Password);
/// tx.commit_into(&mut ChangeSet::default());
///
/// assert!(is_password_input(store.try_row::<TextInput>(node).unwrap()));
/// ```
#[inline]
pub fn is_password_input(ti: TextInputRef<'_>) -> bool {
    ti.secure() || ti.input_kind() == InputKind::Password
}

/// The single multiline rule: a [`TextInput`] is effectively multiline only when `multiline` is
/// set **and** it is not a password input (so `secure && multiline` or `Password && multiline`
/// never degrades to plaintext `<textarea>` or accepts pasted `\n`/`\t`).
///
/// # Examples
///
/// ```rust
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
/// use nativeview_text_input::{effective_multiline, TextInput};
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let node = tx.create();
/// tx.set_children(NodeId::ROOT, &[node]);
/// tx.edit::<TextInput>(node).multiline(true).secure(true);
/// tx.commit_into(&mut ChangeSet::default());
///
/// assert!(!effective_multiline(store.try_row::<TextInput>(node).unwrap()));
/// ```
#[inline]
pub fn effective_multiline(ti: TextInputRef<'_>) -> bool {
    ti.multiline() && !is_password_input(ti)
}

/// Returns the effective `nv.res.conversation_context` [`ResourceId`] for `ti`, strictly
/// suppressing it (returning [`ResourceId::NONE`]) whenever [`is_password_input`] is true so
/// password fields never leak conversation context to OS keyboards or on-device AI.
#[inline]
pub fn effective_conversation_context_id(ti: TextInputRef<'_>) -> ResourceId {
    if is_password_input(ti) {
        ResourceId::NONE
    } else {
        ti.conversation_context()
    }
}

/// Resolves the effective [`ConversationContextView`] for `ti` from `store`, strictly suppressing
/// it (returning `None`) whenever [`is_password_input`] is true.
#[inline]
pub fn effective_conversation_context<'a>(
    store: &'a NodeStore,
    ti: TextInputRef<'_>,
) -> Option<ConversationContextView<'a>> {
    let id = effective_conversation_context_id(ti);
    if id.is_none() {
        return None;
    }
    store.resource::<ConversationContext>(id)
}

const _: () = assert!(TextInput::DESC.key.0 == Key64::of("nv.text_input").0);
const _: () = assert!(TextInput::DESC.words() == 24);
const _: () = assert!(TextInput::DESC.events_word == 0);
const _: () = assert!(TextInput::DESC.fields.len() == 23);
const _: () = assert!(
    (TextInput::DESC.flags & nativeview_abi::table::table_flags::INHERITS_TYPOGRAPHY) != 0
);
const _: () = assert!(core::mem::size_of::<TextInputEvent>() == 1);
const _: () = assert!(TextInputEvent::COUNT == 7);
const _: () = assert!(TextInputEvent::EVENT_SET.flags);

#[cfg(test)]
mod tests;
#[cfg(test)]
mod rect_tests;

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}
    #[doc = include_str!("../docs/selection-ime-and-spans.mdx")]
    mod selection_ime_and_spans {}
    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
    #[doc = include_str!("../docs/conversation-context.mdx")]
    mod conversation_context {}
}
