//! Plan structures (`SharedPlan`, `ChunkPlan`, `SplitPlan`) and symbol/dependency resolution for
//! Primary, Shared-DAG chunks, and Secondary route chunks.

use std::collections::{BTreeMap, BTreeSet};

use super::bitset::ItemReachability;
use super::cluster::SharedCluster;
use super::graph_helpers::{
    IndirectTablePlan, ReachState, merge_sorted_ranges, resolve_obj_shared_deps,
};
use super::ops::FuncSummary;
use super::parse::ParsedModule;
use super::table_slots::TableSlotAnalysis;
use super::SplitError;

/// Emission plan for one lazy shared chunk in the topological shared DAG (`0..K`, deps first).
#[derive(Debug, Clone)]
pub(crate) struct SharedPlan {
    /// Original global function indices of all defined functions in this shared chunk.
    pub shared_orig_funcs: Vec<u32>,
    /// Shared `elem[0]` table slots `(slot_idx, orig_func_idx)` sorted by `slot_idx`.
    pub shared_table_slots: Vec<(u32, u32)>,
    /// Shared linear memory 0 data intervals `[start, end)` sorted & merged.
    pub shared_data_ranges: Vec<(u32, u32)>,
    /// Sorted unique original global function indices of Primary functions imported here.
    pub imported_primary_funcs: Vec<u32>,
    /// Sorted unique `(dep_shared_group_idx, orig_func_idx)` functions imported from upstream
    /// shared chunks (`dep_shared_group_idx < self_idx`).
    pub imported_shared_funcs: Vec<(usize, u32)>,
    /// Sorted unique original global indices referenced by this shared chunk.
    pub imported_primary_globals: Vec<u32>,
    /// Upstream shared group indices required before instantiating this chunk (topological order).
    pub dep_shared_groups: Vec<usize>,
    /// Sorted route chunk IDs that depend on this shared chunk.
    pub route_users: Vec<String>,
    /// Maps original global function index -> function index inside this shared chunk.
    pub orig_to_shared_func: BTreeMap<u32, u32>,
    /// Shared function indices (in this chunk's index space) exported as `__nv_sp_sh_<idx>`.
    pub exported_shared_funcs: BTreeSet<u32>,
    /// Whether any function or data segment in this shared chunk accesses linear memory 0.
    pub uses_memory: bool,
}

/// Emission plan for a single lazy secondary route chunk.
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
    /// Sorted unique `(shared_group_idx, orig_func_idx)` shared functions imported by this chunk.
    pub imported_shared_funcs: Vec<(usize, u32)>,
    /// Sorted unique original global indices referenced by this chunk.
    pub imported_primary_globals: Vec<u32>,
    /// Shared group indices required before instantiating this route chunk (topological order).
    pub dep_shared_groups: Vec<usize>,
    /// Whether any function or data segment in this chunk accesses linear memory 0.
    pub uses_memory: bool,
}

/// Complete partitioning plan for Primary + shared-chunk DAG + all Secondary route chunks.
#[derive(Debug, Clone)]
pub(crate) struct SplitPlan {
    pub indirect_table: IndirectTablePlan,
    /// Original defined function indices (0..num_defined) kept in Primary (in original order).
    /// Includes all Primary functions AND all split-root trampolines.
    pub primary_kept_def_indices: Vec<usize>,
    /// Maps original global function index -> new Primary global function index.
    pub orig_to_primary_func: BTreeMap<u32, u32>,
    /// Maps split-root original global function index -> assigned dispatch table slot.
    pub split_root_slots: BTreeMap<u32, u32>,
    /// `elem[0]` table slots moved out of Primary into shared or secondary chunks.
    pub partitioned_table_slots: BTreeSet<u32>,
    /// Indices into `ParsedModule::elements` that are partitioned by `partitioned_table_slots`.
    pub partitioned_elem_indices: BTreeSet<usize>,
    /// Sorted, non-overlapping linear memory 0 `[start, end)` intervals moved out of Primary's
    /// `DataSection` into shared or secondary chunks.
    pub partitioned_data_ranges: Vec<(u32, u32)>,
    /// Planned shared chunks in topological instantiation order (`0..K`, dependencies first).
    pub shared_chunks: Vec<SharedPlan>,
    /// Per-route chunk plans in deterministic `chunk_id` order.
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
    Shared(usize),
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_split_plan(
    module: &ParsedModule<'_>,
    indirect_table: IndirectTablePlan,
    is_split_root: &[bool],
    primary_state: &ReachState,
    slots_sorted: &[(u32, u32)],
    summaries: &[FuncSummary],
    slot_analysis: Option<&TableSlotAnalysis>,
    can_partition_data: bool,
    reach: &ItemReachability,
    clusters: &[SharedCluster],
) -> Result<SplitPlan, SplitError> {
    let num_imp_funcs = module.num_imported_funcs();
    let num_def_funcs = module.defined_func_types.len();
    let num_routes = module.split_roots.len();

    // 1. Assign every defined function, partitioned slot, and partitioned DataObject.
    let mut placement = vec![FuncPlacement::Primary; num_def_funcs];
    let mut func_to_shared: BTreeMap<u32, usize> = BTreeMap::new();
    let mut slot_to_shared: BTreeMap<u32, usize> = BTreeMap::new();
    let mut obj_to_shared: BTreeMap<usize, usize> = BTreeMap::new();

    for (g_idx, cluster) in clusters.iter().enumerate() {
        for &orig_fn in &cluster.funcs {
            let def_idx = (orig_fn - num_imp_funcs) as usize;
            placement[def_idx] = FuncPlacement::Shared(g_idx);
            func_to_shared.insert(orig_fn, g_idx);
        }
        for &(slot, _) in &cluster.slots {
            slot_to_shared.insert(slot, g_idx);
        }
        for &obj_id in &cluster.objs {
            obj_to_shared.insert(obj_id, g_idx);
        }
    }
    for (def_idx, place) in placement.iter_mut().enumerate() {
        let orig_fn = num_imp_funcs + def_idx as u32;
        if is_split_root[def_idx]
            || primary_state.funcs.contains(&orig_fn)
            || matches!(*place, FuncPlacement::Shared(_))
        {
            continue;
        }
        if reach.func_routes[def_idx].count() == 1
            && let Some(owner) = reach.func_routes[def_idx].first_bit()
        {
            *place = FuncPlacement::Exclusive(owner);
        }
    }

    let mut chunk_exclusive_slots: Vec<Vec<(u32, u32)>> = vec![Vec::new(); num_routes];
    let mut partitioned_table_slots = BTreeSet::new();
    for (si, &(slot, orig_fn)) in slots_sorted.iter().enumerate() {
        if primary_state.slots.contains(&slot) {
            continue;
        }
        if slot_to_shared.contains_key(&slot) {
            partitioned_table_slots.insert(slot);
        } else if reach.slot_routes[si].count() == 1
            && let Some(owner) = reach.slot_routes[si].first_bit()
        {
            chunk_exclusive_slots[owner].push((slot, orig_fn));
            partitioned_table_slots.insert(slot);
        }
    }
    for slots in &mut chunk_exclusive_slots {
        slots.sort_unstable_by_key(|&(slot, _)| slot);
    }

    let mut chunk_exclusive_data: Vec<Vec<(u32, u32)>> = vec![Vec::new(); num_routes];
    let mut partitioned_data_ranges: Vec<(u32, u32)> = Vec::new();
    if can_partition_data && let Some(analysis) = slot_analysis {
        for (obj_id, obj) in analysis.data_objects.iter().enumerate() {
            if primary_state.objs.contains(&obj_id)
                || analysis.pinned_primary_data_objs.contains(&obj_id)
            {
                continue;
            }
            if obj_to_shared.contains_key(&obj_id) {
                partitioned_data_ranges.push((obj.start, obj.end));
            } else if reach.obj_routes[obj_id].count() == 1
                && let Some(owner) = reach.obj_routes[obj_id].first_bit()
            {
                chunk_exclusive_data[owner].push((obj.start, obj.end));
                partitioned_data_ranges.push((obj.start, obj.end));
            }
        }
        for ranges in &mut chunk_exclusive_data {
            merge_sorted_ranges(ranges);
        }
        merge_sorted_ranges(&mut partitioned_data_ranges);
    }

    // 2. Build Primary kept-function list & index map.
    let mut primary_kept_def_indices = Vec::new();
    let mut orig_to_primary_func = BTreeMap::new();
    for imp_idx in 0..num_imp_funcs {
        orig_to_primary_func.insert(imp_idx, imp_idx);
    }
    let mut next_primary_func = num_imp_funcs;
    for (def_idx, &place) in placement.iter().enumerate() {
        if place == FuncPlacement::Primary {
            let orig_func = num_imp_funcs + def_idx as u32;
            primary_kept_def_indices.push(def_idx);
            orig_to_primary_func.insert(orig_func, next_primary_func);
            next_primary_func += 1;
        }
    }

    // 3. Build `SharedPlan`s in topological order (0..K).
    let mut primary_extra_fn_exports = BTreeSet::new();
    let mut primary_extra_global_exports = BTreeSet::new();
    let mut shared_plans = build_shared_plans(
        module,
        clusters,
        summaries,
        slot_analysis,
        &func_to_shared,
        &slot_to_shared,
        &obj_to_shared,
        &orig_to_primary_func,
        &mut primary_extra_fn_exports,
        &mut primary_extra_global_exports,
    )?;

    // 4. Build per-route `ChunkPlan`s and mark required Primary + Shared exports.
    let slot_base = indirect_table.slot_base();
    let mut split_root_slots = BTreeMap::new();
    let mut chunks = Vec::with_capacity(num_routes);
    let mut route_users_per_shared: Vec<BTreeSet<String>> =
        vec![BTreeSet::new(); shared_plans.len()];

    for (chunk_idx, root) in module.split_roots.iter().enumerate() {
        let table_slot = slot_base + chunk_idx as u32;
        split_root_slots.insert(root.orig_func_idx, table_slot);

        let mut exclusive_orig_funcs = vec![root.orig_func_idx];
        for (def_idx, &place) in placement.iter().enumerate() {
            if place == FuncPlacement::Exclusive(chunk_idx) {
                exclusive_orig_funcs.push(num_imp_funcs + def_idx as u32);
            }
        }
        let exclusive_set: BTreeSet<u32> = exclusive_orig_funcs.iter().copied().collect();

        let mut imported_primary_fn_set = BTreeSet::new();
        let mut imported_shared_fn_set: BTreeSet<(usize, u32)> = BTreeSet::new();
        let mut imported_global_set = BTreeSet::new();
        let mut dep_shared_set = BTreeSet::new();
        let mut uses_memory = false;

        // Every cluster whose route union includes `chunk_idx` owns at least one function, table
        // slot, or `.rodata` object transitively reached by this route.
        for (sh_g, cluster) in clusters.iter().enumerate() {
            if cluster.routes.contains(chunk_idx) {
                dep_shared_set.insert(sh_g);
            }
        }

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
                if let Some(&sh_g) = func_to_shared.get(&callee) {
                    imported_shared_fn_set.insert((sh_g, callee));
                    dep_shared_set.insert(sh_g);
                    let sh_fn_idx = shared_plans[sh_g]
                        .orig_to_shared_func
                        .get(&callee)
                        .copied()
                        .ok_or_else(|| {
                            SplitError::Encode(format!(
                                "internal error: shared group {sh_g} missing func {callee}"
                            ))
                        })?;
                    shared_plans[sh_g].exported_shared_funcs.insert(sh_fn_idx);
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
            if let Some(&sh_g) = func_to_shared.get(&orig_fn) {
                imported_shared_fn_set.insert((sh_g, orig_fn));
                dep_shared_set.insert(sh_g);
                let sh_fn_idx = shared_plans[sh_g]
                    .orig_to_shared_func
                    .get(&orig_fn)
                    .copied()
                    .ok_or_else(|| {
                        SplitError::Encode(format!(
                            "internal error: shared group {sh_g} missing slot target {orig_fn}"
                        ))
                    })?;
                shared_plans[sh_g].exported_shared_funcs.insert(sh_fn_idx);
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

        // Transitively close shared dependencies (BTreeSet keeps topological index order 0..K).
        let direct_shared: Vec<usize> = dep_shared_set.iter().copied().collect();
        for sh_g in direct_shared {
            for &trans in &shared_plans[sh_g].dep_shared_groups {
                dep_shared_set.insert(trans);
            }
        }
        for &sh_g in &dep_shared_set {
            route_users_per_shared[sh_g].insert(root.chunk_id.clone());
        }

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
            dep_shared_groups: dep_shared_set.into_iter().collect(),
            uses_memory,
        });
    }

    for (sp, users) in shared_plans.iter_mut().zip(route_users_per_shared) {
        if !users.is_empty() {
            sp.route_users = users.into_iter().collect();
        }
    }

    let partitioned_elem_indices = slot_analysis
        .map(|a| a.partitioned_elem_indices.iter().copied().collect())
        .unwrap_or_default();

    Ok(SplitPlan {
        indirect_table,
        primary_kept_def_indices,
        orig_to_primary_func,
        split_root_slots,
        partitioned_table_slots,
        partitioned_elem_indices,
        partitioned_data_ranges,
        shared_chunks: shared_plans,
        chunks,
        primary_extra_fn_exports,
        primary_extra_global_exports,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_shared_plans(
    module: &ParsedModule<'_>,
    clusters: &[SharedCluster],
    summaries: &[FuncSummary],
    slot_analysis: Option<&TableSlotAnalysis>,
    func_to_shared: &BTreeMap<u32, usize>,
    slot_to_shared: &BTreeMap<u32, usize>,
    obj_to_shared: &BTreeMap<usize, usize>,
    orig_to_primary_func: &BTreeMap<u32, u32>,
    primary_extra_fn_exports: &mut BTreeSet<u32>,
    primary_extra_global_exports: &mut BTreeSet<u32>,
) -> Result<Vec<SharedPlan>, SplitError> {
    let num_imp_funcs = module.num_imported_funcs();
    let mut shared_plans: Vec<SharedPlan> = Vec::with_capacity(clusters.len());
    let mut obj_dep_memo: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

    for (g_idx, cluster) in clusters.iter().enumerate() {
        let mut imp_primary_fn = BTreeSet::new();
        let mut imp_shared_fn: BTreeSet<(usize, u32)> = BTreeSet::new();
        let mut imp_global = BTreeSet::new();
        let mut dep_groups = BTreeSet::new();

        let mut shared_data_ranges: Vec<(u32, u32)> = Vec::new();
        if let Some(analysis) = slot_analysis {
            for &obj_id in &cluster.objs {
                let obj = &analysis.data_objects[obj_id];
                shared_data_ranges.push((obj.start, obj.end));
                for &slot in &obj.slots {
                    if let Some(&dep_g) = slot_to_shared.get(&slot)
                        && dep_g != g_idx
                    {
                        dep_groups.insert(dep_g);
                    }
                }
                for &next_obj in &obj.refs {
                    for dep_g in resolve_obj_shared_deps(
                        &mut obj_dep_memo,
                        next_obj,
                        analysis,
                        obj_to_shared,
                        slot_to_shared,
                    ) {
                        if dep_g != g_idx {
                            dep_groups.insert(dep_g);
                        }
                    }
                }
            }
            merge_sorted_ranges(&mut shared_data_ranges);
        }

        let mut uses_memory = !shared_data_ranges.is_empty();
        for &orig_func in &cluster.funcs {
            let def_idx = (orig_func - num_imp_funcs) as usize;
            let summary = &summaries[def_idx];
            if summary.uses_memory {
                uses_memory = true;
            }
            for &callee in &summary.called_funcs {
                match func_to_shared.get(&callee) {
                    Some(&dep_g) if dep_g == g_idx => {}
                    Some(&dep_g) => {
                        imp_shared_fn.insert((dep_g, callee));
                        dep_groups.insert(dep_g);
                    }
                    None => {
                        let &primary_idx = orig_to_primary_func.get(&callee).ok_or_else(|| {
                            SplitError::Encode(format!(
                                "internal error: shared chunk {g_idx} calls function {callee} missing from Primary"
                            ))
                        })?;
                        imp_primary_fn.insert(callee);
                        primary_extra_fn_exports.insert(primary_idx);
                    }
                }
            }
            for &g in &summary.used_globals {
                imp_global.insert(g);
                primary_extra_global_exports.insert(g);
            }
            if let Some(analysis) = slot_analysis {
                for &slot in &analysis.func_direct_slots[def_idx] {
                    if let Some(&dep_g) = slot_to_shared.get(&slot)
                        && dep_g != g_idx
                    {
                        dep_groups.insert(dep_g);
                    }
                }
                for &obj_id in &analysis.func_data_refs[def_idx] {
                    for dep_g in resolve_obj_shared_deps(
                        &mut obj_dep_memo,
                        obj_id,
                        analysis,
                        obj_to_shared,
                        slot_to_shared,
                    ) {
                        if dep_g != g_idx {
                            dep_groups.insert(dep_g);
                        }
                    }
                }
            }
        }
        for &(_, target_fn) in &cluster.slots {
            if let Some(&dep_g) = func_to_shared.get(&target_fn)
                && dep_g != g_idx
            {
                imp_shared_fn.insert((dep_g, target_fn));
                dep_groups.insert(dep_g);
            }
        }
        if uses_memory && module.memory0_type().is_none() {
            return Err(SplitError::Parse(
                "shared chunk uses linear memory but module defines no memory 0".to_owned(),
            ));
        }

        // Transitive closure of shared dependencies (all upstream `dep_g < g_idx`).
        let direct_deps: Vec<usize> = dep_groups.iter().copied().collect();
        for dep_g in direct_deps {
            if dep_g >= g_idx {
                return Err(SplitError::Encode(format!(
                    "internal error: non-topological shared dependency {g_idx} -> {dep_g}"
                )));
            }
            for &trans in &shared_plans[dep_g].dep_shared_groups {
                dep_groups.insert(trans);
            }
        }

        let imported_primary_funcs: Vec<u32> = imp_primary_fn.into_iter().collect();
        let imported_shared_funcs: Vec<(usize, u32)> = imp_shared_fn.into_iter().collect();
        let orig_to_shared_func = child_function_indices(
            &imported_primary_funcs,
            &imported_shared_funcs,
            &cluster.funcs,
        );
        for &(dep_g, orig_fn) in &imported_shared_funcs {
            let sh_fn_idx = shared_plans[dep_g]
                .orig_to_shared_func
                .get(&orig_fn)
                .copied()
                .ok_or_else(|| {
                    SplitError::Encode(format!(
                        "internal error: upstream shared group {dep_g} missing func {orig_fn}"
                    ))
                })?;
            shared_plans[dep_g].exported_shared_funcs.insert(sh_fn_idx);
        }

        let route_users: Vec<String> = cluster
            .routes
            .iter_ones()
            .filter_map(|r| module.split_roots.get(r).map(|sr| sr.chunk_id.clone()))
            .collect();

        shared_plans.push(SharedPlan {
            shared_orig_funcs: cluster.funcs.clone(),
            shared_table_slots: cluster.slots.clone(),
            shared_data_ranges,
            imported_primary_funcs,
            imported_shared_funcs,
            imported_primary_globals: imp_global.into_iter().collect(),
            dep_shared_groups: dep_groups.into_iter().collect(),
            route_users,
            orig_to_shared_func,
            exported_shared_funcs: BTreeSet::new(),
            uses_memory,
        });
    }

    Ok(shared_plans)
}

/// A child numbers imports first (primary, then shared), then its own definitions. Shared
/// indices are needed to resolve downstream imports. Route indices are only needed on a miss.
pub(super) fn child_function_indices(
    primary: &[u32],
    shared: &[(usize, u32)],
    defined: &[u32],
) -> BTreeMap<u32, u32> {
    primary
        .iter()
        .chain(shared.iter().map(|(_, orig)| orig))
        .chain(defined)
        .enumerate()
        .map(|(index, &orig)| (orig, index as u32))
        .collect()
}
