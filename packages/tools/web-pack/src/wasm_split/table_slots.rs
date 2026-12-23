//! Relocation-backed indirect-table (`elem[0]`) slot and static `DataObject` reachability analysis.
//!
//! Consumes standard WebAssembly object-file custom sections (`linking`, `reloc.DATA`, and
//! `reloc.CODE`, emitted via `-Clink-arg=--emit-relocs`) to determine which `elem[0]` table slots
//! and static `DataObject` intervals are reachable from Primary vs exclusively from a single split
//! chunk.

use std::collections::{HashMap, HashSet};

use wasmparser::{DataKind, ElementItems, ElementKind, Operator};

use super::ops::{eval_const_i32, operator_memarg, read_leb_i64, read_leb_u64};
use super::parse::ParsedModule;
use super::reloc_parse::{
    build_synthetic_data_objects, collect_active_data_segs, data_address_bounds,
    find_data_seg_at_sec_offset, lookup_data_obj, lookup_data_obj_ending_at,
    parse_linking_data_objects, parse_reloc_section, R_WASM_FUNCTION_INDEX_LEB,
    R_WASM_FUNCTION_OFFSET_I32, R_WASM_MEMORY_ADDR_I32, R_WASM_MEMORY_ADDR_LEB,
    R_WASM_MEMORY_ADDR_LOCREL_I32, R_WASM_MEMORY_ADDR_SLEB, R_WASM_SECTION_OFFSET_I32,
    R_WASM_TABLE_INDEX_I32, R_WASM_TABLE_INDEX_SLEB,
};
use super::SplitError;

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

/// Complete indirect-table (`elem[0]`) slot and static `DataObject` reachability graph for joint
/// BFS in `graph.rs`.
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
    /// True when `linking` `SYMTAB_DATA` produced full object extents and no passive data segments
    /// exist (safe to partition chunk-exclusive `DataObject` intervals out of Primary's DataSection).
    pub can_partition_data: bool,
    /// Direct `def_idx -> table_slot` edges from code.
    pub func_direct_slots: Vec<Vec<u32>>,
    /// Direct `def_idx -> data_object_id` edges from code.
    pub func_data_refs: Vec<Vec<usize>>,
}

/// Analyzes `elem[0]` table-slot and `DataObject` reachability when `reloc.DATA` or `reloc.CODE`
/// is present.
pub(crate) fn analyze_table_slots(
    module: &ParsedModule<'_>,
    dispatch_table_idx: u32,
    allow_slot_partitioning: bool,
) -> Result<Option<TableSlotAnalysis>, SplitError> {
    if module.reloc_data_section.is_none() && module.reloc_code_section.is_none() {
        return Ok(None);
    }

    // 1. Collect partitionable active element segments on `dispatch_table_idx`.
    let mut partitioned_elem_indices = HashSet::new();
    let mut slot_to_func = HashMap::new();
    if allow_slot_partitioning {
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
    }

    // 2. Collect active data segments in memory 0 with their DataSection-relative offsets.
    let active_data_segs = collect_active_data_segs(module)?;
    let has_passive_data = module
        .datas
        .iter()
        .any(|d| !matches!(d.kind, DataKind::Active { memory_index: 0, .. }));
    if slot_to_func.is_empty() && (module.linking_section.is_none() || active_data_segs.is_empty()) {
        return Ok(None);
    }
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
    let (mut data_objects, sym_to_obj, from_linking) =
        if let Some(linking_bytes) = module.linking_section {
            let Some((objs, sym_map)) =
                parse_linking_data_objects(linking_bytes, &active_data_segs)
            else {
                return Ok(None);
            };
            (objs, sym_map, true)
        } else {
            (
                build_synthetic_data_objects(&reloc_data_entries, &active_data_segs),
                HashMap::new(),
                false,
            )
        };

    let can_partition_data = from_linking
        && !has_passive_data
        && !data_objects.is_empty()
        && module.memory0_type().is_some();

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
                if let Some(&dst_obj) = sym_to_obj.get(&entry.sym_idx) {
                    if let Some(obj_id) = src_obj {
                        data_objects[obj_id].refs.push(dst_obj);
                    } else {
                        pinned_primary_data_objs.insert(dst_obj);
                    }
                }
                if let Some(dst_obj) = lookup_data_obj(&data_objects, target_addr) {
                    if let Some(obj_id) = src_obj {
                        data_objects[obj_id].refs.push(dst_obj);
                    } else {
                        pinned_primary_data_objs.insert(dst_obj);
                    }
                }
            }
            R_WASM_FUNCTION_OFFSET_I32 | R_WASM_SECTION_OFFSET_I32 => {}
            _ => return Ok(None),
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
                if u >= data_min && u <= data_max {
                    if let Some(obj_id) = lookup_data_obj(&data_objects, u) {
                        pinned_primary_data_objs.insert(obj_id);
                    } else if let Some(obj_id) = lookup_data_obj_ending_at(&data_objects, u) {
                        pinned_primary_data_objs.insert(obj_id);
                    }
                }
            }
        }
    }

    // 7. Collect `CODE -> (table_slot, data_obj)` edges.
    let num_def_funcs = module.code_bodies.len();
    let mut func_direct_slots = vec![Vec::new(); num_def_funcs];
    let mut func_data_refs = vec![Vec::new(); num_def_funcs];

    let used_exact_reloc_code = try_apply_exact_reloc_code(
        module,
        &slot_to_func,
        &data_objects,
        &sym_to_obj,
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
                    if u >= data_min && u <= data_max {
                        if let Some(obj_id) = lookup_data_obj(&data_objects, u) {
                            data_refs.push(obj_id);
                        } else if let Some(obj_id) = lookup_data_obj_ending_at(&data_objects, u) {
                            data_refs.push(obj_id);
                        }
                    }
                } else if let Some(memarg) = operator_memarg(&op)
                    && memarg.memory == 0
                    && memarg.offset <= u32::MAX as u64
                {
                    let u = memarg.offset as u32;
                    if u >= data_min && u <= data_max {
                        if let Some(obj_id) = lookup_data_obj(&data_objects, u) {
                            data_refs.push(obj_id);
                        } else if let Some(obj_id) = lookup_data_obj_ending_at(&data_objects, u) {
                            data_refs.push(obj_id);
                        }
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
        can_partition_data,
        func_direct_slots,
        func_data_refs,
    }))
}

fn try_apply_exact_reloc_code(
    module: &ParsedModule<'_>,
    slot_to_func: &HashMap<u32, u32>,
    data_objects: &[DataObject],
    sym_to_obj: &HashMap<u32, usize>,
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

    for entry in &entries {
        if entry.offset >= code_bytes.len() {
            return false;
        }
        match entry.rtype {
            R_WASM_FUNCTION_INDEX_LEB
                if entry.offset == 0
                    || !matches!(code_bytes[entry.offset - 1], 0x10 | 0x12 | 0xd2) =>
            {
                return false;
            }
            R_WASM_TABLE_INDEX_SLEB | R_WASM_MEMORY_ADDR_SLEB
                if entry.offset == 0 || code_bytes[entry.offset - 1] != 0x41 =>
            {
                return false;
            }
            _ => {}
        }
    }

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
                if let Some(&obj_id) = sym_to_obj.get(&entry.sym_idx) {
                    func_data_refs[def_idx].push(obj_id);
                }
                if let Some(obj_id) = lookup_data_obj(data_objects, val as u32) {
                    func_data_refs[def_idx].push(obj_id);
                }
            }
            R_WASM_MEMORY_ADDR_SLEB => {
                let Some((val, _)) = read_leb_i64(code_bytes, entry.offset) else {
                    return false;
                };
                if let Some(&obj_id) = sym_to_obj.get(&entry.sym_idx) {
                    func_data_refs[def_idx].push(obj_id);
                }
                if let Some(obj_id) = lookup_data_obj(data_objects, val as u32) {
                    func_data_refs[def_idx].push(obj_id);
                }
            }
            _ => {}
        }
    }

    true
}
