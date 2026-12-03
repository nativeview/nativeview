//! Positional `nve-codec` wire encoder/decoder codegen for TypeScript (`@nativeview/host` `WireWriter` / `WireReader`).

use crate::schema::hybrid::{HybridFileSpec, HybridParamSpec, HybridType};
use crate::targets::direct_model::{
    WirePayloadShape, camel_enum_wire_write_method, camel_wire_write_method, wire_min_bytes,
};
use crate::writer::CodeWriter;

use super::super::TsImports;
use super::super::bin_emitter::{ts_param_ident, ts_type};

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
        HybridType::Struct(s) => writeln!(out, "{indent}encode{s}Wire({w}, {expr});"),
        HybridType::Value => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const _bw{d} = new _nve.BinWriter();");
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
        HybridType::ModStatus => writeln!(out, "{indent}{dst} = _nve.decodeModStatus({r}.readI32());"),
        HybridType::Usize => writeln!(out, "{indent}{dst} = _nve.checkedUsize({r}.readU64());"),
        HybridType::U64 => writeln!(out, "{indent}{dst} = {r}.readU64();"),
        HybridType::I64 => writeln!(out, "{indent}{dst} = {r}.readI64();"),
        HybridType::F32 => writeln!(out, "{indent}{dst} = {r}.readF32();"),
        HybridType::F64 => writeln!(out, "{indent}{dst} = {r}.readF64();"),
        HybridType::Enum(name) => writeln!(out, "{indent}{dst} = decode{name}Wire({r});"),
        HybridType::String => writeln!(out, "{indent}{dst} = {r}.readStr();"),
        HybridType::Bytes => writeln!(out, "{indent}{dst} = {r}.readBytes();"),
        HybridType::Struct(s) => writeln!(out, "{indent}{dst} = decode{s}Wire({r});"),
        HybridType::Value => {
            writeln!(out, "{indent}{dst} = _nve.DynamicValue.read(new _nve.BinReader({r}.readBytes()));");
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
            writeln!(out, "{indent}  if (_n{d} > _nve.MAX_WIRE_VEC_ITEMS) throw new _nve.WireCodecError('lenOverflow', String(_n{d}));");
            if min_elem > 0 {
                writeln!(out, "{indent}  if (_n{d} > Math.floor({r}.remaining / {min_elem})) throw new _nve.WireCodecError('truncated', String(_n{d}));");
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

/// Emits zero-waste payload encoding into `const <dst>: Uint8Array = ...` matching `WirePayloadShape`.
pub(crate) fn emit_ts_encode_shape(
    out: &mut CodeWriter,
    indent: &str,
    dst: &str,
    shape: &WirePayloadShape,
    items: &[(&str, &HybridType)],
    spec: &HybridFileSpec,
) {
    match shape {
        WirePayloadShape::Empty => writeln!(out, "{indent}const {dst} = new Uint8Array(0);"),
        WirePayloadShape::RawStr => {
            let expr = items[0].0;
            writeln!(out, "{indent}const {dst} = _nve.encodeUtf8Strict({expr});");
        }
        WirePayloadShape::RawBytes => writeln!(out, "{indent}const {dst} = {};", items[0].0),
        WirePayloadShape::OptRawStr => {
            let expr = items[0].0;
            writeln!(out, "{indent}let {dst}: Uint8Array;");
            writeln!(out, "{indent}if ({expr} === null || {expr} === void 0) {{");
            writeln!(out, "{indent}  {dst} = new Uint8Array([0]);");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}  const _nveRaw = _nve.encodeUtf8Strict({expr});");
            writeln!(out, "{indent}  const _nveOw = new _nve.WireWriter(1 + _nveRaw.byteLength);");
            writeln!(out, "{indent}  _nveOw.putU8(1);");
            writeln!(out, "{indent}  _nveOw.putRaw(_nveRaw);");
            writeln!(out, "{indent}  {dst} = _nveOw.toBytes();");
            writeln!(out, "{indent}}}");
        }
        WirePayloadShape::OptRawBytes => {
            let expr = items[0].0;
            writeln!(out, "{indent}let {dst}: Uint8Array;");
            writeln!(out, "{indent}if ({expr} === null || {expr} === void 0) {{");
            writeln!(out, "{indent}  {dst} = new Uint8Array([0]);");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}  const _nveOw = new _nve.WireWriter(1 + {expr}.byteLength);");
            writeln!(out, "{indent}  _nveOw.putU8(1);");
            writeln!(out, "{indent}  _nveOw.putRaw({expr});");
            writeln!(out, "{indent}  {dst} = _nveOw.toBytes();");
            writeln!(out, "{indent}}}");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{indent}const _nveWw = new _nve.WireWriter();");
            for (expr, ty) in items {
                emit_ts_wire_write(out, indent, "_nveWw", expr, ty, spec);
            }
            writeln!(out, "{indent}const {dst} = _nveWw.toBytes();");
        }
    }
}

/// Emits zero-waste payload decoding from `Uint8Array` `src` into `dst` (single value).
pub(crate) fn emit_ts_decode_single_shape(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    indent: &str,
    src: &str,
    dst: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    match crate::targets::direct_model::classify_wire_single(ty, spec) {
        WirePayloadShape::Empty => {
            writeln!(
                out,
                "{indent}if ({src}.byteLength !== 0) throw new _nve.WireCodecError('trailingBytes', String({src}.byteLength));"
            );
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "{indent}{dst} = _nve.decodeUtf8Strict({src});");
        }
        WirePayloadShape::RawBytes => writeln!(out, "{indent}{dst} = {src}.slice();"),
        WirePayloadShape::OptRawStr => {
            writeln!(out, "{indent}if ({src}.byteLength === 0) throw new _nve.WireCodecError('truncated', 'opt tag');");
            writeln!(out, "{indent}const _nveTag = {src}[0];");
            writeln!(out, "{indent}if (_nveTag === 0) {{");
            writeln!(out, "{indent}  if ({src}.byteLength !== 1) throw new _nve.WireCodecError('trailingBytes', String({src}.byteLength - 1));");
            writeln!(out, "{indent}  {dst} = null;");
            writeln!(out, "{indent}}} else if (_nveTag === 1) {{");
            writeln!(out, "{indent}  {dst} = _nve.decodeUtf8Strict({src}.subarray(1));");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}  throw new _nve.WireCodecError('badBool', String(_nveTag));");
            writeln!(out, "{indent}}}");
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "{indent}if ({src}.byteLength === 0) throw new _nve.WireCodecError('truncated', 'opt tag');");
            writeln!(out, "{indent}const _nveTag = {src}[0];");
            writeln!(out, "{indent}if (_nveTag === 0) {{");
            writeln!(out, "{indent}  if ({src}.byteLength !== 1) throw new _nve.WireCodecError('trailingBytes', String({src}.byteLength - 1));");
            writeln!(out, "{indent}  {dst} = null;");
            writeln!(out, "{indent}}} else if (_nveTag === 1) {{");
            writeln!(out, "{indent}  {dst} = {src}.subarray(1).slice();");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}  throw new _nve.WireCodecError('badBool', String(_nveTag));");
            writeln!(out, "{indent}}}");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{indent}const _nveWr = new _nve.WireReader({src});");
            emit_ts_wire_read(out, imports, indent, "_nveWr", dst, ty, spec);
            writeln!(out, "{indent}_nveWr.requireEnd();");
        }
    }
}

/// Emits zero-waste decoding of a parameter slice `params` from `Uint8Array` `src`, returning bound local names.
pub(crate) fn emit_ts_decode_params(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    indent: &str,
    src: &str,
    params: &[HybridParamSpec],
    spec: &HybridFileSpec,
) -> Vec<String> {
    match params {
        [] => {
            writeln!(
                out,
                "{indent}if ({src}.byteLength !== 0) throw new _nve.WireCodecError('trailingBytes', String({src}.byteLength));"
            );
            Vec::new()
        }
        [only] => {
            let local = format!("_nveP_{}", ts_param_ident(&only.name));
            writeln!(out, "{indent}let {local}!: {};", ts_type(&only.ty, imports));
            emit_ts_decode_single_shape(out, imports, indent, src, &local, &only.ty, spec);
            vec![local]
        }
        many => {
            writeln!(out, "{indent}const _nveWr = new _nve.WireReader({src});");
            let mut locals = Vec::with_capacity(many.len());
            for (idx, p) in many.iter().enumerate() {
                let local = format!("_nveP{idx}");
                writeln!(out, "{indent}let {local}!: {};", ts_type(&p.ty, imports));
                emit_ts_wire_read(out, imports, indent, "_nveWr", &local, &p.ty, spec);
                locals.push(local);
            }
            writeln!(out, "{indent}_nveWr.requireEnd();");
            locals
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_size_vec_omits_min_bytes_truncation_division() {
        let spec = HybridFileSpec::default();
        let mut out = CodeWriter::new();
        let mut imports = TsImports::default();
        emit_ts_wire_read(
            &mut out,
            &mut imports,
            "  ",
            "_r",
            "_dst",
            &HybridType::Vec(Box::new(HybridType::FixedArray {
                elem: Box::new(HybridType::U8),
                len: 0,
            })),
            &spec,
        );
        let zst_code = out.into_string();
        assert!(zst_code.contains("MAX_WIRE_VEC_ITEMS"));
        assert!(
            !zst_code.contains("Math.floor(_r.remaining /"),
            "zero-size Vec must not emit remaining / min_elem division:\n{zst_code}"
        );

        let mut out_u32 = CodeWriter::new();
        let mut imports_u32 = TsImports::default();
        emit_ts_wire_read(
            &mut out_u32,
            &mut imports_u32,
            "  ",
            "_r",
            "_dst",
            &HybridType::Vec(Box::new(HybridType::U32)),
            &spec,
        );
        assert!(out_u32.into_string().contains("Math.floor(_r.remaining / 4)"));
    }
}
