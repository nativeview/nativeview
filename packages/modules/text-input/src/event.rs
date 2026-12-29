//! Events emitted by the [`TextInput`] table (`nv.text_input`) and [`EventBatchBuf`] encoding /
//! decoding helpers.

use nativeview_abi::{
    EventBatchBuf, EventEnum, EventFlags, NodeId, NvAbi, SurfaceId, TimestampUs, ValidatedEvent,
};

use crate::{
    TextInput, TextSelection, TextSelectionRect, decode_selection_payload,
    decode_selection_rect_payload, encode_selection_payload, encode_selection_rect_payload,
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
        self.push_event_text(
            nativeview_abi::TableEventInput {
                table: TextInput::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [0; 6],
            },
            TextInputEvent::Change,
            text,
        );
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
        self.push_event_text(
            nativeview_abi::TableEventInput {
                table: TextInput::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [0; 6],
            },
            TextInputEvent::Submit,
            text,
        );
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
        self.push_event_text(
            nativeview_abi::TableEventInput {
                table: TextInput::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [0; 6],
            },
            event,
            text,
        );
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

const _: () = assert!(core::mem::size_of::<TextInputEvent>() == 1);
const _: () = assert!(TextInputEvent::COUNT == 7);
const _: () = assert!(TextInputEvent::EVENT_SET.flags);
