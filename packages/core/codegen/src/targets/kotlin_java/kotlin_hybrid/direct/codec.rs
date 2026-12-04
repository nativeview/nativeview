//! Positional `nativeview-codec` wire encoder/decoder codegen for Android Kotlin (`io.github.nativeview.host.WireCodec`).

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
            writeln!(out, "{indent}    val _nvBw{depth} = BinWriter()");
            writeln!(out, "{indent}    {expr}.writeTo(_nvBw{depth})");
            writeln!(out, "{indent}    {w}.putBytes(_nvBw{depth}.toByteArray())");
            writeln!(out, "{indent}}}");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val _nvOv{depth} = {expr}");
            writeln!(out, "{indent}    if (_nvOv{depth} != null) {{");
            writeln!(out, "{indent}        {w}.putBool(true)");
            emit_kotlin_wire_write(
                out,
                &format!("{indent}        "),
                w,
                &format!("_nvOv{depth}"),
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
            writeln!(out, "{indent}    val _nvSeq{depth} = {expr}");
            writeln!(out, "{indent}    {w}.putU32(_nvSeq{depth}.size)");
            writeln!(out, "{indent}    for (_nvEl{depth} in _nvSeq{depth}) {{");
            emit_kotlin_wire_write(
                out,
                &format!("{indent}        "),
                w,
                &format!("_nvEl{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, len } => {
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val _nvArr{depth} = {expr}");
            writeln!(
                out,
                "{indent}    if (_nvArr{depth}.size != {len}) throw WireCodec.DirectException(WireCodec.ModStatus.CODEC.code, \"fixed array length mismatch\")"
            );
            writeln!(out, "{indent}    for (_nvEl{depth} in _nvArr{depth}) {{");
            emit_kotlin_wire_write(
                out,
                &format!("{indent}        "),
                w,
                &format!("_nvEl{depth}"),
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
            writeln!(out, "{indent}        val _nvOv{depth}: {}", kotlin_type(inner));
            emit_kotlin_wire_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nvOv{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}        _nvOv{depth}");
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
            writeln!(out, "{indent}    val _nvN{depth} = {r}.readU32()");
            writeln!(
                out,
                "{indent}    if (_nvN{depth} < 0 || _nvN{depth} > WireCodec.DEFAULT_MAX_ITEMS) throw WireCodec.DirectException(WireCodec.ModStatus.CODEC.code, \"list length out of bounds\")"
            );
            if min_elem > 0 {
                writeln!(out, "{indent}    val _nvMaxFit{depth} = {r}.remaining() / {min_elem}");
                writeln!(
                    out,
                    "{indent}    if (_nvN{depth} > _nvMaxFit{depth}) throw WireCodec.DirectException(WireCodec.ModStatus.CODEC.code, \"truncated list\")"
                );
                writeln!(
                    out,
                    "{indent}    val _nvList{depth} = ArrayList<{elem}>(minOf(_nvN{depth}, _nvMaxFit{depth}))"
                );
            } else {
                writeln!(out, "{indent}    val _nvList{depth} = ArrayList<{elem}>()");
            }
            writeln!(out, "{indent}    repeat(_nvN{depth}) {{");
            writeln!(out, "{indent}        val _nvEl{depth}: {elem}");
            emit_kotlin_wire_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nvEl{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}        _nvList{depth}.add(_nvEl{depth})");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {dst} = _nvList{depth}");
            writeln!(out, "{indent}}} finally {{");
            writeln!(out, "{indent}    {r}.leaveDepth()");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, len } => {
            let elem_kt = kotlin_type(elem);
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val _nvList{depth} = ArrayList<{elem_kt}>({len})");
            writeln!(out, "{indent}    repeat({len}) {{");
            writeln!(out, "{indent}        val _nvEl{depth}: {elem_kt}");
            emit_kotlin_wire_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nvEl{depth}"),
                elem,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}        _nvList{depth}.add(_nvEl{depth})");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {dst} = _nvList{depth}");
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

/// Kotlin type of a direct-host `_nvDispatch*` parameter (matching `jni_sig_direct_host_param`).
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

/// Method name of the internal Kotlin host dispatcher (`_nvDispatch<Pascal>`).
pub(crate) fn kt_dispatch_method_name(method_name: &str) -> String {
    format!("_nvDispatch{}", to_pascal_case(method_name))
}
