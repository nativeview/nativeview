//! From the row of a field to its live element.

use nativeview_abi::NodeId;
use nativeview_abi::hash::HashMap;
use nativeview_store::NodeStore;
use nativeview_text_input::{TextInput, TextInputRef, TextRegion, region_of};

use super::events::lock;
use super::{Rules, spans_of};
use crate::TextInputWebSystem;
use crate::region::lets_write;

fn rules_of(store: &NodeStore, node: NodeId, ti: TextInputRef<'_>) -> Rules {
    let locked = crate::is_disabled(store, node) || !lets_write(store, node);
    Rules::of(ti, locked)
}

impl TextInputWebSystem {
    /// Takes the live element of a region, and what the app says about it.
    pub(crate) fn mount_region(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        let Some(row) = store.try_row::<TextRegion>(node) else {
            return;
        };
        let mut fields = lock(&self.rich_fields);
        if !fields.mount_region(node, el, row) {
            return;
        }
        fields.for_each(|id, field| {
            if let Some(ti) = store.try_row::<TextInput>(id) {
                field.rules = rules_of(store, id, ti);
            }
        });
    }

    pub(crate) fn unmount_region(&self, node: NodeId) {
        lock(&self.rich_fields).regions.remove(&node);
    }

    /// Before a commit. `moves` when the nodes of the regions change with it.
    pub(crate) fn before_commit(&self, moves: bool) {
        let mut fields = lock(&self.rich_fields);
        fields.guard.take_back();
        fields.unsealed |= moves;
    }

    /// After a commit: what is no text is out of reach, and the caret is where the app wants it.
    pub(crate) fn settle_regions(
        &self,
        store: &NodeStore,
        live: &HashMap<NodeId, web_sys::Element>,
    ) {
        let mut fields = lock(&self.rich_fields);
        if std::mem::take(&mut fields.unsealed) {
            fields.seal(store, live);
        }
        fields.select_wanted(self.ime.is_composing());
        fields.guard.keep();
    }

    /// Takes `el` as the element of a rich field; `true` when it is new.
    pub(crate) fn mount_rich(
        &self,
        store: &NodeStore,
        node: NodeId,
        ti: TextInputRef<'_>,
        el: &web_sys::Element,
    ) -> bool {
        let mut fields = lock(&self.rich_fields);
        let fresh = fields.get(node).is_none_or(|f| f.element() != el);
        let field = fields.mount(node, el);
        field.rules = rules_of(store, node, ti);
        field.in_region = region_of(store, node).is_some();
        fresh
    }

    /// Shows the row's text and spans; its spans alone when the field already shows its text.
    pub(crate) fn show_rich(
        &self,
        store: &NodeStore,
        node: NodeId,
        ti: TextInputRef<'_>,
        write: bool,
        composing: bool,
    ) -> bool {
        let mut fields = lock(&self.rich_fields);
        let Some(field) = fields.get_mut(node) else {
            return false;
        };
        let differs = field.shown() != ti.value();
        if composing {
            field.show_later(spans_of(store, ti));
        } else if write || !differs {
            field.show(ti.value(), spans_of(store, ti));
        }
        write && differs && !composing
    }
}
