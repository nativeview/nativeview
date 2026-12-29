//! Multi-route call-graph reachability, soundness closure, and shared-cluster partitioning.

use std::collections::{BTreeMap, BTreeSet};

use wasmparser::ExternalKind;

use super::bitset::compute_route_reachability;
use super::cluster::{SharedCandidates, plan_shared_clusters};
use super::graph_helpers::{
    IndirectTablePlan, ReachState, collect_const_expr_funcs, collect_element_funcs,
    expand_joint_reachable, plan_indirect_table,
};
use super::ops::scan_function_body;
use super::parse::ParsedModule;
use super::plan::{SplitPlan, build_split_plan};
use super::table_slots;
use super::{SPLIT_SYMBOL_PREFIX, SplitError, SplitOptions};

pub(crate) use super::graph_helpers::IndirectTablePlan as IndirectTablePlanReexport;
pub(crate) use super::plan::{ChunkPlan, SplitPlan as SplitPlanReexport};

pub(crate) fn partition_call_graph(
    module: &ParsedModule<'_>,
    opts: &SplitOptions,
) -> Result<SplitPlan, SplitError> {
    let num_imp_funcs = module.num_imported_funcs();
    let num_def_funcs = module.defined_func_types.len();
    let num_routes = module.split_roots.len();
    let min_shared_routes = opts.min_shared_routes.max(2);
    let allow_shared = opts.max_shared_chunks > 0 && num_routes >= min_shared_routes;

    let indirect_table = plan_indirect_table(module, num_routes as u32);
    let dispatch_table_idx = indirect_table.table_idx();

    // 1. Scan every defined function body for calls, globals, memory, and primary-only ops.
    let mut summaries = Vec::with_capacity(num_def_funcs);
    for body in &module.code_bodies {
        summaries.push(scan_function_body(body, dispatch_table_idx)?);
    }

    let mut is_split_root = vec![false; num_def_funcs];
    let mut split_root_set: BTreeSet<u32> = BTreeSet::new();
    for root in &module.split_roots {
        let def_idx = (root.orig_func_idx - num_imp_funcs) as usize;
        if summaries[def_idx].must_stay_primary {
            return Err(SplitError::Unsupported(format!(
                "split root '{}' contains a primary-only WASM instruction (non-dispatch table, RefFunc, bulk-memory, or exception)",
                root.export_name
            )));
        }
        is_split_root[def_idx] = true;
        split_root_set.insert(root.orig_func_idx);
    }

    // 1b. Analyze indirect-table (`elem[0]`) slot and static `DataObject` reachability.
    let allow_slot_partitioning = matches!(indirect_table, IndirectTablePlan::GrowExisting { .. });
    let slot_analysis =
        table_slots::analyze_table_slots(module, dispatch_table_idx, allow_slot_partitioning)?;

    // 2. Collect Primary roots and run joint BFS reachability (stopping at split roots).
    let primary_roots = collect_primary_roots(module, &summaries, slot_analysis.as_ref())?;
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

    // Prepare dense deterministic slot tables.
    let mut slots_sorted: Vec<(u32, u32)> = slot_analysis
        .as_ref()
        .map(|a| a.slot_to_func.iter().map(|(&s, &f)| (s, f)).collect())
        .unwrap_or_default();
    slots_sorted.sort_unstable_by_key(|&(slot, _)| slot);
    let slot_to_dense: BTreeMap<u32, usize> = slots_sorted
        .iter()
        .enumerate()
        .map(|(i, &(slot, _))| (slot, i))
        .collect();
    let num_objs = slot_analysis.as_ref().map_or(0, |a| a.data_objects.len());

    let primary_funcs: Vec<bool> = (0..num_def_funcs)
        .map(|d| primary_state.funcs.contains(&(num_imp_funcs + d as u32)))
        .collect();
    let primary_slots: Vec<bool> = slots_sorted
        .iter()
        .map(|&(slot, _)| primary_state.slots.contains(&slot))
        .collect();
    let primary_objs: Vec<bool> = (0..num_objs)
        .map(|o| primary_state.objs.contains(&o))
        .collect();

    // 3. Linear-time SCC + topological bitset reachability across all R routes.
    let reach = compute_route_reachability(
        num_imp_funcs,
        num_def_funcs,
        &module.split_roots,
        &is_split_root,
        &primary_funcs,
        &primary_slots,
        &primary_objs,
        &slots_sorted,
        &slot_to_dense,
        &summaries,
        slot_analysis.as_ref(),
    );

    // 4. Soundness + shared-eligibility fixed-point closure into `primary_state`.
    let is_ineligible_multi =
        |count: usize| count >= 2 && (!allow_shared || count < min_shared_routes);
    close_primary_eligibility(
        &mut primary_state,
        num_imp_funcs,
        num_def_funcs,
        &is_split_root,
        &split_root_set,
        &slots_sorted,
        &summaries,
        slot_analysis.as_ref(),
        &reach,
        is_ineligible_multi,
    );

    // 5. Collect eligible shared candidates and run DAG-preserving multi-route clustering.
    let any_data_segment_ops = summaries.iter().any(|s| s.uses_data_segment_ops);
    let can_partition_data = slot_analysis
        .as_ref()
        .is_some_and(|a| a.can_partition_data && !any_data_segment_ops);

    let mut cand_funcs = Vec::new();
    let mut cand_slots = Vec::new();
    let mut cand_objs = Vec::new();
    if allow_shared {
        for def_idx in 0..num_def_funcs {
            let orig_fn = num_imp_funcs + def_idx as u32;
            if is_split_root[def_idx] || primary_state.funcs.contains(&orig_fn) {
                continue;
            }
            if reach.func_routes[def_idx].count() >= min_shared_routes {
                let body_bytes = module.code_bodies[def_idx].range().len();
                cand_funcs.push((orig_fn, body_bytes, reach.func_routes[def_idx].clone()));
            }
        }
        for (si, &(slot, target_fn)) in slots_sorted.iter().enumerate() {
            if primary_state.slots.contains(&slot) {
                continue;
            }
            if reach.slot_routes[si].count() >= min_shared_routes {
                cand_slots.push((slot, target_fn, reach.slot_routes[si].clone()));
            }
        }
        if can_partition_data && let Some(ref analysis) = slot_analysis {
            for (obj_id, obj) in analysis.data_objects.iter().enumerate() {
                if primary_state.objs.contains(&obj_id)
                    || analysis.pinned_primary_data_objs.contains(&obj_id)
                {
                    continue;
                }
                if reach.obj_routes[obj_id].count() >= min_shared_routes {
                    let len = obj.end.saturating_sub(obj.start) as usize;
                    cand_objs.push((obj_id, len, reach.obj_routes[obj_id].clone()));
                }
            }
        }
    }

    let cluster_outcome = plan_shared_clusters(
        SharedCandidates {
            num_imp_funcs,
            funcs: cand_funcs,
            slots: cand_slots,
            objs: cand_objs,
            summaries: &summaries,
            analysis: slot_analysis.as_ref(),
        },
        opts,
    )?;

    if cluster_outcome.fallback_to_primary {
        close_primary_eligibility(
            &mut primary_state,
            num_imp_funcs,
            num_def_funcs,
            &is_split_root,
            &split_root_set,
            &slots_sorted,
            &summaries,
            slot_analysis.as_ref(),
            &reach,
            |count| count >= 2,
        );
    }

    // 6. Materialize final Primary, Shared-DAG, and Secondary route chunk plans.
    build_split_plan(
        module,
        indirect_table,
        &is_split_root,
        &primary_state,
        &slots_sorted,
        &summaries,
        slot_analysis.as_ref(),
        can_partition_data,
        &reach,
        &cluster_outcome.clusters,
    )
}

fn collect_primary_roots(
    module: &ParsedModule<'_>,
    summaries: &[super::ops::FuncSummary],
    slot_analysis: Option<&table_slots::TableSlotAnalysis>,
) -> Result<Vec<u32>, SplitError> {
    let num_imp_funcs = module.num_imported_funcs();
    let mut primary_roots = Vec::new();
    for exp in &module.exports {
        if exp.kind == ExternalKind::Func && !exp.name.starts_with(SPLIT_SYMBOL_PREFIX) {
            primary_roots.push(exp.index);
        }
    }
    if let Some(start_fn) = module.start {
        primary_roots.push(start_fn);
    }
    for (elem_idx, elem) in module.elements.iter().enumerate() {
        if slot_analysis.is_some_and(|a| a.partitioned_elem_indices.contains(&elem_idx)) {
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
    Ok(primary_roots)
}

#[allow(clippy::too_many_arguments)]
fn close_primary_eligibility(
    primary_state: &mut ReachState,
    num_imp_funcs: u32,
    num_def_funcs: usize,
    is_split_root: &[bool],
    split_root_set: &BTreeSet<u32>,
    slots_sorted: &[(u32, u32)],
    summaries: &[super::ops::FuncSummary],
    slot_analysis: Option<&table_slots::TableSlotAnalysis>,
    reach: &super::bitset::ItemReachability,
    ineligible_multi: impl Fn(usize) -> bool,
) {
    loop {
        let mut newly_pinned_funcs = Vec::new();
        let mut newly_pinned_slots = Vec::new();
        let mut newly_pinned_objs = Vec::new();

        for def_idx in 0..num_def_funcs {
            let orig_fn = num_imp_funcs + def_idx as u32;
            if is_split_root[def_idx] || primary_state.funcs.contains(&orig_fn) {
                continue;
            }
            let c = reach.func_routes[def_idx].count();
            if c == 0 || ineligible_multi(c) {
                newly_pinned_funcs.push(orig_fn);
            }
        }
        for (si, &(slot, orig_fn)) in slots_sorted.iter().enumerate() {
            if primary_state.slots.contains(&slot) {
                continue;
            }
            let c = reach.slot_routes[si].count();
            let target_in_primary = orig_fn < num_imp_funcs
                || split_root_set.contains(&orig_fn)
                || primary_state.funcs.contains(&orig_fn);
            let target_ok = !target_in_primary && {
                let def_idx = (orig_fn - num_imp_funcs) as usize;
                let fc = reach.func_routes[def_idx].count();
                fc > 0 && !ineligible_multi(fc)
            };
            if c == 0 || ineligible_multi(c) || !target_ok {
                newly_pinned_slots.push(slot);
                if orig_fn >= num_imp_funcs
                    && !split_root_set.contains(&orig_fn)
                    && !primary_state.funcs.contains(&orig_fn)
                {
                    newly_pinned_funcs.push(orig_fn);
                }
            }
        }
        if let Some(analysis) = slot_analysis {
            for (obj_id, routes) in reach
                .obj_routes
                .iter()
                .enumerate()
                .take(analysis.data_objects.len())
            {
                if primary_state.objs.contains(&obj_id) {
                    continue;
                }
                let c = routes.count();
                if analysis.pinned_primary_data_objs.contains(&obj_id)
                    || c == 0
                    || ineligible_multi(c)
                {
                    newly_pinned_objs.push(obj_id);
                }
            }
        }

        if newly_pinned_funcs.is_empty()
            && newly_pinned_slots.is_empty()
            && newly_pinned_objs.is_empty()
        {
            break;
        }
        expand_joint_reachable(
            primary_state,
            &newly_pinned_funcs,
            &newly_pinned_slots,
            &newly_pinned_objs,
            num_imp_funcs,
            summaries,
            slot_analysis,
            |f| split_root_set.contains(&f),
        );
    }
}
