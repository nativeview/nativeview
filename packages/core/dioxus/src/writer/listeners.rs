//! Typed per-table listener subscriptions (`EventSet` bits in each table's `events_word`) plus
//! dense auxiliary flags for listeners without a table (`ontableevent`, custom named events).

use std::any::Any;

use dioxus_core::{AttributeValue, ElementId, IntoAttributeValue};
use nve_abi::table::TableKey;
use nve_abi::{
    DragDropEvent, EventEnum, EventId, EventSet, InteractionEvent, LayoutEvent, ScrollEvent,
    TextInputEvent,
};
use nve_tables::tables::{DragDrop, Interaction, Layout, Scroll, Shortcuts, TextInput};
use nve_store::{HasEvents, NodeId, NveTable, TableStorage, Transaction};

use crate::table_attr::{TableAttr, TableWriter};

use super::{NveMutationWriter, StoreMutationTx};

/// [`NveMutationWriter::aux_event_flags`] bit of a generic `ontableevent` handler.
const AUX_TABLE_EVENT: u8 = 1 << 0;
/// [`NveMutationWriter::aux_event_flags`] bit of any custom named (`CustomEvent`) handler.
const AUX_CUSTOM_EVENT: u8 = 1 << 1;
use nve_store::MAX_TREE_DEPTH;

impl NveMutationWriter {
    #[inline]
    pub fn has_listener<T: HasEvents>(&self, node_id: NodeId, event: T::Event) -> bool {
        let mask = self.store.node_events_mask(T::slot(), node_id);
        (mask & event.bit()) != 0
    }

    /// Walks up from `node_id` to `NodeId::ROOT` checking if any ancestor listens to `(T, event)`.
    pub fn has_listener_in_chain<T: HasEvents>(&self, node_id: NodeId, event: T::Event) -> bool {
        self.resolve_listener::<T>(node_id, event, true).is_some()
    }

    /// Resolves the Dioxus [`ElementId`] that should receive `(T, event)` starting at `node_id`.
    ///
    /// `dioxus-core` only populates `runtime.elements[id]` for elements that own an
    /// `AttributeValue::Listener`, so dispatching a bubbling event with a listener-less child's
    /// `ElementId` would be silently dropped before reaching listening ancestors. When `bubbles`
    /// is `true`, this walks up to the nearest live ancestor that listens to `(T, event)` and has
    /// a bound `ElementId`, preserving full upward bubbling through `dioxus-core`.
    pub fn resolve_listener<T: HasEvents>(
        &self,
        node_id: NodeId,
        event: T::Event,
        bubbles: bool,
    ) -> Option<ElementId> {
        let slot = T::slot();
        let bit = event.bit();
        let mut cur = Some(node_id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(nid) = cur else {
                break;
            };
            if !self.store.is_live(nid) {
                break;
            }
            if (self.store.node_events_mask(slot, nid) & bit) != 0
                && let Some(el_id) = self.element_id_of(nid)
            {
                return Some(el_id);
            }
            if !bubbles {
                break;
            }
            cur = self.store.parent(nid).filter(|&p| p != nid);
        }
        None
    }

    /// Resolves a live fallback global-key target (`Interaction::global_key_target` or sparse
    /// [`Shortcuts`] table) listening to [`InteractionEvent::KeyDown`] (zero allocations).
    pub fn resolve_shortcuts_listener(&self) -> Option<ElementId> {
        let slot = Interaction::slot();
        let bit = InteractionEvent::KeyDown.bit();
        if let Some(TableStorage {
            owners, row_count, ..
        }) = self.store.table_storage(slot)
        {
            for &nid in owners.iter().take(row_count) {
                if !nid.is_null()
                    && self.store.is_live(nid)
                    && self
                        .store
                        .try_row::<Interaction>(nid)
                        .is_some_and(|i| i.global_key_target() && (i.listeners().raw() & bit) != 0)
                    && let Some(el_id) = self.element_id_of(nid)
                {
                    return Some(el_id);
                }
            }
        }
        let TableStorage {
            owners, row_count, ..
        } = self.store.table_storage(Shortcuts::slot())?;
        for &nid in owners.iter().take(row_count) {
            if !nid.is_null()
                && self.store.is_live(nid)
                && (self.store.node_events_mask(slot, nid) & bit) != 0
                && let Some(el_id) = self.element_id_of(nid)
            {
                return Some(el_id);
            }
        }
        None
    }

    /// Resolves the Dioxus [`ElementId`] for a custom named event (`AUX_CUSTOM_EVENT`), walking
    /// ancestors when `bubbles` is `true` so listener-less children still reach enclosing handlers.
    pub fn resolve_custom_listener(&self, node_id: NodeId, bubbles: bool) -> Option<ElementId> {
        let mut cur = Some(node_id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(nid) = cur else {
                break;
            };
            if !self.store.is_live(nid) {
                break;
            }
            let has_custom =
                (self.aux_event_flags.get(nid.index()).copied().unwrap_or(0) & AUX_CUSTOM_EVENT)
                    != 0;
            if has_custom && let Some(el_id) = self.element_id_of(nid) {
                return Some(el_id);
            }
            if !bubbles {
                break;
            }
            cur = self.store.parent(nid).filter(|&p| p != nid);
        }
        None
    }

    #[inline]
    fn node_has_table_event_listener(
        &self,
        nid: NodeId,
        slot: Option<nve_store::TableSlot>,
        bit: u32,
    ) -> bool {
        if (self.aux_event_flags.get(nid.index()).copied().unwrap_or(0) & AUX_TABLE_EVENT) != 0 {
            return true;
        }
        slot.is_some_and(|s| (self.store.node_events_mask(s, nid) & bit) != 0)
    }

    /// Checks whether `node_id` itself carries either a generic `ontableevent` handler or a table's
    /// own `events_word` subscription bit (target-only check for `EventFlags::NO_BUBBLE`).
    pub fn has_table_event_listener(
        &self,
        node_id: NodeId,
        table: TableKey,
        event: EventId,
    ) -> bool {
        self.resolve_table_event_listener(node_id, table, event, false)
            .is_some()
    }

    /// Walks up from `node_id` checking for either a generic `ontableevent` handler or a table's
    /// own `events_word` subscription bit.
    pub fn has_table_event_listener_in_chain(
        &self,
        node_id: NodeId,
        table: TableKey,
        event: EventId,
    ) -> bool {
        self.resolve_table_event_listener(node_id, table, event, true)
            .is_some()
    }

    /// Resolves the Dioxus [`ElementId`] for a generic table event (`ontableevent` or table bit).
    pub fn resolve_table_event_listener(
        &self,
        node_id: NodeId,
        table: TableKey,
        event: EventId,
        bubbles: bool,
    ) -> Option<ElementId> {
        let slot = nve_store::slot_of(table);
        let bit = if event.raw() < 32 { 1u32 << event.raw() } else { 0 };
        let mut cur = Some(node_id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(nid) = cur else {
                break;
            };
            if !self.store.is_live(nid) {
                break;
            }
            if self.node_has_table_event_listener(nid, slot, bit)
                && let Some(el_id) = self.element_id_of(nid)
            {
                return Some(el_id);
            }
            if !bubbles {
                break;
            }
            cur = self.store.parent(nid).filter(|&p| p != nid);
        }
        None
    }
}

impl StoreMutationTx<'_, '_> {
    fn set_aux_event_flag(&mut self, node: NodeId, bit: u8, set: bool) {
        let idx = node.index();
        if set {
            if idx >= self.aux_event_flags.len() {
                self.aux_event_flags.resize(idx + 1, 0);
            }
            self.aux_event_flags[idx] |= bit;
        } else if let Some(slot) = self.aux_event_flags.get_mut(idx) {
            *slot &= !bit;
        }
    }

    pub(crate) fn set_event_listener(&mut self, node: NodeId, name: &str, listen: bool) {
        macro_rules! toggle {
            ($table:ty, $ev:expr) => {{
                if listen {
                    self.tx.edit::<$table>(node).listen($ev);
                } else if self.tx.store().has::<$table>(node) {
                    self.tx.edit::<$table>(node).unlisten($ev);
                }
            }};
        }
        match name {
            "press" | "onpress" | "click" | "onclick" => toggle!(Interaction, InteractionEvent::Press),
            "longpress" | "onlongpress" => toggle!(Interaction, InteractionEvent::LongPress),
            "pointerdown" | "onpointerdown" => toggle!(Interaction, InteractionEvent::PointerDown),
            "pointermove" | "onpointermove" => toggle!(Interaction, InteractionEvent::PointerMove),
            "pointerup" | "onpointerup" => toggle!(Interaction, InteractionEvent::PointerUp),
            "pointercancel" | "onpointercancel" => {
                toggle!(Interaction, InteractionEvent::PointerCancel)
            }
            "pointerenter" | "onpointerenter" => toggle!(Interaction, InteractionEvent::PointerEnter),
            "pointerleave" | "onpointerleave" => toggle!(Interaction, InteractionEvent::PointerLeave),
            "wheel" | "onwheel" => toggle!(Interaction, InteractionEvent::Wheel),
            "focus" | "onfocus" => toggle!(Interaction, InteractionEvent::Focus),
            "blur" | "onblur" => toggle!(Interaction, InteractionEvent::Blur),
            "keydown" | "onkeydown" => toggle!(Interaction, InteractionEvent::KeyDown),
            "keyup" | "onkeyup" => toggle!(Interaction, InteractionEvent::KeyUp),
            "change" | "onchange" | "input" | "oninput" => toggle!(TextInput, TextInputEvent::Change),
            "submit" | "onsubmit" => toggle!(TextInput, TextInputEvent::Submit),
            "compositionstart" | "oncompositionstart" => {
                toggle!(TextInput, TextInputEvent::CompositionStart)
            }
            "compositionupdate" | "oncompositionupdate" => {
                toggle!(TextInput, TextInputEvent::CompositionUpdate)
            }
            "compositionend" | "oncompositionend" => {
                toggle!(TextInput, TextInputEvent::CompositionEnd)
            }
            "scroll" | "onscroll" => toggle!(Scroll, ScrollEvent::Scroll),
            "layout" | "onlayout" => toggle!(Layout, LayoutEvent::Layout),
            "dragstart" | "ondragstart" => toggle!(DragDrop, DragDropEvent::DragStart),
            "dragmove" | "ondragmove" => toggle!(DragDrop, DragDropEvent::DragMove),
            "dragend" | "ondragend" => toggle!(DragDrop, DragDropEvent::DragEnd),
            "dragenter" | "ondragenter" => toggle!(DragDrop, DragDropEvent::DragEnter),
            "dragover" | "ondragover" => toggle!(DragDrop, DragDropEvent::DragOver),
            "dragleave" | "ondragleave" => toggle!(DragDrop, DragDropEvent::DragLeave),
            "drop" | "ondrop" => toggle!(DragDrop, DragDropEvent::Drop),
            "tableevent" | "ontableevent" => self.set_aux_event_flag(node, AUX_TABLE_EVENT, listen),
            _ => self.set_aux_event_flag(node, AUX_CUSTOM_EVENT, listen),
        }
    }
}

/// Generic [`TableWriter`] subscribing a node to a typed [`EventSet<T::Event>`] on any
/// [`HasEvents`] table without adding per-table listener arms to `nve-dioxus`.
///
/// Pass directly to `nve_table` (implements [`IntoAttributeValue`]) or compose with sibling table
/// writers via [`TableListenerAttr::into_attr`] + [`TableAttr::chain`] / [`TableAttr::chain_all`].
/// Updates touch only `T::LISTENERS` (`events_word`) and removal unsubscribes only its own bits
/// without detaching `T`, preserving sibling data fields on the same table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableListenerAttr<T: HasEvents> {
    events: EventSet<T::Event>,
    _table: core::marker::PhantomData<fn() -> T>,
}

impl<T: HasEvents> TableListenerAttr<T> {
    /// Subscribes to every event bit set in `events`.
    #[inline]
    pub const fn new(events: EventSet<T::Event>) -> Self {
        Self {
            events,
            _table: core::marker::PhantomData,
        }
    }

    /// Subscribes to a single typed table event.
    #[inline]
    pub fn one(event: T::Event) -> Self {
        Self::new(EventSet::one(event))
    }

    /// Adds another event to this subscription set.
    #[inline]
    pub fn with(mut self, event: T::Event) -> Self {
        self.events = EventSet::from_raw(self.events.raw() | event.bit());
        self
    }

    /// Returns the subscribed [`EventSet`].
    #[inline]
    pub const fn events(self) -> EventSet<T::Event> {
        self.events
    }

    /// Converts into a composable [`TableAttr`].
    #[inline]
    pub fn into_attr(self) -> TableAttr {
        TableAttr::new(self)
    }
}

impl<T: HasEvents> From<TableListenerAttr<T>> for TableAttr {
    #[inline]
    fn from(value: TableListenerAttr<T>) -> Self {
        value.into_attr()
    }
}

impl<T: HasEvents> IntoAttributeValue for TableListenerAttr<T> {
    #[inline]
    fn into_value(self) -> AttributeValue {
        self.into_attr().into_value()
    }
}

impl<T: HasEvents> TableWriter for TableListenerAttr<T> {
    #[inline]
    fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
        if self.events.is_empty() && !tx.store().has::<T>(node) {
            return;
        }
        tx.set(node, T::LISTENERS, self.events);
    }

    #[inline]
    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId) {
        if !tx.store().has::<T>(node) {
            return;
        }
        let current = tx.store().node_events_mask(T::slot(), node);
        let remaining = EventSet::<T::Event>::from_raw(current & !self.events.raw());
        tx.set(node, T::LISTENERS, remaining);
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased Dioxus attribute diff: one downcast per changed `nve_table` attribute, after the writer TypeIds matched (never per node)"
    )]
    fn writes_same(&self, other: &dyn TableWriter) -> bool {
        (other as &dyn Any)
            .downcast_ref::<Self>()
            .is_some_and(|o| o.events == self.events)
    }
}

/// Convenience constructor producing a composable [`TableAttr`] that subscribes `node` to `events`
/// on any [`HasEvents`] table `T`.
#[inline]
pub fn table_listener_attr<T: HasEvents>(events: EventSet<T::Event>) -> TableAttr {
    TableListenerAttr::<T>::new(events).into_attr()
}
