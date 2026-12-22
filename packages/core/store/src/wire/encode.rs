//! `ChangeSet` + `NodeStore` → `NV02` bytes.

use nativeview_abi::table::{table_flags, MAX_TABLE_SLOTS};
use rustc_hash::FxHashMap;

use crate::changes::ChangeSet;
use crate::id::{NodeId, ResourceId};
use crate::resource::words_as_le_bytes;
use crate::span_pool::StrSpan;
use crate::store::NodeStore;
use crate::table::TableSlot;

use super::{pad4, Op, HEADER_WORDS, MAGIC, VERSION};

/// Raw descriptor payload for one `NV02` `Op::DeclareTables` entry.
///
/// Shared by [`WireEncoder`] and test/tool suites so `Op::DeclareTables` wire framing has a single
/// source of truth across the workspace.
#[derive(Debug, Clone, Copy)]
pub struct DeclareTableWire<'a> {
    /// Canonical 64-bit table key (`xxh64(name)`).
    pub key: nativeview_abi::table::TableKey,
    /// Deterministic schema hash covering field kinds, packing, defaults, and resource kinds.
    pub schema_hash: u64,
    /// Session-scoped wire slot assigned by the sender (`0..MAX_TABLE_SLOTS`).
    pub wire_slot: TableSlot,
    /// Storage mode byte (`0` = dense, `1` = sparse).
    pub storage: u8,
    /// Wire-transmitted `table_flags` bitmask (process-local `HOST_SLOT` stripped).
    pub flags: u16,
    /// Number of `u32` words per row (`1..=32`).
    pub words: u8,
    /// Bitmask of starting word indices holding two-word string spans.
    pub str_words: u32,
    /// Bitmask of word indices holding [`ResourceId`] references.
    pub resource_words: u32,
    /// Realization priority rank (`0` = non-realizing container table).
    pub realization_priority: u32,
    /// Default row word values (`len == words`).
    pub defaults: &'a [u32],
    /// Per-word `effect` bitmask slice (`len == words`).
    pub word_effects: &'a [u8],
    /// Human-readable UTF-8 table name (e.g. `"nv.layout"`).
    pub name: &'a str,
}

impl<'a> DeclareTableWire<'a> {
    /// Builds a wire entry from a compiled [`nativeview_abi::table::TableDesc`], stripping process-local
    /// `HOST_SLOT` bits identically to [`WireEncoder`].
    #[inline]
    pub fn from_desc(wire_slot: u8, desc: &'a nativeview_abi::table::TableDesc) -> Self {
        Self {
            key: desc.key,
            schema_hash: desc.schema_hash,
            wire_slot: TableSlot(wire_slot),
            storage: desc.storage as u8,
            flags: desc.flags & !table_flags::HOST_SLOT,
            words: desc.defaults.len() as u8,
            str_words: desc.str_words,
            resource_words: desc.resource_words,
            realization_priority: desc.realization_priority as u32,
            defaults: desc.defaults,
            word_effects: desc.word_effects,
            name: desc.name,
        }
    }

    /// Appends this `Op::DeclareTables` entry (4-byte padded) to `out`.
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.key.lo().to_le_bytes());
        out.extend_from_slice(&self.key.hi().to_le_bytes());
        out.extend_from_slice(&(self.schema_hash as u32).to_le_bytes());
        out.extend_from_slice(&((self.schema_hash >> 32) as u32).to_le_bytes());
        let packed = self.wire_slot.0 as u32
            | (self.storage as u32) << 8
            | ((self.flags & 0xFF) as u32) << 16
            | (self.words as u32) << 24;
        out.extend_from_slice(&packed.to_le_bytes());
        out.extend_from_slice(&self.str_words.to_le_bytes());
        out.extend_from_slice(&self.resource_words.to_le_bytes());
        let priority_and_flags_hi =
            self.realization_priority | (((self.flags >> 8) as u32) << 8);
        out.extend_from_slice(&priority_and_flags_hi.to_le_bytes());
        for &v in self.defaults {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(self.word_effects);
        out.resize(pad4(out.len()), 0);
        out.extend_from_slice(&(self.name.len() as u32).to_le_bytes());
        out.extend_from_slice(self.name.as_bytes());
        out.resize(pad4(out.len()), 0);
    }
}

/// Appends one canonical `Op::DeclareTables` entry for `desc` at `wire_slot` to `out`.
#[inline]
pub fn encode_declare_table_entry(
    out: &mut Vec<u8>,
    wire_slot: u8,
    desc: &nativeview_abi::table::TableDesc,
) {
    DeclareTableWire::from_desc(wire_slot, desc).encode(out);
}

/// Sender-side session state: declared table bitmask plus reusable topological-sort scratch
/// buffers (zero steady-state allocations when encoding nested resources).
#[derive(Debug, Default, Clone)]
pub struct WireEncoder {
    declared: u128,
    last_token_epoch: u64,
    last_token_scope_epoch: u64,
    bindings_scratch: Vec<NodeId>,
    topo_state: FxHashMap<ResourceId, u8>,
    topo_out: Vec<ResourceId>,
    topo_stack: Vec<(ResourceId, usize)>,
}

struct W<'a> {
    out: &'a mut Vec<u8>,
    ops: u32,
    op_start: usize,
}

impl W<'_> {
    #[inline(always)]
    fn u32(&mut self, v: u32) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }

    fn bytes(&mut self, b: &[u8]) {
        self.out.extend_from_slice(b);
        self.out.resize(pad4(self.out.len()), 0);
    }

    fn begin(&mut self, op: Op, table: u8, count: u32) {
        self.op_start = self.out.len();
        let inline = if count < 0xFFFF { count } else { 0xFFFF };
        self.u32(op as u32 | ((table as u32) << 8) | (inline << 16));
        self.u32(0);
        if count >= 0xFFFF {
            self.u32(count);
        }
    }

    fn end(&mut self) {
        let words = ((self.out.len() - self.op_start) / 4 - 2) as u32;
        self.out[self.op_start + 4..self.op_start + 8].copy_from_slice(&words.to_le_bytes());
        self.ops += 1;
    }

    /// Emits `op` with a count-prefixed list of raw words, skipping empty lists.
    fn list(&mut self, op: Op, table: u8, items: impl ExactSizeIterator<Item = u32>) {
        if items.len() == 0 {
            return;
        }
        self.begin(op, table, items.len() as u32);
        for v in items {
            self.u32(v);
        }
        self.end();
    }
}

impl WireEncoder {
    /// Forgets declared tables (e.g. after the receiver restarted).
    pub fn reset(&mut self) {
        self.declared = 0;
        self.last_token_epoch = 0;
        self.last_token_scope_epoch = 0;
    }

    /// Appends a self-contained `NV02` keyframe (`frame = 1`, `DeclareTables` + all live nodes,
    /// resources, non-default words, strings, and children) for `store` to `out`.
    pub fn encode_full(&mut self, store: &NodeStore, out: &mut Vec<u8>) {
        self.encode_full_with_labels(store, core::iter::empty(), out);
    }

    /// Appends a self-contained `NV02` keyframe (`frame = 1`) while preserving an upstream
    /// producer's `(wire_slot, local_slot)` table labels (e.g. from
    /// [`super::WireDecoder::declared_wire_tables`]).
    ///
    /// Every `(wire_slot, local_slot)` in `wire_tables` is declared in `Op::DeclareTables`
    /// (including sparse tables with zero currently-attached rows) and all `Patch` / `SetStrings`
    /// ops use the matching upstream `wire_slot`, so subsequent incremental deltas from the
    /// original producer apply without `WireError::UndeclaredTable`.
    pub fn encode_full_with_labels(
        &mut self,
        store: &NodeStore,
        wire_tables: impl IntoIterator<Item = (u8, TableSlot)>,
        out: &mut Vec<u8>,
    ) {
        self.reset();
        let mut forced = Vec::new();
        let mut local_to_wire = [u8::MAX; MAX_TABLE_SLOTS];
        for (wire_slot, local_slot) in wire_tables {
            if (wire_slot as usize) < MAX_TABLE_SLOTS && (local_slot.0 as usize) < MAX_TABLE_SLOTS {
                local_to_wire[local_slot.0 as usize] = wire_slot;
                forced.push((wire_slot, local_slot));
            }
        }
        let has_labels = !forced.is_empty();

        let mut changes = ChangeSet {
            frame: 1,
            ..Default::default()
        };

        let mut live: Vec<crate::id::NodeId> = store.live_nodes().collect();
        live.sort_unstable_by_key(|id| id.raw());
        for &id in &live {
            changes.created.push(id);
            if !store.children(id).is_empty() {
                changes.children.push(id);
            }
            if store.tokens().bindings(id).is_some() {
                changes.token_bindings_dirty.push(id);
            }
        }

        let mut seen_res = std::collections::HashSet::new();
        for slot in store.table_slots() {
            let Some(desc) = store.table_meta(slot) else {
                continue;
            };
            let mut nodes = Vec::new();
            let mut masks = Vec::new();
            for &id in &live {
                let Some(words) = store.words(id, slot) else {
                    continue;
                };
                let mut mask = 0u32;
                for (i, (&w, &def)) in words.iter().zip(desc.defaults().iter()).enumerate() {
                    if w != def {
                        mask |= 1u32 << i;
                    }
                }
                // Include non-empty strings even if off == 0.
                let mut str_bits = desc.str_words();
                while str_bits != 0 {
                    let i = str_bits.trailing_zeros() as usize;
                    str_bits &= str_bits - 1;
                    if words.get(i + 1).copied().unwrap_or(0) != 0 {
                        mask |= 1u32 << i;
                    }
                }
                // Collect referenced live resources.
                let mut res_bits = desc.resource_words();
                while res_bits != 0 {
                    let i = res_bits.trailing_zeros() as usize;
                    res_bits &= res_bits - 1;
                    let rid = crate::id::ResourceId(words.get(i).copied().unwrap_or(0));
                    if !rid.is_none() && seen_res.insert(rid) {
                        changes.resources_defined.push(rid);
                    }
                }
                nodes.push(id);
                masks.push(mask);
            }
            if !nodes.is_empty() {
                let t = changes.next_table(slot);
                t.nodes = nodes;
                t.masks = masks;
            }
        }

        // Expand transitive child resources so keyframes define every dependency before its parent.
        let mut cursor = 0usize;
        let res_store = store.resources();
        while cursor < changes.resources_defined.len() {
            let rid = changes.resources_defined[cursor];
            cursor += 1;
            for &cid in res_store.children_of(rid) {
                if !cid.is_none() && seen_res.insert(cid) {
                    changes.resources_defined.push(cid);
                }
            }
        }

        let label_map = has_labels.then_some(&local_to_wire);
        self.encode_inner(store, &changes, &forced, label_map, out);
    }

    /// Appends one `NV02` frame for `changes` (read against the post-commit `store`) to `out`.
    pub fn encode(&mut self, store: &NodeStore, changes: &ChangeSet, out: &mut Vec<u8>) {
        self.encode_inner(store, changes, &[], None, out);
    }

    fn encode_inner(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        force_declare: &[(u8, TableSlot)],
        local_to_wire: Option<&[u8; MAX_TABLE_SLOTS]>,
        out: &mut Vec<u8>,
    ) {
        let wire_of = |local: TableSlot| -> u8 {
            local_to_wire
                .and_then(|map| map.get(local.0 as usize).copied())
                .filter(|&w| w != u8::MAX)
                .unwrap_or(local.0)
        };
        let base = out.len();
        let mut w = W { out, ops: 0, op_start: 0 };
        for _ in 0..HEADER_WORDS {
            w.u32(0);
        }

        // DeclareTables: every forced or changed table not yet declared in this session.
        let mut to_declare: Vec<(u8, TableSlot)> = Vec::new();
        let mut declared_now = 0u128;
        for &(wire_slot, local_slot) in force_declare {
            let bit = 1u128 << wire_slot;
            if (self.declared | declared_now) & bit == 0
                && (store.table_meta(local_slot).is_some()
                    || crate::table::try_desc(local_slot).is_some())
            {
                to_declare.push((wire_slot, local_slot));
                declared_now |= bit;
            }
        }
        let mut need = 0u128;
        for t in changes.tables() {
            need |= t.slot.bit();
        }
        let mut need_bits = need;
        while need_bits != 0 {
            let local_slot = TableSlot(need_bits.trailing_zeros() as u8);
            need_bits &= need_bits - 1;
            let wire_slot = wire_of(local_slot);
            let bit = 1u128 << wire_slot;
            if (self.declared | declared_now) & bit == 0
                && (store.table_meta(local_slot).is_some()
                    || crate::table::try_desc(local_slot).is_some())
            {
                to_declare.push((wire_slot, local_slot));
                declared_now |= bit;
            }
        }
        if !to_declare.is_empty() {
            w.begin(Op::DeclareTables, 0, to_declare.len() as u32);
            for (wire_slot, local_slot) in to_declare {
                let entry = if let Some(m) = store.table_meta(local_slot) {
                    DeclareTableWire {
                        key: m.key(),
                        schema_hash: m.schema_hash(),
                        wire_slot: TableSlot(wire_slot),
                        storage: m.storage() as u8,
                        flags: m.flags() & !table_flags::HOST_SLOT,
                        words: m.defaults().len() as u8,
                        str_words: m.str_words(),
                        resource_words: m.resource_words(),
                        realization_priority: m.realization_priority() as u32,
                        defaults: m.defaults(),
                        word_effects: m.word_effects(),
                        name: m.name(),
                    }
                } else {
                    DeclareTableWire::from_desc(wire_slot, crate::table::desc(local_slot))
                };
                entry.encode(w.out);
            }
            w.end();
            self.declared |= declared_now;
        }

        w.list(Op::CreateNodes, 0, changes.created.iter().map(|n| n.raw()));

        if !changes.resources_defined.is_empty() {
            let res = store.resources();
            let has_children = changes
                .resources_defined
                .iter()
                .any(|&id| !res.children_of(id).is_empty());
            let emit_order: &[ResourceId] = if !has_children {
                &changes.resources_defined
            } else {
                topo_sort_defined_resources_into(
                    &changes.resources_defined,
                    res,
                    &mut self.topo_state,
                    &mut self.topo_out,
                    &mut self.topo_stack,
                );
                &self.topo_out
            };
            w.begin(Op::DefineResources, 0, emit_order.len() as u32);
            for &id in emit_order {
                let kind = res.kind(id).unwrap_or_default();
                let children = res.children_of(id);
                let raw_words = res.raw_words(id).unwrap_or(&[]);
                let raw_bytes = words_as_le_bytes(raw_words);
                debug_assert!(raw_bytes.len() <= u32::MAX as usize);
                let byte_len = raw_bytes.len() as u32;
                w.u32(id.0);
                w.u32(kind.lo());
                w.u32(kind.hi());
                w.u32(res.is_ephemeral(id) as u32);
                w.u32(children.len() as u32);
                for &cid in children {
                    w.u32(cid.0);
                }
                w.u32(byte_len);
                w.out.extend_from_slice(raw_bytes);
            }
            w.end();
        }

        for t in changes.tables() {
            let slot = wire_of(t.slot);
            let Some(desc) = store.table_meta(t.slot) else { continue };
            let str_words = desc.str_words();
            let str_pairs = str_words | str_words << 1;
            if !t.nodes.is_empty() {
                let needs_patch = |mask: u32| -> bool {
                    let m = mask & !str_pairs;
                    m != 0 || (mask & str_words) == 0
                };
                let patch_count = t.iter().filter(|(_, mask)| needs_patch(*mask)).count() as u32;
                if patch_count > 0 {
                    w.begin(Op::Patch, slot, patch_count);
                    for (id, mask) in t.iter() {
                        if !needs_patch(mask) {
                            continue;
                        }
                        let words = store.words(id, t.slot).unwrap_or(&[]);
                        let m = mask & !str_pairs;
                        w.u32(id.raw());
                        w.u32(m);
                        let mut bits = m;
                        while bits != 0 {
                            let i = bits.trailing_zeros() as usize;
                            bits &= bits - 1;
                            w.u32(words.get(i).copied().unwrap_or(0));
                        }
                    }
                    w.end();
                }
                if str_words != 0 {
                    let str_count: u32 = t
                        .iter()
                        .map(|(_, m)| (m & str_words).count_ones())
                        .sum();
                    if str_count > 0 {
                        w.begin(Op::SetStrings, slot, str_count);
                        for (id, mask) in t.iter() {
                            let mut bits = mask & str_words;
                            if bits == 0 {
                                continue;
                            }
                            let words = store.words(id, t.slot).unwrap_or(&[]);
                            while bits != 0 {
                                let i = bits.trailing_zeros() as usize;
                                bits &= bits - 1;
                                let text = store.text.str_unchecked(StrSpan::new(words[i], words[i + 1]));
                                let len = text.len();
                                assert!(
                                    len <= 0x00FF_FFFF,
                                    "NV02 string length {len} exceeds 16 MiB wire limit"
                                );
                                w.u32(id.raw());
                                w.u32((i as u32) | ((len as u32) << 8));
                                w.bytes(text.as_bytes());
                            }
                        }
                        w.end();
                    }
                }
            }
            w.list(Op::Detach, slot, t.detached.iter().map(|n| n.raw()));
        }

        if !changes.children.is_empty() {
            w.begin(Op::SetChildren, 0, changes.children.len() as u32);
            for &p in &changes.children {
                let kids = store.children(p);
                w.u32(p.raw());
                w.u32(kids.len() as u32);
                for k in kids {
                    w.u32(k.raw());
                }
            }
            w.end();
        }

        super::tokens::encode_tokens(
            store,
            changes,
            &mut self.last_token_epoch,
            &mut self.last_token_scope_epoch,
            &mut self.bindings_scratch,
            w.out,
            &mut w.ops,
        );

        w.list(Op::RemoveNodes, 0, changes.removed.iter().map(|n| n.raw()));
        w.list(
            Op::ReleaseResources,
            0,
            changes.resources_released.iter().map(|r: &ResourceId| r.0),
        );

        let ops = w.ops;
        let words = ((out.len() - base) / 4) as u32;
        let header = [
            MAGIC,
            VERSION as u32,
            changes.frame as u32,
            (changes.frame >> 32) as u32,
            ops,
            words,
        ];
        for (i, v) in header.iter().enumerate() {
            out[base + i * 4..base + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
}

/// Iterative post-order topological sort of newly defined resources into reusable scratch buffers so
/// children always precede their parent in `Op::DefineResources` with zero steady-state allocs.
fn topo_sort_defined_resources_into(
    defined: &[ResourceId],
    res: &crate::resource::ResourceStore,
    state: &mut FxHashMap<ResourceId, u8>,
    out: &mut Vec<ResourceId>,
    stack: &mut Vec<(ResourceId, usize)>,
) {
    // Map each defined id -> state (`0` = unvisited, `1` = on stack, `2` = emitted).
    state.clear();
    out.clear();
    stack.clear();
    state.reserve(defined.len());
    out.reserve(defined.len());
    stack.reserve(defined.len());
    for &id in defined {
        state.insert(id, 0);
    }
    for &root in defined {
        if state.get(&root).copied() != Some(0) {
            continue;
        }
        state.insert(root, 1);
        stack.push((root, 0));
        while let Some((cur, idx)) = stack.last_mut() {
            let kids = res.children_of(*cur);
            if *idx < kids.len() {
                let kid = kids[*idx];
                *idx += 1;
                if state.get(&kid).copied() == Some(0) {
                    state.insert(kid, 1);
                    stack.push((kid, 0));
                }
            } else if let Some((done, _)) = stack.pop() {
                state.insert(done, 2);
                out.push(done);
            }
        }
    }
}
