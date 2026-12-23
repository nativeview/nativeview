//! Exclusive + shared (`shared.wasm`) call-graph partitioning and symbol planning.

use std::collections::{BTreeSet, HashMap, HashSet};

use wasmparser::ExternalKind;

use super::graph_helpers::{
    ChunkOwnership, IndirectTablePlan, ReachState, chunk_ownership_in, collect_const_expr_funcs,
    collect_element_funcs, expand_joint_reachable, merge_sorted_ranges, plan_indirect_table,
};
use super::ops::scan_function_body;
use super::parse::ParsedModule;
use super::table_slots;
use super::{SPLIT_SYMBOL_PREFIX, SplitError};

pub(crate) use super::graph_helpers::IndirectTablePlan as IndirectTablePlanReexport;

/// Emission plan for the lazy common chunk (`shared.wasm`) holding items reachable from `>= 2`
/// lazy chunks and unreachable from Primary.
#[derive(Debug, Clone)]
pub(crate) struct SharedPlan {
    /// Original global function indices of all defined functions in `shared.wasm`.
    pub shared_orig_funcs: Vec<u32>,
    /// Shared `elem[0]` table slots `(slot_idx, orig_func_idx)` sorted by `slot_idx`.
    pub shared_table_slots: Vec<(u32, u32)>,
    /// Shared linear memory 0 data intervals `[start, end)` sorted & merged.
    pub shared_data_ranges: Vec<(u32, u32)>,
    /// Sorted unique original global function indices of Primary functions referenced by `shared`.
    pub imported_primary_funcs: Vec<u32>,
    /// Sorted unique original global indices referenced by `shared`.
    pub imported_primary_globals: Vec<u32>,
    /// Maps original global function index -> function index inside `shared.wasm`.
    pub orig_to_shared_func: HashMap<u32, u32>,
    /// Shared function indices (in `shared.wasm`'s index space) exported as `__nv_sp_sh_<idx>`.
    pub exported_shared_funcs: BTreeSet<u32>,
    /// Whether any function or data segment in `shared.wasm` accesses linear memory 0.
    pub uses_memory: bool,
}

impl SharedPlan {
    pub(crate) fn is_empty(&self) -> bool {
        self.shared_orig_funcs.is_empty()
            && self.shared_table_slots.is_empty()
            && self.shared_data_ranges.is_empty()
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
    /// Sorted unique original global function indices of `shared.wasm` functions referenced by this chunk.
    pub imported_shared_funcs: Vec<u32>,
    /// Sorted unique original global indices referenced by this chunk.
    pub imported_primary_globals: Vec<u32>,
    /// Whether any function or data segment in this chunk accesses linear memory 0.
    pub uses_memory: bool,
    /// Whether `shared.wasm` must be instantiated before this chunk runs.
    pub depends_on_shared: bool,
}

/// Complete partitioning plan for Primary + optional `shared.wasm` + all Secondary chunks.
#[derive(Debug, Clone)]
pub(crate) struct SplitPlan {
    pub indirect_table: IndirectTablePlan,
    /// Original defined function indices (0..num_defined) kept in Primary (in original order).
    /// Includes all Primary functions AND all split-root trampolines.
    pub primary_kept_def_indices: Vec<usize>,
    /// Maps original global function index -> new Primary global function index.
    pub orig_to_primary_func: HashMap<u32, u32>,
    /// Maps split-root original global function index -> assigned dispatch table slot.
    pub split_root_slots: HashMap<u32, u32>,
    /// `elem[0]` table slots moved out of Primary into `shared.wasm` or secondary chunks.
    pub partitioned_table_slots: HashSet<u32>,
    /// Indices into `ParsedModule::elements` that are partitioned by `partitioned_table_slots`.
    pub partitioned_elem_indices: HashSet<usize>,
    /// Sorted, non-overlapping linear memory 0 `[start, end)` intervals moved out of Primary's
    /// `DataSection` into `shared.wasm` or secondary chunks.
    pub partitioned_data_ranges: Vec<(u32, u32)>,
    /// Optional lazy common chunk plan (`None` when no items are shared exclusively by `>= 2` chunks).
    pub shared: Option<SharedPlan>,
    /// Per-chunk plans in deterministic `chunk_id` order.
    pub chunks: Vec<ChunkPlan>,
    /// New Primary global function indices that must be exported as `__nv_sp_fn_<idx>`.
    pub primary_extra_fn_exports: BTreeSet<u32>,
    /// Primary global indices that must be exported as `__nv_sp_g_<idx>`.
    pub primary_extra_global_exports: BTreeSet<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FuncPlacement {
    Primary,
    Exclusive(usize),
    Shared,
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

    // 3. Joint BFS reachability from Primary roots (stopping at split roots).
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

    // 4. Joint BFS reachability from each split root (stopping at OTHER split roots).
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

    // 4b. Joint fixed-point soundness closure for `elem[0]` slots and `DataObject`s:
    //     - Unreached slots/data objects (0 chunks) or pinned objects stay in Primary.
    //     - Exclusive slots (1 chunk) can target an exclusive function of that chunk OR a shared
    //       function in `shared.wasm`.
    //     - Shared slots (`>= 2` chunks) can target a shared function in `shared.wasm`.
    //     - Any slot whose target is in Primary, imported, or a split root is pinned to Primary.
    let mut chunk_exclusive_slots: Vec<Vec<(u32, u32)>> = vec![Vec::new(); module.split_roots.len()];
    let mut shared_table_slots: Vec<(u32, u32)> = Vec::new();
    let mut shared_slot_set: HashSet<u32> = HashSet::new();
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
                let slot_owner = chunk_ownership_in(&chunk_states, |s| s.slots.contains(&slot));
                let func_can_leave_primary = orig_func >= num_imp_funcs
                    && !split_root_set.contains(&orig_func)
                    && !primary_state.funcs.contains(&orig_func);
                let func_ok = match slot_owner {
                    ChunkOwnership::Exclusive(owner) => {
                        func_can_leave_primary
                            && matches!(
                                chunk_ownership_in(&chunk_states, |s| s.funcs.contains(&orig_func)),
                                ChunkOwnership::Exclusive(f_owner) if f_owner == owner
                            )
                            || (func_can_leave_primary
                                && chunk_ownership_in(&chunk_states, |s| {
                                    s.funcs.contains(&orig_func)
                                }) == ChunkOwnership::Shared)
                    }
                    ChunkOwnership::Shared => {
                        func_can_leave_primary
                            && chunk_ownership_in(&chunk_states, |s| s.funcs.contains(&orig_func))
                                == ChunkOwnership::Shared
                    }
                    ChunkOwnership::None => false,
                };
                if !func_ok {
                    primary_state.slots.insert(slot);
                    if func_can_leave_primary {
                        newly_pinned_funcs.push(orig_func);
                    }
                }
            }
            for obj_id in 0..analysis.data_objects.len() {
                if primary_state.objs.contains(&obj_id) {
                    continue;
                }
                if analysis.pinned_primary_data_objs.contains(&obj_id)
                    || chunk_ownership_in(&chunk_states, |s| s.objs.contains(&obj_id))
                        == ChunkOwnership::None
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
            if primary_state.slots.contains(&slot) {
                continue;
            }
            match chunk_ownership_in(&chunk_states, |s| s.slots.contains(&slot)) {
                ChunkOwnership::Exclusive(owner) => {
                    chunk_exclusive_slots[owner].push((slot, orig_func));
                    partitioned_table_slots.insert(slot);
                }
                ChunkOwnership::Shared => {
                    shared_table_slots.push((slot, orig_func));
                    shared_slot_set.insert(slot);
                    partitioned_table_slots.insert(slot);
                }
                ChunkOwnership::None => {}
            }
        }
        for slots in &mut chunk_exclusive_slots {
            slots.sort_unstable_by_key(|&(slot, _)| slot);
        }
        shared_table_slots.sort_unstable_by_key(|&(slot, _)| slot);
    }

    // 4c. Partition exclusive AND shared (`>= 2` chunks, 0 Primary) `DataObject` intervals out of
    //     Primary's `DataSection`.
    let mut chunk_exclusive_data: Vec<Vec<(u32, u32)>> = vec![Vec::new(); module.split_roots.len()];
    let mut shared_data_ranges: Vec<(u32, u32)> = Vec::new();
    let mut shared_obj_set: HashSet<usize> = HashSet::new();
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
            match chunk_ownership_in(&chunk_states, |s| s.objs.contains(&obj_id)) {
                ChunkOwnership::Exclusive(owner) => {
                    chunk_exclusive_data[owner].push((obj.start, obj.end));
                    partitioned_data_ranges.push((obj.start, obj.end));
                }
                ChunkOwnership::Shared => {
                    shared_data_ranges.push((obj.start, obj.end));
                    shared_obj_set.insert(obj_id);
                    partitioned_data_ranges.push((obj.start, obj.end));
                }
                ChunkOwnership::None => {}
            }
        }
        for ranges in &mut chunk_exclusive_data {
            merge_sorted_ranges(ranges);
        }
        merge_sorted_ranges(&mut shared_data_ranges);
        merge_sorted_ranges(&mut partitioned_data_ranges);
    }

    // 5. Classify defined functions into Primary, Exclusive(chunk_idx), or Shared (`>= 2` chunks).
    let mut placement: Vec<FuncPlacement> = vec![FuncPlacement::Primary; num_def_funcs];
    let mut shared_orig_funcs: Vec<u32> = Vec::new();
    for (def_idx, place) in placement.iter_mut().enumerate() {
        let orig_func = num_imp_funcs + def_idx as u32;
        if split_root_set.contains(&orig_func) || primary_state.funcs.contains(&orig_func) {
            continue;
        }
        match chunk_ownership_in(&chunk_states, |s| s.funcs.contains(&orig_func)) {
            ChunkOwnership::Exclusive(owner) => *place = FuncPlacement::Exclusive(owner),
            ChunkOwnership::Shared => {
                *place = FuncPlacement::Shared;
                shared_orig_funcs.push(orig_func);
            }
            ChunkOwnership::None => {}
        }
    }
    let shared_func_set: HashSet<u32> = shared_orig_funcs.iter().copied().collect();

    // 6. Build Primary kept-function list & index map (imports stay 0..num_imp_funcs; kept defined
    //    functions include Primary functions AND all split-root trampolines).
    let mut primary_kept_def_indices = Vec::new();
    let mut orig_to_primary_func = HashMap::new();
    for imp_idx in 0..num_imp_funcs {
        orig_to_primary_func.insert(imp_idx, imp_idx);
    }
    let mut next_primary_func = num_imp_funcs;
    for (def_idx, place) in placement.iter().enumerate() {
        if *place == FuncPlacement::Primary {
            let orig_func = num_imp_funcs + def_idx as u32;
            primary_kept_def_indices.push(def_idx);
            orig_to_primary_func.insert(orig_func, next_primary_func);
            next_primary_func += 1;
        }
    }

    // 6b. Build `SharedPlan` if any functions, table slots, or data ranges are shared across chunks.
    let mut primary_extra_fn_exports = BTreeSet::new();
    let mut primary_extra_global_exports = BTreeSet::new();
    let has_shared = !shared_orig_funcs.is_empty()
        || !shared_table_slots.is_empty()
        || !shared_data_ranges.is_empty();

    let mut shared_plan = if has_shared {
        let mut imp_fn_set = BTreeSet::new();
        let mut imp_global_set = BTreeSet::new();
        let mut uses_memory = !shared_data_ranges.is_empty();

        for &orig_func in &shared_orig_funcs {
            let def_idx = (orig_func - num_imp_funcs) as usize;
            let summary = &summaries[def_idx];
            if summary.uses_memory {
                uses_memory = true;
            }
            for &callee in &summary.called_funcs {
                if !shared_func_set.contains(&callee) {
                    let &primary_idx = orig_to_primary_func.get(&callee).ok_or_else(|| {
                        SplitError::Encode(format!(
                            "internal error: shared chunk calls function {callee} missing from Primary"
                        ))
                    })?;
                    imp_fn_set.insert(callee);
                    primary_extra_fn_exports.insert(primary_idx);
                }
            }
            for &g in &summary.used_globals {
                imp_global_set.insert(g);
                primary_extra_global_exports.insert(g);
            }
        }
        if uses_memory && module.memory0_type().is_none() {
            return Err(SplitError::Parse(
                "shared chunk uses linear memory but module defines no memory 0".to_owned(),
            ));
        }

        let imported_primary_funcs: Vec<u32> = imp_fn_set.into_iter().collect();
        let mut orig_to_shared_func = HashMap::new();
        for (i, &orig_fn) in imported_primary_funcs.iter().enumerate() {
            orig_to_shared_func.insert(orig_fn, i as u32);
        }
        let num_sh_imp = imported_primary_funcs.len() as u32;
        for (i, &orig_fn) in shared_orig_funcs.iter().enumerate() {
            orig_to_shared_func.insert(orig_fn, num_sh_imp + i as u32);
        }

        Some(SharedPlan {
            shared_orig_funcs,
            shared_table_slots,
            shared_data_ranges,
            imported_primary_funcs,
            imported_primary_globals: imp_global_set.into_iter().collect(),
            orig_to_shared_func,
            exported_shared_funcs: BTreeSet::new(),
            uses_memory,
        })
    } else {
        None
    };

    // 7. Build per-chunk plans and collect Primary + Shared exports required by secondary chunks.
    let slot_base = indirect_table.slot_base();
    let mut split_root_slots = HashMap::new();
    let mut chunks = Vec::with_capacity(module.split_roots.len());

    for (chunk_idx, root) in module.split_roots.iter().enumerate() {
        let table_slot = slot_base + chunk_idx as u32;
        split_root_slots.insert(root.orig_func_idx, table_slot);

        let mut exclusive_orig_funcs = vec![root.orig_func_idx];
        for (def_idx, place) in placement.iter().enumerate() {
            if *place == FuncPlacement::Exclusive(chunk_idx) {
                exclusive_orig_funcs.push(num_imp_funcs + def_idx as u32);
            }
        }
        let exclusive_set: HashSet<u32> = exclusive_orig_funcs.iter().copied().collect();

        let mut imported_primary_fn_set = BTreeSet::new();
        let mut imported_shared_fn_set = BTreeSet::new();
        let mut imported_global_set = BTreeSet::new();
        let mut uses_memory = false;

        for &orig_func in &exclusive_orig_funcs {
            let def_idx = (orig_func - num_imp_funcs) as usize;
            let summary = &summaries[def_idx];
            if summary.uses_memory {
                uses_memory = true;
            }
            for &callee in &summary.called_funcs {
                if exclusive_set.contains(&callee) {
                    continue;
                }
                if shared_func_set.contains(&callee) {
                    imported_shared_fn_set.insert(callee);
                    if let Some(ref mut sp) = shared_plan {
                        let sh_idx = sp.orig_to_shared_func[&callee];
                        sp.exported_shared_funcs.insert(sh_idx);
                    }
                } else {
                    let &primary_idx = orig_to_primary_func.get(&callee).ok_or_else(|| {
                        SplitError::Encode(format!(
                            "internal error: chunk '{}' calls function {callee} missing from Primary",
                            root.chunk_id
                        ))
                    })?;
                    imported_primary_fn_set.insert(callee);
                    primary_extra_fn_exports.insert(primary_idx);
                }
            }
            for &g in &summary.used_globals {
                imported_global_set.insert(g);
                primary_extra_global_exports.insert(g);
            }
        }

        let exclusive_table_slots = std::mem::take(&mut chunk_exclusive_slots[chunk_idx]);
        for &(_, orig_fn) in &exclusive_table_slots {
            if shared_func_set.contains(&orig_fn) {
                imported_shared_fn_set.insert(orig_fn);
                if let Some(ref mut sp) = shared_plan {
                    let sh_idx = sp.orig_to_shared_func[&orig_fn];
                    sp.exported_shared_funcs.insert(sh_idx);
                }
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

        let uses_shared_data = chunk_states[chunk_idx]
            .objs
            .iter()
            .any(|o| shared_obj_set.contains(o));
        let uses_shared_slots = chunk_states[chunk_idx]
            .slots
            .iter()
            .any(|s| shared_slot_set.contains(s));
        let depends_on_shared = shared_plan.as_ref().is_some_and(|sp| !sp.is_empty())
            && (!imported_shared_fn_set.is_empty() || uses_shared_data || uses_shared_slots);

        chunks.push(ChunkPlan {
            chunk_id: root.chunk_id.clone(),
            split_root_orig_func: root.orig_func_idx,
            table_slot,
            exclusive_orig_funcs,
            exclusive_table_slots,
            exclusive_data_ranges,
            imported_primary_funcs: imported_primary_fn_set.into_iter().collect(),
            imported_shared_funcs: imported_shared_fn_set.into_iter().collect(),
            imported_primary_globals: imported_global_set.into_iter().collect(),
            uses_memory,
            depends_on_shared,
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
        shared: shared_plan.filter(|sp| !sp.is_empty()),
        chunks,
        primary_extra_fn_exports,
        primary_extra_global_exports,
    })
}
