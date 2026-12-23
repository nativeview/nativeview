//! `wasm_encoder::reencode`-based Primary and Secondary chunk binary emission.

use std::collections::{BTreeMap, HashMap, HashSet};

use wasm_encoder::reencode::{Reencode, utils as reencode_utils};
use wasm_encoder::{
    CodeSection, ConstExpr, DataCountSection, DataSection, EntityType, ExportSection, Function,
    FunctionSection, GlobalSection, ImportSection, Instruction, MemorySection, Module, RefType,
    StartSection, TableSection, TableType, TagSection, TypeSection,
};
use wasmparser::ExternalKind;

use super::data_emit::{
    build_primary_data_segments, build_secondary_data_segments, emit_primary_elements,
    encode_primary_data_section, ensure_primary_export,
};
use super::graph::{ChunkPlan, IndirectTablePlanReexport as IndirectTablePlan, SplitPlan};
use super::parse::ParsedModule;
use super::shared_emit::{emit_shared, encode_active_table_slots};
use super::{
    SPLIT_ENV_MODULE, SPLIT_FN_EXPORT_PREFIX, SPLIT_GLOBAL_EXPORT_PREFIX, SPLIT_MEMORY_EXPORT,
    SPLIT_SHARED_FN_EXPORT_PREFIX, SPLIT_SHARED_MODULE, SPLIT_TABLE_EXPORT, SharedChunkOutput,
    SplitChunkOutput, SplitError, SplitOutput,
};

pub(crate) fn emit_split_modules(
    module: &ParsedModule<'_>,
    plan: &SplitPlan,
) -> Result<SplitOutput, SplitError> {
    let primary = emit_primary(module, plan)?;
    let shared = match plan.shared {
        Some(ref sp) => {
            let (wasm, shared_data_bytes) = emit_shared(module, plan, sp)?;
            Some(SharedChunkOutput {
                wasm,
                shared_funcs: sp.shared_orig_funcs.len(),
                shared_data_bytes,
                shared_table_slots: sp.shared_table_slots.len(),
                imported_primary_funcs: sp.imported_primary_funcs.len(),
                imported_primary_globals: sp.imported_primary_globals.len(),
            })
        }
        None => None,
    };
    let mut chunks = BTreeMap::new();
    for chunk_plan in &plan.chunks {
        let (wasm, exclusive_data_bytes) = emit_secondary(module, plan, chunk_plan)?;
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
                depends_on_shared: chunk_plan.depends_on_shared,
            },
        );
    }

    Ok(SplitOutput {
        primary,
        shared,
        chunks,
        total_defined_funcs: module.defined_func_types.len(),
        primary_defined_funcs: plan.primary_kept_def_indices.len(),
    })
}

struct PrimaryReencoder<'a> {
    func_map: &'a HashMap<u32, u32>,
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
                self.error
                    .get_or_insert_with(|| format!("Primary missing remapped function index {func}"));
                func
            }
        }
    }
}

fn emit_primary(module: &ParsedModule<'_>, plan: &SplitPlan) -> Result<Vec<u8>, SplitError> {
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
        let mut existing: HashMap<String, (ExternalKind, u32)> = HashMap::new();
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

    // 10. Element section (remapped; chunk-exclusive `elem[0]` slots left null via split runs).
    if !module.elements.is_empty() {
        let elements = emit_primary_elements(module, plan, &mut reenc)?;
        if !elements.is_empty() {
            out.section(&elements);
        }
    }

    // 11. DataCount section (when present in input; reflects post-partition segment count).
    let primary_data_segs = build_primary_data_segments(module, &plan.partitioned_data_ranges)?;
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

    // 13. Data section (chunk-exclusive DataObject intervals carved out into secondary chunks).
    if !primary_data_segs.is_empty() {
        let datas = encode_primary_data_section(&mut reenc, &primary_data_segs)?;
        out.section(&datas);
    }

    reenc.take_error()?;
    Ok(out.finish())
}

pub(crate) struct SecondaryReencoder {
    func_map: HashMap<u32, u32>,
    global_map: HashMap<u32, u32>,
    dispatch_table_idx: u32,
    error: Option<String>,
}

impl SecondaryReencoder {
    pub(crate) fn new(
        func_map: HashMap<u32, u32>,
        global_map: HashMap<u32, u32>,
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

impl Reencode for SecondaryReencoder {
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
    chunk: &ChunkPlan,
) -> Result<(Vec<u8>, usize), SplitError> {
    let mut func_map = HashMap::new();
    let mut next_fn_idx = 0u32;
    for &orig_fn in &chunk.imported_primary_funcs {
        func_map.insert(orig_fn, next_fn_idx);
        next_fn_idx += 1;
    }
    for &orig_fn in &chunk.imported_shared_funcs {
        func_map.insert(orig_fn, next_fn_idx);
        next_fn_idx += 1;
    }
    for &orig_fn in &chunk.exclusive_orig_funcs {
        func_map.insert(orig_fn, next_fn_idx);
        next_fn_idx += 1;
    }

    let mut global_map = HashMap::new();
    for (imp_idx, &orig_g) in chunk.imported_primary_globals.iter().enumerate() {
        global_map.insert(orig_g, imp_idx as u32);
    }

    let mut reenc = SecondaryReencoder {
        func_map,
        global_map,
        dispatch_table_idx: plan.indirect_table.table_idx(),
        error: None,
    };

    let mut out = Module::new();

    // 1. Type section (1:1 with Primary so CallIndirect / BlockType type indices stay valid).
    if !module.rec_groups.is_empty() {
        let mut types = TypeSection::new();
        for group in &module.rec_groups {
            reenc
                .parse_recursive_type_group(types.ty(), group.clone())
                .map_err(|e| {
                    SplitError::Encode(format!("chunk '{}' type section: {e}", chunk.chunk_id))
                })?;
        }
        out.section(&types);
    }

    // 2. Import section: memory (if used), __indirect_function_table, primary funcs, primary globals.
    {
        let mut imports = ImportSection::new();

        if chunk.uses_memory {
            let mem0 = module.memory0_type().ok_or_else(|| {
                SplitError::Encode(format!(
                    "chunk '{}' requires memory 0, which does not exist",
                    chunk.chunk_id
                ))
            })?;
            imports.import(
                SPLIT_ENV_MODULE,
                SPLIT_MEMORY_EXPORT,
                EntityType::Memory(reencode_utils::memory_type(&mut reenc, mem0)),
            );
        }

        let (tbl_min, tbl_max) = plan.indirect_table.table_limits();
        imports.import(
            SPLIT_ENV_MODULE,
            SPLIT_TABLE_EXPORT,
            EntityType::Table(TableType {
                element_type: RefType::FUNCREF,
                minimum: tbl_min,
                maximum: tbl_max,
                table64: false,
                shared: false,
            }),
        );

        let mut seen_imports = HashSet::new();
        for &orig_fn in &chunk.imported_primary_funcs {
            let primary_idx = plan.orig_to_primary_func[&orig_fn];
            let name = format!("{SPLIT_FN_EXPORT_PREFIX}{primary_idx}");
            debug_assert!(seen_imports.insert(name.clone()));
            let ty_idx = module.func_type_idx(orig_fn)?;
            imports.import(SPLIT_ENV_MODULE, &name, EntityType::Function(ty_idx));
        }

        if !chunk.imported_shared_funcs.is_empty() {
            let shared_plan = plan.shared.as_ref().ok_or_else(|| {
                SplitError::Encode(format!(
                    "chunk '{}' imports shared functions but no shared chunk was planned",
                    chunk.chunk_id
                ))
            })?;
            for &orig_fn in &chunk.imported_shared_funcs {
                let sh_idx = shared_plan.orig_to_shared_func[&orig_fn];
                let name = format!("{SPLIT_SHARED_FN_EXPORT_PREFIX}{sh_idx}");
                let ty_idx = module.func_type_idx(orig_fn)?;
                imports.import(SPLIT_SHARED_MODULE, &name, EntityType::Function(ty_idx));
            }
        }

        for &orig_g in &chunk.imported_primary_globals {
            let name = format!("{SPLIT_GLOBAL_EXPORT_PREFIX}{orig_g}");
            let g_ty = reencode_utils::global_type(&mut reenc, module.global_type(orig_g)?)
                .map_err(|e| {
                    SplitError::Encode(format!("chunk '{}' global import: {e}", chunk.chunk_id))
                })?;
            imports.import(SPLIT_ENV_MODULE, &name, EntityType::Global(g_ty));
        }

        out.section(&imports);
    }

    // 3. Function section: only this chunk's exclusive functions.
    {
        let mut funcs = FunctionSection::new();
        for &orig_fn in &chunk.exclusive_orig_funcs {
            funcs.function(module.func_type_idx(orig_fn)?);
        }
        out.section(&funcs);
    }

    // 4. Element section: active segments patching `__indirect_function_table` with this chunk's
    //    split root AND every chunk-exclusive `elem[0]` slot (grouped into contiguous runs).
    {
        let mut all_slots: Vec<(u32, u32)> =
            Vec::with_capacity(chunk.exclusive_table_slots.len() + 1);
        all_slots.extend_from_slice(&chunk.exclusive_table_slots);
        all_slots.push((chunk.table_slot, chunk.split_root_orig_func));
        all_slots.sort_unstable_by_key(|&(slot, _)| slot);
        let elements = encode_active_table_slots(&all_slots, &mut reenc);
        out.section(&elements);
    }

    // 5. Code section: reencoded exclusive function bodies.
    {
        let num_imp_funcs = module.num_imported_funcs();
        let mut code = CodeSection::new();
        for &orig_fn in &chunk.exclusive_orig_funcs {
            let def_idx = (orig_fn - num_imp_funcs) as usize;
            reenc
                .parse_function_body(&mut code, module.code_bodies[def_idx].clone())
                .map_err(|e| {
                    SplitError::Encode(format!(
                        "chunk '{}' code body for orig func {orig_fn}: {e}",
                        chunk.chunk_id
                    ))
                })?;
        }
        out.section(&code);
    }

    // 6. Data section: active memory-0 segments populating chunk-exclusive static data at its
    //    original addresses upon instantiation.
    let (sec_data_segs, exclusive_data_bytes) =
        build_secondary_data_segments(module, &chunk.exclusive_data_ranges)?;
    if !sec_data_segs.is_empty() {
        let mut datas = DataSection::new();
        for (addr, bytes) in &sec_data_segs {
            datas.active(0, &ConstExpr::i32_const(*addr as i32), bytes.iter().copied());
        }
        out.section(&datas);
    }

    reenc.take_error()?;
    Ok((out.finish(), exclusive_data_bytes))
}

/// Surfaces the first error a reencoder recorded while its `Reencode` callbacks could not fail.
fn take_encode_error(error: &mut Option<String>) -> Result<(), SplitError> {
    error.take().map_or(Ok(()), |err| Err(SplitError::Encode(err)))
}
