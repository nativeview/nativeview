//! Exclusive call-graph partitioning and shared table/memory/symbol planning.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use wasmparser::{ElementItems, ExternalKind, Operator, RefType};

use super::ops::{FuncSummary, scan_function_body};
use super::parse::ParsedModule;
use super::table_slots::{self, TableSlotAnalysis};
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
    /// Chunk-exclusive `elem[0]` table slots `(slot_idx, orig_func_idx)` sorted by `slot_idx`.
    pub exclusive_table_slots: Vec<(u32, u32)>,
    /// Chunk-exclusive linear memory 0 data intervals `[start, end)` sorted & merged.
    pub exclusive_data_ranges: Vec<(u32, u32)>,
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
    /// `elem[0]` table slots moved out of Primary into secondary chunks (left null in Primary).
    pub partitioned_table_slots: HashSet<u32>,
    /// Indices into `ParsedModule::elements` that are partitioned by `partitioned_table_slots`.
    pub partitioned_elem_indices: HashSet<usize>,
    /// Sorted, non-overlapping linear memory 0 `[start, end)` intervals moved out of Primary's
    /// `DataSection` into secondary chunks.
    pub partitioned_data_ranges: Vec<(u32, u32)>,
    /// Per-chunk plans in deterministic `chunk_id` order.
    pub chunks: Vec<ChunkPlan>,
    /// New Primary global function indices that must be exported as `__nv_sp_fn_<idx>`.
    pub primary_extra_fn_exports: BTreeSet<u32>,
    /// Primary global indices that must be exported as `__nv_sp_g_<idx>`.
    pub primary_extra_global_exports: BTreeSet<u32>,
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

    // 1b. Analyze indirect-table (`elem[0]`) slot and static `DataObject` reachability when
    //     relocation metadata is present.
    let allow_slot_partitioning = matches!(indirect_table, IndirectTablePlan::GrowExisting { .. });
    let slot_analysis =
        table_slots::analyze_table_slots(module, dispatch_table_idx, allow_slot_partitioning)?;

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
    for (elem_idx, elem) in module.elements.iter().enumerate() {
        if slot_analysis
            .as_ref()
            .is_some_and(|a| a.partitioned_elem_indices.contains(&elem_idx))
        {
            continue;
        }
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

    // 3. Joint BFS reachability from Primary roots (stopping at split roots, since Primary calls
    //    their trampolines rather than their real implementations).
    let mut primary_state = ReachState::default();
    if let Some(ref analysis) = slot_analysis {
        let pinned_slots: Vec<u32> = analysis.pinned_primary_slots.iter().copied().collect();
        let pinned_objs: Vec<usize> = analysis.pinned_primary_data_objs.iter().copied().collect();
        expand_joint_reachable(
            &mut primary_state,
            &primary_roots,
            &pinned_slots,
            &pinned_objs,
            num_imp_funcs,
            &summaries,
            Some(analysis),
            |f| split_root_set.contains(&f),
        );
    } else {
        expand_joint_reachable(
            &mut primary_state,
            &primary_roots,
            &[],
            &[],
            num_imp_funcs,
            &summaries,
            None,
            |f| split_root_set.contains(&f),
        );
    }

    // 4. Joint BFS reachability from each split root (expanding its own body, stopping at OTHER
    //    split roots so cross-chunk calls go through Primary trampolines).
    let mut chunk_states: Vec<ReachState> = Vec::with_capacity(module.split_roots.len());
    for root in &module.split_roots {
        let mut state = ReachState::default();
        let stop_at_other_root = |f: u32| f != root.orig_func_idx && split_root_set.contains(&f);
        expand_joint_reachable(
            &mut state,
            &[root.orig_func_idx],
            &[],
            &[],
            num_imp_funcs,
            &summaries,
            slot_analysis.as_ref(),
            stop_at_other_root,
        );
        chunk_states.push(state);
    }

    // 4b. Joint fixed-point soundness closure for `elem[0]` slots and `DataObject`s: any slot or
    //     data object that is NOT exclusively owned by a single chunk (including shared or
    //     unreached items) stays in Primary, so its target functions, outgoing `reloc.DATA` refs,
    //     and transitive closure must also stay in Primary.
    let mut chunk_exclusive_slots: Vec<Vec<(u32, u32)>> = vec![Vec::new(); module.split_roots.len()];
    let mut partitioned_table_slots = HashSet::new();
    let partitioned_elem_indices = slot_analysis
        .as_ref()
        .map(|a| a.partitioned_elem_indices.clone())
        .unwrap_or_default();

    if let Some(ref analysis) = slot_analysis {
        loop {
            let mut newly_pinned_funcs = Vec::new();
            let mut newly_pinned_objs = Vec::new();
            for (&slot, &orig_func) in &analysis.slot_to_func {
                if primary_state.slots.contains(&slot) {
                    continue;
                }
                let unique_slot_owner = unique_owner_in(&chunk_states, |s| s.slots.contains(&slot));
                let func_ok = match unique_slot_owner {
                    Some(owner) => {
                        orig_func >= num_imp_funcs
                            && !split_root_set.contains(&orig_func)
                            && !primary_state.funcs.contains(&orig_func)
                            && unique_owner_in(&chunk_states, |s| s.funcs.contains(&orig_func))
                                == Some(owner)
                    }
                    None => false,
                };
                if !func_ok {
                    primary_state.slots.insert(slot);
                    if orig_func >= num_imp_funcs
                        && !split_root_set.contains(&orig_func)
                        && !primary_state.funcs.contains(&orig_func)
                    {
                        newly_pinned_funcs.push(orig_func);
                    }
                }
            }
            for obj_id in 0..analysis.data_objects.len() {
                if primary_state.objs.contains(&obj_id) {
                    continue;
                }
                if analysis.pinned_primary_data_objs.contains(&obj_id)
                    || unique_owner_in(&chunk_states, |s| s.objs.contains(&obj_id)).is_none()
                {
                    newly_pinned_objs.push(obj_id);
                }
            }
            if newly_pinned_funcs.is_empty() && newly_pinned_objs.is_empty() {
                break;
            }
            expand_joint_reachable(
                &mut primary_state,
                &newly_pinned_funcs,
                &[],
                &newly_pinned_objs,
                num_imp_funcs,
                &summaries,
                Some(analysis),
                |f| split_root_set.contains(&f),
            );
        }

        for (&slot, &orig_func) in &analysis.slot_to_func {
            if !primary_state.slots.contains(&slot)
                && let Some(owner) = unique_owner_in(&chunk_states, |s| s.slots.contains(&slot))
            {
                chunk_exclusive_slots[owner].push((slot, orig_func));
                partitioned_table_slots.insert(slot);
            }
        }
        for slots in &mut chunk_exclusive_slots {
            slots.sort_unstable_by_key(|&(slot, _)| slot);
        }
    }

    // 4c. Partition chunk-exclusive `DataObject` intervals out of Primary's `DataSection` into
    //     secondary chunks when full `linking` `SYMTAB_DATA` extents are available and no passive
    //     segments or bulk-memory `memory.init`/`data.drop` instructions exist.
    let mut chunk_exclusive_data: Vec<Vec<(u32, u32)>> = vec![Vec::new(); module.split_roots.len()];
    let mut partitioned_data_ranges: Vec<(u32, u32)> = Vec::new();
    let any_data_segment_ops = summaries.iter().any(|s| s.uses_data_segment_ops);
    if let Some(ref analysis) = slot_analysis
        && analysis.can_partition_data
        && !any_data_segment_ops
    {
        for (obj_id, obj) in analysis.data_objects.iter().enumerate() {
            if primary_state.objs.contains(&obj_id)
                || analysis.pinned_primary_data_objs.contains(&obj_id)
            {
                continue;
            }
            if let Some(owner) = unique_owner_in(&chunk_states, |s| s.objs.contains(&obj_id)) {
                chunk_exclusive_data[owner].push((obj.start, obj.end));
                partitioned_data_ranges.push((obj.start, obj.end));
            }
        }
        for ranges in &mut chunk_exclusive_data {
            merge_sorted_ranges(ranges);
        }
        merge_sorted_ranges(&mut partitioned_data_ranges);
    }

    // 5. Partition defined functions: a non-root function belongs exclusively to chunk `i` iff it
    //    is NOT in `primary_state.funcs` and is in `chunk_states[i].funcs` for EXACTLY ONE `i`.
    let mut exclusive_owner: Vec<Option<usize>> = vec![None; num_def_funcs];
    for (def_idx, owner) in exclusive_owner.iter_mut().enumerate() {
        let orig_func = num_imp_funcs + def_idx as u32;
        if split_root_set.contains(&orig_func) || primary_state.funcs.contains(&orig_func) {
            continue;
        }
        *owner = unique_owner_in(&chunk_states, |s| s.funcs.contains(&orig_func));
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

        let exclusive_data_ranges = std::mem::take(&mut chunk_exclusive_data[chunk_idx]);
        if !exclusive_data_ranges.is_empty() {
            uses_memory = true;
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
            exclusive_table_slots: std::mem::take(&mut chunk_exclusive_slots[chunk_idx]),
            exclusive_data_ranges,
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
        partitioned_table_slots,
        partitioned_elem_indices,
        partitioned_data_ranges,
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

#[derive(Default)]
struct ReachState {
    funcs: HashSet<u32>,
    objs: HashSet<usize>,
    slots: HashSet<u32>,
}

fn unique_owner_in<T>(items: &[T], pred: impl Fn(&T) -> bool) -> Option<usize> {
    let mut owner: Option<usize> = None;
    for (idx, item) in items.iter().enumerate() {
        if pred(item) {
            if owner.is_some() {
                return None;
            }
            owner = Some(idx);
        }
    }
    owner
}

#[allow(clippy::too_many_arguments)]
fn expand_joint_reachable(
    state: &mut ReachState,
    seed_funcs: &[u32],
    seed_slots: &[u32],
    seed_objs: &[usize],
    num_imp_funcs: u32,
    summaries: &[FuncSummary],
    analysis: Option<&TableSlotAnalysis>,
    mut stop_before_expand: impl FnMut(u32) -> bool,
) {
    let mut func_q = VecDeque::new();
    let mut obj_q = VecDeque::new();
    let mut slot_q = VecDeque::new();

    for &f in seed_funcs {
        if f >= num_imp_funcs && !stop_before_expand(f) && state.funcs.insert(f) {
            func_q.push_back(f);
        }
    }
    for &s in seed_slots {
        if state.slots.insert(s) {
            slot_q.push_back(s);
        }
    }
    for &o in seed_objs {
        if state.objs.insert(o) {
            obj_q.push_back(o);
        }
    }

    while !func_q.is_empty() || !obj_q.is_empty() || !slot_q.is_empty() {
        while let Some(curr) = func_q.pop_front() {
            let def_idx = (curr - num_imp_funcs) as usize;
            let Some(summary) = summaries.get(def_idx) else {
                continue;
            };
            for &callee in &summary.called_funcs {
                if callee >= num_imp_funcs
                    && !stop_before_expand(callee)
                    && state.funcs.insert(callee)
                {
                    func_q.push_back(callee);
                }
            }
            if let Some(a) = analysis {
                for &slot in &a.func_direct_slots[def_idx] {
                    if state.slots.insert(slot) {
                        slot_q.push_back(slot);
                    }
                }
                for &obj_id in &a.func_data_refs[def_idx] {
                    if state.objs.insert(obj_id) {
                        obj_q.push_back(obj_id);
                    }
                }
            }
        }
        while let Some(obj_id) = obj_q.pop_front() {
            let Some(a) = analysis else {
                break;
            };
            let obj = &a.data_objects[obj_id];
            for &slot in &obj.slots {
                if state.slots.insert(slot) {
                    slot_q.push_back(slot);
                }
            }
            for &next_obj in &obj.refs {
                if state.objs.insert(next_obj) {
                    obj_q.push_back(next_obj);
                }
            }
        }
        while let Some(slot) = slot_q.pop_front() {
            let Some(a) = analysis else {
                break;
            };
            if let Some(&target_fn) = a.slot_to_func.get(&slot)
                && target_fn >= num_imp_funcs
                && !stop_before_expand(target_fn)
                && state.funcs.insert(target_fn)
            {
                func_q.push_back(target_fn);
            }
        }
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

fn merge_sorted_ranges(ranges: &mut Vec<(u32, u32)>) {
    if ranges.len() <= 1 {
        return;
    }
    ranges.sort_unstable();
    let mut write = 0usize;
    for read in 1..ranges.len() {
        let (start, end) = ranges[read];
        if start <= ranges[write].1 {
            ranges[write].1 = ranges[write].1.max(end);
        } else {
            write += 1;
            ranges[write] = (start, end);
        }
    }
    ranges.truncate(write + 1);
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
