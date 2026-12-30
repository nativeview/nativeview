//! Fingerprints follow the byte-producing inputs of the two reencoders. In particular,
//! never hash a body by its offset, a shared import by its topological group number,
//! or a sliced data segment by its parent segment.

use nativeview_hash::Xxh64Hasher;
use std::hash::Hash;

use super::super::{
    SplitError, data_emit::PrimaryDataSeg, parse::ParsedModule, plan::SplitPlan,
    shared_emit::ChildModuleSpec,
};

pub(in crate::wasm_split) fn primary_key(
    hash: &mut Xxh64Hasher,
    module: &ParsedModule<'_>,
    plan: &SplitPlan,
    data: &[PrimaryDataSeg<'_>],
) -> Result<(), SplitError> {
    module.layout.hash(hash);
    plan.indirect_table.hash(hash);
    plan.orig_to_primary_func.hash(hash);
    plan.split_root_slots.hash(hash);
    plan.primary_extra_fn_exports.hash(hash);
    plan.primary_extra_global_exports.hash(hash);
    plan.partitioned_elem_indices.hash(hash);
    plan.partitioned_table_slots.hash(hash);

    // Split roots turn into trampolines in Primary. Their real bodies belong to routes.
    for &def in &plan.primary_kept_def_indices {
        module.defined_func_types[def].hash(hash);
        let orig = module.num_imported_funcs() + def as u32;
        if !plan.split_root_slots.contains_key(&orig) {
            module.code_bodies[def].as_bytes().hash(hash);
        }
    }
    data.len().hash(hash);
    for segment in data {
        match segment {
            PrimaryDataSeg::Verbatim(datum) => {
                0u8.hash(hash);
                module.wasm_bytes[datum.range.clone()].hash(hash);
            }
            PrimaryDataSeg::ActiveSlice { addr, bytes } => {
                1u8.hash(hash);
                (addr, bytes).hash(hash);
            }
        }
    }
    Ok(())
}

pub(in crate::wasm_split) fn child_key(
    hash: &mut Xxh64Hasher,
    module: &ParsedModule<'_>,
    plan: &SplitPlan,
    shared_ids: &[String],
    spec: &ChildModuleSpec<'_>,
    data: &[(u32, &[u8])],
) -> Result<(), SplitError> {
    module.type_hash.hash(hash);
    plan.indirect_table.table_idx().hash(hash);
    plan.indirect_table.table_limits().hash(hash);
    spec.uses_memory.then(|| module.memory0_type()).hash(hash);
    // These ordered lists also define the complete child_function_indices remapping.
    spec.imported_primary_funcs.hash(hash);
    for &orig in spec.imported_primary_funcs {
        (
            plan.orig_to_primary_func.get(&orig),
            module.func_type_idx(orig)?,
        )
            .hash(hash);
    }
    spec.imported_shared_funcs.len().hash(hash);
    for &(group, orig) in spec.imported_shared_funcs {
        let (id, index) = spec.shared_import(plan, shared_ids, group, orig)?;
        (orig, id, index, module.func_type_idx(orig)?).hash(hash);
    }
    spec.imported_primary_globals.hash(hash);
    for &orig in spec.imported_primary_globals {
        module.global_type(orig)?.hash(hash);
    }
    spec.exported_func_indices.hash(hash);
    spec.table_slots.hash(hash);
    spec.defined_orig_funcs.hash(hash);
    for &orig in spec.defined_orig_funcs {
        let def = (orig - module.num_imported_funcs()) as usize;
        module.func_type_idx(orig)?.hash(hash);
        module.code_bodies[def].as_bytes().hash(hash);
    }
    data.hash(hash);
    Ok(())
}
