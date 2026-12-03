//! Swift 6 positional `WireWriter` / `WireReader` codegen (`nve-codec` parity) shared by
//! `types_emitter` and `direct_emitter`.

use crate::naming::swift_ident;
use crate::schema::hybrid::{HybridFileSpec, HybridStructSpec, HybridType};
use crate::targets::direct_model::{enum_repr, wire_min_bytes};
use crate::writer::CodeWriter;

use super::super::codec_emitter::swift_type;

pub(crate) fn swift_wire_write_can_throw(ty: &HybridType) -> bool {
    match ty {
        HybridType::Usize
        | HybridType::String
        | HybridType::Bytes
        | HybridType::Struct(_)
        | HybridType::Vec(_)
        | HybridType::FixedArray { .. } => true,
        HybridType::Optional(inner) => swift_wire_write_can_throw(inner),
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
            writeln!(out, "{indent}guard let _nveUsz{depth} = UInt64(exactly: {expr}) else {{ throw WireCodecError.lenOverflow }}");
            writeln!(out, "{indent}{w}.putU64(_nveUsz{depth})");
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
        HybridType::Struct(_) => writeln!(out, "{indent}try {expr}.encodeWire(into: &{w})"),
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if let _nveOpt{depth} = {expr} {{");
            writeln!(out, "{indent}    {w}.putBool(true)");
            emit_swift_wire_write(
                out,
                &format!("{indent}    "),
                w,
                &format!("_nveOpt{depth}"),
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
            writeln!(out, "{indent}for _nveItem{depth} in {expr} {{");
            emit_swift_wire_write(
                out,
                &format!("{indent}    "),
                w,
                &format!("_nveItem{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, len } => {
            writeln!(out, "{indent}guard {expr}.count == {len} else {{ throw WireCodecError.lenOverflow }}");
            writeln!(out, "{indent}for _nveItem{depth} in {expr} {{");
            emit_swift_wire_write(
                out,
                &format!("{indent}    "),
                w,
                &format!("_nveItem{depth}"),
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
            writeln!(out, "{indent}    guard let _nveUsz{depth} = Int(exactly: try {r}.readU64()) else {{ throw WireCodecError.lenOverflow }}");
            writeln!(out, "{indent}    {dst} = _nveUsz{depth}");
            writeln!(out, "{indent}}}");
        }
        HybridType::F32 => writeln!(out, "{indent}{dst} = try {r}.readF32()"),
        HybridType::F64 => writeln!(out, "{indent}{dst} = try {r}.readF64()"),
        HybridType::ModStatus => {
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    let _nveMs{depth} = try {r}.readI32()");
            writeln!(out, "{indent}    guard let _nveSt{depth} = ModStatus(rawValue: _nveMs{depth}) else {{ throw WireCodecError.invalidEnum(\"ModStatus\", Int64(_nveMs{depth})) }}");
            writeln!(out, "{indent}    {dst} = _nveSt{depth}");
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
            writeln!(out, "{indent}    let _nveRaw = try {r}.{read}()");
            writeln!(
                out,
                "{indent}    guard let _nveEnum = {name}(rawValue: _nveRaw) else {{ throw WireCodecError.invalidEnum(\"{name}\", Int64(_nveRaw)) }}"
            );
            writeln!(out, "{indent}    {dst} = _nveEnum");
            writeln!(out, "{indent}}}");
        }
        HybridType::String => writeln!(out, "{indent}{dst} = try {r}.readStr()"),
        HybridType::Bytes => writeln!(out, "{indent}{dst} = try {r}.readBytes()"),
        HybridType::Struct(name) => {
            writeln!(out, "{indent}{dst} = try {name}.decodeWire(from: &{r})");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    try {r}.enterDepth()");
            writeln!(out, "{indent}    defer {{ {r}.leaveDepth() }}");
            writeln!(out, "{indent}    if try {r}.readBool() {{");
            writeln!(out, "{indent}        let _nveOpt{depth}: {}", swift_type(inner));
            emit_swift_wire_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nveOpt{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}        {dst} = _nveOpt{depth}");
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
            writeln!(out, "{indent}    let _nveCnt{depth} = try {r}.readU32()");
            writeln!(out, "{indent}    guard _nveCnt{depth} <= wireDefaultMaxItems else {{ throw WireCodecError.lenOverflow }}");
            if min_elem > 0 {
                writeln!(out, "{indent}    let _nveMaxFit{depth} = {r}.remaining / {min_elem}");
                writeln!(out, "{indent}    guard UInt64(_nveCnt{depth}) <= UInt64(_nveMaxFit{depth}) else {{ throw WireCodecError.truncated }}");
            }
            writeln!(out, "{indent}    var _nveArr{depth}: [{}] = []", swift_type(inner));
            if min_elem > 0 {
                writeln!(out, "{indent}    _nveArr{depth}.reserveCapacity(min(Int(_nveCnt{depth}), _nveMaxFit{depth}))");
            }
            writeln!(out, "{indent}    for _ in 0..<_nveCnt{depth} {{");
            writeln!(out, "{indent}        let _nveEl{depth}: {}", swift_type(inner));
            emit_swift_wire_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nveEl{depth}"),
                inner,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}        _nveArr{depth}.append(_nveEl{depth})");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {dst} = _nveArr{depth}");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, len } => {
            writeln!(out, "{indent}do {{");
            writeln!(out, "{indent}    var _nveArr{depth}: [{}] = []", swift_type(elem));
            writeln!(out, "{indent}    _nveArr{depth}.reserveCapacity({len})");
            writeln!(out, "{indent}    for _ in 0..<{len} {{");
            writeln!(out, "{indent}        let _nveEl{depth}: {}", swift_type(elem));
            emit_swift_wire_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nveEl{depth}"),
                elem,
                spec,
                depth + 1,
            );
            writeln!(out, "{indent}        _nveArr{depth}.append(_nveEl{depth})");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {dst} = _nveArr{depth}");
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
    writeln!(out, "        var _nveOut = {}()", s.name);
    for f in &s.fields {
        let fname = swift_ident(&f.name);
        emit_swift_wire_read(out, "        ", "r", &format!("_nveOut.{fname}"), &f.ty, spec, 0);
    }
    writeln!(out, "        return _nveOut");
    writeln!(out, "    }}");
}
