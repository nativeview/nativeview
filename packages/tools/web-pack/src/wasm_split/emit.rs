//! `wasm_encoder::reencode`-based Primary, Shared-DAG, and Secondary chunk binary emission.

use std::collections::{BTreeMap, BTreeSet};

use wasm_encoder::reencode::{Reencode, utils as reencode_utils};
use wasm_encoder::{
    CodeSection, DataCountSection, ExportSection, Function, FunctionSection, GlobalSection,
    ImportSection, Instruction, MemorySection, Module, RefType, StartSection, TableSection,
    TableType, TagSection, TypeSection,
};
use wasmparser::ExternalKind;

use crate::compress::content_hash_12;

use super::data_emit::{
    PrimaryDataSeg, build_primary_data_segments, emit_primary_elements,
    encode_primary_data_section, ensure_primary_export,
};
use super::graph::{
    ChunkPlan, IndirectTablePlanReexport as IndirectTablePlan, SplitPlanReexport as SplitPlan,
};
use super::incremental::{self, SplitCache, Unit};
use super::parse::ParsedModule;
use super::shared_emit::{ChildModuleSpec, emit_child_module};
use super::{
    SPLIT_FN_EXPORT_PREFIX, SPLIT_GLOBAL_EXPORT_PREFIX, SPLIT_MEMORY_EXPORT, SPLIT_SHARED_CHUNK_ID,
    SPLIT_SHARED_CHUNK_PREFIX, SPLIT_TABLE_EXPORT, SharedChunkOutput, SplitChunkOutput, SplitError,
    SplitOutput,
};

pub(super) fn emit_split_modules(
    module: &ParsedModule<'_>,
    plan: &SplitPlan,
    mut cache: Option<&mut SplitCache<'_>>,
) -> Result<SplitOutput, SplitError> {
    let primary_data = build_primary_data_segments(module, &plan.partitioned_data_ranges)?;
    let primary = incremental::emit(
        cache.as_deref_mut(),
        Unit::Primary,
        "primary",
        |hash| incremental::primary_key(hash, module, plan, &primary_data),
        || emit_primary(module, plan, &primary_data),
    )?;

    // Emit shared chunks in topological order (0..K) so every downstream shared/route chunk
    // binds the exact content-hashed import module name of its upstream shared dependencies.
    let total_shared = plan.shared_chunks.len();
    let mut emitted_shared_ids: Vec<String> = Vec::with_capacity(total_shared);
    let mut used_shared_ids: BTreeSet<String> = BTreeSet::new();
    let mut shared_chunks: BTreeMap<String, SharedChunkOutput> = BTreeMap::new();

    for (g_idx, sp) in plan.shared_chunks.iter().enumerate() {
        let label = format!("shared[{g_idx}]");
        let (wasm, shared_data_bytes) = emit_child_module(
            module,
            plan,
            &emitted_shared_ids,
            cache.as_deref_mut(),
            Unit::Shared(g_idx),
            ChildModuleSpec {
                label: &label,
                defined_orig_funcs: &sp.shared_orig_funcs,
                imported_primary_funcs: &sp.imported_primary_funcs,
                imported_shared_funcs: &sp.imported_shared_funcs,
                imported_primary_globals: &sp.imported_primary_globals,
                exported_func_indices: Some(&sp.exported_shared_funcs),
                table_slots: &sp.shared_table_slots,
                data_ranges: &sp.shared_data_ranges,
                uses_memory: sp.uses_memory,
                func_map: Some(&sp.orig_to_shared_func),
            },
        )?;
        let content_hash = content_hash_12(&wasm);
        let chunk_id = if total_shared == 1 {
            SPLIT_SHARED_CHUNK_ID.to_owned()
        } else {
            allocate_shared_chunk_id(&content_hash, &mut used_shared_ids)
        };
        let shared_deps: Vec<String> = sp
            .dep_shared_groups
            .iter()
            .filter_map(|&dep_g| emitted_shared_ids.get(dep_g).cloned())
            .collect();

        emitted_shared_ids.push(chunk_id.clone());
        shared_chunks.insert(
            chunk_id.clone(),
            SharedChunkOutput {
                chunk_id,
                content_hash,
                wasm,
                shared_funcs: sp.shared_orig_funcs.len(),
                shared_data_bytes,
                shared_table_slots: sp.shared_table_slots.len(),
                imported_primary_funcs: sp.imported_primary_funcs.len(),
                imported_shared_funcs: sp.imported_shared_funcs.len(),
                imported_primary_globals: sp.imported_primary_globals.len(),
                shared_deps,
                route_users: sp.route_users.clone(),
            },
        );
    }

    let mut chunks = BTreeMap::new();
    for chunk_plan in &plan.chunks {
        let (wasm, exclusive_data_bytes) = emit_secondary(
            module,
            plan,
            &emitted_shared_ids,
            chunk_plan,
            cache.as_deref_mut(),
        )?;
        let shared_deps: Vec<String> = chunk_plan
            .dep_shared_groups
            .iter()
            .filter_map(|&dep_g| emitted_shared_ids.get(dep_g).cloned())
            .collect();
        let depends_on_shared = !shared_deps.is_empty();
        chunks.insert(
            chunk_plan.chunk_id.clone(),
            SplitChunkOutput {
                chunk_id: chunk_plan.chunk_id.clone(),
                wasm,
                exclusive_funcs: chunk_plan.exclusive_orig_funcs.len(),
                exclusive_data_bytes,
                imported_primary_funcs: chunk_plan.imported_primary_funcs.len(),
                imported_shared_funcs: chunk_plan.imported_shared_funcs.len(),
                imported_primary_globals: chunk_plan.imported_primary_globals.len(),
                table_slot: chunk_plan.table_slot,
                depends_on_shared,
                shared_deps,
            },
        );
    }

    let shared = if shared_chunks.len() == 1 {
        shared_chunks.values().next().cloned().map(Box::new)
    } else {
        None
    };

    Ok(SplitOutput {
        primary,
        shared,
        shared_chunks,
        shared_order: emitted_shared_ids,
        chunks,
        total_defined_funcs: module.defined_func_types.len(),
        primary_defined_funcs: plan.primary_kept_def_indices.len(),
    })
}

fn allocate_shared_chunk_id(content_hash: &str, used: &mut BTreeSet<String>) -> String {
    let short = format!(
        "{SPLIT_SHARED_CHUNK_PREFIX}{}",
        &content_hash[..8.min(content_hash.len())]
    );
    if used.insert(short.clone()) {
        return short;
    }
    let full = format!("{SPLIT_SHARED_CHUNK_PREFIX}{content_hash}");
    if used.insert(full.clone()) {
        return full;
    }
    let mut seq = 1usize;
    loop {
        let candidate = format!("{full}_{seq}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        seq += 1;
    }
}

struct PrimaryReencoder<'a> {
    func_map: &'a BTreeMap<u32, u32>,
    error: Option<String>,
}

impl PrimaryReencoder<'_> {
    fn take_error(&mut self) -> Result<(), SplitError> {
        take_encode_error(&mut self.error)
    }
}

impl Reencode for PrimaryReencoder<'_> {
    type Error = std::convert::Infallible;

    fn function_index(&mut self, func: u32) -> u32 {
        match self.func_map.get(&func) {
            Some(&mapped) => mapped,
            None => {
                self.error.get_or_insert_with(|| {
                    format!("Primary missing remapped function index {func}")
                });
                func
            }
        }
    }
}

fn emit_primary(
    module: &ParsedModule<'_>,
    plan: &SplitPlan,
    primary_data_segs: &[PrimaryDataSeg<'_>],
) -> Result<Vec<u8>, SplitError> {
    let mut reenc = PrimaryReencoder {
        func_map: &plan.orig_to_primary_func,
        error: None,
    };
    let mut out = Module::new();

    // 1. Type section (1:1).
    if !module.rec_groups.is_empty() {
        let mut types = TypeSection::new();
        for group in &module.rec_groups {
            reenc
                .parse_recursive_type_group(types.ty(), group.clone())
                .map_err(|e| SplitError::Encode(format!("primary type section: {e}")))?;
        }
        out.section(&types);
    }

    // 2. Import section (1:1).
    if !module.imports.is_empty() {
        let mut imports = ImportSection::new();
        for imp in &module.imports {
            reenc
                .parse_import(&mut imports, *imp)
                .map_err(|e| SplitError::Encode(format!("primary import section: {e}")))?;
        }
        out.section(&imports);
    }

    // 3. Function section (only kept defined functions + split-root trampolines).
    if !plan.primary_kept_def_indices.is_empty() {
        let mut funcs = FunctionSection::new();
        for &def_idx in &plan.primary_kept_def_indices {
            funcs.function(module.defined_func_types[def_idx]);
        }
        out.section(&funcs);
    }

    // 4. Table section (grow existing indirect table or append new dispatch table).
    {
        let mut tables = TableSection::new();
        for (def_idx, table) in module.tables.iter().enumerate() {
            let mut tbl = table.clone();
            if let IndirectTablePlan::GrowExisting {
                def_idx: target_def_idx,
                new_min,
                new_max,
                ..
            } = plan.indirect_table
                && def_idx == target_def_idx
            {
                tbl.ty.initial = new_min;
                tbl.ty.maximum = new_max;
            }
            reenc
                .parse_table(&mut tables, tbl)
                .map_err(|e| SplitError::Encode(format!("primary table section: {e}")))?;
        }
        if let IndirectTablePlan::CreateNew { min, max, .. } = plan.indirect_table {
            tables.table(TableType {
                element_type: RefType::FUNCREF,
                minimum: min,
                maximum: max,
                table64: false,
                shared: false,
            });
        }
        if !tables.is_empty() {
            out.section(&tables);
        }
    }

    // 5. Memory section (1:1).
    if !module.memories.is_empty() {
        let mut memories = MemorySection::new();
        for mem in &module.memories {
            memories.memory(reencode_utils::memory_type(&mut reenc, *mem));
        }
        out.section(&memories);
    }

    // 6. Tag section (1:1).
    if !module.tags.is_empty() {
        let mut tags = TagSection::new();
        for tag in &module.tags {
            tags.tag(reencode_utils::tag_type(&mut reenc, *tag));
        }
        out.section(&tags);
    }

    // 7. Global section (reencoded so any RefFunc in init expr is remapped).
    if !module.globals.is_empty() {
        let mut globals = GlobalSection::new();
        for global in &module.globals {
            reenc
                .parse_global(&mut globals, global.clone())
                .map_err(|e| SplitError::Encode(format!("primary global section: {e}")))?;
        }
        out.section(&globals);
    }

    // 8. Export section (original exports remapped + memory + indirect table + internal symbols).
    {
        let mut exports = ExportSection::new();
        let mut existing: BTreeMap<String, (ExternalKind, u32)> = BTreeMap::new();
        for exp in &module.exports {
            let remapped_idx = reenc.external_index(exp.kind, exp.index);
            existing.insert(exp.name.to_owned(), (exp.kind, remapped_idx));
            reenc.parse_export(&mut exports, *exp);
        }

        if module.memory0_type().is_some() {
            ensure_primary_export(
                &mut exports,
                &mut existing,
                SPLIT_MEMORY_EXPORT,
                ExternalKind::Memory,
                0,
            )?;
        }

        let dispatch_table_idx = plan.indirect_table.table_idx();
        ensure_primary_export(
            &mut exports,
            &mut existing,
            SPLIT_TABLE_EXPORT,
            ExternalKind::Table,
            dispatch_table_idx,
        )?;

        for &primary_fn_idx in &plan.primary_extra_fn_exports {
            let name = format!("{SPLIT_FN_EXPORT_PREFIX}{primary_fn_idx}");
            ensure_primary_export(
                &mut exports,
                &mut existing,
                &name,
                ExternalKind::Func,
                primary_fn_idx,
            )?;
        }

        for &global_idx in &plan.primary_extra_global_exports {
            let name = format!("{SPLIT_GLOBAL_EXPORT_PREFIX}{global_idx}");
            ensure_primary_export(
                &mut exports,
                &mut existing,
                &name,
                ExternalKind::Global,
                global_idx,
            )?;
        }

        if !exports.is_empty() {
            out.section(&exports);
        }
    }

    // 9. Start section (remapped).
    if let Some(start_fn) = module.start {
        let mapped = reenc.function_index(start_fn);
        out.section(&StartSection {
            function_index: mapped,
        });
    }

    // 10. Element section (remapped; partitioned `elem[0]` slots left null via split runs).
    if !module.elements.is_empty() {
        let elements = emit_primary_elements(module, plan, &mut reenc)?;
        if !elements.is_empty() {
            out.section(&elements);
        }
    }

    // 11. DataCount section (when present in input; reflects post-partition segment count).
    if module.data_count.is_some() {
        out.section(&DataCountSection {
            count: primary_data_segs.len() as u32,
        });
    }

    // 12. Code section (trampolines for split roots, reencoded bodies for kept functions).
    if !plan.primary_kept_def_indices.is_empty() {
        let num_imp_funcs = module.num_imported_funcs();
        let dispatch_table_idx = plan.indirect_table.table_idx();
        let mut code = CodeSection::new();

        for &def_idx in &plan.primary_kept_def_indices {
            let orig_func_idx = num_imp_funcs + def_idx as u32;
            if let Some(&slot) = plan.split_root_slots.get(&orig_func_idx) {
                let type_idx = module.defined_func_types[def_idx];
                let func_ty = module.func_type(type_idx)?;
                let mut f = Function::new([]);
                for param_idx in 0..func_ty.params().len() as u32 {
                    f.instruction(&Instruction::LocalGet(param_idx));
                }
                f.instruction(&Instruction::I32Const(slot as i32));
                f.instruction(&Instruction::CallIndirect {
                    type_index: type_idx,
                    table_index: dispatch_table_idx,
                });
                f.instruction(&Instruction::End);
                code.function(&f);
            } else {
                reenc
                    .parse_function_body(&mut code, module.code_bodies[def_idx].clone())
                    .map_err(|e| {
                        SplitError::Encode(format!(
                            "primary code body for func {orig_func_idx}: {e}"
                        ))
                    })?;
            }
        }
        out.section(&code);
    }

    // 13. Data section (partitioned DataObject intervals carved out into shared/route chunks).
    if !primary_data_segs.is_empty() {
        let datas = encode_primary_data_section(&mut reenc, primary_data_segs)?;
        out.section(&datas);
    }

    reenc.take_error()?;
    Ok(out.finish())
}

pub(crate) struct SecondaryReencoder<'a> {
    func_map: &'a BTreeMap<u32, u32>,
    global_map: BTreeMap<u32, u32>,
    dispatch_table_idx: u32,
    error: Option<String>,
}

impl<'a> SecondaryReencoder<'a> {
    pub(crate) fn new(
        func_map: &'a BTreeMap<u32, u32>,
        global_map: BTreeMap<u32, u32>,
        dispatch_table_idx: u32,
    ) -> Self {
        Self {
            func_map,
            global_map,
            dispatch_table_idx,
            error: None,
        }
    }

    pub(crate) fn take_error(&mut self) -> Result<(), SplitError> {
        take_encode_error(&mut self.error)
    }
}

impl Reencode for SecondaryReencoder<'_> {
    type Error = std::convert::Infallible;

    fn function_index(&mut self, func: u32) -> u32 {
        match self.func_map.get(&func) {
            Some(&mapped) => mapped,
            None => {
                self.error.get_or_insert_with(|| {
                    format!("Secondary chunk missing remapped function index {func}")
                });
                func
            }
        }
    }

    fn global_index(&mut self, global: u32) -> u32 {
        match self.global_map.get(&global) {
            Some(&mapped) => mapped,
            None => {
                self.error.get_or_insert_with(|| {
                    format!("Secondary chunk missing remapped global index {global}")
                });
                global
            }
        }
    }

    fn table_index(&mut self, table: u32) -> u32 {
        if table == self.dispatch_table_idx {
            0
        } else {
            self.error.get_or_insert_with(|| {
                format!("Secondary chunk referenced non-dispatch table index {table}")
            });
            table
        }
    }
}

fn emit_secondary(
    module: &ParsedModule<'_>,
    plan: &SplitPlan,
    emitted_shared_ids: &[String],
    chunk: &ChunkPlan,
    cache: Option<&mut SplitCache<'_>>,
) -> Result<(Vec<u8>, usize), SplitError> {
    let mut all_slots: Vec<(u32, u32)> = Vec::with_capacity(chunk.exclusive_table_slots.len() + 1);
    all_slots.extend_from_slice(&chunk.exclusive_table_slots);
    all_slots.push((chunk.table_slot, chunk.split_root_orig_func));
    all_slots.sort_unstable_by_key(|&(slot, _)| slot);

    let label = format!("chunk '{}'", chunk.chunk_id);
    emit_child_module(
        module,
        plan,
        emitted_shared_ids,
        cache,
        Unit::Route(chunk.chunk_id.clone()),
        ChildModuleSpec {
            label: &label,
            defined_orig_funcs: &chunk.exclusive_orig_funcs,
            imported_primary_funcs: &chunk.imported_primary_funcs,
            imported_shared_funcs: &chunk.imported_shared_funcs,
            imported_primary_globals: &chunk.imported_primary_globals,
            exported_func_indices: None,
            table_slots: &all_slots,
            data_ranges: &chunk.exclusive_data_ranges,
            uses_memory: chunk.uses_memory,
            func_map: None,
        },
    )
}

/// Surfaces the first error a reencoder recorded while its `Reencode` callbacks could not fail.
fn take_encode_error(error: &mut Option<String>) -> Result<(), SplitError> {
    error
        .take()
        .map_or(Ok(()), |err| Err(SplitError::Encode(err)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocate_shared_chunk_id_falls_back_on_8hex_and_12hex_hash_collisions() {
        let mut used = BTreeSet::new();
        assert_eq!(
            allocate_shared_chunk_id("abcdef012345", &mut used),
            "__shared_abcdef01"
        );
        // 8-hex prefix collision falls back to full 12-hex hash.
        assert_eq!(
            allocate_shared_chunk_id("abcdef019999", &mut used),
            "__shared_abcdef019999"
        );
        // Identical 12-hex hash collision appends deterministic numeric suffixes.
        assert_eq!(
            allocate_shared_chunk_id("abcdef019999", &mut used),
            "__shared_abcdef019999_1"
        );
        assert_eq!(
            allocate_shared_chunk_id("abcdef019999", &mut used),
            "__shared_abcdef019999_2"
        );
    }
}
