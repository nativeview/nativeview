//! Standard WebAssembly object-file relocation (`reloc.*`) and `linking` `SYMTAB_DATA` parsing.

use std::collections::HashMap;

use wasmparser::DataKind;

use super::ops::{eval_const_i32, read_leb_i64, read_leb_u64};
use super::parse::ParsedModule;
use super::table_slots::DataObject;
use super::SplitError;

// Standard WebAssembly object-file relocation types (tool-conventions/Linking.md).
pub(crate) const R_WASM_FUNCTION_INDEX_LEB: u8 = 0;
pub(crate) const R_WASM_TABLE_INDEX_SLEB: u8 = 1;
pub(crate) const R_WASM_TABLE_INDEX_I32: u8 = 2;
pub(crate) const R_WASM_MEMORY_ADDR_LEB: u8 = 3;
pub(crate) const R_WASM_MEMORY_ADDR_SLEB: u8 = 4;
pub(crate) const R_WASM_MEMORY_ADDR_I32: u8 = 5;
pub(crate) const R_WASM_FUNCTION_OFFSET_I32: u8 = 8;
pub(crate) const R_WASM_SECTION_OFFSET_I32: u8 = 9;
const R_WASM_MEMORY_ADDR_REL_SLEB: u8 = 11;
const R_WASM_MEMORY_ADDR_LEB64: u8 = 14;
const R_WASM_MEMORY_ADDR_SLEB64: u8 = 15;
const R_WASM_MEMORY_ADDR_I64: u8 = 16;
const R_WASM_MEMORY_ADDR_REL_SLEB64: u8 = 17;
const R_WASM_MEMORY_ADDR_TLS_SLEB: u8 = 21;
const R_WASM_FUNCTION_OFFSET_I64: u8 = 22;
pub(crate) const R_WASM_MEMORY_ADDR_LOCREL_I32: u8 = 23;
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

pub(crate) const fn is_memory_addr_reloc(rtype: u8) -> bool {
    matches!(
        rtype,
        R_WASM_MEMORY_ADDR_LEB
            | R_WASM_MEMORY_ADDR_SLEB
            | R_WASM_MEMORY_ADDR_I32
            | R_WASM_MEMORY_ADDR_REL_SLEB
            | R_WASM_MEMORY_ADDR_LEB64
            | R_WASM_MEMORY_ADDR_SLEB64
            | R_WASM_MEMORY_ADDR_I64
            | R_WASM_MEMORY_ADDR_REL_SLEB64
            | R_WASM_MEMORY_ADDR_TLS_SLEB
            | R_WASM_MEMORY_ADDR_LOCREL_I32
            | R_WASM_MEMORY_ADDR_TLS_SLEB64
    )
}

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

pub(crate) struct ActiveDataSeg<'a> {
    pub seg_idx: usize,
    pub mem_base: u32,
    pub sec_start: usize,
    pub bytes: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RelocEntry {
    pub rtype: u8,
    pub offset: usize,
    pub sym_idx: u32,
    pub addend: i64,
}

pub(crate) struct LinkingDataSymbols {
    pub objects: Vec<DataObject>,
    pub sym_to_obj: HashMap<u32, usize>,
    pub sym_addrs: HashMap<u32, u32>,
}

pub(crate) fn collect_active_data_segs<'a>(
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

pub(crate) fn data_address_bounds(segs: &[ActiveDataSeg<'_>]) -> (u32, u32) {
    let mut min_addr = u32::MAX;
    let mut max_addr = 0u32;
    for seg in segs {
        min_addr = min_addr.min(seg.mem_base);
        max_addr = max_addr.max(seg.mem_base.saturating_add(seg.bytes.len() as u32));
    }
    (min_addr, max_addr)
}

pub(crate) fn find_data_seg_at_sec_offset<'a>(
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

pub(crate) fn lookup_data_obj(objs: &[DataObject], addr: u32) -> Option<usize> {
    let idx = objs.partition_point(|o| o.start <= addr);
    let obj_id = idx.checked_sub(1)?;
    (addr < objs[obj_id].end).then_some(obj_id)
}

pub(crate) fn lookup_data_obj_ending_at(objs: &[DataObject], addr: u32) -> Option<usize> {
    let idx = objs.partition_point(|o| o.start < addr);
    let obj_id = idx.checked_sub(1)?;
    (objs[obj_id].end == addr).then_some(obj_id)
}

pub(crate) fn parse_reloc_section(bytes: &[u8]) -> Option<Vec<RelocEntry>> {
    let (_, mut pos) = read_leb_u64(bytes, 0)?; // target section index
    let (count, next) = read_leb_u64(bytes, pos)?;
    pos = next;
    let mut entries = Vec::with_capacity((count as usize).min(bytes.len()));
    for _ in 0..count {
        let rtype = *bytes.get(pos)?;
        pos += 1;
        let (offset, next) = read_leb_u64(bytes, pos)?;
        pos = next;
        let (sym_idx, next) = read_leb_u64(bytes, pos)?;
        pos = next;
        let addend = if reloc_has_addend(rtype) {
            let (val, next) = read_leb_i64(bytes, pos)?;
            pos = next;
            val
        } else {
            0
        };
        entries.push(RelocEntry {
            rtype,
            offset: offset as usize,
            sym_idx: sym_idx as u32,
            addend,
        });
    }
    Some(entries)
}

pub(crate) fn parse_linking_data_objects(
    bytes: &[u8],
    segs: &[ActiveDataSeg<'_>],
) -> Option<LinkingDataSymbols> {
    let (version, mut pos) = read_leb_u64(bytes, 0)?;
    if version != 2 {
        return None;
    }
    let seg_bases: HashMap<usize, u32> = segs.iter().map(|s| (s.seg_idx, s.mem_base)).collect();
    let mut intervals: Vec<(u32, u32)> = Vec::new();
    let mut sym_starts: Vec<(u32, u32)> = Vec::new();
    let mut sym_addrs: HashMap<u32, u32> = HashMap::new();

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
            for sym_idx in 0..count {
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
                            if let Some(&base) = seg_bases.get(&(seg_idx as usize)) {
                                let start = base.saturating_add(off as u32);
                                sym_addrs.insert(sym_idx as u32, start);
                                if sz > 0 {
                                    let end = start.saturating_add(sz as u32);
                                    intervals.push((start, end));
                                    sym_starts.push((sym_idx as u32, start));
                                }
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

    let objects = merge_intervals_into_objects(intervals);
    let mut sym_to_obj = HashMap::with_capacity(sym_starts.len());
    for (sym_idx, start) in sym_starts {
        if let Some(obj_id) = lookup_data_obj(&objects, start) {
            sym_to_obj.insert(sym_idx, obj_id);
        }
    }
    Some(LinkingDataSymbols {
        objects,
        sym_to_obj,
        sym_addrs,
    })
}

pub(crate) fn build_synthetic_data_objects(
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
