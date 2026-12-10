//! Direct3D High-Level Shading Language (`HLSL SM 5.0`) backend emitter via `naga::back::hlsl`.

use std::borrow::Cow;

use naga::back::hlsl;
use naga::valid::{Capabilities, ModuleInfo, ValidationFlags, Validator};
use naga::{Module, ResourceBinding, ShaderStage};
use nativeview_shader::ShaderLanguage;

use crate::CompileError;
use crate::reflect::{FragmentContract, ShaderReflection};

pub(crate) fn emit_hlsl(
    module: &Module,
    info: &ModuleInfo,
    reflection: &ShaderReflection,
    contract: &FragmentContract,
) -> Result<String, CompileError> {
    // `nativeview-shader` HLSL validation requires `main` or `fs_main` entry point naming.
    let target_ep = if reflection.entry_point == "main" || reflection.entry_point == "fs_main" {
        reflection.entry_point.as_str()
    } else {
        "fs_main"
    };

    let has_collision = module
        .types
        .iter()
        .any(|(_, ty)| ty.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(target_ep)))
        || module
            .global_variables
            .iter()
            .any(|(_, gv)| gv.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(target_ep)))
        || module
            .constants
            .iter()
            .any(|(_, c)| c.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(target_ep)))
        || module
            .functions
            .iter()
            .any(|(_, f)| f.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(target_ep)));

    let (module_cow, info_cow, ep_name): (Cow<'_, Module>, Cow<'_, ModuleInfo>, String) =
        if reflection.entry_point == target_ep && !has_collision {
            (
                Cow::Borrowed(module),
                Cow::Borrowed(info),
                target_ep.to_owned(),
            )
        } else {
            let mut cloned = module.clone();
            rename_colliding_symbols(&mut cloned, target_ep);
            if let Some(ep) = cloned.entry_points.get_mut(contract.entry_point_index) {
                ep.name = target_ep.to_owned();
            }
            let mut validator = Validator::new(ValidationFlags::all(), Capabilities::empty());
            let new_info = validator
                .validate(&cloned)
                .map_err(|err| CompileError::Emit {
                    language: ShaderLanguage::Hlsl,
                    message: format!("re-validation failed after HLSL entry point rename: {err}"),
                })?;
            (
                Cow::Owned(cloned),
                Cow::Owned(new_info),
                target_ep.to_owned(),
            )
        };

    let mut binding_map = hlsl::BindingMap::new();
    if contract.uniform_global.is_some() {
        binding_map.insert(
            ResourceBinding {
                group: 0,
                binding: 0,
            },
            hlsl::BindTarget {
                space: 0,
                register: 0,
                ..hlsl::BindTarget::default()
            },
        );
    }

    let options = hlsl::Options {
        shader_model: hlsl::ShaderModel::V5_0,
        binding_map,
        fake_missing_bindings: false,
        ..hlsl::Options::default()
    };

    let pipeline_options = hlsl::PipelineOptions {
        entry_point: Some((ShaderStage::Fragment, ep_name.clone())),
        multisampled: false,
    };

    let mut out = String::new();
    let mut writer = hlsl::Writer::new(&mut out, &options, &pipeline_options);
    let reflection_info = writer
        .write(&module_cow, &info_cow, None)
        .map_err(|err| CompileError::Emit {
            language: ShaderLanguage::Hlsl,
            message: err.to_string(),
        })?;

    match reflection_info
        .entry_point_names
        .get(contract.entry_point_index)
    {
        Some(Ok(emitted)) if emitted == &ep_name => Ok(out),
        other => Err(CompileError::Emit {
            language: ShaderLanguage::Hlsl,
            message: format!(
                "HLSL entry point name mismatch: expected `{ep_name}`, got {other:?}"
            ),
        }),
    }
}

fn rename_colliding_symbols(module: &mut Module, target_ep: &str) {
    let mut used_names: Vec<String> = vec![target_ep.to_owned()];
    for (_, ty) in module.types.iter() {
        if let Some(n) = &ty.name {
            used_names.push(n.clone());
        }
    }
    for (_, gv) in module.global_variables.iter() {
        if let Some(n) = &gv.name {
            used_names.push(n.clone());
        }
    }
    for (_, c) in module.constants.iter() {
        if let Some(n) = &c.name {
            used_names.push(n.clone());
        }
    }
    for (_, f) in module.functions.iter() {
        if let Some(n) = &f.name {
            used_names.push(n.clone());
        }
    }

    let mut alloc_unique = |prefix: &str, idx: usize| -> String {
        let mut candidate = format!("{prefix}_{idx}");
        let mut suffix = 0u32;
        while used_names
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&candidate))
        {
            suffix += 1;
            candidate = format!("{prefix}_{idx}_{suffix}");
        }
        used_names.push(candidate.clone());
        candidate
    };

    let colliding_types: Vec<_> = module
        .types
        .iter()
        .filter_map(|(h, ty)| {
            ty.name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(target_ep))
                .then_some(h)
        })
        .collect();
    for ty_h in colliding_types {
        let mut replaced = module.types[ty_h].clone();
        replaced.name = Some(alloc_unique("nv_hlsl_ty", ty_h.index()));
        module.types.replace(ty_h, replaced);
    }

    for (gv_h, gv) in module.global_variables.iter_mut() {
        if gv
            .name
            .as_deref()
            .is_some_and(|n| n.eq_ignore_ascii_case(target_ep))
        {
            gv.name = Some(alloc_unique("nv_hlsl_gv", gv_h.index()));
        }
    }

    for (c_h, c) in module.constants.iter_mut() {
        if c.name
            .as_deref()
            .is_some_and(|n| n.eq_ignore_ascii_case(target_ep))
        {
            c.name = Some(alloc_unique("nv_hlsl_const", c_h.index()));
        }
    }

    for (fn_h, func) in module.functions.iter_mut() {
        if func
            .name
            .as_deref()
            .is_some_and(|n| n.eq_ignore_ascii_case(target_ep))
        {
            func.name = Some(alloc_unique("nv_hlsl_fn", fn_h.index()));
        }
    }
}
