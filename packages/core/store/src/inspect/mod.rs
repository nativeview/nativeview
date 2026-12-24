//! Generic compile-time [`TableDesc`] reflection and ephemeral field overrides (`devtools` feature).
//!
//! Because every `#[derive(NvTable)]` table (both core tables and all capability modules) emits a
//! complete [`TableDesc`] with [`FieldDesc`] bit offsets, [`FieldKind`], [`OptEncoding`], and
//! [`ValueSetDesc`] variant/flag names, this module inspects and live-overrides any table on any
//! [`NodeStore`] with zero per-table boilerplate — and compiles to 0 bytes when `devtools` is off.

mod override_ledger;
mod override_value;
#[cfg(test)]
mod tests;

use core::fmt;

use nativeview_abi::table::{
    FieldDesc, FieldKind, OptEncoding, TableDesc, TableKey, ValueSetDesc, Word, NO_VAL_WORD,
};

use crate::id::{NodeId, ResourceId};
use crate::span_pool::StrSpan;
use crate::store::NodeStore;
use crate::table::{slot_of, TableSlot};
use crate::value::{GridLine, Length, Rgba, WordValue};

pub use override_ledger::OverrideLedger;
pub use override_value::OverrideValue;

/// Error returned by generic reflection or ephemeral field override operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InspectError {
    /// Target node is null or dead in the store.
    DeadNode(NodeId),
    /// Table key/name is not registered in the current process.
    UnknownTable(String),
    /// Named field does not exist on the target table.
    UnknownField {
        /// Canonical table name.
        table: &'static str,
        /// Requested field name.
        field: String,
    },
    /// Supplied override value type does not match the field's [`FieldKind`] or [`OptEncoding`].
    TypeMismatch {
        /// Canonical table name.
        table: &'static str,
        /// Field name.
        field: &'static str,
        /// Expected kind description.
        expected: &'static str,
    },
    /// Field kind cannot be overridden generically (e.g. refcounted [`FieldKind::Resource`] blobs).
    UnsupportedFieldKind {
        /// Canonical table name.
        table: &'static str,
        /// Field name.
        field: &'static str,
        /// Field kind.
        kind: FieldKind,
    },
    /// Failed to parse a string representation into the field's value type.
    ParseError {
        /// Field name.
        field: &'static str,
        /// Human-readable reason.
        detail: String,
    },
}

impl fmt::Display for InspectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeadNode(id) => write!(f, "node {} is not live", id.raw()),
            Self::UnknownTable(name) => write!(f, "unknown table `{name}`"),
            Self::UnknownField { table, field } => {
                write!(f, "table `{table}` has no field `{field}`")
            }
            Self::TypeMismatch {
                table,
                field,
                expected,
            } => write!(f, "type mismatch for `{table}.{field}` (expected {expected})"),
            Self::UnsupportedFieldKind { table, field, kind } => {
                write!(f, "cannot generically override `{table}.{field}` of kind {kind:?}")
            }
            Self::ParseError { field, detail } => {
                write!(f, "failed to parse value for `{field}`: {detail}")
            }
        }
    }
}

impl std::error::Error for InspectError {}

/// Decoded value of a single table field read generically through [`FieldDesc`].
#[derive(Debug, Clone, PartialEq)]
pub enum InspectValue {
    /// Optional field currently unset (`None`).
    None,
    /// Boolean flag.
    Bool(bool),
    /// Unsigned 32-bit integer.
    U32(u32),
    /// Signed 32-bit integer.
    I32(i32),
    /// 32-bit IEEE float.
    F32(f32),
    /// Unsigned 64-bit integer.
    U64(u64),
    /// Signed 64-bit integer.
    I64(i64),
    /// 64-bit IEEE float.
    F64(f64),
    /// Packed RGBA8888 color.
    Color(Rgba),
    /// Tagged CSS/Flexbox length.
    Length(Length),
    /// Packed CSS Grid line placement.
    GridLine(GridLine),
    /// Enum discriminant with optional variant & type name from [`ValueSetDesc`].
    Enum {
        /// Raw discriminant value.
        raw: u32,
        /// Named enum variant, if resolved.
        variant: Option<&'static str>,
        /// Enum type name, if available.
        set_name: Option<&'static str>,
    },
    /// Bitflag mask with resolved active flag names from [`ValueSetDesc`].
    Flags {
        /// Raw bitmask.
        raw: u32,
        /// Flag set type name, if available.
        set_name: Option<&'static str>,
        /// Active flag names in declaration order.
        active: Vec<&'static str>,
    },
    /// UTF-8 string resolved from `StrArena`.
    Str(String),
    /// Node reference handle.
    Node(NodeId),
    /// Opaque resource handle.
    Resource(ResourceId),
}

impl InspectValue {
    /// Formats a concise human-readable display string for CLI/DevTools rendering.
    pub fn display_compact(&self) -> String {
        match self {
            Self::None => "none".to_owned(),
            Self::Bool(b) => b.to_string(),
            Self::U32(v) => v.to_string(),
            Self::I32(v) => v.to_string(),
            Self::F32(v) => format_f32(*v),
            Self::U64(v) => v.to_string(),
            Self::I64(v) => v.to_string(),
            Self::F64(v) => format!("{v}"),
            Self::Color(c) => {
                if c.a() == 255 {
                    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
                } else {
                    format!("#{:02x}{:02x}{:02x}{:02x}", c.r(), c.g(), c.b(), c.a())
                }
            }
            Self::Length(l) => format_length(*l),
            Self::GridLine(g) => match g {
                GridLine::Auto => "auto".to_owned(),
                GridLine::Line(n) => n.to_string(),
                GridLine::Span(n) => format!("span {n}"),
            },
            Self::Enum { raw, variant, .. } => match variant {
                Some(v) => (*v).to_owned(),
                None => format!("{raw}"),
            },
            Self::Flags { raw, active, .. } => {
                if active.is_empty() {
                    if *raw == 0 {
                        "0".to_owned()
                    } else {
                        format!("0x{raw:x}")
                    }
                } else {
                    active.join("|")
                }
            }
            Self::Str(s) => format!("{s:?}"),
            Self::Node(id) => {
                if id.is_null() {
                    "null".to_owned()
                } else {
                    format!("#{}", id.raw())
                }
            }
            Self::Resource(rid) => {
                if rid.is_none() {
                    "res:none".to_owned()
                } else {
                    format!("res:{}", rid.0)
                }
            }
        }
    }
}

fn format_f32(v: f32) -> String {
    if v.is_finite() && (v - v.round()).abs() < 1e-4 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// Formats a [`Length`] in CSS-like syntax (`auto`, `16px`, `50%`, `25cqw`).
pub fn format_length(l: Length) -> String {
    if l.is_auto() {
        "auto".to_owned()
    } else if l.is_percent() {
        format!("{}%", format_f32(l.value()))
    } else if let Some(u) = l.container_unit() {
        format!("{}{}", format_f32(l.value()), u.css_suffix())
    } else {
        format!("{}px", format_f32(l.value()))
    }
}

/// Decoded snapshot of a single field on an attached table row.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldSnapshot {
    /// Rust/ABI field name.
    pub name: &'static str,
    /// ABI field kind.
    pub kind: FieldKind,
    /// True when the field accepts `None`.
    pub optional: bool,
    /// Effect bitmask invalidated when this field changes.
    pub effects: u8,
    /// True when the current value equals the table's compile-time default.
    pub is_default: bool,
    /// For inherited tables, whether this field's `__explicit` bit is set on the node.
    pub is_explicit: bool,
    /// Decoded value.
    pub value: InspectValue,
    /// Named enum variants or bitflags metadata, if declared.
    pub value_set: Option<&'static ValueSetDesc>,
}

/// Decoded snapshot of one attached table on a node.
#[derive(Debug, Clone, PartialEq)]
pub struct TableSnapshot {
    /// Stable 64-bit table identity.
    pub key: TableKey,
    /// Process-local slot index.
    pub slot: TableSlot,
    /// Canonical table name (e.g. `"nv.layout"`).
    pub name: &'static str,
    /// True if word 0 is the `__explicit` bitmask of an inherited table.
    pub inherited: bool,
    /// Active event listener names from `events_word`, if any.
    pub events: Vec<&'static str>,
    /// Decoded fields.
    pub fields: Vec<FieldSnapshot>,
}

#[inline]
pub(crate) fn bit_mask(bits: u8) -> u32 {
    if bits >= 32 {
        u32::MAX
    } else if bits == 0 {
        0
    } else {
        (1u32 << bits) - 1
    }
}

#[inline]
pub(crate) fn sign_extend(raw: u32, bits: u8) -> i32 {
    let w = bits.clamp(1, 32);
    let shift = 32 - w;
    ((raw << shift) as i32) >> shift
}

fn decode_scalar_bits(raw: u32, bits: u8, kind: FieldKind, vs: Option<&'static ValueSetDesc>) -> InspectValue {
    if let Some(vs) = vs {
        if vs.flags {
            let active = vs
                .values
                .iter()
                .filter_map(|&(name, mask)| (mask != 0 && (raw & mask) == mask).then_some(name))
                .collect();
            return InspectValue::Flags {
                raw,
                set_name: Some(vs.name),
                active,
            };
        }
        if kind == FieldKind::Enum || kind == FieldKind::U32 {
            let variant = vs
                .values
                .iter()
                .find_map(|&(name, val)| (val == raw).then_some(name));
            return InspectValue::Enum {
                raw,
                variant,
                set_name: Some(vs.name),
            };
        }
    }

    match kind {
        FieldKind::Bool => InspectValue::Bool(raw != 0),
        FieldKind::U32 => InspectValue::U32(raw),
        FieldKind::I32 => InspectValue::I32(sign_extend(raw, bits)),
        FieldKind::F32 => InspectValue::F32(f32::from_bits(raw)),
        FieldKind::Enum => InspectValue::Enum {
            raw,
            variant: None,
            set_name: vs.map(|s| s.name),
        },
        FieldKind::Color => InspectValue::Color(Rgba::from_bits(raw)),
        FieldKind::Length => InspectValue::Length(Length::from_word(raw)),
        FieldKind::GridLine => InspectValue::GridLine(GridLine::from_word(raw)),
        FieldKind::Node => InspectValue::Node(NodeId::from_raw_or_null(raw)),
        FieldKind::Resource => InspectValue::Resource(ResourceId(raw)),
        FieldKind::Str | FieldKind::U64 | FieldKind::I64 | FieldKind::F64 => InspectValue::U32(raw),
    }
}

/// The value of `field` that `id` shows, and whether it comes from the theme. The row `words` keeps
/// the color of the theme it was written in.
pub(crate) fn shown_value(
    store: &NodeStore,
    id: NodeId,
    table: &TableDesc,
    words: &[Word],
    field: &FieldDesc,
) -> (InspectValue, bool) {
    if field.kind == FieldKind::Color
        && let Some(color) = store.bound_color(id, table, field.word)
    {
        return (InspectValue::Color(color), true);
    }
    (decode_field(store, words, field), false)
}

/// Decodes a single [`FieldDesc`] from raw table `words` against `store`.
pub fn decode_field(store: &NodeStore, words: &[Word], field: &FieldDesc) -> InspectValue {
    let w = field.word as usize;
    match field.kind {
        FieldKind::Str => {
            if w + 1 >= words.len() {
                return InspectValue::Str(String::new());
            }
            let span = StrSpan::new(words[w], words[w + 1]);
            let s = store.try_text(span).unwrap_or("");
            return InspectValue::Str(s.to_owned());
        }
        FieldKind::U64 => {
            if w + 1 >= words.len() {
                return InspectValue::U64(0);
            }
            let raw = (words[w] as u64) | ((words[w + 1] as u64) << 32);
            return InspectValue::U64(raw);
        }
        FieldKind::I64 => {
            if w + 1 >= words.len() {
                return InspectValue::I64(0);
            }
            let raw = (words[w] as u64) | ((words[w + 1] as u64) << 32);
            return InspectValue::I64(raw as i64);
        }
        FieldKind::F64 => {
            if w + 1 >= words.len() {
                return InspectValue::F64(0.0);
            }
            let raw = (words[w] as u64) | ((words[w + 1] as u64) << 32);
            return InspectValue::F64(f64::from_bits(raw));
        }
        FieldKind::Resource => {
            let raw = words.get(w).copied().unwrap_or(0);
            return InspectValue::Resource(ResourceId(raw));
        }
        _ => {}
    }

    if w >= words.len() {
        return InspectValue::None;
    }

    match field.opt_encoding {
        OptEncoding::WideBit => {
            let present = ((words[w] >> field.shift) & 1) != 0;
            if !present {
                return InspectValue::None;
            }
            let vw = field.val_word as usize;
            if vw >= words.len() || field.val_word == NO_VAL_WORD {
                return InspectValue::None;
            }
            decode_scalar_bits(words[vw], 32, field.kind, field.values)
        }
        OptEncoding::Required => {
            let mask = bit_mask(field.bits);
            let raw = (words[w] >> field.shift) & mask;
            decode_scalar_bits(raw, field.bits, field.kind, field.values)
        }
        OptEncoding::ZeroNiche => {
            let mask = bit_mask(field.bits);
            let raw = (words[w] >> field.shift) & mask;
            if raw == 0 {
                InspectValue::None
            } else {
                decode_scalar_bits(raw, field.bits, field.kind, field.values)
            }
        }
        OptEncoding::Bit0Present => {
            let mask = bit_mask(field.bits);
            let raw = (words[w] >> field.shift) & mask;
            if (raw & 1) == 0 {
                InspectValue::None
            } else {
                let payload_bits = field.bits.saturating_sub(1);
                decode_scalar_bits(raw >> 1, payload_bits, field.kind, field.values)
            }
        }
        OptEncoding::PlusOne => {
            let mask = bit_mask(field.bits);
            let raw = (words[w] >> field.shift) & mask;
            if raw == 0 {
                InspectValue::None
            } else if field.kind == FieldKind::Enum && field.bits == 2 && field.values.is_none() {
                match raw {
                    1 => InspectValue::Bool(false),
                    2 => InspectValue::Bool(true),
                    _ => InspectValue::None,
                }
            } else {
                decode_scalar_bits(raw - 1, field.bits, field.kind, field.values)
            }
        }
        OptEncoding::TagXor => {
            let mask = bit_mask(field.bits);
            let raw = (words[w] >> field.shift) & mask;
            match field.kind {
                FieldKind::Length => {
                    if (raw & nativeview_abi::table::NV_LENGTH_TAG_MASK) == 0 {
                        InspectValue::None
                    } else {
                        InspectValue::Length(Length::from_word(
                            raw ^ nativeview_abi::table::NV_LENGTH_TAG_MASK,
                        ))
                    }
                }
                FieldKind::GridLine => {
                    const NICHE: u32 = 0b11 << 14;
                    if (raw & NICHE) == 0 {
                        InspectValue::None
                    } else {
                        InspectValue::GridLine(GridLine::from_word(raw ^ NICHE))
                    }
                }
                _ => {
                    if raw == 0 {
                        InspectValue::None
                    } else {
                        decode_scalar_bits(raw, field.bits, field.kind, field.values)
                    }
                }
            }
        }
    }
}

fn field_equals_default(store: &NodeStore, desc: &'static TableDesc, words: &[Word], field: &FieldDesc) -> bool {
    let w = field.word as usize;
    let defaults = desc.defaults;
    match field.kind {
        FieldKind::Str => {
            if w + 1 >= words.len() {
                return true;
            }
            words[w + 1] == 0
        }
        FieldKind::U64 | FieldKind::I64 | FieldKind::F64 => {
            if w + 1 >= words.len() || w + 1 >= defaults.len() {
                return true;
            }
            words[w] == defaults[w] && words[w + 1] == defaults[w + 1]
        }
        _ => {
            if w >= words.len() || w >= defaults.len() {
                return true;
            }
            match field.opt_encoding {
                OptEncoding::WideBit => {
                    let cur_p = (words[w] >> field.shift) & 1;
                    let def_p = (defaults[w] >> field.shift) & 1;
                    if cur_p != def_p {
                        return false;
                    }
                    if cur_p == 0 {
                        return true;
                    }
                    let vw = field.val_word as usize;
                    vw < words.len() && vw < defaults.len() && words[vw] == defaults[vw]
                }
                _ => {
                    let mask = bit_mask(field.bits);
                    let cur = (words[w] >> field.shift) & mask;
                    let def = (defaults[w] >> field.shift) & mask;
                    let _ = store;
                    cur == def
                }
            }
        }
    }
}

/// Decodes one table attached to `id` into a [`TableSnapshot`].
///
/// When `include_defaults` is `false`, fields equal to the table's compile-time default (and not
/// marked explicit on inherited tables) are omitted for concise inspection.
pub fn read_table(
    store: &NodeStore,
    id: NodeId,
    slot: TableSlot,
    include_defaults: bool,
) -> Option<TableSnapshot> {
    let nr = store.get(id)?;
    let words = nr.words(slot)?;
    let desc = store.table_desc(slot)?;
    let explicit_word = if desc.inherited && !words.is_empty() {
        words[0]
    } else {
        0
    };

    let mut events = Vec::new();
    if desc.events_word != NO_VAL_WORD
        && let Some(evs) = desc.events
        && let Some(&ev_bits) = words.get(desc.events_word as usize)
        && ev_bits != 0
    {
        for &(name, bit) in evs.values {
            if bit != 0 && (ev_bits & bit) == bit {
                events.push(name);
            }
        }
    }

    let mut fields = Vec::new();
    for (idx, field) in desc.fields.iter().enumerate() {
        if field.name == "__explicit" || field.name == "listeners" {
            continue;
        }
        let is_explicit = desc.inherited && idx < 32 && ((explicit_word >> idx) & 1) != 0;
        let (value, from_theme) = shown_value(store, id, desc, words, field);
        let is_default = !from_theme && field_equals_default(store, desc, words, field);
        if !include_defaults && is_default && !is_explicit {
            continue;
        }
        fields.push(FieldSnapshot {
            name: field.name,
            kind: field.kind,
            optional: field.opt_encoding != OptEncoding::Required,
            effects: field.effects,
            is_default,
            is_explicit,
            value,
            value_set: field.values,
        });
    }

    Some(TableSnapshot {
        key: desc.key,
        slot,
        name: desc.name,
        inherited: desc.inherited,
        events,
        fields,
    })
}

/// Decodes every table currently attached to `id` in deterministic slot order.
pub fn read_node_tables(
    store: &NodeStore,
    id: NodeId,
    include_defaults: bool,
) -> Vec<TableSnapshot> {
    let Some(nr) = store.get(id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for slot in nr.tables().iter_slots() {
        if let Some(snap) = read_table(store, id, slot, include_defaults) {
            out.push(snap);
        }
    }
    out
}

/// Resolves a canonical table name (e.g. `"nv.visual"`, `"nv.layout"`) to its registered [`TableSlot`].
#[inline]
pub fn find_table_slot_by_name(name: &str) -> Option<TableSlot> {
    slot_of(TableKey::of(name))
}
