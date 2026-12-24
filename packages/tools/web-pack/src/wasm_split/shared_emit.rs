//! `shared.wasm` common-chunk binary emission and shared active element-section encoding.

use std::borrow::Cow;
use std::collections::HashMap;

use wasm_encoder::reencode::{Reencode, utils as reencode_utils};
use wasm_encoder::{
    CodeSection, ConstExpr, DataSection, ElementSection, Elements, EntityType, ExportKind,
    ExportSection, FunctionSection, ImportSection, Module, RefType, TableType, TypeSection,
};

use super::data_emit::build_secondary_data_segments;
use super::emit::SecondaryReencoder;
use super::graph::{SharedPlan, SplitPlan};
use super::parse::ParsedModule;
use super::{
    SPLIT_ENV_MODULE, SPLIT_FN_EXPORT_PREFIX, SPLIT_GLOBAL_EXPORT_PREFIX, SPLIT_MEMORY_EXPORT,
    SPLIT_SHARED_FN_EXPORT_PREFIX, SPLIT_TABLE_EXPORT, SplitError,
};

pub(crate) fn emit_shared(
    module: &ParsedModule<'_>,
    plan: &SplitPlan,
    shared: &SharedPlan,
) -> Result<(Vec<u8>, usize), SplitError> {
    let mut global_map = HashMap::new();
    for (imp_idx, &orig_g) in shared.imported_primary_globals.iter().enumerate() {
        global_map.insert(orig_g, imp_idx as u32);
    }

    let mut reenc = SecondaryReencoder::new(
        shared.orig_to_shared_func.clone(),
        global_map,
        plan.indirect_table.table_idx(),
    );

    let mut out = Module::new();

    // 1. Type section (1:1 with Primary).
    if !module.rec_groups.is_empty() {
        let mut types = TypeSection::new();
        for group in &module.rec_groups {
            reenc
                .parse_recursive_type_group(types.ty(), group.clone())
                .map_err(|e| SplitError::Encode(format!("shared type section: {e}")))?;
        }
        out.section(&types);
    }

    // 2. Import section: memory (if used), __indirect_function_table, primary funcs, primary globals.
    {
        let mut imports = ImportSection::new();
        if shared.uses_memory {
            let mem0 = module.memory0_type().ok_or_else(|| {
                SplitError::Encode("shared chunk requires memory 0, which does not exist".to_owned())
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
        for &orig_fn in &shared.imported_primary_funcs {
            let primary_idx = plan.orig_to_primary_func[&orig_fn];
            let name = format!("{SPLIT_FN_EXPORT_PREFIX}{primary_idx}");
            let ty_idx = module.func_type_idx(orig_fn)?;
            imports.import(SPLIT_ENV_MODULE, &name, EntityType::Function(ty_idx));
        }
        for &orig_g in &shared.imported_primary_globals {
            let name = format!("{SPLIT_GLOBAL_EXPORT_PREFIX}{orig_g}");
            let g_ty = reencode_utils::global_type(&mut reenc, module.global_type(orig_g)?)
                .map_err(|e| SplitError::Encode(format!("shared global import: {e}")))?;
            imports.import(SPLIT_ENV_MODULE, &name, EntityType::Global(g_ty));
        }
        out.section(&imports);
    }

    // 3. Function section.
    if !shared.shared_orig_funcs.is_empty() {
        let mut funcs = FunctionSection::new();
        for &orig_fn in &shared.shared_orig_funcs {
            funcs.function(module.func_type_idx(orig_fn)?);
        }
        out.section(&funcs);
    }

    // 4. Export section: export shared functions referenced by secondary chunks.
    if !shared.exported_shared_funcs.is_empty() {
        let mut exports = ExportSection::new();
        for &sh_idx in &shared.exported_shared_funcs {
            let name = format!("{SPLIT_SHARED_FN_EXPORT_PREFIX}{sh_idx}");
            exports.export(&name, ExportKind::Func, sh_idx);
        }
        out.section(&exports);
    }

    // 5. Element section: active segments patching `__indirect_function_table` for shared slots.
    if !shared.shared_table_slots.is_empty() {
        let elements = encode_active_table_slots(&shared.shared_table_slots, &mut reenc);
        out.section(&elements);
    }

    // 6. Code section.
    if !shared.shared_orig_funcs.is_empty() {
        let num_imp_funcs = module.num_imported_funcs();
        let mut code = CodeSection::new();
        for &orig_fn in &shared.shared_orig_funcs {
            let def_idx = (orig_fn - num_imp_funcs) as usize;
            reenc
                .parse_function_body(&mut code, module.code_bodies[def_idx].clone())
                .map_err(|e| {
                    SplitError::Encode(format!("shared code body for orig func {orig_fn}: {e}"))
                })?;
        }
        out.section(&code);
    }

    // 7. Data section: active memory-0 segments for shared `.rodata`.
    let (sh_data_segs, shared_data_bytes) =
        build_secondary_data_segments(module, &shared.shared_data_ranges)?;
    if !sh_data_segs.is_empty() {
        let mut datas = DataSection::new();
        for (addr, bytes) in &sh_data_segs {
            datas.active(0, &ConstExpr::i32_const(*addr as i32), bytes.iter().copied());
        }
        out.section(&datas);
    }

    reenc.take_error()?;
    Ok((out.finish(), shared_data_bytes))
}

pub(crate) fn encode_active_table_slots(
    sorted_slots: &[(u32, u32)],
    reenc: &mut SecondaryReencoder,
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
