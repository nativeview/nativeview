//! Binary struct/event/value JS codec emitters for `export_web_component`.

use crate::naming::{escape_ts_single_quoted, to_camel_case};
use crate::schema::hybrid::{HybridEventSpec, HybridStructSpec, HybridType};
use crate::targets::export_common::event_stem_pascal;
use crate::writer::CodeWriter;

pub(super) fn emit_js_struct_codec(out: &mut CodeWriter, s: &HybridStructSpec) {
    writeln!(out, "function _encodeStruct{}(_w, _val) {{", s.name);
    writeln!(out, "  const _m = _w.beginMap({});", s.fields.len());
    for f in &s.fields {
        let key = escape_ts_single_quoted(&f.name);
        let prop = to_camel_case(&f.name);
        writeln!(out, "  _w.writeMapKey('{key}');");
        emit_js_bin_write(out, "  ", "_w", &format!("_val.{prop}"), &f.ty, 0);
    }
    writeln!(out, "  _w.end(_m);");
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "function _decodeStruct{}(_r) {{", s.name);
    writeln!(out, "  const _out = {{}};");
    writeln!(out, "  if (_r.peekTag() !== BinTag.Map) {{ _r.skipValue(); return _out; }}");
    writeln!(out, "  _r.readMap((_count) => {{");
    writeln!(out, "    for (let _i = 0; _i < _count; _i++) {{");
    writeln!(out, "      switch (_r.readMapKey()) {{");
    for f in &s.fields {
        let key = escape_ts_single_quoted(&f.name);
        let prop = to_camel_case(&f.name);
        writeln!(out, "        case '{key}':");
        emit_js_bin_read(out, "          ", "_r", &format!("_out.{prop}"), &f.ty, 0);
        writeln!(out, "          break;");
    }
    writeln!(out, "        default: _r.skipValue(); break;");
    writeln!(out, "      }}");
    writeln!(out, "    }}");
    writeln!(out, "  }});");
    writeln!(out, "  return _out;");
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn emit_js_event_decoder(out: &mut CodeWriter, ev: &HybridEventSpec) {
    let stem = event_stem_pascal(&ev.name);
    writeln!(out, "function _decodeEvent{stem}(_bytes) {{");
    writeln!(out, "  const _r = new BinReader(_bytes);");
    writeln!(out, "  const _out = {{}};");
    writeln!(out, "  _r.readMap((_count) => {{");
    writeln!(out, "    for (let _i = 0; _i < _count; _i++) {{");
    writeln!(out, "      switch (_r.readMapKey()) {{");
    for p in &ev.params {
        let key = escape_ts_single_quoted(&p.name);
        let prop = to_camel_case(&p.name);
        writeln!(out, "        case '{key}':");
        emit_js_bin_read(out, "          ", "_r", &format!("_out.{prop}"), &p.ty, 0);
        writeln!(out, "          break;");
    }
    writeln!(out, "        default: _r.skipValue(); break;");
    writeln!(out, "      }}");
    writeln!(out, "    }}");
    writeln!(out, "  }});");
    writeln!(out, "  _r.requireEnd();");
    writeln!(out, "  return _out;");
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn emit_js_bin_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    depth: usize,
) {
    match ty {
        HybridType::Optional(inner) => {
            let v = format!("_opt{depth}");
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const {v} = {expr};");
            writeln!(out, "{indent}  if ({v} === null || {v} === undefined) {{ {w}.writeNull(); }} else {{");
            emit_js_bin_write(out, &format!("{indent}    "), w, &v, inner, depth + 1);
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Bool => writeln!(out, "{indent}{w}.writeBool(Boolean({expr}));"),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::ModStatus
        | HybridType::Enum(_) => {
            writeln!(
                out,
                "{indent}{w}.writeI64Bits(Key64.fromSafeInteger(Math.trunc(Number({expr}))));"
            );
        }
        HybridType::U32 => {
            writeln!(
                out,
                "{indent}{w}.writeI64Bits(Key64.fromSafeInteger(Number({expr}) >>> 0));"
            );
        }
        HybridType::I64 => writeln!(out, "{indent}{w}.writeI64(BigInt({expr}));"),
        HybridType::U64 => {
            writeln!(out, "{indent}{w}.writeI64Bits(Key64.fromBigInt(BigInt({expr})));");
        }
        HybridType::F32 | HybridType::F64 => writeln!(out, "{indent}{w}.writeF64(Number({expr}));"),
        HybridType::String => writeln!(out, "{indent}{w}.writeStr(String({expr}));"),
        HybridType::Bytes => {
            writeln!(
                out,
                "{indent}{w}.writeBytes({expr} instanceof Uint8Array ? {expr} : new Uint8Array({expr}));"
            );
        }
        HybridType::Struct(s) => writeln!(out, "{indent}_encodeStruct{s}({w}, {expr});"),
        HybridType::Value => writeln!(out, "{indent}writeJsValue({w}, {expr});"),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            let arr = format!("_arr{depth}");
            let m = format!("_am{depth}");
            let el = format!("_el{depth}");
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const {arr} = Array.isArray({expr}) ? {expr} : [];");
            writeln!(out, "{indent}  const {m} = {w}.beginArray({arr}.length);");
            writeln!(out, "{indent}  for (const {el} of {arr}) {{");
            emit_js_bin_write(out, &format!("{indent}    "), w, &el, inner, depth + 1);
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {w}.end({m});");
            writeln!(out, "{indent}}}");
        }
        _ => writeln!(out, "{indent}{w}.writeNull();"),
    }
}

fn emit_js_bin_read(
    out: &mut CodeWriter,
    indent: &str,
    r: &str,
    dst: &str,
    ty: &HybridType,
    depth: usize,
) {
    match ty {
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if ({r}.peekTag() === BinTag.Null) {{ {r}.readNull(); {dst} = null; }} else {{");
            emit_js_bin_read(out, &format!("{indent}  "), r, dst, inner, depth + 1);
            writeln!(out, "{indent}}}");
        }
        HybridType::Bool => writeln!(out, "{indent}{dst} = {r}.readBool();"),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::ModStatus
        | HybridType::Enum(_) => writeln!(out, "{indent}{dst} = Number({r}.readI64());"),
        HybridType::U32 => writeln!(out, "{indent}{dst} = Number({r}.readI64()) >>> 0;"),
        HybridType::I64 => writeln!(out, "{indent}{dst} = {r}.readI64();"),
        HybridType::U64 => writeln!(out, "{indent}{dst} = BigInt.asUintN(64, {r}.readI64());"),
        HybridType::F32 | HybridType::F64 => {
            writeln!(
                out,
                "{indent}{dst} = {r}.peekTag() === BinTag.I64 ? Number({r}.readI64()) : {r}.readF64();"
            );
        }
        HybridType::String => writeln!(out, "{indent}{dst} = {r}.readStr();"),
        HybridType::Bytes => writeln!(out, "{indent}{dst} = {r}.readBytes().slice();"),
        HybridType::Struct(s) => writeln!(out, "{indent}{dst} = _decodeStruct{s}({r});"),
        HybridType::Value => writeln!(out, "{indent}{dst} = readJsValue({r});"),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            let cnt = format!("_ac{depth}");
            let arr = format!("_arr{depth}");
            let idx = format!("_j{depth}");
            let el = format!("_el{depth}");
            writeln!(out, "{indent}const {arr} = [];");
            writeln!(out, "{indent}{r}.readArray(({cnt}) => {{");
            writeln!(out, "{indent}  for (let {idx} = 0; {idx} < {cnt}; {idx}++) {{");
            writeln!(out, "{indent}    let {el};");
            emit_js_bin_read(out, &format!("{indent}    "), r, &el, inner, depth + 1);
            writeln!(out, "{indent}    {arr}.push({el});");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}});");
            writeln!(out, "{indent}{dst} = {arr};");
        }
        _ => writeln!(out, "{indent}{r}.skipValue();"),
    }
}
