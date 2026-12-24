//! Instruction and constant-expression scanning helpers shared by `graph.rs`, `table_slots.rs`, and
//! `emit.rs`.

use wasmparser::{ConstExpr, FunctionBody, MemArg, Operator};

use super::SplitError;

/// Per-function static call/global/memory summary used by call-graph partitioning.
#[derive(Default)]
pub(crate) struct FuncSummary {
    pub called_funcs: Vec<u32>,
    pub used_globals: Vec<u32>,
    pub uses_memory: bool,
    pub uses_data_segment_ops: bool,
    pub must_stay_primary: bool,
}

/// Evaluates an `i32.const <val>; end` constant expression, returning `Some(val as u32)` when
/// non-negative.
pub(crate) fn eval_const_i32(expr: &ConstExpr<'_>) -> Result<Option<u32>, SplitError> {
    let mut reader = expr.get_operators_reader();
    let first = reader.read().map_err(|e| SplitError::Parse(e.to_string()))?;
    let second = reader.read().map_err(|e| SplitError::Parse(e.to_string()))?;
    if !reader.eof() {
        return Ok(None);
    }
    match (first, second) {
        (Operator::I32Const { value }, Operator::End) if value >= 0 => Ok(Some(value as u32)),
        _ => Ok(None),
    }
}

/// Decodes an unsigned LEB128 `u64` starting at `pos`, returning `(value, next_pos)`.
pub(crate) fn read_leb_u64(bytes: &[u8], mut pos: usize) -> Option<(u64, usize)> {
    let mut result = 0u64;
    let mut shift = 0u32;
    loop {
        let byte = *bytes.get(pos)?;
        pos += 1;
        result |= u64::from(byte & 0x7f).checked_shl(shift)?;
        if byte & 0x80 == 0 {
            return Some((result, pos));
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
}

/// Decodes a signed LEB128 `i64` starting at `pos`, returning `(value, next_pos)`.
pub(crate) fn read_leb_i64(bytes: &[u8], mut pos: usize) -> Option<(i64, usize)> {
    let mut result = 0i64;
    let mut shift = 0u32;
    loop {
        let byte = *bytes.get(pos)?;
        pos += 1;
        result |= i64::from(byte & 0x7f).checked_shl(shift)?;
        shift += 7;
        if byte & 0x80 == 0 {
            if shift < 64 && (byte & 0x40) != 0 {
                result |= !0i64 << shift;
            }
            return Some((result, pos));
        }
        if shift >= 64 {
            return None;
        }
    }
}

/// Scans a defined function body for direct calls, global accesses, memory accesses, and
/// primary-only instructions.
pub(crate) fn scan_function_body(
    body: &FunctionBody<'_>,
    dispatch_table_idx: u32,
) -> Result<FuncSummary, SplitError> {
    let mut summary = FuncSummary::default();
    let mut reader = body
        .get_operators_reader()
        .map_err(|e| SplitError::Parse(e.to_string()))?;

    while !reader.eof() {
        let op = reader.read().map_err(|e| SplitError::Parse(e.to_string()))?;
        match op {
            Operator::Call { function_index } | Operator::ReturnCall { function_index } => {
                summary.called_funcs.push(function_index);
            }
            Operator::RefFunc { function_index } => {
                summary.called_funcs.push(function_index);
                summary.must_stay_primary = true;
            }
            Operator::GlobalGet { global_index } | Operator::GlobalSet { global_index } => {
                summary.used_globals.push(global_index);
            }
            Operator::CallIndirect { table_index, .. }
            | Operator::ReturnCallIndirect { table_index, .. } => {
                if table_index != dispatch_table_idx {
                    summary.must_stay_primary = true;
                }
            }
            Operator::TableGet { table }
            | Operator::TableSet { table }
            | Operator::TableSize { table }
            | Operator::TableGrow { table }
            | Operator::TableFill { table } => {
                if table != dispatch_table_idx {
                    summary.must_stay_primary = true;
                }
            }
            Operator::TableCopy {
                dst_table,
                src_table,
            } => {
                if dst_table != dispatch_table_idx || src_table != dispatch_table_idx {
                    summary.must_stay_primary = true;
                }
            }
            Operator::MemoryInit { .. } | Operator::DataDrop { .. } => {
                summary.uses_data_segment_ops = true;
                summary.must_stay_primary = true;
            }
            Operator::TableInit { .. }
            | Operator::ElemDrop { .. }
            | Operator::Throw { .. }
            | Operator::Try { .. }
            | Operator::TryTable { .. }
            | Operator::Catch { .. } => {
                summary.must_stay_primary = true;
            }
            Operator::MemorySize { mem }
            | Operator::MemoryGrow { mem }
            | Operator::MemoryFill { mem } => {
                summary.uses_memory = true;
                if mem != 0 {
                    summary.must_stay_primary = true;
                }
            }
            Operator::MemoryCopy { dst_mem, src_mem } => {
                summary.uses_memory = true;
                if dst_mem != 0 || src_mem != 0 {
                    summary.must_stay_primary = true;
                }
            }
            other => {
                if let Some(memarg) = operator_memarg(&other) {
                    summary.uses_memory = true;
                    if memarg.memory != 0 {
                        summary.must_stay_primary = true;
                    }
                }
            }
        }
    }

    Ok(summary)
}

/// Extracts the `MemArg` of any WebAssembly memory load/store/SIMD/atomic operator.
pub(crate) fn operator_memarg<'a>(op: &'a Operator<'a>) -> Option<&'a MemArg> {
    match op {
        Operator::I32Load { memarg }
        | Operator::I64Load { memarg }
        | Operator::F32Load { memarg }
        | Operator::F64Load { memarg }
        | Operator::I32Load8S { memarg }
        | Operator::I32Load8U { memarg }
        | Operator::I32Load16S { memarg }
        | Operator::I32Load16U { memarg }
        | Operator::I64Load8S { memarg }
        | Operator::I64Load8U { memarg }
        | Operator::I64Load16S { memarg }
        | Operator::I64Load16U { memarg }
        | Operator::I64Load32S { memarg }
        | Operator::I64Load32U { memarg }
        | Operator::I32Store { memarg }
        | Operator::I64Store { memarg }
        | Operator::F32Store { memarg }
        | Operator::F64Store { memarg }
        | Operator::I32Store8 { memarg }
        | Operator::I32Store16 { memarg }
        | Operator::I64Store8 { memarg }
        | Operator::I64Store16 { memarg }
        | Operator::I64Store32 { memarg }
        | Operator::V128Load { memarg }
        | Operator::V128Load8x8S { memarg }
        | Operator::V128Load8x8U { memarg }
        | Operator::V128Load16x4S { memarg }
        | Operator::V128Load16x4U { memarg }
        | Operator::V128Load32x2S { memarg }
        | Operator::V128Load32x2U { memarg }
        | Operator::V128Load8Splat { memarg }
        | Operator::V128Load16Splat { memarg }
        | Operator::V128Load32Splat { memarg }
        | Operator::V128Load64Splat { memarg }
        | Operator::V128Load32Zero { memarg }
        | Operator::V128Load64Zero { memarg }
        | Operator::V128Store { memarg }
        | Operator::V128Load8Lane { memarg, .. }
        | Operator::V128Load16Lane { memarg, .. }
        | Operator::V128Load32Lane { memarg, .. }
        | Operator::V128Load64Lane { memarg, .. }
        | Operator::V128Store8Lane { memarg, .. }
        | Operator::V128Store16Lane { memarg, .. }
        | Operator::V128Store32Lane { memarg, .. }
        | Operator::V128Store64Lane { memarg, .. }
        | Operator::MemoryAtomicNotify { memarg }
        | Operator::MemoryAtomicWait32 { memarg }
        | Operator::MemoryAtomicWait64 { memarg }
        | Operator::I32AtomicLoad { memarg }
        | Operator::I64AtomicLoad { memarg }
        | Operator::I32AtomicLoad8U { memarg }
        | Operator::I32AtomicLoad16U { memarg }
        | Operator::I64AtomicLoad8U { memarg }
        | Operator::I64AtomicLoad16U { memarg }
        | Operator::I64AtomicLoad32U { memarg }
        | Operator::I32AtomicStore { memarg }
        | Operator::I64AtomicStore { memarg }
        | Operator::I32AtomicStore8 { memarg }
        | Operator::I32AtomicStore16 { memarg }
        | Operator::I64AtomicStore8 { memarg }
        | Operator::I64AtomicStore16 { memarg }
        | Operator::I64AtomicStore32 { memarg }
        | Operator::I32AtomicRmwAdd { memarg }
        | Operator::I64AtomicRmwAdd { memarg }
        | Operator::I32AtomicRmw8AddU { memarg }
        | Operator::I32AtomicRmw16AddU { memarg }
        | Operator::I64AtomicRmw8AddU { memarg }
        | Operator::I64AtomicRmw16AddU { memarg }
        | Operator::I64AtomicRmw32AddU { memarg }
        | Operator::I32AtomicRmwSub { memarg }
        | Operator::I64AtomicRmwSub { memarg }
        | Operator::I32AtomicRmw8SubU { memarg }
        | Operator::I32AtomicRmw16SubU { memarg }
        | Operator::I64AtomicRmw8SubU { memarg }
        | Operator::I64AtomicRmw16SubU { memarg }
        | Operator::I64AtomicRmw32SubU { memarg }
        | Operator::I32AtomicRmwAnd { memarg }
        | Operator::I64AtomicRmwAnd { memarg }
        | Operator::I32AtomicRmw8AndU { memarg }
        | Operator::I32AtomicRmw16AndU { memarg }
        | Operator::I64AtomicRmw8AndU { memarg }
        | Operator::I64AtomicRmw16AndU { memarg }
        | Operator::I64AtomicRmw32AndU { memarg }
        | Operator::I32AtomicRmwOr { memarg }
        | Operator::I64AtomicRmwOr { memarg }
        | Operator::I32AtomicRmw8OrU { memarg }
        | Operator::I32AtomicRmw16OrU { memarg }
        | Operator::I64AtomicRmw8OrU { memarg }
        | Operator::I64AtomicRmw16OrU { memarg }
        | Operator::I64AtomicRmw32OrU { memarg }
        | Operator::I32AtomicRmwXor { memarg }
        | Operator::I64AtomicRmwXor { memarg }
        | Operator::I32AtomicRmw8XorU { memarg }
        | Operator::I32AtomicRmw16XorU { memarg }
        | Operator::I64AtomicRmw8XorU { memarg }
        | Operator::I64AtomicRmw16XorU { memarg }
        | Operator::I64AtomicRmw32XorU { memarg }
        | Operator::I32AtomicRmwXchg { memarg }
        | Operator::I64AtomicRmwXchg { memarg }
        | Operator::I32AtomicRmw8XchgU { memarg }
        | Operator::I32AtomicRmw16XchgU { memarg }
        | Operator::I64AtomicRmw8XchgU { memarg }
        | Operator::I64AtomicRmw16XchgU { memarg }
        | Operator::I64AtomicRmw32XchgU { memarg }
        | Operator::I32AtomicRmwCmpxchg { memarg }
        | Operator::I64AtomicRmwCmpxchg { memarg }
        | Operator::I32AtomicRmw8CmpxchgU { memarg }
        | Operator::I32AtomicRmw16CmpxchgU { memarg }
        | Operator::I64AtomicRmw8CmpxchgU { memarg }
        | Operator::I64AtomicRmw16CmpxchgU { memarg }
        | Operator::I64AtomicRmw32CmpxchgU { memarg } => Some(memarg),
        _ => None,
    }
}
