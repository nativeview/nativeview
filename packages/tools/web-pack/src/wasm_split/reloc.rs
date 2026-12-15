//! Relocation-backed indirect-table (`elem[0]`) slot reachability analysis.
//!
//! Consumes standard WebAssembly object-file custom sections (`linking`, `reloc.DATA`, and
//! `reloc.CODE`, emitted via `-Clink-arg=--emit-relocs`) to determine which `elem[0]` table slots
//! are reachable from Primary vs exclusively from a single split chunk.
//!
//! When `wasm-bindgen` has rewritten the `code` section (so `reloc.CODE` offsets no longer match
//! the post-`wasm-bindgen` `code` section while `data` and `reloc.DATA` remain byte-identical),
//! this module automatically falls back to sound `i32.const` + `memarg.offset` scanning over the
//! post-`wasm-bindgen` function bodies while still using exact `reloc.DATA` + `linking` vtable
//! edges. When no relocation sections are present at all, analysis returns `None` and every
//! `elem[0]` slot stays in Primary (100% backwards-compatible).

use std::collections::{HashMap, HashSet};

use wasmparser::{DataKind, ElementItems, ElementKind, Operator};

use super::SplitError;
use super::ops::{eval_const_i32, operator_memarg, read_leb_i64, read_leb_u64};
use super::parse::ParsedModule;

// Standard WebAssembly object-file relocation types (tool-conventions/Linking.md).
pub(crate) const R_WASM_FUNCTION_INDEX_LEB: u8 = 0;
pub(crate) const R_WASM_TABLE_INDEX_SLEB: u8 = 1;
pub(crate) const R_WASM_TABLE_INDEX_I32: u8 = 2;
pub(crate) const R_WASM_MEMORY_ADDR_LEB: u8 = 3;
pub(crate) const R_WASM_MEMORY_ADDR_SLEB: u8 = 4;
pub(crate) const R_WASM_MEMORY_ADDR_I32: u8 = 5;
const R_WASM_FUNCTION_OFFSET_I32: u8 = 8;
const R_WASM_SECTION_OFFSET_I32: u8 = 9;
const R_WASM_MEMORY_ADDR_REL_SLEB: u8 = 11;
const R_WASM_MEMORY_ADDR_LEB64: u8 = 14;
const R_WASM_MEMORY_ADDR_SLEB64: u8 = 15;
const R_WASM_MEMORY_ADDR_I64: u8 = 16;
const R_WASM_MEMORY_ADDR_REL_SLEB64: u8 = 17;
const R_WASM_MEMORY_ADDR_TLS_SLEB: u8 = 21;
const R_WASM_FUNCTION_OFFSET_I64: u8 = 22;
const R_WASM_MEMORY_ADDR_LOCREL_I32: u8 = 23;
const R_WASM_MEMORY_ADDR_TLS_SLEB64: u8 = 25;

const WASM_SYMBOL_TABLE: u8 = 8;
const SYMTAB_FUNCTION: u8 = 0;
const SYMTAB_DATA: u8 = 1;
const SYMTAB_GLOBAL: u8 = 2;
const SYMTAB_SECTION: u8 = 3;
const SYMTAB_EVENT: u8 = 4;
const SYMTAB_TABLE: u8 = 5;
const SYM_UNDEFINED: u32 = 0x10;
const SYM_EXPLICIT_NAME: u32 = 0x40;

const fn reloc_has_addend(rtype: u8) -> bool {
    matches!(
        rtype,
        R_WASM_MEMORY_ADDR_LEB
            | R_WASM_MEMORY_ADDR_SLEB
            | R_WASM_MEMORY_ADDR_I32
            | R_WASM_FUNCTION_OFFSET_I32
            | R_WASM_SECTION_OFFSET_I32
            | R_WASM_MEMORY_ADDR_REL_SLEB
            | R_WASM_MEMORY_ADDR_LEB64
            | R_WASM_MEMORY_ADDR_SLEB64
            | R_WASM_MEMORY_ADDR_I64
            | R_WASM_MEMORY_ADDR_REL_SLEB64
            | R_WASM_MEMORY_ADDR_TLS_SLEB
            | R_WASM_FUNCTION_OFFSET_I64
            | R_WASM_MEMORY_ADDR_LOCREL_I32
            | R_WASM_MEMORY_ADDR_TLS_SLEB64
    )
}

/// One disjoint static data object `[start, end)` in linear memory 0 (merged from `SYMTAB_DATA`).
#[derive(Debug, Clone)]
pub(crate) struct DataObject {
    pub start: u32,
    pub end: u32,
    /// `elem[0]` table slots stored inside this data object (`R_WASM_TABLE_INDEX_I32`).
    pub slots: Vec<u32>,
    /// Indices into `TableSlotAnalysis::data_objects` referenced by this object.
    pub refs: Vec<usize>,
}

/// Complete indirect-table (`elem[0]`) slot reachability graph for joint BFS in `graph.rs`.
#[derive(Debug)]
pub(crate) struct TableSlotAnalysis {
    /// Indices into `ParsedModule::elements` that are partitioned by this analysis.
    pub partitioned_elem_indices: HashSet<usize>,
    /// Partitioned `elem[0]` slot index -> original global function index.
    pub slot_to_func: HashMap<u32, u32>,
    /// Table slots unconditionally pinned in Primary (e.g. referenced by globals or uncovered data).
    pub pinned_primary_slots: HashSet<u32>,
    /// Data objects unconditionally pinned in Primary (e.g. referenced by globals).
    pub pinned_primary_data_objs: HashSet<usize>,
    /// Disjoint static data objects sorted by `start`.
    pub data_objects: Vec<DataObject>,
    /// Direct `def_idx -> table_slot` edges from code.
    pub func_direct_slots: Vec<Vec<u32>>,
    /// Direct `def_idx -> data_object_id` edges from code.
    pub func_data_refs: Vec<Vec<usize>>,
}

struct ActiveDataSeg<'a> {
    seg_idx: usize,
    mem_base: u32,
    sec_start: usize,
    bytes: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
struct RelocEntry {
    rtype: u8,
    offset: usize,
}

/// Analyzes `elem[0]` table-slot reachability when `reloc.DATA` or `reloc.CODE` is present.
///
/// Returns `Ok(None)` when relocation metadata is absent or an unsupported relocation/element
/// form is encountered, causing callers to keep every `elem[0]` slot in Primary.
pub(crate) fn analyze_table_slots(
    module: &ParsedModule<'_>,
    dispatch_table_idx: u32,
) -> Result<Option<TableSlotAnalysis>, SplitError> {
    if module.reloc_data_section.is_none() && module.reloc_code_section.is_none() {
        return Ok(None);
    }

    // 1. Collect partitionable active element segments on `dispatch_table_idx`.
    let mut partitioned_elem_indices = HashSet::new();
    let mut slot_to_func = HashMap::new();
    for (elem_idx, elem) in module.elements.iter().enumerate() {
        let ElementKind::Active {
            table_index,
            offset_expr,
        } = &elem.kind
        else {
            continue;
        };
        if table_index.unwrap_or(0) != dispatch_table_idx {
            continue;
        }
        let Some(base) = eval_const_i32(offset_expr)? else {
            continue;
        };
        let mut entries: Vec<(u32, u32)> = Vec::new();
        let mut ok = true;
        match &elem.items {
            ElementItems::Functions(reader) => {
                for (i, func_res) in reader.clone().into_iter().enumerate() {
                    let func_idx = func_res.map_err(|e| SplitError::Parse(e.to_string()))?;
                    entries.push((base + i as u32, func_idx));
                }
            }
            ElementItems::Expressions(_, reader) => {
                for (i, expr_res) in reader.clone().into_iter().enumerate() {
                    let expr = expr_res.map_err(|e| SplitError::Parse(e.to_string()))?;
                    let mut op_reader = expr.get_operators_reader();
                    let op = op_reader
                        .read()
                        .map_err(|e| SplitError::Parse(e.to_string()))?;
                    let end = op_reader
                        .read()
                        .map_err(|e| SplitError::Parse(e.to_string()))?;
                    if !op_reader.eof() || !matches!(end, Operator::End) {
                        ok = false;
                        break;
                    }
                    match op {
                        Operator::RefFunc { function_index } => {
                            entries.push((base + i as u32, function_index));
                        }
                        Operator::RefNull { .. } => {}
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
            }
        }
        if ok && !entries.is_empty() {
            partitioned_elem_indices.insert(elem_idx);
            for (slot, func_idx) in entries {
                slot_to_func.insert(slot, func_idx);
            }
        }
    }

    if slot_to_func.is_empty() {
        return Ok(None);
    }

    // 2. Collect active data segments in memory 0 with their DataSection-relative offsets.
    let active_data_segs = collect_active_data_segs(module)?;
    let (data_min, data_max) = data_address_bounds(&active_data_segs);

    // 3. Parse `reloc.DATA` (if present).
    let reloc_data_entries = match module.reloc_data_section {
        Some(bytes) => match parse_reloc_section(bytes) {
            Some(entries) => entries,
            None => return Ok(None),
        },
        None => Vec::new(),
    };

    // 4. Build disjoint `DataObject` intervals from `linking` `SYMTAB_DATA` (or synthetic 4-byte
    //    objects from `reloc.DATA` when `linking` is absent).
    let mut data_objects = if let Some(linking_bytes) = module.linking_section {
        let Some(objs) = parse_linking_data_objects(linking_bytes, &active_data_segs) else {
            return Ok(None);
        };
        objs
    } else {
        build_synthetic_data_objects(&reloc_data_entries, &active_data_segs)
    };

    // 5. Populate `DataObject` -> `table_slot` and `DataObject` -> `DataObject` edges from `reloc.DATA`.
    let mut pinned_primary_slots = HashSet::new();
    let mut pinned_primary_data_objs = HashSet::new();
    for entry in &reloc_data_entries {
        let Some((seg, seg_off)) = find_data_seg_at_sec_offset(&active_data_segs, entry.offset)
        else {
            return Ok(None);
        };
        if seg_off + 4 > seg.bytes.len() {
            return Ok(None);
        }
        let mem_addr = seg.mem_base.wrapping_add(seg_off as u32);
        let raw_val = u32::from_le_bytes([
            seg.bytes[seg_off],
            seg.bytes[seg_off + 1],
            seg.bytes[seg_off + 2],
            seg.bytes[seg_off + 3],
        ]);
        let src_obj = lookup_data_obj(&data_objects, mem_addr);

        match entry.rtype {
            R_WASM_TABLE_INDEX_I32 => {
                if slot_to_func.contains_key(&raw_val) {
                    if let Some(obj_id) = src_obj {
                        data_objects[obj_id].slots.push(raw_val);
                    } else {
                        pinned_primary_slots.insert(raw_val);
                    }
                }
            }
            R_WASM_MEMORY_ADDR_I32 | R_WASM_MEMORY_ADDR_LOCREL_I32 => {
                let target_addr = if entry.rtype == R_WASM_MEMORY_ADDR_LOCREL_I32 {
                    mem_addr.wrapping_add(raw_val)
                } else {
                    raw_val
                };
                if let Some(dst_obj) = lookup_data_obj(&data_objects, target_addr) {
                    if let Some(obj_id) = src_obj {
                        data_objects[obj_id].refs.push(dst_obj);
                    } else {
                        pinned_primary_data_objs.insert(dst_obj);
                    }
                }
            }
            R_WASM_FUNCTION_OFFSET_I32 | R_WASM_SECTION_OFFSET_I32 => {}
            _ => {
                // Unknown relocation type in `reloc.DATA`: fail-safe to keeping all slots in Primary.
                return Ok(None);
            }
        }
    }

    // 6. Pin any table slots or data objects referenced by Global initializers in Primary.
    for global in &module.globals {
        let mut reader = global.init_expr.get_operators_reader();
        while !reader.eof() {
            let op = reader.read().map_err(|e| SplitError::Parse(e.to_string()))?;
            if let Operator::I32Const { value } = op {
                let u = value as u32;
                if slot_to_func.contains_key(&u) {
                    pinned_primary_slots.insert(u);
                }
                if u >= data_min
                    && u < data_max
                    && let Some(obj_id) = lookup_data_obj(&data_objects, u)
                {
                    pinned_primary_data_objs.insert(obj_id);
                }
            }
        }
    }

    // 7. Collect `CODE -> (table_slot, data_obj)` edges.
    //    Use exact `reloc.CODE` when its offsets match the current `code` section verbatim;
    //    otherwise (e.g. post-`wasm-bindgen`), soundly scan `i32.const` and `memarg.offset`.
    let num_def_funcs = module.code_bodies.len();
    let mut func_direct_slots = vec![Vec::new(); num_def_funcs];
    let mut func_data_refs = vec![Vec::new(); num_def_funcs];

    let used_exact_reloc_code = try_apply_exact_reloc_code(
        module,
        &slot_to_func,
        &data_objects,
        &mut func_direct_slots,
        &mut func_data_refs,
    );

    if !used_exact_reloc_code {
        for (def_idx, body) in module.code_bodies.iter().enumerate() {
            let mut reader = body
                .get_operators_reader()
                .map_err(|e| SplitError::Parse(e.to_string()))?;
            let slots = &mut func_direct_slots[def_idx];
            let data_refs = &mut func_data_refs[def_idx];
            while !reader.eof() {
                let op = reader.read().map_err(|e| SplitError::Parse(e.to_string()))?;
                if let Operator::I32Const { value } = op {
                    let u = value as u32;
                    if slot_to_func.contains_key(&u) {
                        slots.push(u);
                    }
                    if u >= data_min
                        && u < data_max
                        && let Some(obj_id) = lookup_data_obj(&data_objects, u)
                    {
                        data_refs.push(obj_id);
                    }
                } else if let Some(memarg) = operator_memarg(&op)
                    && memarg.memory == 0
                    && memarg.offset <= u32::MAX as u64
                {
                    let u = memarg.offset as u32;
                    if u >= data_min
                        && u < data_max
                        && let Some(obj_id) = lookup_data_obj(&data_objects, u)
                    {
                        data_refs.push(obj_id);
                    }
                }
            }
        }
    }

    Ok(Some(TableSlotAnalysis {
        partitioned_elem_indices,
        slot_to_func,
        pinned_primary_slots,
        pinned_primary_data_objs,
        data_objects,
        func_direct_slots,
        func_data_refs,
    }))
}

fn try_apply_exact_reloc_code(
    module: &ParsedModule<'_>,
    slot_to_func: &HashMap<u32, u32>,
    data_objects: &[DataObject],
    func_direct_slots: &mut [Vec<u32>],
    func_data_refs: &mut [Vec<usize>],
) -> bool {
    let (Some(reloc_bytes), Some(code_range)) =
        (module.reloc_code_section, module.code_section_range.as_ref())
    else {
        return false;
    };
    let Some(entries) = parse_reloc_section(reloc_bytes) else {
        return false;
    };
    let code_bytes = &module.wasm_bytes[code_range.clone()];

    // Verify `reloc.CODE` offsets match `code_bytes` (rejects post-`wasm-bindgen` rewritten code).
    for entry in &entries {
        if entry.offset >= code_bytes.len() {
            return false;
        }
        match entry.rtype {
            R_WASM_FUNCTION_INDEX_LEB => {
                if entry.offset == 0 || !matches!(code_bytes[entry.offset - 1], 0x10 | 0x12 | 0xd2)
                {
                    return false;
                }
            }
            R_WASM_TABLE_INDEX_SLEB | R_WASM_MEMORY_ADDR_SLEB => {
                if entry.offset == 0 || code_bytes[entry.offset - 1] != 0x41 {
                    return false;
                }
            }
            _ => {}
        }
    }

    // Build sorted code-section-relative body ranges for O(log F) offset -> `def_idx` mapping.
    let body_ranges: Vec<(usize, usize)> = module
        .code_bodies
        .iter()
        .map(|body| {
            let r = body.range();
            (
                r.start.saturating_sub(code_range.start),
                r.end.saturating_sub(code_range.start),
            )
        })
        .collect();

    for entry in &entries {
        let idx = body_ranges.partition_point(|&(start, _)| start <= entry.offset);
        let Some(def_idx) = idx.checked_sub(1) else {
            return false;
        };
        if entry.offset >= body_ranges[def_idx].1 {
            return false;
        }
        match entry.rtype {
            R_WASM_TABLE_INDEX_SLEB => {
                let Some((val, _)) = read_leb_i64(code_bytes, entry.offset) else {
                    return false;
                };
                let slot = val as u32;
                if slot_to_func.contains_key(&slot) {
                    func_direct_slots[def_idx].push(slot);
                }
            }
            R_WASM_MEMORY_ADDR_LEB => {
                let Some((val, _)) = read_leb_u64(code_bytes, entry.offset) else {
                    return false;
                };
                if let Some(obj_id) = lookup_data_obj(data_objects, val as u32) {
                    func_data_refs[def_idx].push(obj_id);
                }
            }
            R_WASM_MEMORY_ADDR_SLEB => {
                let Some((val, _)) = read_leb_i64(code_bytes, entry.offset) else {
                    return false;
                };
                if let Some(obj_id) = lookup_data_obj(data_objects, val as u32) {
                    func_data_refs[def_idx].push(obj_id);
                }
            }
            _ => {}
        }
    }

    true
}

fn collect_active_data_segs<'a>(
    module: &ParsedModule<'a>,
) -> Result<Vec<ActiveDataSeg<'a>>, SplitError> {
    let Some(ref data_sec_range) = module.data_section_range else {
        return Ok(Vec::new());
    };
    let wasm_base = module.wasm_bytes.as_ptr() as usize;
    let mut segs = Vec::new();
    for (seg_idx, datum) in module.datas.iter().enumerate() {
        let DataKind::Active {
            memory_index: 0,
            offset_expr,
        } = &datum.kind
        else {
            continue;
        };
        let Some(mem_base) = eval_const_i32(offset_expr)? else {
            continue;
        };
        let payload_abs = (datum.data.as_ptr() as usize).saturating_sub(wasm_base);
        if payload_abs < data_sec_range.start || payload_abs > data_sec_range.end {
            continue;
        }
        segs.push(ActiveDataSeg {
            seg_idx,
            mem_base,
            sec_start: payload_abs - data_sec_range.start,
            bytes: datum.data,
        });
    }
    Ok(segs)
}

fn data_address_bounds(segs: &[ActiveDataSeg<'_>]) -> (u32, u32) {
    let mut min_addr = u32::MAX;
    let mut max_addr = 0u32;
    for seg in segs {
        min_addr = min_addr.min(seg.mem_base);
        max_addr = max_addr.max(seg.mem_base.saturating_add(seg.bytes.len() as u32));
    }
    (min_addr, max_addr)
}

fn find_data_seg_at_sec_offset<'a>(
    segs: &'a [ActiveDataSeg<'a>],
    sec_offset: usize,
) -> Option<(&'a ActiveDataSeg<'a>, usize)> {
    for seg in segs {
        if sec_offset >= seg.sec_start && sec_offset < seg.sec_start + seg.bytes.len() {
            return Some((seg, sec_offset - seg.sec_start));
        }
    }
    None
}

fn lookup_data_obj(objs: &[DataObject], addr: u32) -> Option<usize> {
    let idx = objs.partition_point(|o| o.start <= addr);
    let obj_id = idx.checked_sub(1)?;
    (addr < objs[obj_id].end).then_some(obj_id)
}

fn parse_reloc_section(bytes: &[u8]) -> Option<Vec<RelocEntry>> {
    let (_, mut pos) = read_leb_u64(bytes, 0)?; // target section index
    let (count, next) = read_leb_u64(bytes, pos)?;
    pos = next;
    let mut entries = Vec::with_capacity((count as usize).min(bytes.len()));
    for _ in 0..count {
        let rtype = *bytes.get(pos)?;
        pos += 1;
        let (offset, next) = read_leb_u64(bytes, pos)?;
        pos = next;
        let (_sym_idx, next) = read_leb_u64(bytes, pos)?;
        pos = next;
        if reloc_has_addend(rtype) {
            let (_addend, next) = read_leb_i64(bytes, pos)?;
            pos = next;
        }
        entries.push(RelocEntry {
            rtype,
            offset: offset as usize,
        });
    }
    Some(entries)
}

fn parse_linking_data_objects(
    bytes: &[u8],
    segs: &[ActiveDataSeg<'_>],
) -> Option<Vec<DataObject>> {
    let (version, mut pos) = read_leb_u64(bytes, 0)?;
    if version != 2 {
        return None;
    }
    let seg_bases: HashMap<usize, u32> = segs.iter().map(|s| (s.seg_idx, s.mem_base)).collect();
    let mut intervals: Vec<(u32, u32)> = Vec::new();

    while pos < bytes.len() {
        let sub_type = *bytes.get(pos)?;
        pos += 1;
        let (sub_len, next) = read_leb_u64(bytes, pos)?;
        pos = next;
        let sub_end = pos.checked_add(sub_len as usize)?;
        if sub_end > bytes.len() {
            return None;
        }
        if sub_type == WASM_SYMBOL_TABLE {
            let (count, mut p) = read_leb_u64(bytes, pos)?;
            for _ in 0..count {
                let kind = *bytes.get(p)?;
                p += 1;
                let (flags, next) = read_leb_u64(bytes, p)?;
                p = next;
                let is_undef = (flags as u32 & SYM_UNDEFINED) != 0;
                let is_explicit = (flags as u32 & SYM_EXPLICIT_NAME) != 0;
                match kind {
                    SYMTAB_FUNCTION | SYMTAB_GLOBAL | SYMTAB_EVENT | SYMTAB_TABLE => {
                        let (_idx, next) = read_leb_u64(bytes, p)?;
                        p = next;
                        if !is_undef || is_explicit {
                            let (nlen, next) = read_leb_u64(bytes, p)?;
                            p = next.checked_add(nlen as usize)?;
                        }
                    }
                    SYMTAB_DATA => {
                        let (nlen, next) = read_leb_u64(bytes, p)?;
                        p = next.checked_add(nlen as usize)?;
                        if !is_undef {
                            let (seg_idx, next) = read_leb_u64(bytes, p)?;
                            let (off, next) = read_leb_u64(bytes, next)?;
                            let (sz, next) = read_leb_u64(bytes, next)?;
                            p = next;
                            if sz > 0
                                && let Some(&base) = seg_bases.get(&(seg_idx as usize))
                            {
                                let start = base.saturating_add(off as u32);
                                let end = start.saturating_add(sz as u32);
                                intervals.push((start, end));
                            }
                        }
                    }
                    SYMTAB_SECTION => {
                        let (_sec_idx, next) = read_leb_u64(bytes, p)?;
                        p = next;
                    }
                    _ => return None,
                }
            }
        }
        pos = sub_end;
    }

    Some(merge_intervals_into_objects(intervals))
}

fn build_synthetic_data_objects(
    entries: &[RelocEntry],
    segs: &[ActiveDataSeg<'_>],
) -> Vec<DataObject> {
    let mut intervals = Vec::new();
    for entry in entries {
        if let Some((seg, seg_off)) = find_data_seg_at_sec_offset(segs, entry.offset) {
            let start = seg.mem_base.wrapping_add(seg_off as u32);
            intervals.push((start, start.saturating_add(4)));
        }
    }
    merge_intervals_into_objects(intervals)
}

fn merge_intervals_into_objects(mut intervals: Vec<(u32, u32)>) -> Vec<DataObject> {
    intervals.sort_unstable();
    let mut objects: Vec<DataObject> = Vec::new();
    for (start, end) in intervals {
        if let Some(last) = objects.last_mut()
            && start < last.end
        {
            last.end = last.end.max(end);
        } else {
            objects.push(DataObject {
                start,
                end,
                slots: Vec::new(),
                refs: Vec::new(),
            });
        }
    }
    objects
}
