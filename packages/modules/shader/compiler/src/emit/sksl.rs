//! SkSL (`SkRuntimeEffect`) and Android AGSL (`RuntimeShader`) dialect over the shared C-like
//! Naga IR emitter.

use std::fmt::Write as _;

use naga::valid::ModuleInfo;
use naga::{Module, Scalar, ScalarKind, VectorSize};
use nativeview_shader::ShaderLanguage;

use crate::CompileError;
use crate::emit::clike::{ClikeDialect, emit_clike};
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
            (ScalarKind::Sint | ScalarKind::Uint, 4) => Ok("int"),
            (ScalarKind::Bool, _) => Ok("bool"),
            _ => Err(format!("unsupported SkSL scalar type {scalar:?}")),
        }
    }

    fn vector_type(&self, size: VectorSize, scalar: Scalar) -> Result<&'static str, String> {
        match (scalar.kind, scalar.width, size) {
            (ScalarKind::Float, 4, VectorSize::Bi) => Ok("float2"),
            (ScalarKind::Float, 4, VectorSize::Tri) => Ok("float3"),
            (ScalarKind::Float, 4, VectorSize::Quad) => Ok("float4"),
            (ScalarKind::Sint | ScalarKind::Uint, 4, VectorSize::Bi) => Ok("int2"),
            (ScalarKind::Sint | ScalarKind::Uint, 4, VectorSize::Tri) => Ok("int3"),
            (ScalarKind::Sint | ScalarKind::Uint, 4, VectorSize::Quad) => Ok("int4"),
            (ScalarKind::Bool, _, VectorSize::Bi) => Ok("bool2"),
            (ScalarKind::Bool, _, VectorSize::Tri) => Ok("bool3"),
            (ScalarKind::Bool, _, VectorSize::Quad) => Ok("bool4"),
            _ => Err(format!("unsupported SkSL vector type {size:?}x{scalar:?}")),
        }
    }

    fn matrix_type(&self, columns: VectorSize, rows: VectorSize) -> &'static str {
        match (columns, rows) {
            (VectorSize::Bi, VectorSize::Bi) => "float2x2",
            (VectorSize::Bi, VectorSize::Tri) => "float2x3",
            (VectorSize::Bi, VectorSize::Quad) => "float2x4",
            (VectorSize::Tri, VectorSize::Bi) => "float3x2",
            (VectorSize::Tri, VectorSize::Tri) => "float3x3",
            (VectorSize::Tri, VectorSize::Quad) => "float3x4",
            (VectorSize::Quad, VectorSize::Bi) => "float4x2",
            (VectorSize::Quad, VectorSize::Tri) => "float4x3",
            (VectorSize::Quad, VectorSize::Quad) => "float4x4",
        }
    }

    fn uniform_field_type(&self, kind: UniformFieldKind) -> &'static str {
        match kind {
            UniformFieldKind::Float => "float",
            UniformFieldKind::Vec2 => "float2",
            UniformFieldKind::Vec3 => "float3",
            UniformFieldKind::Vec4 => "float4",
            UniformFieldKind::Int | UniformFieldKind::Uint => "int",
        }
    }

    fn frag_coord_ident(&self) -> &'static str {
        "fragCoord"
    }

    fn write_entry_signature(&self, out: &mut String, _reflection: &ShaderReflection) {
        out.push_str("half4 main(float2 fragCoord) {\n");
    }

    fn write_entry_return(&self, out: &mut String, indent: &str, expr_str: &str) {
        let _ = writeln!(out, "{indent}return half4({expr_str});");
    }

    fn supports_uint(&self) -> bool {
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
        matches!(
            name,
            "main"
                | "fragCoord"
                | "half"
                | "half2"
                | "half3"
                | "half4"
                | "half2x2"
                | "half3x3"
                | "half4x4"
                | "float"
                | "float2"
                | "float3"
                | "float4"
                | "float2x2"
                | "float3x3"
                | "float4x4"
                | "int"
                | "int2"
                | "int3"
                | "int4"
                | "uint"
                | "uint2"
                | "uint3"
                | "uint4"
                | "bool"
                | "bool2"
                | "bool3"
                | "bool4"
                | "vec2"
                | "vec3"
                | "vec4"
                | "ivec2"
                | "ivec3"
                | "ivec4"
                | "bvec2"
                | "bvec3"
                | "bvec4"
                | "mat2"
                | "mat3"
                | "mat4"
                | "void"
                | "in"
                | "out"
                | "inout"
                | "uniform"
                | "const"
                | "struct"
                | "if"
                | "else"
                | "for"
                | "while"
                | "do"
                | "switch"
                | "case"
                | "default"
                | "break"
                | "continue"
                | "return"
                | "discard"
                | "true"
                | "false"
                | "shader"
                | "colorFilter"
                | "blender"
                | "sample"
                | "filter"
                | "input"
                | "output"
                | "precision"
                | "lowp"
                | "mediump"
                | "highp"
                | "flat"
                | "noperspective"
                | "layout"
                | "inline"
                | "noinline"
                | "sk_FragCoord"
        )
    }
}
