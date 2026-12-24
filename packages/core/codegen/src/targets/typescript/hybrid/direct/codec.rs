//! Positional `nativeview-codec` wire encoder/decoder codegen for TypeScript (`@nativeview/host` `WireWriter` / `WireReader`).

use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::{
    camel_enum_wire_write_method, camel_wire_write_method, wire_min_bytes,
};
use crate::writer::CodeWriter;

use super::super::TsImports;
use super::super::bin_emitter::ts_type;

/// Emits TypeScript statements writing `expr` of type `ty` into `WireWriter` `w`.
pub(crate) fn emit_ts_wire_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    if let Some(method) = camel_wire_write_method(ty) {
        writeln!(out, "{indent}{w}.{method}({expr});");
        return;
    }
    let d = indent.len();
    match ty {
        HybridType::Enum(name) => {
            let method = camel_enum_wire_write_method(spec, name);
            writeln!(out, "{indent}{w}.{method}({expr});");
        }
        HybridType::Struct(s) | HybridType::TaggedEnum(s) => {
            writeln!(out, "{indent}encode{s}Wire({w}, {expr});")
        }
        HybridType::Box(inner) => {
            emit_ts_wire_write(out, indent, w, expr, inner, spec);
        }
        HybridType::Handle(name) if spec.is_serializable_handle(name) => {
            writeln!(out, "{indent}{w}.putU64({expr}.requireRawValue());");
        }
        HybridType::Value => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const _bw{d} = new _nv.BinWriter();");
            writeln!(out, "{indent}  {expr}.writeTo(_bw{d});");
            writeln!(out, "{indent}  {w}.putBytes(_bw{d}.bytes);");
            writeln!(out, "{indent}}}");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if ({expr} !== null && {expr} !== void 0) {{");
            writeln!(out, "{indent}  {w}.putBool(true);");
            emit_ts_wire_write(out, &format!("{indent}  "), w, expr, inner, spec);
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}  {w}.putBool(false);");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  {w}.putLen({expr}.length);");
            writeln!(out, "{indent}  for (const _el{d} of {expr}) {{");
            emit_ts_wire_write(out, &format!("{indent}    "), w, &format!("_el{d}"), inner, spec);
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem: inner, len } => {
            writeln!(out, "{indent}{{");
            writeln!(
                out,
                "{indent}  if ({expr}.length !== {len}) throw new RangeError(`expected fixed array of length {len}, got ${{{expr}.length}}`);"
            );
            writeln!(out, "{indent}  for (const _el{d} of {expr}) {{");
            emit_ts_wire_write(out, &format!("{indent}    "), w, &format!("_el{d}"), inner, spec);
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        _ => {}
    }
}

/// Emits TypeScript statements reading a `ty` from `WireReader` `r` into `dst`.
pub(crate) fn emit_ts_wire_read(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    indent: &str,
    r: &str,
    dst: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    let d = indent.len();
    match ty {
        HybridType::Bool => writeln!(out, "{indent}{dst} = {r}.readBool();"),
        HybridType::U8 => writeln!(out, "{indent}{dst} = {r}.readU8();"),
        HybridType::U16 => writeln!(out, "{indent}{dst} = {r}.readU16();"),
        HybridType::U32 => writeln!(out, "{indent}{dst} = {r}.readU32();"),
        HybridType::I32 => writeln!(out, "{indent}{dst} = {r}.readI32();"),
        HybridType::ModStatus => writeln!(out, "{indent}{dst} = _nv.decodeModStatus({r}.readI32());"),
        HybridType::Usize => writeln!(out, "{indent}{dst} = _nv.checkedUsize({r}.readU64());"),
        HybridType::U64 => writeln!(out, "{indent}{dst} = {r}.readU64();"),
        HybridType::I64 => writeln!(out, "{indent}{dst} = {r}.readI64();"),
        HybridType::F32 => writeln!(out, "{indent}{dst} = {r}.readF32();"),
        HybridType::F64 => writeln!(out, "{indent}{dst} = {r}.readF64();"),
        HybridType::Enum(name) => writeln!(out, "{indent}{dst} = decode{name}Wire({r});"),
        HybridType::String => writeln!(out, "{indent}{dst} = {r}.readStr();"),
        HybridType::Bytes => writeln!(out, "{indent}{dst} = {r}.readBytes();"),
        HybridType::Struct(s) | HybridType::TaggedEnum(s) => {
            writeln!(out, "{indent}{dst} = decode{s}Wire({r});")
        }
        HybridType::Box(inner) => {
            writeln!(out, "{indent}{r}.enterDepth();");
            writeln!(out, "{indent}try {{");
            emit_ts_wire_read(out, imports, &format!("{indent}  "), r, dst, inner, spec);
            writeln!(out, "{indent}}} finally {{");
            writeln!(out, "{indent}  {r}.leaveDepth();");
            writeln!(out, "{indent}}}");
        }
        HybridType::Handle(name) if spec.is_serializable_handle(name) => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const _h{d} = {r}.readU64();");
            writeln!(
                out,
                "{indent}  if (_h{d} === 0n) throw new _nv.WireCodecError('invalidHandle', 'zero {name} on wire');"
            );
            writeln!(out, "{indent}  {dst} = new {name}(_h{d});");
            writeln!(out, "{indent}}}");
        }
        HybridType::Value => {
            writeln!(out, "{indent}{dst} = _nv.DynamicValue.read(new _nv.BinReader({r}.readBytesView()));");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if (!{r}.readBool()) {{");
            writeln!(out, "{indent}  {dst} = null;");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}  {r}.enterDepth();");
            writeln!(out, "{indent}  try {{");
            writeln!(out, "{indent}    let _ov{d}!: {};", ts_type(inner, imports));
            emit_ts_wire_read(out, imports, &format!("{indent}    "), r, &format!("_ov{d}"), inner, spec);
            writeln!(out, "{indent}    {dst} = _ov{d};");
            writeln!(out, "{indent}  }} finally {{");
            writeln!(out, "{indent}    {r}.leaveDepth();");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            let elem_ty = ts_type(inner, imports);
            let min_elem = wire_min_bytes(inner, spec);
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const _n{d} = {r}.readU32();");
            writeln!(out, "{indent}  if (_n{d} > _nv.MAX_WIRE_VEC_ITEMS) throw new _nv.WireCodecError('lenOverflow', String(_n{d}));");
            if min_elem > 0 {
                writeln!(out, "{indent}  if (_n{d} > Math.floor({r}.remaining / {min_elem})) throw new _nv.WireCodecError('truncated', String(_n{d}));");
            }
            writeln!(out, "{indent}  {r}.enterDepth();");
            writeln!(out, "{indent}  try {{");
            writeln!(out, "{indent}    const _arr{d}: Array<{elem_ty}> = [];");
            writeln!(out, "{indent}    for (let _i{d} = 0; _i{d} < _n{d}; _i{d} += 1) {{");
            writeln!(out, "{indent}      let _el{d}!: {elem_ty};");
            emit_ts_wire_read(out, imports, &format!("{indent}      "), r, &format!("_el{d}"), inner, spec);
            writeln!(out, "{indent}      _arr{d}.push(_el{d});");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {dst} = _arr{d};");
            writeln!(out, "{indent}  }} finally {{");
            writeln!(out, "{indent}    {r}.leaveDepth();");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem: inner, len } => {
            let elem_ty = ts_type(inner, imports);
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const _arr{d}: Array<{elem_ty}> = [];");
            writeln!(out, "{indent}  for (let _i{d} = 0; _i{d} < {len}; _i{d} += 1) {{");
            writeln!(out, "{indent}    let _el{d}!: {elem_ty};");
            emit_ts_wire_read(out, imports, &format!("{indent}    "), r, &format!("_el{d}"), inner, spec);
            writeln!(out, "{indent}    _arr{d}.push(_el{d});");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {dst} = _arr{d};");
            writeln!(out, "{indent}}}");
        }
        HybridType::Void
        | HybridType::Result { .. }
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_)
        | HybridType::Handle(_) => {}
    }
}
