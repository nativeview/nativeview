//! Canonical WGSL backend emitter via `naga::back::wgsl`.

use naga::Module;
use naga::back::wgsl::{self, WriterFlags};
use naga::valid::ModuleInfo;
use nativeview_shader::ShaderLanguage;

use crate::CompileError;

pub(crate) fn emit_wgsl(module: &Module, info: &ModuleInfo) -> Result<String, CompileError> {
    wgsl::write_string(module, info, WriterFlags::empty()).map_err(|err| CompileError::Emit {
        language: ShaderLanguage::Wgsl,
        message: err.to_string(),
    })
}
