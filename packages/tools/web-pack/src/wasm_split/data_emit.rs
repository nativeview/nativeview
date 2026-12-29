//! Active `DataSection` partitioning helpers for Primary and Secondary split WASM modules.

use std::borrow::Cow;
use std::collections::BTreeMap;

use wasm_encoder::reencode::{Reencode, utils as reencode_utils};
use wasm_encoder::{ConstExpr, DataSection, ElementSection, Elements, ExportKind, ExportSection, RefType};
use wasmparser::{Data, DataKind, ElementItems, ElementKind, ExternalKind};

use super::plan::SplitPlan;
use super::ops;
use super::parse::ParsedModule;
use super::SplitError;

/// One segment emitted into Primary's `DataSection` after carving out chunk-exclusive intervals.
pub(crate) enum PrimaryDataSeg<'a> {
    /// Original untouched data segment reencoded verbatim.
    Verbatim(Data<'a>),
    /// Carved active memory-0 sub-segment at its original linear-memory address.
    ActiveSlice { addr: u32, bytes: &'a [u8] },
}

/// Computes Primary's `DataSection` segments after subtracting sorted non-overlapping `partitioned`
/// `[start, end)` linear-memory intervals.
pub(crate) fn build_primary_data_segments<'a>(
    module: &ParsedModule<'a>,
    partitioned: &[(u32, u32)],
) -> Result<Vec<PrimaryDataSeg<'a>>, SplitError> {
    if partitioned.is_empty() {
        return Ok(module
            .datas
            .iter()
            .cloned()
            .map(PrimaryDataSeg::Verbatim)
            .collect());
    }

    let mut out = Vec::with_capacity(module.datas.len());
    for datum in &module.datas {
        let DataKind::Active {
            memory_index: 0,
            offset_expr,
        } = &datum.kind
        else {
            out.push(PrimaryDataSeg::Verbatim(datum.clone()));
            continue;
        };
        let Some(seg_start) = ops::eval_const_i32(offset_expr)? else {
            out.push(PrimaryDataSeg::Verbatim(datum.clone()));
            continue;
        };
        let seg_len = datum.data.len() as u32;
        let seg_end = seg_start.saturating_add(seg_len);

        // Find first partitioned range whose end exceeds `seg_start`.
        let first = partitioned.partition_point(|&(_, end)| end <= seg_start);
        if first >= partitioned.len() || partitioned[first].0 >= seg_end {
            out.push(PrimaryDataSeg::Verbatim(datum.clone()));
            continue;
        }

        let mut cursor = seg_start;
        for &(cut_start, cut_end) in &partitioned[first..] {
            if cut_start >= seg_end {
                break;
            }
            let clamped_start = cut_start.max(seg_start);
            let clamped_end = cut_end.min(seg_end);
            if clamped_start > cursor {
                let lo = (cursor - seg_start) as usize;
                let hi = (clamped_start - seg_start) as usize;
                out.push(PrimaryDataSeg::ActiveSlice {
                    addr: cursor,
                    bytes: &datum.data[lo..hi],
                });
            }
            cursor = cursor.max(clamped_end);
        }
        if cursor < seg_end {
            let lo = (cursor - seg_start) as usize;
            out.push(PrimaryDataSeg::ActiveSlice {
                addr: cursor,
                bytes: &datum.data[lo..],
            });
        }
    }
    Ok(out)
}

/// Encodes `segments` into a WASM `DataSection`.
pub(crate) fn encode_primary_data_section<R: Reencode<Error = std::convert::Infallible>>(
    reenc: &mut R,
    segments: &[PrimaryDataSeg<'_>],
) -> Result<DataSection, SplitError> {
    let mut datas = DataSection::new();
    for seg in segments {
        match seg {
            PrimaryDataSeg::Verbatim(datum) => {
                reenc
                    .parse_data(&mut datas, datum.clone())
                    .map_err(|e| SplitError::Encode(format!("primary data section: {e}")))?;
            }
            PrimaryDataSeg::ActiveSlice { addr, bytes } => {
                datas.active(0, &ConstExpr::i32_const(*addr as i32), bytes.iter().copied());
            }
        }
    }
    Ok(datas)
}

/// Carved secondary active memory-0 `(addr, bytes)` slices and their total byte count.
pub(crate) type SecondaryDataSegments<'a> = (Vec<(u32, &'a [u8])>, usize);

/// Extracts and merges contiguous active memory-0 byte slices for a secondary chunk's
/// `exclusive_ranges` (`[start, end)`), returning `(segments, total_bytes)`.
pub(crate) fn build_secondary_data_segments<'a>(
    module: &ParsedModule<'a>,
    exclusive_ranges: &[(u32, u32)],
) -> Result<SecondaryDataSegments<'a>, SplitError> {
    if exclusive_ranges.is_empty() {
        return Ok((Vec::new(), 0));
    }

    let mut out: Vec<(u32, &'a [u8])> = Vec::new();
    let mut total_bytes = 0usize;

    for datum in &module.datas {
        let DataKind::Active {
            memory_index: 0,
            offset_expr,
        } = &datum.kind
        else {
            continue;
        };
        let Some(seg_start) = ops::eval_const_i32(offset_expr)? else {
            continue;
        };
        let seg_end = seg_start.saturating_add(datum.data.len() as u32);
        let first = exclusive_ranges.partition_point(|&(_, end)| end <= seg_start);
        for &(r_start, r_end) in &exclusive_ranges[first..] {
            if r_start >= seg_end {
                break;
            }
            let lo_addr = r_start.max(seg_start);
            let hi_addr = r_end.min(seg_end);
            if lo_addr < hi_addr {
                let lo = (lo_addr - seg_start) as usize;
                let hi = (hi_addr - seg_start) as usize;
                let slice = &datum.data[lo..hi];
                total_bytes += slice.len();
                out.push((lo_addr, slice));
            }
        }
    }

    Ok((out, total_bytes))
}

pub(crate) fn emit_primary_elements<R: Reencode<Error = std::convert::Infallible>>(
    module: &ParsedModule<'_>,
    plan: &SplitPlan,
    reenc: &mut R,
) -> Result<ElementSection, SplitError> {
    let mut elements = ElementSection::new();
    for (elem_idx, elem) in module.elements.iter().enumerate() {
        let can_partition = !plan.partitioned_table_slots.is_empty()
            && plan.partitioned_elem_indices.contains(&elem_idx);
        let active_base = match &elem.kind {
            ElementKind::Active {
                table_index,
                offset_expr,
            } if can_partition => ops::eval_const_i32(offset_expr)?.map(|b| (*table_index, b)),
            _ => None,
        };
        let Some((table_index, base)) = active_base else {
            reenc
                .parse_element(&mut elements, elem.clone())
                .map_err(|e| SplitError::Encode(format!("primary element section: {e}")))?;
            continue;
        };
        let tbl_idx_opt = table_index.filter(|&t| t != 0);
        match &elem.items {
            ElementItems::Functions(reader) => {
                let mut run_start = 0u32;
                let mut run_funcs: Vec<u32> = Vec::new();
                for (i, func_res) in reader.clone().into_iter().enumerate() {
                    let orig_fn = func_res.map_err(|e| SplitError::Parse(e.to_string()))?;
                    let slot = base + i as u32;
                    if plan.partitioned_table_slots.contains(&slot) {
                        flush_func_elem_run(&mut elements, tbl_idx_opt, run_start, &mut run_funcs);
                    } else {
                        if run_funcs.is_empty() {
                            run_start = slot;
                        }
                        run_funcs.push(reenc.function_index(orig_fn));
                    }
                }
                flush_func_elem_run(&mut elements, tbl_idx_opt, run_start, &mut run_funcs);
            }
            ElementItems::Expressions(ref_ty, reader) => {
                let enc_ref_ty = reencode_utils::ref_type(reenc, *ref_ty)
                    .map_err(|e| SplitError::Encode(format!("primary element ref type: {e}")))?;
                let mut run_start = 0u32;
                let mut run_exprs: Vec<ConstExpr> = Vec::new();
                for (i, expr_res) in reader.clone().into_iter().enumerate() {
                    let expr = expr_res.map_err(|e| SplitError::Parse(e.to_string()))?;
                    let slot = base + i as u32;
                    if plan.partitioned_table_slots.contains(&slot) {
                        flush_expr_elem_run(&mut elements, tbl_idx_opt, enc_ref_ty, run_start, &mut run_exprs);
                    } else {
                        if run_exprs.is_empty() {
                            run_start = slot;
                        }
                        let enc = reenc.const_expr(expr).map_err(|e| {
                            SplitError::Encode(format!("primary element const expr: {e}"))
                        })?;
                        run_exprs.push(enc);
                    }
                }
                flush_expr_elem_run(&mut elements, tbl_idx_opt, enc_ref_ty, run_start, &mut run_exprs);
            }
        }
    }
    Ok(elements)
}

fn flush_func_elem_run(
    elements: &mut ElementSection,
    table_idx: Option<u32>,
    run_start: u32,
    run_funcs: &mut Vec<u32>,
) {
    if !run_funcs.is_empty() {
        elements.active(
            table_idx,
            &ConstExpr::i32_const(run_start as i32),
            Elements::Functions(Cow::Borrowed(run_funcs)),
        );
        run_funcs.clear();
    }
}

fn flush_expr_elem_run(
    elements: &mut ElementSection,
    table_idx: Option<u32>,
    ref_ty: RefType,
    run_start: u32,
    run_exprs: &mut Vec<ConstExpr>,
) {
    if !run_exprs.is_empty() {
        elements.active(
            table_idx,
            &ConstExpr::i32_const(run_start as i32),
            Elements::Expressions(ref_ty, Cow::Borrowed(run_exprs)),
        );
        run_exprs.clear();
    }
}

pub(crate) fn ensure_primary_export(
    exports: &mut ExportSection,
    existing: &mut BTreeMap<String, (ExternalKind, u32)>,
    name: &str,
    kind: ExternalKind,
    index: u32,
) -> Result<(), SplitError> {
    if let Some(&(existing_kind, existing_idx)) = existing.get(name) {
        if existing_kind == kind && existing_idx == index {
            return Ok(());
        }
        return Err(SplitError::Unsupported(format!(
            "export name '{name}' already exported as {existing_kind:?}({existing_idx}), conflicts with {kind:?}({index})"
        )));
    }
    let enc_kind = match kind {
        ExternalKind::Func => ExportKind::Func,
        ExternalKind::Table => ExportKind::Table,
        ExternalKind::Memory => ExportKind::Memory,
        ExternalKind::Global => ExportKind::Global,
        ExternalKind::Tag => ExportKind::Tag,
    };
    exports.export(name, enc_kind, index);
    existing.insert(name.to_owned(), (kind, index));
    Ok(())
}
