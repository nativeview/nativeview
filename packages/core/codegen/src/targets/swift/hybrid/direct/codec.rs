//! Swift 6 positional `WireWriter` / `WireReader` codegen (`nativeview-codec` parity) shared by
//! `types_emitter` and `direct_emitter`.

use crate::naming::swift_ident;
use crate::schema::hybrid::{HybridFileSpec, HybridStructSpec, HybridType};
use crate::targets::direct_model::{enum_repr, wire_min_bytes};
use crate::writer::CodeWriter;

use super::super::codec_emitter::swift_type;
use super::super::swift_label;

pub(crate) fn swift_wire_write_can_throw(ty: &HybridType) -> bool {
    match ty {
        HybridType::Usize
        | HybridType::String
        | HybridType::Bytes
        | HybridType::Struct(_)
        | HybridType::TaggedEnum(_)
        | HybridType::Handle(_)
        | HybridType::Value
        | HybridType::Vec(_)
        | HybridType::FixedArray { .. } => true,
        HybridType::Optional(inner) | HybridType::Box(inner) => swift_wire_write_can_throw(inner),
        _ => false,
    }
}

pub(crate) fn emit_swift_wire_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
    depth: usize,
) {
    match ty {
        HybridType::Void => {}
        HybridType::Bool => writeln!(out, "{indent}{w}.putBool({expr})"),
        HybridType::U8 => writeln!(out, "{indent}{w}.putU8({expr})"),
        HybridType::U16 => writeln!(out, "{indent}{w}.putU16({expr})"),
        HybridType::U32 => writeln!(out, "{indent}{w}.putU32({expr})"),
        HybridType::I32 => writeln!(out, "{indent}{w}.putI32({expr})"),
        HybridType::U64 => writeln!(out, "{indent}{w}.putU64({expr})"),
        HybridType::I64 => writeln!(out, "{indent}{w}.putI64({expr})"),
        HybridType::Usize => {
            writeln!(out, "{indent}guard let _nvUsz{depth} = UInt64(exactly: {expr}) else {{ throw WireCodecError.lenOverflow }}");
            writeln!(out, "{indent}{w}.putU64(_nvUsz{depth})");
        }
        HybridType::F32 => writeln!(out, "{indent}{w}.putF32({expr})"),
        HybridType::F64 => writeln!(out, "{indent}{w}.putF64({expr})"),
        HybridType::ModStatus => writeln!(out, "{indent}{w}.putI32({expr}.rawValue)"),
        HybridType::Enum(name) => {
            let put = match enum_repr(spec, name) {
                "u8" => "putU8",
                "u16" => "putU16",
                "i32" => "putI32",
                _ => "putU32",
            };
            writeln!(out, "{indent}{w}.{put}({expr}.rawValue)");
        }
        HybridType::String => writeln!(out, "{indent}try {w}.putStr({expr})"),
        HybridType::Bytes => writeln!(out, "{indent}try {w}.putBytes({expr})"),
        HybridType::Struct(_) | HybridType::TaggedEnum(_) => {
            writeln!(out, "{indent}try {expr}.encodeWire(into: &{w})")
        }
        HybridType::Value => writeln!(out, "{indent}try {w}.putBytes({expr}.bytes)"),
        HybridType::Box(inner) => {
            emit_swift_wire_write(out, indent, w, expr, inner, spec, depth);
        }
        HybridType::Handle(name) if spec.is_serializable_handle(name) => {
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    let _nvH{depth} = try {expr}.requireRawValue()");
            writeln!(out, "{indent}    {w}.putU64(_nvH{depth})");
            writeln!(out, "{indent}}} catch {{");
            writeln!(
                out,
                "{indent}    throw WireCodecError.invalidHandle(\"{name} handle is closed\")"
            );
            writeln!(out, "{indent}}}");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if let _nvOpt{depth} = {expr} {{");
            writeln!(out, "{indent}    {w}.putBool(true)");
            emit_swift_wire_write(
                out,
                &format!("{indent}    "),
                w,
                &format!("_nvOpt{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}    {w}.putBool(false)");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{indent}try {w}.putLen({expr}.count)");
            writeln!(out, "{indent}for _nvItem{depth} in {expr} {{");
            emit_swift_wire_write(
                out,
                &format!("{indent}    "),
                w,
                &format!("_nvItem{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, len } => {
            writeln!(out, "{indent}guard {expr}.count == {len} else {{ throw WireCodecError.lenOverflow }}");
            writeln!(out, "{indent}for _nvItem{depth} in {expr} {{");
            emit_swift_wire_write(
                out,
                &format!("{indent}    "),
                w,
                &format!("_nvItem{depth}"),
                elem,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}}}");
        }
        _ => {}
    }
}

pub(crate) fn emit_swift_wire_read(
    out: &mut CodeWriter,
    indent: &str,
    r: &str,
    dst: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
    depth: usize,
) {
    match ty {
        HybridType::Void => {}
        HybridType::Bool => writeln!(out, "{indent}{dst} = try {r}.readBool()"),
        HybridType::U8 => writeln!(out, "{indent}{dst} = try {r}.readU8()"),
        HybridType::U16 => writeln!(out, "{indent}{dst} = try {r}.readU16()"),
        HybridType::U32 => writeln!(out, "{indent}{dst} = try {r}.readU32()"),
        HybridType::I32 => writeln!(out, "{indent}{dst} = try {r}.readI32()"),
        HybridType::U64 => writeln!(out, "{indent}{dst} = try {r}.readU64()"),
        HybridType::I64 => writeln!(out, "{indent}{dst} = try {r}.readI64()"),
        HybridType::Usize => {
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    guard let _nvUsz{depth} = Int(exactly: try {r}.readU64()) else {{ throw WireCodecError.lenOverflow }}");
            writeln!(out, "{indent}    {dst} = _nvUsz{depth}");
            writeln!(out, "{indent}}}");
        }
        HybridType::F32 => writeln!(out, "{indent}{dst} = try {r}.readF32()"),
        HybridType::F64 => writeln!(out, "{indent}{dst} = try {r}.readF64()"),
        HybridType::ModStatus => {
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    let _nvMs{depth} = try {r}.readI32()");
            writeln!(out, "{indent}    guard let _nvSt{depth} = ModStatus(rawValue: _nvMs{depth}) else {{ throw WireCodecError.invalidEnum(\"ModStatus\", Int64(_nvMs{depth})) }}");
            writeln!(out, "{indent}    {dst} = _nvSt{depth}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Enum(name) => {
            let read = match enum_repr(spec, name) {
                "u8" => "readU8",
                "u16" => "readU16",
                "i32" => "readI32",
                _ => "readU32",
            };
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    let _nvRaw = try {r}.{read}()");
            writeln!(
                out,
                "{indent}    guard let _nvEnum = {name}(rawValue: _nvRaw) else {{ throw WireCodecError.invalidEnum(\"{name}\", Int64(_nvRaw)) }}"
            );
            writeln!(out, "{indent}    {dst} = _nvEnum");
            writeln!(out, "{indent}}}");
        }
        HybridType::String => writeln!(out, "{indent}{dst} = try {r}.readStr()"),
        HybridType::Bytes => writeln!(out, "{indent}{dst} = try {r}.readBytes()"),
        HybridType::Struct(name) | HybridType::TaggedEnum(name) => {
            writeln!(out, "{indent}{dst} = try {name}.decodeWire(from: &{r})");
        }
        HybridType::Box(inner) => {
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    try {r}.enterDepth()");
            writeln!(out, "{indent}    defer {{ {r}.leaveDepth() }}");
            emit_swift_wire_read(out, &format!("{indent}    "), r, dst, inner, spec, depth + 1);
            writeln!(out, "{indent}}}");
        }
        HybridType::Handle(name) if spec.is_serializable_handle(name) => {
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    let _nvH{depth} = try {r}.readU64()");
            writeln!(
                out,
                "{indent}    guard _nvH{depth} != 0 else {{ throw WireCodecError.invalidHandle(\"zero {name} on wire\") }}"
            );
            writeln!(out, "{indent}    {dst} = {name}(rawValue: _nvH{depth})");
            writeln!(out, "{indent}}}");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    try {r}.enterDepth()");
            writeln!(out, "{indent}    defer {{ {r}.leaveDepth() }}");
            writeln!(out, "{indent}    if try {r}.readBool() {{");
            writeln!(out, "{indent}        let _nvOpt{depth}: {}", swift_type(inner));
            emit_swift_wire_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nvOpt{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}        {dst} = _nvOpt{depth}");
            writeln!(out, "{indent}    }} else {{");
            writeln!(out, "{indent}        {dst} = nil");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            let min_elem = wire_min_bytes(inner, spec);
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    try {r}.enterDepth()");
            writeln!(out, "{indent}    defer {{ {r}.leaveDepth() }}");
            writeln!(out, "{indent}    let _nvCnt{depth} = try {r}.readU32()");
            writeln!(out, "{indent}    guard _nvCnt{depth} <= wireDefaultMaxItems else {{ throw WireCodecError.lenOverflow }}");
            if min_elem > 0 {
                writeln!(out, "{indent}    let _nvMaxFit{depth} = {r}.remaining / {min_elem}");
                writeln!(out, "{indent}    guard UInt64(_nvCnt{depth}) <= UInt64(_nvMaxFit{depth}) else {{ throw WireCodecError.truncated }}");
            }
            writeln!(out, "{indent}    var _nvArr{depth}: [{}] = []", swift_type(inner));
            if min_elem > 0 {
                writeln!(out, "{indent}    _nvArr{depth}.reserveCapacity(Swift.min(Int(_nvCnt{depth}), _nvMaxFit{depth}))");
            }
            writeln!(out, "{indent}    for _ in 0..<_nvCnt{depth} {{");
            writeln!(out, "{indent}        let _nvEl{depth}: {}", swift_type(inner));
            emit_swift_wire_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nvEl{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}        _nvArr{depth}.append(_nvEl{depth})");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {dst} = _nvArr{depth}");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, len } => {
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    var _nvArr{depth}: [{}] = []", swift_type(elem));
            writeln!(out, "{indent}    _nvArr{depth}.reserveCapacity({len})");
            writeln!(out, "{indent}    for _ in 0..<{len} {{");
            writeln!(out, "{indent}        let _nvEl{depth}: {}", swift_type(elem));
            emit_swift_wire_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nvEl{depth}"),
                elem,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}        _nvArr{depth}.append(_nvEl{depth})");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {dst} = _nvArr{depth}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Value => {
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    let _nvDv{depth} = try {r}.readBytes()");
            writeln!(out, "{indent}    do {{ {dst} = try DynamicValue(bytes: _nvDv{depth}) }} catch {{ throw WireCodecError.invalidUtf8 }}");
            writeln!(out, "{indent}}}");
        }
        _ => {}
    }
}

pub(crate) fn emit_swift_struct_wire_methods(
    out: &mut CodeWriter,
    s: &HybridStructSpec,
    spec: &HybridFileSpec,
) {
    writeln!(out);
    writeln!(
        out,
        "    public func encodeWire(into w: inout WireWriter) throws(WireCodecError) {{"
    );
    for f in &s.fields {
        let fname = swift_ident(&f.name);
        emit_swift_wire_write(out, "        ", "w", &format!("self.{fname}"), &f.ty, spec, 0);
    }
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(
        out,
        "    public static func decodeWire(from r: inout WireReader) throws(WireCodecError) -> {} {{",
        s.name
    );
    let mut args = Vec::with_capacity(s.fields.len());
    for (idx, f) in s.fields.iter().enumerate() {
        let var = format!("_nvF{idx}");
        writeln!(out, "        let {var}: {}", swift_type(&f.ty));
        emit_swift_wire_read(out, "        ", "r", &var, &f.ty, spec, 0);
        args.push(format!("{}: {var}", swift_label(&f.name)));
    }
    writeln!(out, "        return {}({})", s.name, args.join(", "));
    writeln!(out, "    }}");
}
