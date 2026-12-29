//! Reading the structure log into [`Logged`], [`Effect`], and [`Latest`] summaries.

use std::collections::BTreeMap;

use nativeview_crdt::says::Stand;
use nativeview_crdt::text::IdSpan;
use nativeview_sync::{StateKey, SyncDoc};

use crate::{FastMap, fast_map_with_capacity};

use super::{Behind, Change, Entry, Id, Order, SegmentId};

const HEX: &[u8; 16] = b"0123456789abcdef";

/// Writes `val` as lowercase hex without leading zeros (at least `"0"`) into `buf` at `pos`.
#[inline]
fn write_hex_trimmed(buf: &mut [u8], pos: &mut usize, val: u64) {
    let shift = if val == 0 {
        0
    } else {
        (63 - val.leading_zeros()) & !3
    };
    let mut s = shift as i32;
    while s >= 0 {
        buf[*pos] = HEX[((val >> s) & 0xF) as usize];
        *pos += 1;
        s -= 4;
    }
}

/// Text of the block or joint that the entry `id` of the document `doc` created.
/// Zero heap allocations (matches `format!("{:016x}/{:x}.{:x}", doc.raw(), id.peer, id.seq)`).
#[inline]
pub(crate) fn text_of_entry(doc: StateKey, id: Id) -> u64 {
    let mut buf = [0u8; 64];
    let raw = doc.raw();
    for i in 0..16 {
        buf[i] = HEX[((raw >> (60 - i * 4)) & 0xF) as usize];
    }
    buf[16] = b'/';
    let mut pos = 17;
    write_hex_trimmed(&mut buf, &mut pos, id.peer);
    buf[pos] = b'.';
    pos += 1;
    write_hex_trimmed(&mut buf, &mut pos, id.seq);
    StateKey::of_bytes(&buf[..pos]).raw()
}

/// Whether somebody else has written in the text that the entry `id` brought.
pub(crate) fn has_words_of_others(doc: &SyncDoc, key: StateKey, id: Id) -> bool {
    let text = doc.read_text(StateKey(text_of_entry(key, id)));
    text.is_some_and(|text| text.visible_spans().any(|span| span.id.peer.0 != id.peer))
}

/// An entry with its place in the log and statement status.
pub(crate) struct Logged {
    pub(crate) order: Order,
    pub(crate) entry: Entry,
    pub(crate) stand: Stand,
    pub(crate) proposed: bool,
    pub(crate) unit_ids: IdSpan,
    /// Precomputed [`text_of_entry`] for entries that own a text (`New`, `Replace`, `Beside`).
    pub(crate) text_raw: u64,
}

impl Logged {
    /// Whether this entry is currently in effect.
    #[inline]
    pub(crate) const fn is_on(&self) -> bool {
        self.stand.is_on_when(self.proposed)
    }

    /// Unit id that names the part this entry belongs to (first op of its unit).
    #[inline]
    pub(crate) fn part_id(&self) -> Id {
        self.unit_ids.id.into()
    }
}

/// Entries of the document `key` in their order, and how many are unreadable.
pub(crate) fn read(doc: &SyncDoc, key: StateKey) -> (Vec<Logged>, usize) {
    let mut unknown = 0;
    let Some(rga) = doc.read_rga(key) else {
        return (Vec::new(), 0);
    };
    let says = doc.says();
    let has_says = says.has_says();
    let has_any = !says.is_empty();
    let log_slot = doc.slot_name(key);
    let mut out = Vec::with_capacity(rga.visible_len());
    for (at, node) in (1u64..).zip(rga.iter_visible()) {
        match Entry::from_value(&node.value) {
            Some(entry) => {
                let proposed = has_any && says.is_proposed(node.id);
                let unit_ids = if proposed
                    || matches!(
                        entry.change,
                        Change::Replace { .. } | Change::Hide { .. }
                    ) {
                    doc.unit_of(node.id)
                        .map_or_else(|| IdSpan::new(node.id, 1), |u| u.ids)
                } else {
                    IdSpan::new(node.id, 1)
                };
                let id: Id = node.id.into();
                let text_raw = if matches!(
                    entry.change,
                    Change::New { .. } | Change::Replace { .. } | Change::Beside { .. }
                ) {
                    text_of_entry(key, id)
                } else {
                    0
                };
                out.push(Logged {
                    order: (at, id),
                    entry,
                    stand: if has_says {
                        says.stand(log_slot, node.id)
                    } else {
                        Stand::Unsaid
                    },
                    proposed,
                    unit_ids,
                    text_raw,
                });
            }
            None => unknown += 1,
        }
    }
    (out, unknown)
}

/// What an entry does to the document. One that is not in effect does nothing but keep its slot:
/// whatever was put behind it stays there.
pub(crate) struct Effect<'a> {
    pub(crate) order: Order,
    pub(crate) change: &'a Change,
    pub(crate) is_on: bool,
    /// `true` when this is a proposed `Change::New` block whose acceptance was contested or taken
    /// back while others' words remain in it (renders as an open passage `{text | }` at its slot).
    pub(crate) open_new: bool,
    /// Precomputed [`text_of_entry`] when `change` creates a text (`New`, `Replace`, `Beside`).
    pub(crate) text_raw: u64,
}

/// Entries that participate in the document structure.
///
/// Unaccepted proposed entries stay out, EXCEPT proposed `Change::New` blocks that are contested or
/// still hold words of others not accounted for by a `Choose(None)` (P4 row 2).
pub(crate) fn effects<'a>(
    doc: &SyncDoc,
    key: StateKey,
    entries: &'a [Logged],
    open_new_blocks: &FastMap<Id, bool>,
) -> Vec<Effect<'a>> {
    let mut out: Vec<Effect<'a>> = Vec::with_capacity(entries.len());
    for logged in entries {
        let (_, id) = logged.order;
        let is_on = logged.is_on();
        let open_new = if open_new_blocks.is_empty() {
            false
        } else {
            open_new_blocks.get(&id).copied().unwrap_or(false)
        };
        if logged.proposed && !is_on && !open_new {
            let keep_closed_slot = matches!(logged.entry.change, Change::New { .. })
                && open_new_blocks.contains_key(&id);
            if !keep_closed_slot {
                continue;
            }
        }
        out.push(Effect {
            order: logged.order,
            change: &logged.entry.change,
            is_on,
            open_new,
            text_raw: logged.text_raw,
        });
    }
    let _ = (doc, key);
    out
}

/// The last word about every block.
#[derive(Default)]
pub(crate) struct Latest<'a> {
    /// The entry that makes a segment continue another block, or `None` for one that was parted.
    pub(crate) joined: FastMap<SegmentId, Option<Id>>,
    /// Removed segments with the end of what was removed.
    pub(crate) hidden: FastMap<SegmentId, Behind>,
    pub(crate) kinds: FastMap<SegmentId, &'a str>,
    pub(crate) attributes: FastMap<SegmentId, BTreeMap<u16, &'a str>>,
    /// Kind each text began with.
    pub(crate) first_kinds: FastMap<u64, &'a str>,
}

impl<'a> Latest<'a> {
    pub(crate) fn read(_key: StateKey, effects: &[Effect<'a>]) -> Self {
        let cap = effects.len().min(4096);
        let mut out = Self {
            joined: FastMap::default(),
            hidden: FastMap::default(),
            kinds: FastMap::default(),
            attributes: FastMap::default(),
            first_kinds: fast_map_with_capacity(cap),
        };
        for effect in effects {
            if let Change::New { kind, .. } = effect.change {
                let own = SegmentId::start(effect.text_raw);
                out.first_kinds.insert(own.text, kind);
                if !effect.is_on && !effect.open_new {
                    let through = Behind {
                        segment: own,
                        char: None,
                    };
                    out.hidden.insert(own, through);
                }
            }
            if !effect.is_on {
                continue;
            }
            match effect.change {
                Change::Join { segment, .. } => {
                    out.joined.insert(*segment, Some(effect.order.1));
                }
                Change::Part { segment } => {
                    out.joined.insert(*segment, None);
                }
                Change::Hide { segment, through } => {
                    out.hidden.insert(*segment, *through);
                }
                Change::Kind { segment, kind, .. } => {
                    out.kinds.insert(*segment, kind);
                }
                Change::Attribute {
                    segment,
                    name,
                    value,
                } => {
                    let own = out.attributes.entry(*segment).or_default();
                    match value {
                        Some(value) => own.insert(*name, value),
                        None => own.remove(name),
                    };
                }
                Change::New { .. }
                | Change::Put { .. }
                | Change::Replace { .. }
                | Change::Choose { .. }
                | Change::Beside { .. } => {}
            }
        }
        out
    }

    pub(crate) fn is_joined(&self, segment: SegmentId) -> bool {
        matches!(self.joined.get(&segment), Some(Some(_)))
    }
}
