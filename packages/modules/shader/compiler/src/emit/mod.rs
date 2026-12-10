//! Target shader code generation across all 6 [`ShaderSource`] backend languages.

mod clike;
mod glsl;
mod hlsl;
mod msl;
mod sksl;
mod spv;
mod wgsl;

use naga::Module;
use naga::valid::ModuleInfo;
use nativeview_shader::ShaderSource;

use crate::reflect::{FragmentContract, ShaderReflection};
use crate::{CompileError, TargetMask};

pub(crate) use clike::is_reserved_clike_ident as is_reserved_uniform_ident;

pub(crate) fn emit_targets(
    module: &Module,
    info: &ModuleInfo,
    reflection: &ShaderReflection,
    contract: &FragmentContract,
    targets: TargetMask,
) -> Result<ShaderSource, CompileError> {
    let mut source = ShaderSource::new();

    if targets.contains(TargetMask::SKSL) {
        let code = sksl::emit_sksl(module, info, reflection, contract)?;
        source = source.with_sksl(code);
    }
    if targets.contains(TargetMask::GLSL_ES300) {
        let code = glsl::emit_glsl_es300(module, info, reflection, contract)?;
        source = source.with_glsl_es300(code);
    }
    if targets.contains(TargetMask::WGSL) {
        let code = wgsl::emit_wgsl(module, info)?;
        source = source.with_wgsl(code);
    }
    if targets.contains(TargetMask::MSL) {
        let code = msl::emit_msl(module, info, reflection, contract)?;
        source = source.with_msl(code);
    }
    if targets.contains(TargetMask::HLSL) {
        let code = hlsl::emit_hlsl(module, info, reflection, contract)?;
        source = source.with_hlsl(code);
    }
    if targets.contains(TargetMask::SPIRV) {
        let words = spv::emit_spirv(module, info, reflection, contract)?;
        source = source.with_spirv(words);
    }

    Ok(source)
}
