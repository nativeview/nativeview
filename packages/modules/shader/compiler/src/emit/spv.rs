//! Vulkan 1.1 / SPIR-V 1.3 binary word stream emitter via `naga::back::spv`.

use naga::back::spv;
use naga::valid::ModuleInfo;
use naga::{Module, ResourceBinding, ShaderStage};
use nativeview_shader::{ShaderLanguage, validate_spirv_words};

use crate::CompileError;
use crate::reflect::{FragmentContract, ShaderReflection};

pub(crate) fn emit_spirv(
    module: &Module,
    info: &ModuleInfo,
    reflection: &ShaderReflection,
    contract: &FragmentContract,
) -> Result<Vec<u32>, CompileError> {
    let mut binding_map = spv::BindingMap::new();
    if contract.uniform_global.is_some() {
        binding_map.insert(
            ResourceBinding {
                group: 0,
                binding: 0,
            },
            spv::BindingInfo {
                descriptor_set: 0,
                binding: 0,
                binding_array_size: None,
                external_texture: false,
            },
        );
    }

    let options = spv::Options {
        lang_version: (1, 3),
        flags: spv::WriterFlags::ADJUST_COORDINATE_SPACE | spv::WriterFlags::LABEL_VARYINGS,
        fake_missing_bindings: false,
        binding_map,
        ..spv::Options::default()
    };

    let pipeline_options = spv::PipelineOptions {
        shader_stage: ShaderStage::Fragment,
        entry_point: reflection.entry_point.clone(),
    };

    let words =
        spv::write_vec(module, info, &options, Some(&pipeline_options)).map_err(|err| {
            CompileError::Emit {
                language: ShaderLanguage::Spirv,
                message: err.to_string(),
            }
        })?;

    validate_spirv_words(&words).map_err(|err| CompileError::Emit {
        language: ShaderLanguage::Spirv,
        message: err.to_string(),
    })?;

    Ok(words)
}
