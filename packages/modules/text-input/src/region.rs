//! Several text fields read as one text ([`TextRegion`], `nv.text_region`).
//!
//! The container of the fields carries the table. A selection goes from a place in one field to a
//! place in another, arrows cross from field to field, and what no field can do alone arrives at
//! the container as a [`TextCommand`] with the range it is about. Typing and deleting inside one
//! field stays a [`Change`](crate::TextInputEvent::Change) of that field.

use nativeview_abi::{
    EventBatchBuf, EventEnum, NodeId, NvAbi, SurfaceId, TableEventInput, TimestampUs,
    ValidatedEvent,
};
use nativeview_store::{NodeStore, NvTable};

use crate::{TextInput, is_rich};

/// Events of a [`TextRegion`], sent to its container.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvTextRegionEvent", c_prefix = "NV_TEXT_REGION_EVENT_")]
pub enum TextRegionEvent {
    /// The user asks for a [`TextCommand`] over a [`RegionSelection`]; the text comes along.
    Command = 0,
    /// The caret or the selection moved ([`RegionSelection`]).
    SelectionChange = 1,
}

/// What the user asks for where one field cannot answer alone.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvAbi)]
#[nativeview_abi(name = "NvTextCommand", c_prefix = "NV_TEXT_COMMAND_")]
pub enum TextCommand {
    /// Put the text in place of the range. A line break in it parts the field it falls into.
    Insert = 0,
    /// Delete the range. At the edge of a field it reaches into the next one, so both join.
    Delete = 1,
    /// Take back the last step.
    Undo = 2,
    /// Do it again.
    Redo = 3,
    /// Put the range on the clipboard.
    Copy = 4,
    /// Put the range on the clipboard and delete it.
    Cut = 5,
    /// Put the clipboard, or what was dropped, in place of the range: plain and as HTML.
    Paste = 6,
}

impl TextCommand {
    /// Every command, in the order of its number.
    pub const ALL: [Self; 7] = [
        Self::Insert,
        Self::Delete,
        Self::Undo,
        Self::Redo,
        Self::Copy,
        Self::Cut,
        Self::Paste,
    ];

    /// The command with this number.
    pub fn from_word(word: u32) -> Option<Self> {
        Self::ALL.get(word as usize).copied()
    }
}

/// A place in one of the fields: before a byte of its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextPlace {
    /// The field.
    pub field: NodeId,
    /// UTF-8 byte offset.
    pub offset: u32,
}

impl TextPlace {
    /// The place before byte `offset` of `field`.
    pub const fn new(field: NodeId, offset: u32) -> Self {
        Self { field, offset }
    }
}

/// From where the user began to select to where the caret is. In a [`RegionCommand`] the anchor
/// always comes first in the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RegionSelection {
    /// Where the selection began.
    pub anchor: TextPlace,
    /// Where the caret is.
    pub focus: TextPlace,
}

impl RegionSelection {
    /// A caret at `place`.
    pub const fn caret(place: TextPlace) -> Self {
        Self {
            anchor: place,
            focus: place,
        }
    }

    /// Whether nothing is selected.
    pub fn is_caret(&self) -> bool {
        self.anchor == self.focus
    }

    fn payload(self, command: u32, plain: u32) -> [u32; 6] {
        let (a, f) = (self.anchor, self.focus);
        [a.field.raw(), a.offset, f.field.raw(), f.offset, command, plain]
    }

    fn from_payload(p: &[u32; 6]) -> Option<Self> {
        Some(Self {
            anchor: TextPlace::new(NodeId::from_raw(p[0])?, p[1]),
            focus: TextPlace::new(NodeId::from_raw(p[2])?, p[3]),
        })
    }
}

/// Reads the text fields inside the node as one text (`nv.text_region`).
///
/// Give it to the container from the start, together with the first field, and only
/// [`rich`](crate::TextInput::rich) fields take part.
///
/// ```rust
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
/// use nativeview_text_input::{TextInput, TextRegion};
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let (page, first, second) = (tx.create(), tx.create(), tx.create());
/// tx.set_children(NodeId::ROOT, &[page]);
/// tx.set_children(page, &[first, second]);
/// tx.attach::<TextRegion>(page);
/// tx.edit::<TextInput>(first).rich(true).multiline(true).value("One");
/// tx.edit::<TextInput>(second).rich(true).multiline(true).value("Two");
/// tx.commit_into(&mut ChangeSet::default());
/// assert!(store.has::<TextRegion>(page));
/// ```
#[derive(NvTable)]
#[nv_table(
    name = "nv.text_region",
    storage = "sparse",
    flags = "publish",
    priority = 45,
    events = TextRegionEvent
)]
pub struct TextRegion {
    /// The text can be selected and copied but not changed.
    #[effect(realize, semantics)]
    pub read_only: bool,
    /// Field in which a requested selection begins (raw [`NodeId`]).
    #[effect(paint)]
    pub anchor_field: u32,
    /// Byte offset in [`Self::anchor_field`].
    #[effect(paint)]
    pub anchor_offset: u32,
    /// Field in which the caret is requested (raw [`NodeId`]).
    #[effect(paint)]
    pub focus_field: u32,
    /// Byte offset in [`Self::focus_field`].
    #[effect(paint)]
    pub focus_offset: u32,
    /// Raise it to request the selection, as with
    /// [`TextInput::selection_gen`](crate::TextInput::selection_gen).
    #[effect(paint)]
    pub selection_gen: u32,
}

impl TextRegionRef<'_> {
    /// The selection the row asks for. `None` without a request.
    pub fn wanted_selection(self) -> Option<RegionSelection> {
        (self.selection_gen() != 0).then_some(())?;
        Some(RegionSelection {
            anchor: TextPlace::new(NodeId::from_raw(self.anchor_field())?, self.anchor_offset()),
            focus: TextPlace::new(NodeId::from_raw(self.focus_field())?, self.focus_offset()),
        })
    }
}

/// The region that reads `node` together with others.
pub fn region_of(store: &NodeStore, node: NodeId) -> Option<NodeId> {
    let mut at = store.parent(node);
    while let Some(node) = at {
        if store.has::<TextRegion>(node) {
            return Some(node);
        }
        at = store.parent(node);
    }
    None
}

/// The fields a region reads as one text, in their order.
pub fn region_fields(store: &NodeStore, region: NodeId) -> Vec<NodeId> {
    fn collect(store: &NodeStore, node: NodeId, out: &mut Vec<NodeId>) {
        for &child in store.children(node) {
            if store.try_row::<TextInput>(child).is_some_and(is_rich) {
                out.push(child);
            } else {
                collect(store, child, out);
            }
        }
    }
    let mut out = Vec::new();
    collect(store, region, &mut out);
    out
}

/// What the user asks a region for ([`TextRegionEvent::Command`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionCommand<'a> {
    /// What to do.
    pub command: TextCommand,
    /// Where: from the anchor to the focus, in the order of the text.
    pub range: RegionSelection,
    /// Text to insert or paste, or the text copied or cut.
    pub text: &'a str,
    /// The same as HTML, when something is pasted that has it. Whoever wrote it is unknown.
    pub html: &'a str,
}

impl<'a> RegionCommand<'a> {
    /// The command, when `ev` brings one.
    pub fn of(ev: &'a ValidatedEvent<'_>) -> Option<Self> {
        let kind: TextRegionEvent = ev.as_event(TextRegion::KEY)?;
        let payload = ev.payload();
        let both = ev.text();
        (kind == TextRegionEvent::Command).then_some(())?;
        Some(Self {
            command: TextCommand::from_word(payload[4])?,
            range: RegionSelection::from_payload(&payload)?,
            text: both.get(..payload[5] as usize)?,
            html: both.get(payload[5] as usize..)?,
        })
    }
}

impl RegionSelection {
    /// The selection, when `ev` reports one ([`TextRegionEvent::SelectionChange`]).
    pub fn of(ev: &ValidatedEvent<'_>) -> Option<Self> {
        let kind: TextRegionEvent = ev.as_event(TextRegion::KEY)?;
        (kind == TextRegionEvent::SelectionChange).then_some(())?;
        Self::from_payload(&ev.payload())
    }
}

/// Sends the events of a [`TextRegion`].
pub trait TextRegionEventBufExt {
    /// Asks `region` for a command.
    fn push_text_command(
        &mut self,
        surface: SurfaceId,
        region: NodeId,
        timestamp: TimestampUs,
        command: RegionCommand<'_>,
    );
    /// Reports where the selection of `region` is now.
    fn push_region_selection(
        &mut self,
        surface: SurfaceId,
        region: NodeId,
        timestamp: TimestampUs,
        selection: RegionSelection,
    );
}

impl TextRegionEventBufExt for EventBatchBuf {
    fn push_text_command(
        &mut self,
        surface: SurfaceId,
        region: NodeId,
        timestamp: TimestampUs,
        command: RegionCommand<'_>,
    ) {
        let RegionCommand { text, html, .. } = command;
        let mut input = TableEventInput::new(TextRegion::KEY, surface, region, timestamp);
        input.payload = command
            .range
            .payload(command.command as u32, text.len() as u32);
        if html.is_empty() {
            self.push_event_text(input, TextRegionEvent::Command, text);
        } else {
            self.push_event_text(input, TextRegionEvent::Command, &[text, html].concat());
        }
    }

    fn push_region_selection(
        &mut self,
        surface: SurfaceId,
        region: NodeId,
        timestamp: TimestampUs,
        selection: RegionSelection,
    ) {
        let mut input = TableEventInput::new(TextRegion::KEY, surface, region, timestamp);
        input.payload = selection.payload(0, 0);
        self.push_event(input, TextRegionEvent::SelectionChange, &[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_and_selections_arrive_as_they_were_sent() {
        let (region, a, b) = (NodeId::new(3, 0), NodeId::new(4, 2), NodeId::new(9, 1));
        let range = RegionSelection {
            anchor: TextPlace::new(b, 7),
            focus: TextPlace::new(a, 0),
        };
        for (number, command) in TextCommand::ALL.into_iter().enumerate() {
            assert_eq!(command as usize, number);
            for (text, html) in [("ä\nb", ""), ("ä", "<b>ä</b>"), ("", "<img>"), ("", "")] {
                let sent = RegionCommand {
                    command,
                    range,
                    text,
                    html,
                };
                let mut events = EventBatchBuf::new();
                events.push_text_command(SurfaceId::ROOT, region, TimestampUs(1), sent);
                events.push_region_selection(SurfaceId::ROOT, region, TimestampUs(2), range);
                let events = events.as_validated();
                let asked = events.get(0).expect("command");
                assert_eq!(asked.node(), region);
                assert_eq!(RegionCommand::of(&asked), Some(sent));
                assert_eq!(RegionSelection::of(&asked), None);
                let moved = events.get(1).expect("selection");
                assert_eq!(RegionSelection::of(&moved), Some(range));
                assert_eq!(RegionCommand::of(&moved), None);
            }
        }
        assert_eq!(TextCommand::from_word(7), None);
        assert!(!range.is_caret() && RegionSelection::caret(range.focus).is_caret());
    }

    #[test]
    fn an_event_that_cuts_a_letter_apart_is_no_command() {
        let node = NodeId::new(3, 0);
        let mut events = EventBatchBuf::new();
        for plain in [1, 9] {
            let mut input =
                TableEventInput::new(TextRegion::KEY, SurfaceId::ROOT, node, TimestampUs(1));
            input.payload = [node.raw(), 0, node.raw(), 0, 0, plain];
            events.push_event_text(input, TextRegionEvent::Command, "ä");
        }
        let events = events.as_validated();
        for ix in 0..2 {
            assert_eq!(RegionCommand::of(&events.get(ix).expect("event")), None);
        }
    }
}
