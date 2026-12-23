//! Positional `nativeview-codec` wire encoder/decoder codegen for Android Kotlin (`io.github.nativeview.host.WireCodec`).

use crate::naming::{kotlin_ident, to_pascal_case};
use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::{
    DirectClientMethod, WirePayloadShape, camel_enum_wire_write_method, camel_wire_write_method,
    enum_repr, wire_min_bytes,
};
use crate::writer::CodeWriter;

use super::super::KOTLIN_PACKAGE;
use super::super::type_helpers::{kotlin_qualified_type, kotlin_type};

/// Emits Kotlin statements writing `expr` of type `ty` into `WireCodec.Writer` `w`.
/// Writes one method parameter: `as_string` marks the non-null `String` overload of a bytes
/// parameter, whose optional form is always present.
pub(crate) fn emit_kotlin_param_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    as_string: bool,
    spec: &HybridFileSpec,
) {
    match ty {
        HybridType::Optional(inner) if as_string => {
            writeln!(out, "{indent}{w}.putBool(true)");
            emit_kotlin_wire_write(out, indent, w, expr, inner, spec, 0);
        }
        _ => emit_kotlin_wire_write(out, indent, w, expr, ty, spec, 0),
    }
}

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
        HybridType::Struct(_) | HybridType::TaggedEnum(_) => {
            writeln!(out, "{indent}{expr}.encodeWire({w})")
        }
        HybridType::Box(inner) => {
            emit_kotlin_wire_write(out, indent, w, expr, inner, spec, depth);
        }
        HybridType::Handle(name) if spec.is_serializable_handle(name) => {
            writeln!(out, "{indent}{w}.putU64({expr}.requireRawValue())");
        }
        HybridType::Value => {
            writeln!(out, "{indent}{expr}.writeWireTo({w})");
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
                "{indent}    if (_nvArr{depth}.size != {len}) throw DirectException(WireCodec.ModStatus.CODEC.code, \"fixed array length mismatch\")"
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
            writeln!(out, "{indent}{dst} = {KOTLIN_PACKAGE}.{name}.fromRaw({r}.{method}())");
        }
        HybridType::String => writeln!(out, "{indent}{dst} = {r}.readStr()"),
        HybridType::Bytes => writeln!(out, "{indent}{dst} = {r}.readBytes()"),
        HybridType::Struct(name) | HybridType::TaggedEnum(name) => {
            writeln!(out, "{indent}{dst} = {KOTLIN_PACKAGE}.{name}.decodeWire({r})")
        }
        HybridType::Box(inner) => {
            writeln!(out, "{indent}{r}.enterDepth()");
            writeln!(out, "{indent}try {{");
            emit_kotlin_wire_read(out, &format!("{indent}    "), r, dst, inner, spec, depth + 1);
            writeln!(out, "{indent}}} finally {{");
            writeln!(out, "{indent}    {r}.leaveDepth()");
            writeln!(out, "{indent}}}");
        }
        HybridType::Handle(name) if spec.is_serializable_handle(name) => {
            writeln!(out, "{indent}{dst} = run {{");
            writeln!(out, "{indent}    val _nvH{depth} = {r}.readU64()");
            writeln!(
                out,
                "{indent}    if (_nvH{depth} == 0L) throw DirectException(WireCodec.ModStatus.CODEC.code, \"zero {name} on wire\")"
            );
            writeln!(out, "{indent}    {KOTLIN_PACKAGE}.{name}(_nvH{depth})");
            writeln!(out, "{indent}}}");
        }
        HybridType::Value => {
            writeln!(out, "{indent}{dst} = DynamicValue.readWire({r})");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}{r}.enterDepth()");
            writeln!(out, "{indent}try {{");
            writeln!(out, "{indent}    {dst} = if (!{r}.readBool()) null else {{");
            writeln!(out, "{indent}        val _nvOv{depth}: {}", kotlin_qualified_type(inner));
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
            let elem = kotlin_qualified_type(inner);
            let min_elem = wire_min_bytes(inner, spec);
            writeln!(out, "{indent}{r}.enterDepth()");
            writeln!(out, "{indent}try {{");
            writeln!(out, "{indent}    val _nvN{depth} = {r}.readU32()");
            writeln!(
                out,
                "{indent}    if (_nvN{depth} < 0 || _nvN{depth} > WireCodec.DEFAULT_MAX_ITEMS) throw DirectException(WireCodec.ModStatus.CODEC.code, \"list length out of bounds\")"
            );
            if min_elem > 0 {
                writeln!(out, "{indent}    val _nvMaxFit{depth} = {r}.remaining() / {min_elem}");
                writeln!(
                    out,
                    "{indent}    if (_nvN{depth} > _nvMaxFit{depth}) throw DirectException(WireCodec.ModStatus.CODEC.code, \"truncated list\")"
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
            HybridType::I64 | HybridType::U64 | HybridType::Usize | HybridType::Handle(_) => "J",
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

/// Emits Kotlin statements encoding `cm`'s request arguments into `val _nvReqBytes: ByteArray`.
pub(crate) fn emit_kotlin_encode_req(
    out: &mut CodeWriter,
    indent: &str,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
    mask: &[bool],
) {
    match &cm.req_wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{indent}val _nvReqBytes = WireCodec.EMPTY_BYTES");
        }
        WirePayloadShape::RawStr => {
            let p = kotlin_ident(&cm.spec.params[0].name);
            writeln!(
                out,
                "{indent}val _nvReqBytes = WireCodec.utf8BytesStrict({p})"
            );
        }
        WirePayloadShape::RawBytes => {
            let p = kotlin_ident(&cm.spec.params[0].name);
            writeln!(out, "{indent}val _nvReqBytes = WireCodec.rawBytes({p})");
        }
        WirePayloadShape::OptRawStr => {
            let p = kotlin_ident(&cm.spec.params[0].name);
            writeln!(
                out,
                "{indent}val _nvReqBytes = WireCodec.encodeOptRawStr({p})"
            );
        }
        WirePayloadShape::OptRawBytes => {
            let p = kotlin_ident(&cm.spec.params[0].name);
            writeln!(
                out,
                "{indent}val _nvReqBytes = WireCodec.encodeOptRawBytes({p})"
            );
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{indent}val _nvW = WireCodec.Writer()");
            for (p, as_string) in cm.spec.params.iter().zip(mask) {
                let pname = kotlin_ident(&p.name);
                emit_kotlin_param_write(out, indent, "_nvW", &pname, &p.ty, *as_string, spec);
            }
            writeln!(out, "{indent}val _nvReqBytes = _nvW.toByteArray()");
        }
    }
}

/// Emits Kotlin statements decoding borrowed `ByteBuffer` `_nvReply` into `val _nvDec`.
pub(crate) fn emit_kotlin_decode_reply(
    out: &mut CodeWriter,
    indent: &str,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    let ok_kt = kotlin_type(cm.ok_ty);
    match &cm.reply_wire_shape {
        WirePayloadShape::Empty => {}
        WirePayloadShape::RawStr => {
            writeln!(
                out,
                "{indent}val _nvDec: {ok_kt} = WireCodec.decodeRawStr(_nvReply)"
            );
        }
        WirePayloadShape::RawBytes => {
            writeln!(
                out,
                "{indent}val _nvDec: {ok_kt} = WireCodec.copyRemaining(_nvReply)"
            );
        }
        WirePayloadShape::OptRawStr => {
            writeln!(
                out,
                "{indent}val _nvDec: {ok_kt} = WireCodec.decodeOptRawStr(_nvReply)"
            );
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(
                out,
                "{indent}val _nvDec: {ok_kt} = WireCodec.decodeOptRawBytes(_nvReply)"
            );
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{indent}val _nvR = WireCodec.Reader(_nvReply)");
            writeln!(out, "{indent}val _nvDec: {ok_kt}");
            emit_kotlin_wire_read(out, indent, "_nvR", "_nvDec", cm.ok_ty, spec, 0);
            writeln!(out, "{indent}_nvR.requireEnd()");
        }
    }
}
