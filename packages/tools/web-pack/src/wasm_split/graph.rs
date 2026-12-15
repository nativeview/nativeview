//! Exclusive call-graph partitioning and shared table/memory/symbol planning.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use wasmparser::{ElementItems, ExternalKind, Operator, RefType};

use super::parse::ParsedModule;
use super::{SPLIT_SYMBOL_PREFIX, SPLIT_TABLE_EXPORT, SplitError};

/// How the shared indirect function table (`__indirect_function_table`) is provisioned in Primary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IndirectTablePlan {
    /// Grow an existing defined `funcref` table in Primary by `num_chunks` slots.
    GrowExisting {
        table_idx: u32,
        def_idx: usize,
        slot_base: u32,
        new_min: u64,
        new_max: Option<u64>,
    },
    /// Append a brand-new defined `funcref` table to Primary dedicated to split dispatch.
    CreateNew {
        table_idx: u32,
        slot_base: u32,
        min: u64,
        max: Option<u64>,
    },
}

impl IndirectTablePlan {
    pub(crate) fn table_idx(&self) -> u32 {
        match self {
            Self::GrowExisting { table_idx, .. } | Self::CreateNew { table_idx, .. } => *table_idx,
        }
    }

    pub(crate) fn slot_base(&self) -> u32 {
        match self {
            Self::GrowExisting { slot_base, .. } | Self::CreateNew { slot_base, .. } => *slot_base,
        }
    }

    pub(crate) fn table_limits(&self) -> (u64, Option<u64>) {
        match self {
            Self::GrowExisting {
                new_min, new_max, ..
            } => (*new_min, *new_max),
            Self::CreateNew { min, max, .. } => (*min, *max),
        }
    }
}

/// Emission plan for a single lazy secondary chunk.
#[derive(Debug, Clone)]
pub(crate) struct ChunkPlan {
    pub chunk_id: String,
    pub split_root_orig_func: u32,
    pub table_slot: u32,
    /// Original global function indices of all defined functions in this chunk (`[split_root, ...]`).
    pub exclusive_orig_funcs: Vec<u32>,
    /// Sorted unique original global function indices of Primary functions referenced by this chunk.
    pub imported_primary_funcs: Vec<u32>,
    /// Sorted unique original global indices referenced by this chunk.
    pub imported_primary_globals: Vec<u32>,
    /// Whether any function in this chunk accesses linear memory 0.
    pub uses_memory: bool,
}

/// Complete partitioning plan for Primary + all Secondary chunks.
#[derive(Debug, Clone)]
pub(crate) struct SplitPlan {
    pub indirect_table: IndirectTablePlan,
    /// Original defined function indices (0..num_defined) kept in Primary (in original order).
    /// Includes all non-exclusive functions AND all split-root trampolines.
    pub primary_kept_def_indices: Vec<usize>,
    /// Maps original global function index -> new Primary global function index.
    pub orig_to_primary_func: HashMap<u32, u32>,
    /// Maps split-root original global function index -> assigned dispatch table slot.
    pub split_root_slots: HashMap<u32, u32>,
    /// Per-chunk plans in deterministic `chunk_id` order.
    pub chunks: Vec<ChunkPlan>,
    /// New Primary global function indices that must be exported as `__nv_sp_fn_<idx>`.
    pub primary_extra_fn_exports: BTreeSet<u32>,
    /// Primary global indices that must be exported as `__nv_sp_g_<idx>`.
    pub primary_extra_global_exports: BTreeSet<u32>,
}

#[derive(Default)]
struct FuncSummary {
    called_funcs: Vec<u32>,
    used_globals: Vec<u32>,
    uses_memory: bool,
    must_stay_primary: bool,
}

pub(crate) fn partition_call_graph(module: &ParsedModule<'_>) -> Result<SplitPlan, SplitError> {
    let num_imp_funcs = module.num_imported_funcs();
    let num_def_funcs = module.defined_func_types.len();
    let num_chunks = module.split_roots.len() as u32;

    let indirect_table = plan_indirect_table(module, num_chunks);
    let dispatch_table_idx = indirect_table.table_idx();

    // 1. Scan every defined function body for calls, globals, memory, and primary-only ops.
    let mut summaries = Vec::with_capacity(num_def_funcs);
    for body in &module.code_bodies {
        summaries.push(scan_function_body(body, dispatch_table_idx)?);
    }

    let split_root_set: HashSet<u32> = module
        .split_roots
        .iter()
        .map(|r| r.orig_func_idx)
        .collect();

    // 2. Collect Primary roots (everything reachable without invoking a split root's real body).
    let mut primary_roots: Vec<u32> = Vec::new();
    for exp in &module.exports {
        if exp.kind == ExternalKind::Func && !exp.name.starts_with(SPLIT_SYMBOL_PREFIX) {
            primary_roots.push(exp.index);
        }
    }
    if let Some(start_fn) = module.start {
        primary_roots.push(start_fn);
    }
    for elem in &module.elements {
        collect_element_funcs(elem, &mut primary_roots)?;
    }
    for global in &module.globals {
        collect_const_expr_funcs(&global.init_expr, &mut primary_roots)?;
    }
    for (def_idx, summary) in summaries.iter().enumerate() {
        if summary.must_stay_primary {
            primary_roots.push(num_imp_funcs + def_idx as u32);
        }
    }

    for root in &module.split_roots {
        let def_idx = (root.orig_func_idx - num_imp_funcs) as usize;
        if summaries[def_idx].must_stay_primary {
            return Err(SplitError::Unsupported(format!(
                "split root '{}' contains a primary-only WASM instruction (non-dispatch table, RefFunc, bulk-memory, or exception)",
                root.export_name
            )));
        }
    }

    // 3. BFS reachability from Primary roots (stopping at split roots, since Primary calls their
    //    trampolines rather than their real implementations).
    let primary_reachable = bfs_reachable(
        &primary_roots,
        num_imp_funcs,
        &summaries,
        |f| split_root_set.contains(&f),
    );

    // 4. BFS reachability from each split root (expanding its own body, stopping at OTHER split
    //    roots so cross-chunk calls go through Primary trampolines).
    let mut chunk_reachables: Vec<HashSet<u32>> = Vec::with_capacity(module.split_roots.len());
    for root in &module.split_roots {
        let stop_at_other_root = |f: u32| f != root.orig_func_idx && split_root_set.contains(&f);
        let reached = bfs_reachable(
            &[root.orig_func_idx],
            num_imp_funcs,
            &summaries,
            stop_at_other_root,
        );
        chunk_reachables.push(reached);
    }

    // 5. Partition defined functions: a non-root function belongs exclusively to chunk `i` iff it
    //    is NOT in `primary_reachable` and is in `chunk_reachables[i]` for EXACTLY ONE `i`.
    let mut exclusive_owner: Vec<Option<usize>> = vec![None; num_def_funcs];
    for def_idx in 0..num_def_funcs {
        let orig_func = num_imp_funcs + def_idx as u32;
        if split_root_set.contains(&orig_func) {
            continue;
        }
        if primary_reachable.contains(&orig_func) {
            continue;
        }
        let mut owner: Option<usize> = None;
        let mut shared = false;
        for (chunk_idx, reached) in chunk_reachables.iter().enumerate() {
            if reached.contains(&orig_func) {
                if owner.is_some() {
                    shared = true;
                    break;
                }
                owner = Some(chunk_idx);
            }
        }
        if !shared {
            exclusive_owner[def_idx] = owner;
        }
    }

    // 6. Build Primary kept-function list & index map (imports stay 0..num_imp_funcs; kept defined
    //    functions include all non-exclusive functions AND all split-root trampolines).
    let mut primary_kept_def_indices = Vec::new();
    let mut orig_to_primary_func = HashMap::new();
    for imp_idx in 0..num_imp_funcs {
        orig_to_primary_func.insert(imp_idx, imp_idx);
    }
    let mut next_primary_func = num_imp_funcs;
    for (def_idx, owner) in exclusive_owner.iter().enumerate() {
        if owner.is_none() {
            let orig_func = num_imp_funcs + def_idx as u32;
            primary_kept_def_indices.push(def_idx);
            orig_to_primary_func.insert(orig_func, next_primary_func);
            next_primary_func += 1;
        }
    }

    // 7. Build per-chunk plans and collect Primary exports required by secondary chunks.
    let slot_base = indirect_table.slot_base();
    let mut split_root_slots = HashMap::new();
    let mut chunks = Vec::with_capacity(module.split_roots.len());
    let mut primary_extra_fn_exports = BTreeSet::new();
    let mut primary_extra_global_exports = BTreeSet::new();

    for (chunk_idx, root) in module.split_roots.iter().enumerate() {
        let table_slot = slot_base + chunk_idx as u32;
        split_root_slots.insert(root.orig_func_idx, table_slot);

        let mut exclusive_orig_funcs = vec![root.orig_func_idx];
        for (def_idx, owner) in exclusive_owner.iter().enumerate() {
            if *owner == Some(chunk_idx) {
                exclusive_orig_funcs.push(num_imp_funcs + def_idx as u32);
            }
        }
        let exclusive_set: HashSet<u32> = exclusive_orig_funcs.iter().copied().collect();

        let mut imported_fn_set = BTreeSet::new();
        let mut imported_global_set = BTreeSet::new();
        let mut uses_memory = false;

        for &orig_func in &exclusive_orig_funcs {
            let def_idx = (orig_func - num_imp_funcs) as usize;
            let summary = &summaries[def_idx];
            if summary.uses_memory {
                uses_memory = true;
            }
            for &callee in &summary.called_funcs {
                if !exclusive_set.contains(&callee) {
                    let &primary_idx = orig_to_primary_func.get(&callee).ok_or_else(|| {
                        SplitError::Encode(format!(
                            "internal error: chunk '{}' calls function {callee} missing from Primary",
                            root.chunk_id
                        ))
                    })?;
                    imported_fn_set.insert(callee);
                    primary_extra_fn_exports.insert(primary_idx);
                }
            }
            for &g in &summary.used_globals {
                imported_global_set.insert(g);
                primary_extra_global_exports.insert(g);
            }
        }

        if uses_memory && module.memory0_type().is_none() {
            return Err(SplitError::Parse(format!(
                "chunk '{}' uses linear memory but module defines no memory 0",
                root.chunk_id
            )));
        }

        chunks.push(ChunkPlan {
            chunk_id: root.chunk_id.clone(),
            split_root_orig_func: root.orig_func_idx,
            table_slot,
            exclusive_orig_funcs,
            imported_primary_funcs: imported_fn_set.into_iter().collect(),
            imported_primary_globals: imported_global_set.into_iter().collect(),
            uses_memory,
        });
    }

    Ok(SplitPlan {
        indirect_table,
        primary_kept_def_indices,
        orig_to_primary_func,
        split_root_slots,
        chunks,
        primary_extra_fn_exports,
        primary_extra_global_exports,
    })
}

fn plan_indirect_table(module: &ParsedModule<'_>, num_chunks: u32) -> IndirectTablePlan {
    let num_imp_tables = module.num_imported_tables();

    // Priority 1: existing defined funcref table exported as `__indirect_function_table`.
    for exp in &module.exports {
        if exp.kind == ExternalKind::Table
            && exp.name == SPLIT_TABLE_EXPORT
            && exp.index >= num_imp_tables
        {
            let def_idx = (exp.index - num_imp_tables) as usize;
            let ty = module.tables[def_idx].ty;
            if !ty.table64 && ty.element_type == RefType::FUNCREF {
                let slot_base = ty.initial as u32;
                let new_min = ty.initial + u64::from(num_chunks);
                let new_max = ty.maximum.map(|m| m.max(new_min));
                return IndirectTablePlan::GrowExisting {
                    table_idx: exp.index,
                    def_idx,
                    slot_base,
                    new_min,
                    new_max,
                };
            }
        }
    }

    // Priority 2: any existing defined 32-bit funcref table (standard LLVM/Rust table 0).
    for (def_idx, table) in module.tables.iter().enumerate() {
        let ty = table.ty;
        if !ty.table64 && ty.element_type == RefType::FUNCREF {
            let table_idx = num_imp_tables + def_idx as u32;
            let slot_base = ty.initial as u32;
            let new_min = ty.initial + u64::from(num_chunks);
            let new_max = ty.maximum.map(|m| m.max(new_min));
            return IndirectTablePlan::GrowExisting {
                table_idx,
                def_idx,
                slot_base,
                new_min,
                new_max,
            };
        }
    }

    // Priority 3: allocate a new defined funcref table dedicated to split dispatch.
    let table_idx = num_imp_tables + module.tables.len() as u32;
    IndirectTablePlan::CreateNew {
        table_idx,
        slot_base: 0,
        min: u64::from(num_chunks),
        max: Some(u64::from(num_chunks)),
    }
}

fn bfs_reachable(
    roots: &[u32],
    num_imp_funcs: u32,
    summaries: &[FuncSummary],
    mut stop_before_expand: impl FnMut(u32) -> bool,
) -> HashSet<u32> {
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    for &r in roots {
        if r >= num_imp_funcs && !stop_before_expand(r) && visited.insert(r) {
            queue.push_back(r);
        }
    }
    while let Some(curr) = queue.pop_front() {
        let def_idx = (curr - num_imp_funcs) as usize;
        let Some(summary) = summaries.get(def_idx) else {
            continue;
        };
        for &callee in &summary.called_funcs {
            if callee >= num_imp_funcs && !stop_before_expand(callee) && visited.insert(callee) {
                queue.push_back(callee);
            }
        }
    }
    visited
}

fn scan_function_body(
    body: &wasmparser::FunctionBody<'_>,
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
            Operator::MemoryInit { .. }
            | Operator::DataDrop { .. }
            | Operator::TableInit { .. }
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
                if let Some(mem) = operator_memarg_memory(&other) {
                    summary.uses_memory = true;
                    if mem != 0 {
                        summary.must_stay_primary = true;
                    }
                }
            }
        }
    }

    Ok(summary)
}

fn operator_memarg_memory(op: &Operator<'_>) -> Option<u32> {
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
        | Operator::I64AtomicRmw32CmpxchgU { memarg } => Some(memarg.memory),
        _ => None,
    }
}

fn collect_element_funcs(
    elem: &wasmparser::Element<'_>,
    out: &mut Vec<u32>,
) -> Result<(), SplitError> {
    match &elem.items {
        ElementItems::Functions(reader) => {
            for func_idx in reader.clone() {
                out.push(func_idx.map_err(|e| SplitError::Parse(e.to_string()))?);
            }
        }
        ElementItems::Expressions(_, reader) => {
            for expr in reader.clone() {
                let expr = expr.map_err(|e| SplitError::Parse(e.to_string()))?;
                collect_const_expr_funcs(&expr, out)?;
            }
        }
    }
    Ok(())
}

fn collect_const_expr_funcs(
    expr: &wasmparser::ConstExpr<'_>,
    out: &mut Vec<u32>,
) -> Result<(), SplitError> {
    let mut reader = expr.get_operators_reader();
    while !reader.eof() {
        let op = reader.read().map_err(|e| SplitError::Parse(e.to_string()))?;
        if let Operator::RefFunc { function_index } = op {
            out.push(function_index);
        }
    }
    Ok(())
}
