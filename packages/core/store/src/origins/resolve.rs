//! Finds the places that set a field.

use std::sync::Arc;

use nativeview_abi::table::{FieldDesc, TableKey, NO_VAL_WORD};
use rustc_hash::FxHashMap;

use super::{enter, FieldWrite, Place, StyleWrite, Writer};
use crate::changes::ChangeSet;
use crate::id::{NodeId, ResourceId, TableSet};
use crate::inspect::{bit_mask, shown_value, InspectValue};
use crate::store::NodeStore;
use crate::table::{slot_of, try_desc, TableSlot};
use crate::tokens::TokenPalette;

/// Where the value of one field comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueOrigin {
    /// The place that set the value on screen.
    pub place: Place,
    /// More places that set the same field, latest first: writes that `place` covers, or, where a
    /// value is put together from several writes (state rules, transforms), the other parts.
    pub others: Vec<Place>,
}

/// A value that can be compared across stores.
#[derive(PartialEq)]
enum Seen {
    Value(InspectValue),
    Resource(Vec<u32>),
}

/// One style write applied alone to an empty node of a store of its own.
struct Probe {
    store: NodeStore,
    node: NodeId,
    /// Keeps the address that identifies this probe from being used again.
    _alone: Arc<dyn super::ApplyAlone>,
}

/// Everything the result of a [`Probe`] depends on.
#[derive(PartialEq, Eq, Hash)]
struct ProbeKey {
    write: usize,
    palette: Option<(u32, u64)>,
    tables: TableSet,
}

impl Probe {
    fn new(write: &StyleWrite, tables: TableSet, palette: Option<&TokenPalette>) -> Self {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        if let Some(palette) = palette {
            tx.set_root_token_palette(palette.colors);
        }
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        for slot in tables.iter_slots() {
            tx.attach_slot(node, slot);
        }
        {
            let _style = enter(Writer::Style);
            write.alone.apply_alone(&mut tx, node);
        }
        tx.commit_into(&mut ChangeSet::default());
        Self { store, node, _alone: Arc::clone(&write.alone) }
    }
}

/// Finds out where values come from. Keeps what it learned about each style write, so asking for
/// many fields of many nodes costs one probe per write.
#[derive(Default)]
pub struct OriginResolver {
    probes: FxHashMap<ProbeKey, Probe>,
}

impl OriginResolver {
    /// Where the value of `field` of `table` on `node` comes from. `None` when nothing set it: the
    /// field shows the default of its table.
    pub fn value(
        &mut self,
        store: &NodeStore,
        node: NodeId,
        table: TableKey,
        field: &str,
    ) -> Option<ValueOrigin> {
        let slot = slot_of(table)?;
        let field = try_desc(slot)?.fields.iter().find(|f| f.name == field)?;
        let last = last_write(&store.origins.get(node)?.fields, slot, field)?;
        let mut setters = self.style_setters(store, node, slot, field);
        let place = match last.place {
            Some(place) => place,
            None => {
                // The last write wins, unless what it sets is not what the screen shows: a style
                // merges some fields from parts.
                let shown = seen(store, node, slot, field);
                let winner = setters.iter().position(|(_, value)| *value == shown).unwrap_or(0);
                if setters.is_empty() {
                    return None;
                }
                setters.remove(winner).0
            }
        };
        let mut others: Vec<Place> = Vec::with_capacity(setters.len());
        for (other, _) in setters {
            if other != place && !others.contains(&other) {
                others.push(other);
            }
        }
        Some(ValueOrigin { place, others })
    }

    /// Every field of `node` that something set, and where from.
    pub fn values(
        &mut self,
        store: &NodeStore,
        node: NodeId,
    ) -> Vec<(TableKey, &'static str, ValueOrigin)> {
        let mut values = Vec::new();
        for desc in store.node_tables(node).iter_slots().filter_map(try_desc) {
            for field in desc.fields {
                if let Some(origin) = self.value(store, node, desc.key, field.name) {
                    values.push((desc.key, field.name, origin));
                }
            }
        }
        values
    }

    /// Style writes of `node` that set `field`, latest first, with the value each gives.
    fn style_setters(
        &mut self,
        store: &NodeStore,
        node: NodeId,
        slot: TableSlot,
        field: &FieldDesc,
    ) -> Vec<(Place, Option<Seen>)> {
        let palette = store.resolve_node_palette(node);
        // Some settings only act on a node that has a table already (a scroll container).
        let tables = store.node_tables(node);
        let mut setters = Vec::new();
        for write in store.style_writes(node).iter().rev() {
            let key = ProbeKey {
                write: write.alone.identity(),
                palette: palette.map(|p| (p.id.0, p.epoch)),
                tables,
            };
            let probe = self
                .probes
                .entry(key)
                .or_insert_with(|| Probe::new(write, tables, palette));
            let sets = probe
                .store
                .origins
                .get(probe.node)
                .and_then(|o| last_write(&o.fields, slot, field))
                .is_some_and(|w| w.place.is_none());
            if sets {
                setters.push((write.place, seen(&probe.store, probe.node, slot, field)));
            }
        }
        setters
    }
}

/// The last write that covers a bit of `field`.
fn last_write(fields: &[FieldWrite], slot: TableSlot, field: &FieldDesc) -> Option<FieldWrite> {
    fields.iter().rev().find(|w| w.slot == slot && covers(w, field)).copied()
}

fn covers(write: &FieldWrite, field: &FieldDesc) -> bool {
    let word = write.word;
    let bits = bit_mask(field.bits).checked_shl(u32::from(field.shift)).unwrap_or(0);
    (word == field.word && write.mask & bits != 0)
        || (field.bits == 64 && word == field.word + 1)
        || (field.val_word != NO_VAL_WORD && word == field.val_word)
}

fn seen(store: &NodeStore, node: NodeId, slot: TableSlot, field: &FieldDesc) -> Option<Seen> {
    let words = store.words(node, slot)?;
    Some(match shown_value(store, node, try_desc(slot)?, words, field).0 {
        InspectValue::Resource(id) if id != ResourceId::NONE => {
            Seen::Resource(store.resources().raw_words(id)?.to_vec())
        }
        value => Seen::Value(value),
    })
}
