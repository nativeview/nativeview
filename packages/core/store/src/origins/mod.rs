//! Where every value was written (`origins` feature, development builds only).
//!
//! A row can only change through [`crate::RowWriter`], so the store sees every write. It notes for
//! each one who made it: a place in the source, or the style of the node. A style is a list of
//! writes with a place each ([`StyleWrite`]); [`OriginResolver`] finds out which of them set a
//! field by applying each one alone.
//!
//! Nothing is inferred from names or text: a branch that did not run left no record.

mod edited;
mod resolve;
#[cfg(test)]
mod tests;

use core::cell::Cell;
use core::panic::Location;
use std::sync::Arc;

use crate::id::NodeId;
use crate::slot_table::NodeSlotTable;
use crate::store::NodeStore;
use crate::table::TableSlot;
use crate::tx::{Transaction, TxCore};

pub use edited::{Edited, Edits};
pub use resolve::{OriginResolver, ValueOrigin};

/// A place in the source.
pub type Place = &'static Location<'static>;

/// Who makes the writes that run now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Writer {
    /// Whoever calls the store.
    #[default]
    Caller,
    /// Code of the component defined here: whoever calls the store. An element that was not written
    /// as one, such as a string, is the component's.
    Component(Place),
    /// The element, modifier or component input written here, however deep the write happens.
    At(Place),
    /// The code at this place, which somebody edited while the app runs. It changes what the place
    /// sets, and leaves alone what another place has set since.
    Edited(Place),
    /// The style of the node ([`TxCore::add_style_writes`]).
    Style,
    /// A developer tool that changes a value for a while. The recorded place stays what it was.
    Tool,
}

thread_local! {
    static WRITER: Cell<Writer> = const { Cell::new(Writer::Caller) };
}

/// The writer that is current on this thread.
#[inline]
pub fn writer() -> Writer {
    WRITER.get()
}

/// Makes `writer` current until the result is dropped.
#[inline]
pub fn enter(writer: Writer) -> Entered {
    Entered(WRITER.replace(writer))
}

/// Restores the writer that was current before [`enter`].
#[must_use = "the writer is only current until this is dropped"]
pub struct Entered(Writer);

impl Drop for Entered {
    #[inline]
    fn drop(&mut self) {
        WRITER.set(self.0);
    }
}

/// Something that can be applied to a node on its own.
pub trait ApplyAlone: Send + Sync {
    /// Writes to `node` what this sets, and nothing else.
    fn apply_alone(&self, tx: &mut Transaction<'_>, node: NodeId);

    /// Address that is the same for the same thing. By default the address of `self`.
    fn identity(&self) -> usize {
        core::ptr::from_ref(self).cast::<()>() as usize
    }
}

/// One write of a style: a builder call, a class literal, or a layer of a recipe.
#[derive(Clone)]
pub struct StyleWrite {
    /// Where it stands in the source.
    pub place: Place,
    /// This write without any other. It shows which fields the write sets, so no list of them has
    /// to be kept anywhere.
    pub alone: Arc<dyn ApplyAlone>,
}

impl PartialEq for StyleWrite {
    fn eq(&self, other: &Self) -> bool {
        self.place == other.place && self.alone.identity() == other.alone.identity()
    }
}

impl core::fmt::Debug for StyleWrite {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.place)
    }
}

/// The last write of some bits of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FieldWrite {
    slot: TableSlot,
    word: u8,
    mask: u32,
    /// `None`: the style of the node.
    place: Option<Place>,
}

/// What the store knows about one node.
#[derive(Default)]
pub(crate) struct NodeOrigin {
    created: Option<Place>,
    /// Oldest first.
    fields: Vec<FieldWrite>,
    /// Writes of the style the node shows, oldest first.
    style: Vec<StyleWrite>,
}

impl NodeOrigin {
    fn note(&mut self, slot: TableSlot, word: usize, mask: u32, place: Option<Place>) {
        let word = word as u8;
        self.fields.retain_mut(|w| {
            if w.slot == slot && w.word == word {
                w.mask &= !mask;
            }
            w.mask != 0
        });
        self.fields.push(FieldWrite { slot, word, mask, place });
    }
}

/// Origins of every live node of a store.
pub(crate) type Origins = NodeSlotTable<NodeOrigin>;

/// Records the writes of one open row.
pub(crate) struct RowOrigin<'a> {
    node: &'a mut NodeOrigin,
    slot: TableSlot,
    writer: Writer,
    caller: Place,
}

impl<'a> RowOrigin<'a> {
    #[track_caller]
    pub(crate) fn open(origins: &'a mut Origins, node: NodeId, slot: TableSlot) -> Self {
        Self {
            node: origins
                .get_or_insert_with(node, NodeOrigin::default)
                .expect("a row belongs to a live node"),
            slot,
            writer: writer(),
            caller: Location::caller(),
        }
    }

    /// The bits `mask` of `word` that the writer may change.
    pub(crate) fn own(&self, word: usize, mask: u32) -> u32 {
        let Writer::Edited(place) = self.writer else { return mask };
        let is_other = |w: &&FieldWrite| w.slot == self.slot && w.word as usize == word && w.place != Some(place);
        self.node.fields.iter().filter(is_other).fold(mask, |own, other| own & !other.mask)
    }

    pub(crate) fn note(&mut self, word: usize, mask: u32) {
        if mask == 0 {
            return;
        }
        let place = match self.writer {
            Writer::Tool => return,
            Writer::Style => None,
            Writer::At(place) | Writer::Edited(place) => Some(place),
            Writer::Caller | Writer::Component(_) => Some(self.caller),
        };
        self.node.note(self.slot, word, mask, place);
    }
}

impl TxCore<'_> {
    /// `node` shows the style made of `writes` from now on, on top of the styles it shows already.
    /// It takes the place of a style that the same code made before.
    pub fn add_style_writes(&mut self, node: NodeId, writes: &[StyleWrite]) {
        if writes.is_empty() {
            return;
        }
        if let Some(origin) = self.store.origins.get_mut(node) {
            let same_code = |shown: &[StyleWrite]| shown.iter().map(|w| w.place).eq(writes.iter().map(|w| w.place));
            if let Some(at) = origin.style.windows(writes.len()).position(same_code) {
                origin.style.drain(at..at + writes.len());
            }
            origin.style.extend_from_slice(writes);
        }
    }

    /// `node` no longer shows the style made of `writes`.
    pub fn remove_style_writes(&mut self, node: NodeId, writes: &[StyleWrite]) {
        if let Some(origin) = self.store.origins.get_mut(node) {
            origin.style.retain(|shown| !writes.contains(shown));
        }
    }

    #[track_caller]
    pub(crate) fn note_created(&mut self, node: NodeId) {
        let place = match writer() {
            Writer::At(place) | Writer::Edited(place) => place,
            _ => Location::caller(),
        };
        self.store
            .origins
            .insert(node, NodeOrigin { created: Some(place), ..NodeOrigin::default() });
    }

    pub(crate) fn forget_origins(&mut self, node: NodeId, slot: TableSlot) {
        if let Some(origin) = self.store.origins.get_mut(node) {
            origin.fields.retain(|w| w.slot != slot);
        }
    }
}

impl NodeStore {
    /// Where the element that is `node` was written.
    pub fn created_at(&self, node: NodeId) -> Option<Place> {
        self.origins.get(node)?.created
    }

    /// The writes that make up the style of `node`, oldest first.
    pub fn style_writes(&self, node: NodeId) -> &[StyleWrite] {
        self.origins.get(node).map_or(&[], |o| &o.style)
    }
}
