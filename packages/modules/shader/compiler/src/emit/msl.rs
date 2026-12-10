//! Apple Metal Shading Language (`MSL 2.3`) backend emitter via `naga::back::msl`.

use naga::back::msl;
use naga::valid::ModuleInfo;
use naga::{Module, ResourceBinding, ShaderStage};
use nativeview_shader::ShaderLanguage;

use crate::CompileError;
use crate::reflect::{FragmentContract, ShaderReflection};

pub(crate) fn emit_msl(
    module: &Module,
    info: &ModuleInfo,
    reflection: &ShaderReflection,
    contract: &FragmentContract,
) -> Result<String, CompileError> {
    let mut ep_resources = msl::EntryPointResources::default();
    if contract.uniform_global.is_some() {
        ep_resources.resources.insert(
            ResourceBinding {
                group: 0,
                binding: 0,
            },
            msl::BindTarget {
                buffer: Some(0),
                ..msl::BindTarget::default()
            },
        );
    }

    let mut per_entry_point_map = msl::EntryPointResourceMap::new();
    per_entry_point_map.insert(reflection.entry_point.clone(), ep_resources);

    let options = msl::Options {
        lang_version: (2, 3),
        per_entry_point_map,
        fake_missing_bindings: false,
        ..msl::Options::default()
    };

    let pipeline_options = msl::PipelineOptions {
        entry_point: Some((ShaderStage::Fragment, reflection.entry_point.clone())),
        ..msl::PipelineOptions::default()
    };

    let (source, translation_info) =
        msl::write_string(module, info, &options, &pipeline_options).map_err(|err| {
            CompileError::Emit {
                language: ShaderLanguage::Msl,
                message: err.to_string(),
            }
        })?;

    for ep_result in translation_info.entry_point_names {
        if let Err(err) = ep_result {
            return Err(CompileError::Emit {
                language: ShaderLanguage::Msl,
                message: err.to_string(),
            });
        }
    }

    Ok(source)
}
