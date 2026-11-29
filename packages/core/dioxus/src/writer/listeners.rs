//! Typed per-table listener subscriptions (`EventSet` bits in each table's `events_word`) plus
//! dense auxiliary flags for listeners without a table (`ontableevent`, custom named events).

use dioxus_core::ElementId;
use nve_abi::table::TableKey;
use nve_abi::{
    DragDropEvent, EventEnum, EventId, InteractionEvent, LayoutEvent, ScrollEvent, TextInputEvent,
};
use nve_tables::tables::{DragDrop, Interaction, Layout, Scroll, Shortcuts, TextInput};
use nve_store::{HasEvents, NodeId, NveTable, TableStorage};

use super::{NveMutationWriter, StoreMutationTx};

/// [`NveMutationWriter::aux_event_flags`] bit of a generic `ontableevent` handler.
const AUX_TABLE_EVENT: u8 = 1 << 0;
/// [`NveMutationWriter::aux_event_flags`] bit of any custom named (`CustomEvent`) handler.
const AUX_CUSTOM_EVENT: u8 = 1 << 1;
/// Upper bound on ancestor-chain traversal to guard against corrupt cyclic parent pointers.
const MAX_TREE_DEPTH: usize = 512;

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

    /// Resolves the live node owning the sparse [`Shortcuts`] table that listens to
    /// [`InteractionEvent::KeyDown`] (zero allocations; O(active ShortcutProviders)).
    pub fn resolve_shortcuts_listener(&self) -> Option<ElementId> {
        let TableStorage {
            owners, row_count, ..
        } = self.store.table_storage(Shortcuts::slot())?;
        let slot = Interaction::slot();
        let bit = InteractionEvent::KeyDown.bit();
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
