//! SkSL (`SkRuntimeEffect`) and Android AGSL (`RuntimeShader`) dialect over the shared C-like
//! Naga IR emitter.

use std::fmt::Write as _;

use naga::valid::ModuleInfo;
use naga::{Module, Scalar, ScalarKind, VectorSize};
use nativeview_shader::ShaderLanguage;

use crate::CompileError;
use crate::emit::clike::{ClikeDialect, emit_clike, is_reserved_clike_ident};
use crate::reflect::{FragmentContract, ShaderReflection, UniformFieldKind};

struct SkslDialect;

pub(crate) fn emit_sksl(
    module: &Module,
    info: &ModuleInfo,
    reflection: &ShaderReflection,
    contract: &FragmentContract,
) -> Result<String, CompileError> {
    emit_clike(&SkslDialect, module, info, reflection, contract)
}

impl ClikeDialect for SkslDialect {
    fn language(&self) -> ShaderLanguage {
        ShaderLanguage::Sksl
    }

    fn write_header(&self, _out: &mut String, _reflection: &ShaderReflection) {}

    fn scalar_type(&self, scalar: Scalar) -> Result<&'static str, String> {
        match (scalar.kind, scalar.width) {
            (ScalarKind::Float, 4) => Ok("float"),
            (ScalarKind::Sint, 4) => Ok("int"),
            (ScalarKind::Uint, 4) => Err(
                "SkSL ES2 does not support unsigned 32-bit integers (u32); use i32 for SkSL/AGSL"
                    .to_owned(),
            ),
            (ScalarKind::Bool, _) => Ok("bool"),
            _ => Err(format!("unsupported SkSL scalar type {scalar:?}")),
        }
    }

    fn vector_type(&self, size: VectorSize, scalar: Scalar) -> Result<&'static str, String> {
        match (scalar.kind, scalar.width, size) {
            (ScalarKind::Float, 4, VectorSize::Bi) => Ok("float2"),
            (ScalarKind::Float, 4, VectorSize::Tri) => Ok("float3"),
            (ScalarKind::Float, 4, VectorSize::Quad) => Ok("float4"),
            (ScalarKind::Sint, 4, VectorSize::Bi) => Ok("int2"),
            (ScalarKind::Sint, 4, VectorSize::Tri) => Ok("int3"),
            (ScalarKind::Sint, 4, VectorSize::Quad) => Ok("int4"),
            (ScalarKind::Uint, 4, _) => Err(
                "SkSL ES2 does not support unsigned 32-bit integer vectors (vecN<u32>); use i32"
                    .to_owned(),
            ),
            (ScalarKind::Bool, _, VectorSize::Bi) => Ok("bool2"),
            (ScalarKind::Bool, _, VectorSize::Tri) => Ok("bool3"),
            (ScalarKind::Bool, _, VectorSize::Quad) => Ok("bool4"),
            _ => Err(format!("unsupported SkSL vector type {size:?}x{scalar:?}")),
        }
    }

    fn matrix_type(&self, columns: VectorSize, rows: VectorSize) -> Result<&'static str, String> {
        match (columns, rows) {
            (VectorSize::Bi, VectorSize::Bi) => Ok("float2x2"),
            (VectorSize::Tri, VectorSize::Tri) => Ok("float3x3"),
            (VectorSize::Quad, VectorSize::Quad) => Ok("float4x4"),
            _ => Err(format!(
                "SkSL ES2 only supports square matrices (float2x2, float3x3, float4x4); got {columns:?}x{rows:?}"
            )),
        }
    }

    fn uniform_field_type(&self, kind: UniformFieldKind) -> Result<&'static str, String> {
        match kind {
            UniformFieldKind::Float => Ok("float"),
            UniformFieldKind::Vec2 => Ok("float2"),
            UniformFieldKind::Vec3 => Ok("float3"),
            UniformFieldKind::Vec4 => Ok("float4"),
            UniformFieldKind::Int => Ok("int"),
            UniformFieldKind::Uint => Err(
                "SkSL ES2 does not support unsigned 32-bit uniform fields (u32); use i32"
                    .to_owned(),
            ),
        }
    }

    fn frag_coord_ident(&self) -> &'static str {
        "fragCoord"
    }

    fn write_entry_signature(
        &self,
        out: &mut String,
        _reflection: &ShaderReflection,
        _contract: &FragmentContract,
    ) {
        out.push_str("half4 main(float2 fragCoord) {\n");
    }

    fn write_entry_return(&self, out: &mut String, indent: &str, expr_str: &str) {
        let _ = writeln!(out, "{indent}return half4({expr_str});");
    }

    fn supports_uint(&self) -> bool {
        false
    }

    fn supports_bitwise(&self) -> bool {
        false
    }

    fn supports_int_modulo(&self) -> bool {
        false
    }

    fn supports_es3_matrix_ops(&self) -> bool {
        false
    }

    fn supports_isnan_isinf(&self) -> bool {
        false
    }

    fn supports_switch(&self) -> bool {
        false
    }

    fn supports_array_constructors(&self) -> bool {
        false
    }

    fn is_reserved_ident(&self, name: &str) -> bool {
        is_reserved_clike_ident(name)
    }
}
