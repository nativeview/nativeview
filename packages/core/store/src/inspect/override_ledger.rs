//! Ephemeral session field overrides ([`OverrideLedger`]) backed by [`TableDesc`] metadata.
//!
//! Writes field-level DevTools tweaks directly through [`RowWriter`] inside a [`Transaction`]
//! while snapshotting each modified `(NodeId, TableSlot)`'s original words and strings so any
//! single node or the entire session resets cleanly with zero disk writes.

use nativeview_abi::table::{
    FieldDesc, FieldKind, OptEncoding, TableDesc, TableKey, Word, NO_VAL_WORD,
};
use rustc_hash::FxHashMap;

use super::override_value::{encode_payload, kind_label, OverrideValue};
use super::{bit_mask, InspectError};
use crate::id::NodeId;
use crate::span_pool::StrSpan;
use crate::store::NodeStore;
use crate::table::{desc, slot_of, TableSlot};
use crate::tokens::SemanticColorSlot;
use crate::tx::{writer_at, Transaction};
use crate::value::{GridLine, Length};

#[derive(Debug, Clone)]
struct SavedRow {
    table_key: TableKey,
    was_attached: bool,
    scalar_words: Vec<(usize, Word)>,
    str_words: Vec<(usize, String)>,
    explicit_word: Option<Word>,
    /// Color fields that the theme set, by word. An override takes them from the theme.
    bound_colors: Vec<(u8, SemanticColorSlot)>,
    overridden_fields: Vec<String>,
}

/// Session-local ledger recording original row data before ephemeral DevTools field overrides so
/// any node or the entire session can be reverted cleanly.
#[derive(Debug, Default)]
pub struct OverrideLedger {
    saved: FxHashMap<(NodeId, TableSlot), SavedRow>,
}

impl OverrideLedger {
    /// Creates an empty override ledger with zero eager allocations.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if `id` currently has at least one active DevTools override.
    #[inline]
    pub fn has_overrides(&self, id: NodeId) -> bool {
        self.saved.keys().any(|&(nid, _)| nid == id)
    }

    /// Returns all `(table_key, field_name)` pairs currently overridden on `id`.
    pub fn overridden_fields(&self, id: NodeId) -> Vec<(TableKey, String)> {
        let mut out = Vec::new();
        for (&(nid, _), row) in &self.saved {
            if nid == id {
                for field in &row.overridden_fields {
                    out.push((row.table_key, field.clone()));
                }
            }
        }
        out
    }

    /// Applies an ephemeral field override identified by [`TableKey`] and `field_name`.
    pub fn apply_by_key(
        &mut self,
        tx: &mut Transaction<'_>,
        id: NodeId,
        table_key: TableKey,
        field_name: &str,
        value: &OverrideValue,
    ) -> Result<(), InspectError> {
        let Some(slot) = slot_of(table_key) else {
            return Err(InspectError::UnknownTable(format!("0x{:016x}", table_key.0)));
        };
        self.apply(tx, id, slot, field_name, value)
    }

    /// Applies an ephemeral field override identified by canonical table name (e.g. `"nv.visual"`).
    pub fn apply_by_name(
        &mut self,
        tx: &mut Transaction<'_>,
        id: NodeId,
        table_name: &str,
        field_name: &str,
        value: &OverrideValue,
    ) -> Result<(), InspectError> {
        let Some(slot) = super::find_table_slot_by_name(table_name) else {
            return Err(InspectError::UnknownTable(table_name.to_owned()));
        };
        self.apply(tx, id, slot, field_name, value)
    }

    /// Applies an ephemeral field override directly into `tx`, snapshotting the row's original
    /// contents on first touch.
    pub fn apply(
        &mut self,
        tx: &mut Transaction<'_>,
        id: NodeId,
        slot: TableSlot,
        field_name: &str,
        value: &OverrideValue,
    ) -> Result<(), InspectError> {
        if !tx.store().is_live(id) {
            return Err(InspectError::DeadNode(id));
        }
        let table_desc = desc(slot);
        let Some((field_idx, field)) = table_desc
            .fields
            .iter()
            .enumerate()
            .find(|(_, f)| f.name == field_name)
        else {
            return Err(InspectError::UnknownField {
                table: table_desc.name,
                field: field_name.to_owned(),
            });
        };

        if field.kind == FieldKind::Resource {
            return Err(InspectError::UnsupportedFieldKind {
                table: table_desc.name,
                field: field.name,
                kind: FieldKind::Resource,
            });
        }

        // Validate value BEFORE mutating the store or recording a saved snapshot.
        let prepared = prepare_field_write(table_desc, field, value)?;

        // Snapshot original row once before first override on `(id, slot)`.
        let entry = self
            .saved
            .entry((id, slot))
            .or_insert_with(|| capture_original_row(tx.store(), id, slot, table_desc));

        #[cfg(feature = "origins")]
        let _tool = crate::origins::enter(crate::origins::Writer::Tool);
        if let Some(bound) = tx.bind_color(id, table_desc, field.word, SemanticColorSlot::NONE) {
            entry.bound_colors.push((field.word, bound));
        }
        let mut writer = writer_at(tx.store_mut(), id.node_index(), slot);
        apply_prepared_write(&mut writer, table_desc, field_idx, field, prepared);

        if !entry.overridden_fields.iter().any(|f| f == field_name) {
            entry.overridden_fields.push(field_name.to_owned());
        }
        Ok(())
    }

    /// Reverts all DevTools overrides recorded for `id`. Returns `true` if any row was restored.
    pub fn reset_node(&mut self, tx: &mut Transaction<'_>, id: NodeId) -> bool {
        let keys: Vec<(NodeId, TableSlot)> = self
            .saved
            .keys()
            .copied()
            .filter(|&(nid, _)| nid == id)
            .collect();
        if keys.is_empty() {
            return false;
        }
        let mut any = false;
        for key in keys {
            if let Some(saved) = self.saved.remove(&key)
                && tx.store().is_live(key.0)
            {
                restore_saved_row(tx, key.0, key.1, &saved);
                any = true;
            }
        }
        any
    }

    /// Reverts every active DevTools override in the ledger. Returns the number of restored rows.
    pub fn reset_all(&mut self, tx: &mut Transaction<'_>) -> usize {
        let all: Vec<((NodeId, TableSlot), SavedRow)> = self.saved.drain().collect();
        let mut count = 0usize;
        for ((id, slot), saved) in all {
            if tx.store().is_live(id) {
                restore_saved_row(tx, id, slot, &saved);
                count += 1;
            }
        }
        count
    }

    /// Drops entries belonging to nodes that are no longer live in `store`.
    pub fn prune_dead(&mut self, store: &NodeStore) {
        self.saved.retain(|&(id, _), _| store.is_live(id));
    }

    /// Clears all tracked entries without mutating any store (e.g. after full reload/keyframe reset).
    pub fn clear(&mut self) {
        self.saved.clear();
    }
}

enum PreparedWrite<'a> {
    Str(&'a str),
    Wide64(u64),
    WideOpt { present: bool, val_bits: u32 },
    Scalar { masked_bits: u32 },
}

fn prepare_field_write<'a>(
    table_desc: &'static TableDesc,
    field: &FieldDesc,
    value: &'a OverrideValue,
) -> Result<PreparedWrite<'a>, InspectError> {
    let table = table_desc.name;
    match field.kind {
        FieldKind::Str => match value {
            OverrideValue::Str(s) => Ok(PreparedWrite::Str(s.as_str())),
            _ => Err(InspectError::TypeMismatch {
                table,
                field: field.name,
                expected: "string",
            }),
        },
        FieldKind::U64 => match value {
            OverrideValue::U64(v) => Ok(PreparedWrite::Wide64(*v)),
            OverrideValue::U32(v) => Ok(PreparedWrite::Wide64(u64::from(*v))),
            _ => Err(InspectError::TypeMismatch {
                table,
                field: field.name,
                expected: "u64",
            }),
        },
        FieldKind::I64 => match value {
            OverrideValue::I64(v) => Ok(PreparedWrite::Wide64(*v as u64)),
            OverrideValue::I32(v) => Ok(PreparedWrite::Wide64(i64::from(*v) as u64)),
            _ => Err(InspectError::TypeMismatch {
                table,
                field: field.name,
                expected: "i64",
            }),
        },
        FieldKind::F64 => match value {
            OverrideValue::F64(v) => Ok(PreparedWrite::Wide64(v.to_bits())),
            OverrideValue::F32(v) => Ok(PreparedWrite::Wide64(f64::from(*v).to_bits())),
            _ => Err(InspectError::TypeMismatch {
                table,
                field: field.name,
                expected: "f64",
            }),
        },
        FieldKind::Resource => Err(InspectError::UnsupportedFieldKind {
            table,
            field: field.name,
            kind: FieldKind::Resource,
        }),
        _ => match field.opt_encoding {
            OptEncoding::WideBit => {
                if field.val_word == NO_VAL_WORD {
                    return Err(InspectError::UnsupportedFieldKind {
                        table,
                        field: field.name,
                        kind: field.kind,
                    });
                }
                if matches!(value, OverrideValue::None) {
                    Ok(PreparedWrite::WideOpt {
                        present: false,
                        val_bits: 0,
                    })
                } else {
                    let bits = encode_payload(table, field, value)?;
                    Ok(PreparedWrite::WideOpt {
                        present: true,
                        val_bits: bits,
                    })
                }
            }
            OptEncoding::Required => {
                if matches!(value, OverrideValue::None) {
                    return Err(InspectError::TypeMismatch {
                        table,
                        field: field.name,
                        expected: kind_label(field.kind),
                    });
                }
                let bits = encode_payload(table, field, value)?;
                Ok(PreparedWrite::Scalar { masked_bits: bits })
            }
            OptEncoding::ZeroNiche => {
                if matches!(value, OverrideValue::None) {
                    Ok(PreparedWrite::Scalar { masked_bits: 0 })
                } else {
                    let bits = encode_payload(table, field, value)?;
                    Ok(PreparedWrite::Scalar { masked_bits: bits })
                }
            }
            OptEncoding::Bit0Present => {
                if matches!(value, OverrideValue::None) {
                    Ok(PreparedWrite::Scalar { masked_bits: 0 })
                } else {
                    let payload = encode_payload(table, field, value)?;
                    Ok(PreparedWrite::Scalar {
                        masked_bits: (payload << 1) | 1,
                    })
                }
            }
            OptEncoding::PlusOne => {
                if matches!(value, OverrideValue::None) {
                    Ok(PreparedWrite::Scalar { masked_bits: 0 })
                } else {
                    let payload = encode_payload(table, field, value)?;
                    Ok(PreparedWrite::Scalar {
                        masked_bits: payload.wrapping_add(1),
                    })
                }
            }
            OptEncoding::TagXor => {
                if matches!(value, OverrideValue::None) {
                    Ok(PreparedWrite::Scalar { masked_bits: 0 })
                } else {
                    let encoded = match (field.kind, value) {
                        (FieldKind::Length, OverrideValue::Length(l)) => Length::opt_to_word(Some(*l)),
                        (FieldKind::GridLine, OverrideValue::GridLine(g)) => {
                            GridLine::opt_to_word(Some(*g))
                        }
                        _ => {
                            return Err(InspectError::TypeMismatch {
                                table,
                                field: field.name,
                                expected: kind_label(field.kind),
                            });
                        }
                    };
                    Ok(PreparedWrite::Scalar {
                        masked_bits: encoded,
                    })
                }
            }
        },
    }
}

fn apply_prepared_write(
    writer: &mut crate::RowWriter<'_>,
    table_desc: &'static TableDesc,
    field_idx: usize,
    field: &FieldDesc,
    prepared: PreparedWrite<'_>,
) {
    let w = field.word as usize;
    match prepared {
        PreparedWrite::Str(text) => {
            writer.put_str(w, text);
        }
        PreparedWrite::Wide64(bits) => {
            writer.put(w, 0, u32::MAX, bits as u32);
            writer.put(w + 1, 0, u32::MAX, (bits >> 32) as u32);
        }
        PreparedWrite::WideOpt { present, val_bits } => {
            let mask = 1u32 << field.shift;
            writer.put(w, u32::from(field.shift), mask, u32::from(present));
            writer.put(field.val_word as usize, 0, u32::MAX, val_bits);
        }
        PreparedWrite::Scalar { masked_bits } => {
            let mask = bit_mask(field.bits) << field.shift;
            writer.put(w, u32::from(field.shift), mask, masked_bits);
        }
    }
    if table_desc.inherited && field_idx < 32 {
        writer.set_explicit_bit(field_idx as u32, field.effects);
    }
}

fn capture_original_row(
    store: &NodeStore,
    id: NodeId,
    slot: TableSlot,
    table_desc: &'static TableDesc,
) -> SavedRow {
    let Some(words) = store.get(id).and_then(|nr| nr.words(slot)) else {
        return SavedRow {
            table_key: table_desc.key,
            was_attached: false,
            scalar_words: Vec::new(),
            str_words: Vec::new(),
            explicit_word: None,
            bound_colors: Vec::new(),
            overridden_fields: Vec::new(),
        };
    };

    let str_start_mask = table_desc.str_words;
    let str_all_mask = str_start_mask | (str_start_mask << 1);
    let res_mask = table_desc.resource_words;
    let mut scalar_words = Vec::new();
    let mut str_words = Vec::new();
    let explicit_word = if table_desc.inherited && !words.is_empty() {
        Some(words[0])
    } else {
        None
    };

    for (wi, &word) in words.iter().enumerate() {
        let bit = if wi < 32 { 1u32 << wi } else { 0 };
        if table_desc.inherited && wi == 0 {
            continue;
        }
        if (str_start_mask & bit) != 0 {
            let span = StrSpan::new(word, words.get(wi + 1).copied().unwrap_or(0));
            let s = store.try_text(span).unwrap_or("").to_owned();
            str_words.push((wi, s));
            continue;
        }
        if (str_all_mask & bit) != 0 || (res_mask & bit) != 0 {
            continue;
        }
        scalar_words.push((wi, word));
    }

    SavedRow {
        table_key: table_desc.key,
        was_attached: true,
        scalar_words,
        str_words,
        explicit_word,
        bound_colors: Vec::new(),
        overridden_fields: Vec::new(),
    }
}

fn restore_saved_row(tx: &mut Transaction<'_>, id: NodeId, slot: TableSlot, saved: &SavedRow) {
    for &(word, bound) in &saved.bound_colors {
        tx.bind_color(id, desc(slot), word, bound);
    }
    if !saved.was_attached {
        tx.detach_slot(id, slot);
        return;
    }
    #[cfg(feature = "origins")]
    let _tool = crate::origins::enter(crate::origins::Writer::Tool);
    let mut writer = writer_at(tx.store_mut(), id.node_index(), slot);
    for &(wi, word) in &saved.scalar_words {
        writer.put(wi, 0, u32::MAX, word);
    }
    for (wi, text) in &saved.str_words {
        writer.put_str(*wi, text);
    }
    if let Some(exp) = saved.explicit_word {
        writer.put_explicit_word(exp);
    }
}
