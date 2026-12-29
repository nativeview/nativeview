//! Unified child-module (shared & secondary route chunk) binary emission and active
//! element-section encoding.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use wasm_encoder::reencode::{Reencode, utils as reencode_utils};
use wasm_encoder::{
    CodeSection, ConstExpr, DataSection, ElementSection, Elements, EntityType, ExportKind,
    ExportSection, FunctionSection, ImportSection, Module, RefType, TableType, TypeSection,
};

use super::data_emit::build_secondary_data_segments;
use super::emit::SecondaryReencoder;
use super::incremental::{self, SplitCache, Unit};
use super::parse::ParsedModule;
use super::plan::SplitPlan;
use super::{
    SPLIT_ENV_MODULE, SPLIT_FN_EXPORT_PREFIX, SPLIT_GLOBAL_EXPORT_PREFIX, SPLIT_MEMORY_EXPORT,
    SPLIT_SHARED_FN_EXPORT_PREFIX, SPLIT_TABLE_EXPORT, SplitError, shared_import_module_name,
};

/// Parameterized specification for emitting either a lazy shared chunk or a lazy route chunk.
pub(crate) struct ChildModuleSpec<'a> {
    pub label: &'a str,
    pub defined_orig_funcs: &'a [u32],
    pub imported_primary_funcs: &'a [u32],
    pub imported_shared_funcs: &'a [(usize, u32)],
    pub imported_primary_globals: &'a [u32],
    pub exported_func_indices: Option<&'a BTreeSet<u32>>,
    pub table_slots: &'a [(u32, u32)],
    pub data_ranges: &'a [(u32, u32)],
    pub uses_memory: bool,
    pub func_map: Option<&'a BTreeMap<u32, u32>>,
}

impl ChildModuleSpec<'_> {
    pub(super) fn shared_import<'a>(
        &self,
        plan: &SplitPlan,
        emitted_shared_ids: &'a [String],
        dep_g: usize,
        orig_fn: u32,
    ) -> Result<(&'a str, u32), SplitError> {
        let dep_plan = plan.shared_chunks.get(dep_g).ok_or_else(|| {
            SplitError::Encode(format!(
                "{} references out-of-range shared group {dep_g}",
                self.label
            ))
        })?;
        let dep_id = emitted_shared_ids.get(dep_g).ok_or_else(|| {
            SplitError::Encode(format!(
                "{} references unemitted shared group {dep_g}",
                self.label
            ))
        })?;
        let sh_idx = dep_plan
            .orig_to_shared_func
            .get(&orig_fn)
            .copied()
            .ok_or_else(|| {
                SplitError::Encode(format!(
                    "{} missing shared func index for orig func {orig_fn} in group {dep_g}",
                    self.label
                ))
            })?;
        Ok((dep_id, sh_idx))
    }
}

/// Emits a validated child WASM module (shared chunk or route chunk), returning
/// `(wasm_bytes, active_data_bytes)`.
pub(super) fn emit_child_module(
    module: &ParsedModule<'_>,
    plan: &SplitPlan,
    emitted_shared_ids: &[String],
    cache: Option<&mut SplitCache<'_>>,
    unit: Unit,
    spec: ChildModuleSpec<'_>,
) -> Result<(Vec<u8>, usize), SplitError> {
    let (data, size) = build_secondary_data_segments(module, spec.data_ranges)?;
    let wasm = incremental::emit(
        cache,
        unit,
        spec.label,
        |hash| incremental::child_key(hash, module, plan, emitted_shared_ids, &spec, &data),
        || encode_child(module, plan, emitted_shared_ids, &spec, &data),
    )?;
    Ok((wasm, size))
}

fn encode_child(
    module: &ParsedModule<'_>,
    plan: &SplitPlan,
    emitted_shared_ids: &[String],
    spec: &ChildModuleSpec<'_>,
    data_segs: &[(u32, &[u8])],
) -> Result<Vec<u8>, SplitError> {
    let mut global_map = BTreeMap::new();
    for (imp_idx, &orig_g) in spec.imported_primary_globals.iter().enumerate() {
        global_map.insert(orig_g, imp_idx as u32);
    }

    let local;
    let func_map = match spec.func_map {
        Some(shared) => shared,
        None => {
            local = super::plan::child_function_indices(
                spec.imported_primary_funcs,
                spec.imported_shared_funcs,
                spec.defined_orig_funcs,
            );
            &local
        }
    };
    let mut reenc = SecondaryReencoder::new(func_map, global_map, plan.indirect_table.table_idx());
    let mut out = Module::new();

    // 1. Type section (1:1 with Primary so CallIndirect / BlockType type indices stay valid).
    if !module.rec_groups.is_empty() {
        let mut types = TypeSection::new();
        for group in &module.rec_groups {
            reenc
                .parse_recursive_type_group(types.ty(), group.clone())
                .map_err(|e| SplitError::Encode(format!("{} type section: {e}", spec.label)))?;
        }
        out.section(&types);
    }

    // 2. Import section: optional memory, __indirect_function_table, primary funcs, upstream
    //    shared funcs, primary globals.
    {
        let mut imports = ImportSection::new();
        if spec.uses_memory {
            let mem0 = module.memory0_type().ok_or_else(|| {
                SplitError::Encode(format!(
                    "{} requires memory 0, which does not exist",
                    spec.label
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
        for &orig_fn in spec.imported_primary_funcs {
            let primary_idx = plan
                .orig_to_primary_func
                .get(&orig_fn)
                .copied()
                .ok_or_else(|| {
                    SplitError::Encode(format!(
                        "{} missing primary index for orig func {orig_fn}",
                        spec.label
                    ))
                })?;
            let name = format!("{SPLIT_FN_EXPORT_PREFIX}{primary_idx}");
            let ty_idx = module.func_type_idx(orig_fn)?;
            imports.import(SPLIT_ENV_MODULE, &name, EntityType::Function(ty_idx));
        }
        for &(dep_g, orig_fn) in spec.imported_shared_funcs {
            let (dep_id, sh_idx) = spec.shared_import(plan, emitted_shared_ids, dep_g, orig_fn)?;
            let mod_name = shared_import_module_name(dep_id);
            let fn_name = format!("{SPLIT_SHARED_FN_EXPORT_PREFIX}{sh_idx}");
            let ty_idx = module.func_type_idx(orig_fn)?;
            imports.import(&mod_name, &fn_name, EntityType::Function(ty_idx));
        }
        for &orig_g in spec.imported_primary_globals {
            let name = format!("{SPLIT_GLOBAL_EXPORT_PREFIX}{orig_g}");
            let g_ty = reencode_utils::global_type(&mut reenc, module.global_type(orig_g)?)
                .map_err(|e| SplitError::Encode(format!("{} global import: {e}", spec.label)))?;
            imports.import(SPLIT_ENV_MODULE, &name, EntityType::Global(g_ty));
        }
        out.section(&imports);
    }

    // 3. Function section.
    if !spec.defined_orig_funcs.is_empty() {
        let mut funcs = FunctionSection::new();
        for &orig_fn in spec.defined_orig_funcs {
            funcs.function(module.func_type_idx(orig_fn)?);
        }
        out.section(&funcs);
    }

    // 4. Export section (shared chunks export functions imported by downstream chunks).
    if let Some(exported) = spec.exported_func_indices
        && !exported.is_empty()
    {
        let mut exports = ExportSection::new();
        for &sh_idx in exported {
            let name = format!("{SPLIT_SHARED_FN_EXPORT_PREFIX}{sh_idx}");
            exports.export(&name, ExportKind::Func, sh_idx);
        }
        out.section(&exports);
    }

    // 5. Element section: active segments patching `__indirect_function_table`.
    if !spec.table_slots.is_empty() {
        let elements = encode_active_table_slots(spec.table_slots, &mut reenc);
        out.section(&elements);
    }

    // 6. Code section.
    if !spec.defined_orig_funcs.is_empty() {
        let num_imp_funcs = module.num_imported_funcs();
        let mut code = CodeSection::new();
        for &orig_fn in spec.defined_orig_funcs {
            let def_idx = (orig_fn - num_imp_funcs) as usize;
            reenc
                .parse_function_body(&mut code, module.code_bodies[def_idx].clone())
                .map_err(|e| {
                    SplitError::Encode(format!(
                        "{} code body for orig func {orig_fn}: {e}",
                        spec.label
                    ))
                })?;
        }
        out.section(&code);
    }

    // 7. Data section: active memory-0 segments populating static data at original addresses.
    if !data_segs.is_empty() {
        let mut datas = DataSection::new();
        for (addr, bytes) in data_segs {
            datas.active(
                0,
                &ConstExpr::i32_const(*addr as i32),
                bytes.iter().copied(),
            );
        }
        out.section(&datas);
    }

    reenc.take_error()?;
    Ok(out.finish())
}

pub(crate) fn encode_active_table_slots(
    sorted_slots: &[(u32, u32)],
    reenc: &mut SecondaryReencoder<'_>,
) -> ElementSection {
    let mut elements = ElementSection::new();
    let mut run_start = 0u32;
    let mut run_funcs: Vec<u32> = Vec::new();
    for &(slot, orig_fn) in sorted_slots {
        let sec_fn = reenc.function_index(orig_fn);
        if !run_funcs.is_empty() && slot != run_start + run_funcs.len() as u32 {
            elements.active(
                Some(0),
                &ConstExpr::i32_const(run_start as i32),
                Elements::Functions(Cow::Borrowed(&run_funcs)),
            );
            run_funcs.clear();
        }
        if run_funcs.is_empty() {
            run_start = slot;
        }
        run_funcs.push(sec_fn);
    }
    if !run_funcs.is_empty() {
        elements.active(
            Some(0),
            &ConstExpr::i32_const(run_start as i32),
            Elements::Functions(Cow::Borrowed(&run_funcs)),
        );
    }
    elements
}
