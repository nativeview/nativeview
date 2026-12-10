//! GLSL ES 3.00 (`#version 300 es`, WebGL2 / GTK / Qt) dialect over the shared C-like Naga IR
//! emitter.

use std::fmt::Write as _;

use naga::valid::ModuleInfo;
use naga::{Module, Scalar, ScalarKind, VectorSize};
use nativeview_shader::ShaderLanguage;

use crate::CompileError;
use crate::emit::clike::{ClikeDialect, emit_clike, is_reserved_clike_ident};
use crate::reflect::{FragmentContract, PositionInput, ShaderReflection, UniformFieldKind};

struct GlslEs300Dialect;

pub(crate) fn emit_glsl_es300(
    module: &Module,
    info: &ModuleInfo,
    reflection: &ShaderReflection,
    contract: &FragmentContract,
) -> Result<String, CompileError> {
    emit_clike(&GlslEs300Dialect, module, info, reflection, contract)
}

impl ClikeDialect for GlslEs300Dialect {
    fn language(&self) -> ShaderLanguage {
        ShaderLanguage::GlslEs300
    }

    fn write_header(&self, out: &mut String, _reflection: &ShaderReflection) {
        out.push_str("#version 300 es\nprecision highp float;\n");
        out.push_str("out vec4 fragColor;\n");
    }

    fn needs_synthetic_resolution(
        &self,
        reflection: &ShaderReflection,
        contract: &FragmentContract,
    ) -> bool {
        contract.position_input != PositionInput::None && !reflection.uses_resolution
    }

    fn scalar_type(&self, scalar: Scalar) -> Result<&'static str, String> {
        match (scalar.kind, scalar.width) {
            (ScalarKind::Float, 4) => Ok("float"),
            (ScalarKind::Sint, 4) => Ok("int"),
            (ScalarKind::Uint, 4) => Ok("uint"),
            (ScalarKind::Bool, _) => Ok("bool"),
            _ => Err(format!("unsupported GLSL ES 3.00 scalar type {scalar:?}")),
        }
    }

    fn vector_type(&self, size: VectorSize, scalar: Scalar) -> Result<&'static str, String> {
        match (scalar.kind, scalar.width, size) {
            (ScalarKind::Float, 4, VectorSize::Bi) => Ok("vec2"),
            (ScalarKind::Float, 4, VectorSize::Tri) => Ok("vec3"),
            (ScalarKind::Float, 4, VectorSize::Quad) => Ok("vec4"),
            (ScalarKind::Sint, 4, VectorSize::Bi) => Ok("ivec2"),
            (ScalarKind::Sint, 4, VectorSize::Tri) => Ok("ivec3"),
            (ScalarKind::Sint, 4, VectorSize::Quad) => Ok("ivec4"),
            (ScalarKind::Uint, 4, VectorSize::Bi) => Ok("uvec2"),
            (ScalarKind::Uint, 4, VectorSize::Tri) => Ok("uvec3"),
            (ScalarKind::Uint, 4, VectorSize::Quad) => Ok("uvec4"),
            (ScalarKind::Bool, _, VectorSize::Bi) => Ok("bvec2"),
            (ScalarKind::Bool, _, VectorSize::Tri) => Ok("bvec3"),
            (ScalarKind::Bool, _, VectorSize::Quad) => Ok("bvec4"),
            _ => Err(format!(
                "unsupported GLSL ES 3.00 vector type {size:?}x{scalar:?}"
            )),
        }
    }

    fn matrix_type(&self, columns: VectorSize, rows: VectorSize) -> Result<&'static str, String> {
        Ok(match (columns, rows) {
            (VectorSize::Bi, VectorSize::Bi) => "mat2",
            (VectorSize::Bi, VectorSize::Tri) => "mat2x3",
            (VectorSize::Bi, VectorSize::Quad) => "mat2x4",
            (VectorSize::Tri, VectorSize::Bi) => "mat3x2",
            (VectorSize::Tri, VectorSize::Tri) => "mat3",
            (VectorSize::Tri, VectorSize::Quad) => "mat3x4",
            (VectorSize::Quad, VectorSize::Bi) => "mat4x2",
            (VectorSize::Quad, VectorSize::Tri) => "mat4x3",
            (VectorSize::Quad, VectorSize::Quad) => "mat4",
        })
    }

    fn uniform_field_type(&self, kind: UniformFieldKind) -> Result<&'static str, String> {
        Ok(match kind {
            UniformFieldKind::Float => "float",
            UniformFieldKind::Vec2 => "vec2",
            UniformFieldKind::Vec3 => "vec3",
            UniformFieldKind::Vec4 => "vec4",
            // WebGL2 `ShaderUniformValue` binds integers via `uniform1i`; cast via `uint(name)` on read.
            UniformFieldKind::Int | UniformFieldKind::Uint => "int",
        })
    }

    fn frag_coord_ident(&self) -> &'static str {
        "_nv_fragCoord"
    }

    fn write_entry_signature(
        &self,
        out: &mut String,
        _reflection: &ShaderReflection,
        contract: &FragmentContract,
    ) {
        out.push_str("void main() {\n");
        if contract.position_input != PositionInput::None {
            out.push_str(
                "    vec2 _nv_fragCoord = vec2(gl_FragCoord.x, iResolution.y - gl_FragCoord.y);\n",
            );
        }
    }

    fn write_entry_return(&self, out: &mut String, indent: &str, expr_str: &str) {
        let _ = writeln!(out, "{indent}fragColor = {expr_str};");
        let _ = writeln!(out, "{indent}return;");
    }

    fn supports_uint(&self) -> bool {
        true
    }

    fn supports_bitwise(&self) -> bool {
        true
    }

    fn supports_int_modulo(&self) -> bool {
        true
    }

    fn supports_es3_matrix_ops(&self) -> bool {
        true
    }

    fn supports_isnan_isinf(&self) -> bool {
        true
    }

    fn supports_switch(&self) -> bool {
        true
    }

    fn supports_array_constructors(&self) -> bool {
        true
    }

    fn is_reserved_ident(&self, name: &str) -> bool {
        is_reserved_clike_ident(name)
    }
}
