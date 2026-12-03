//! Positional `nve-codec` wire encoder/decoder codegen for Android Kotlin (`dev.nve.host.WireCodec`).

use crate::naming::to_pascal_case;
use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::{
    camel_enum_wire_write_method, camel_wire_write_method, enum_repr, wire_min_bytes,
};
use crate::writer::CodeWriter;

use super::super::type_helpers::kotlin_type;

/// Emits Kotlin statements writing `expr` of type `ty` into `WireCodec.Writer` `w`.
pub(crate) fn emit_kotlin_wire_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
    depth: usize,
) {
    if let Some(method) = camel_wire_write_method(ty) {
        writeln!(out, "{indent}{w}.{method}({expr})");
        return;
    }
    match ty {
        HybridType::Enum(name) => {
            let method = camel_enum_wire_write_method(spec, name);
            writeln!(out, "{indent}{w}.{method}({expr}.rawValue)");
        }
        HybridType::Struct(_) => writeln!(out, "{indent}{expr}.encodeWire({w})"),
        HybridType::Value => {
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val _nveBw{depth} = BinWriter()");
            writeln!(out, "{indent}    {expr}.writeTo(_nveBw{depth})");
            writeln!(out, "{indent}    {w}.putBytes(_nveBw{depth}.toByteArray())");
            writeln!(out, "{indent}}}");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val _nveOv{depth} = {expr}");
            writeln!(out, "{indent}    if (_nveOv{depth} != null) {{");
            writeln!(out, "{indent}        {w}.putBool(true)");
            emit_kotlin_wire_write(
                out,
                &format!("{indent}        "),
                w,
                &format!("_nveOv{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}    }} else {{");
            writeln!(out, "{indent}        {w}.putBool(false)");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val _nveSeq{depth} = {expr}");
            writeln!(out, "{indent}    {w}.putU32(_nveSeq{depth}.size)");
            writeln!(out, "{indent}    for (_nveEl{depth} in _nveSeq{depth}) {{");
            emit_kotlin_wire_write(
                out,
                &format!("{indent}        "),
                w,
                &format!("_nveEl{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, len } => {
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val _nveArr{depth} = {expr}");
            writeln!(
                out,
                "{indent}    if (_nveArr{depth}.size != {len}) throw WireCodec.DirectException(WireCodec.ModStatus.CODEC.code, \"fixed array length mismatch\")"
            );
            writeln!(out, "{indent}    for (_nveEl{depth} in _nveArr{depth}) {{");
            emit_kotlin_wire_write(
                out,
                &format!("{indent}        "),
                w,
                &format!("_nveEl{depth}"),
                elem,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}}}");
        }
        _ => {}
    }
}

/// Emits Kotlin statements reading a `ty` from `WireCodec.Reader` `r` into `dst`.
pub(crate) fn emit_kotlin_wire_read(
    out: &mut CodeWriter,
    indent: &str,
    r: &str,
    dst: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
    depth: usize,
) {
    match ty {
        HybridType::Bool => writeln!(out, "{indent}{dst} = {r}.readBool()"),
        HybridType::U8 => writeln!(out, "{indent}{dst} = {r}.readU8()"),
        HybridType::U16 => writeln!(out, "{indent}{dst} = {r}.readU16()"),
        HybridType::U32 => writeln!(out, "{indent}{dst} = {r}.readU32()"),
        HybridType::I32 => writeln!(out, "{indent}{dst} = {r}.readI32()"),
        HybridType::ModStatus => {
            writeln!(out, "{indent}{dst} = WireCodec.ModStatus.decodeCode({r}.readI32()).code");
        }
        HybridType::U64 | HybridType::Usize => writeln!(out, "{indent}{dst} = {r}.readU64()"),
        HybridType::I64 => writeln!(out, "{indent}{dst} = {r}.readI64()"),
        HybridType::F32 => writeln!(out, "{indent}{dst} = {r}.readF32()"),
        HybridType::F64 => writeln!(out, "{indent}{dst} = {r}.readF64()"),
        HybridType::Enum(name) => {
            let method = match enum_repr(spec, name) {
                "u8" => "readU8",
                "u16" => "readU16",
                "i32" => "readI32",
                _ => "readU32",
            };
            writeln!(out, "{indent}{dst} = {name}.fromRaw({r}.{method}())");
        }
        HybridType::String => writeln!(out, "{indent}{dst} = {r}.readStr()"),
        HybridType::Bytes => writeln!(out, "{indent}{dst} = {r}.readBytes()"),
        HybridType::Struct(name) => writeln!(out, "{indent}{dst} = {name}.decodeWire({r})"),
        HybridType::Value => {
            writeln!(out, "{indent}{dst} = DynamicValue.read(BinReader({r}.readBytes()))");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}{r}.enterDepth()");
            writeln!(out, "{indent}try {{");
            writeln!(out, "{indent}    {dst} = if (!{r}.readBool()) null else {{");
            writeln!(out, "{indent}        val _nveOv{depth}: {}", kotlin_type(inner));
            emit_kotlin_wire_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nveOv{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}        _nveOv{depth}");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}}} finally {{");
            writeln!(out, "{indent}    {r}.leaveDepth()");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            let elem = kotlin_type(inner);
            let min_elem = wire_min_bytes(inner, spec);
            writeln!(out, "{indent}{r}.enterDepth()");
            writeln!(out, "{indent}try {{");
            writeln!(out, "{indent}    val _nveN{depth} = {r}.readU32()");
            writeln!(
                out,
                "{indent}    if (_nveN{depth} < 0 || _nveN{depth} > WireCodec.DEFAULT_MAX_ITEMS) throw WireCodec.DirectException(WireCodec.ModStatus.CODEC.code, \"list length out of bounds\")"
            );
            if min_elem > 0 {
                writeln!(out, "{indent}    val _nveMaxFit{depth} = {r}.remaining() / {min_elem}");
                writeln!(
                    out,
                    "{indent}    if (_nveN{depth} > _nveMaxFit{depth}) throw WireCodec.DirectException(WireCodec.ModStatus.CODEC.code, \"truncated list\")"
                );
                writeln!(
                    out,
                    "{indent}    val _nveList{depth} = ArrayList<{elem}>(minOf(_nveN{depth}, _nveMaxFit{depth}))"
                );
            } else {
                writeln!(out, "{indent}    val _nveList{depth} = ArrayList<{elem}>()");
            }
            writeln!(out, "{indent}    repeat(_nveN{depth}) {{");
            writeln!(out, "{indent}        val _nveEl{depth}: {elem}");
            emit_kotlin_wire_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nveEl{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}        _nveList{depth}.add(_nveEl{depth})");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {dst} = _nveList{depth}");
            writeln!(out, "{indent}}} finally {{");
            writeln!(out, "{indent}    {r}.leaveDepth()");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, len } => {
            let elem_kt = kotlin_type(elem);
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val _nveList{depth} = ArrayList<{elem_kt}>({len})");
            writeln!(out, "{indent}    repeat({len}) {{");
            writeln!(out, "{indent}        val _nveEl{depth}: {elem_kt}");
            emit_kotlin_wire_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nveEl{depth}"),
                elem,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}        _nveList{depth}.add(_nveEl{depth})");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {dst} = _nveList{depth}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Void
        | HybridType::Result { .. }
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_)
        | HybridType::Handle(_) => {}
    }
}

/// JNI method signature character(s) for a Kotlin direct-host dispatch parameter.
pub(crate) fn jni_sig_direct_host_param(ty: &HybridType, spec: &HybridFileSpec) -> &'static str {
    use crate::targets::direct_model::{DirectParamKind, classify_direct_param};
    match classify_direct_param(ty, spec) {
        DirectParamKind::Scalar => match ty {
            HybridType::Bool => "Z",
            HybridType::U8
            | HybridType::U16
            | HybridType::I32
            | HybridType::U32
            | HybridType::ModStatus
            | HybridType::Enum(_) => "I",
            HybridType::I64 | HybridType::U64 | HybridType::Usize => "J",
            HybridType::F32 => "F",
            HybridType::F64 => "D",
            HybridType::Struct(_) => "[B",
            _ => "[B",
        },
        DirectParamKind::Str | DirectParamKind::OptStr => "Ljava/lang/String;",
        DirectParamKind::Bytes
        | DirectParamKind::OptBytes
        | DirectParamKind::OptPod { .. }
        | DirectParamKind::WireEncoded => "[B",
    }
}

/// Kotlin type of a direct-host `_nveDispatch*` parameter (matching `jni_sig_direct_host_param`).
pub(crate) fn kt_direct_host_param_type(ty: &HybridType, spec: &HybridFileSpec) -> &'static str {
    use crate::targets::direct_model::{DirectParamKind, classify_direct_param};
    match classify_direct_param(ty, spec) {
        DirectParamKind::Scalar => match super::super::type_helpers::kotlin_jni_param_type(ty) {
            "ByteBuffer" => "ByteArray",
            other => other,
        },
        DirectParamKind::Str => "String",
        DirectParamKind::OptStr => "String?",
        DirectParamKind::Bytes | DirectParamKind::WireEncoded => "ByteArray",
        DirectParamKind::OptBytes | DirectParamKind::OptPod { .. } => "ByteArray?",
    }
}

/// Method name of the internal Kotlin host dispatcher (`_nveDispatch<Pascal>`).
pub(crate) fn kt_dispatch_method_name(method_name: &str) -> String {
    format!("_nveDispatch{}", to_pascal_case(method_name))
}
