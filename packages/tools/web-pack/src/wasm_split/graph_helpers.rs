//! Shared reachability, indirect-table planning, and range-merging helpers for `wasm-split`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use wasmparser::{ElementItems, ExternalKind, Operator, RefType};

use super::ops::FuncSummary;
use super::parse::ParsedModule;
use super::table_slots::TableSlotAnalysis;
use super::{SPLIT_TABLE_EXPORT, SplitError};

/// How the shared indirect function table (`__indirect_function_table`) is provisioned in Primary.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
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

pub(crate) fn plan_indirect_table(module: &ParsedModule<'_>, num_chunks: u32) -> IndirectTablePlan {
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
pub(crate) struct ReachState {
    pub funcs: BTreeSet<u32>,
    pub objs: BTreeSet<usize>,
    pub slots: BTreeSet<u32>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn expand_joint_reachable(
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

pub(crate) fn collect_element_funcs(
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

pub(crate) fn merge_sorted_ranges(ranges: &mut Vec<(u32, u32)>) {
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

/// Resolves every shared group transitively reachable from `start_obj` through `DataObject`
/// references when `start_obj` itself is not owned by any shared chunk (for example when
/// `can_partition_data == false` and static vtables remain in Primary's `DataSection` while their
/// referenced `elem[0]` table slots live in shared chunks).
pub(crate) fn resolve_obj_shared_deps(
    memo: &mut BTreeMap<usize, Vec<usize>>,
    start_obj: usize,
    analysis: &TableSlotAnalysis,
    obj_to_shared: &BTreeMap<usize, usize>,
    slot_to_shared: &BTreeMap<u32, usize>,
) -> Vec<usize> {
    if let Some(&dst_g) = obj_to_shared.get(&start_obj) {
        return vec![dst_g];
    }
    if let Some(cached) = memo.get(&start_obj) {
        return cached.clone();
    }
    let mut out = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    visited.insert(start_obj);
    queue.push_back(start_obj);

    while let Some(oid) = queue.pop_front() {
        if let Some(&dst_g) = obj_to_shared.get(&oid) {
            out.insert(dst_g);
            continue;
        }
        let Some(obj) = analysis.data_objects.get(oid) else {
            continue;
        };
        for &slot in &obj.slots {
            if let Some(&dst_g) = slot_to_shared.get(&slot) {
                out.insert(dst_g);
            }
        }
        for &next_obj in &obj.refs {
            if visited.insert(next_obj) {
                queue.push_back(next_obj);
            }
        }
    }

    let resolved: Vec<usize> = out.into_iter().collect();
    memo.insert(start_obj, resolved.clone());
    resolved
}

pub(crate) fn collect_const_expr_funcs(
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
