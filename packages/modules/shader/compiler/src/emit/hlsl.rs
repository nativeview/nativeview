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
    let (module_cow, info_cow, ep_name): (Cow<'_, Module>, Cow<'_, ModuleInfo>, String) =
        if reflection.entry_point == "main" || reflection.entry_point == "fs_main" {
            (
                Cow::Borrowed(module),
                Cow::Borrowed(info),
                reflection.entry_point.clone(),
            )
        } else {
            let mut cloned = module.clone();
            for (_, func) in cloned.functions.iter_mut() {
                if func.name.as_deref() == Some("fs_main") {
                    func.name = Some("_nv_fs_main_helper".to_owned());
                }
            }
            if let Some(ep) = cloned.entry_points.get_mut(contract.entry_point_index) {
                ep.name = "fs_main".to_owned();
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
                "fs_main".to_owned(),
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
        entry_point: Some((ShaderStage::Fragment, ep_name)),
        multisampled: false,
    };

    let mut out = String::new();
    let mut writer = hlsl::Writer::new(&mut out, &options, &pipeline_options);
    writer
        .write(&module_cow, &info_cow, None)
        .map_err(|err| CompileError::Emit {
            language: ShaderLanguage::Hlsl,
            message: err.to_string(),
        })?;

    Ok(out)
}
