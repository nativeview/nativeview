//! TypeScript `NvBinValue` encoders, decoders, and type helpers over `@nativeview/host`'s
//! `BinWriter` / `BinReader` / `DynamicValue`.

use crate::writer::CodeWriter;

use super::*;

pub(super) fn ts_param_ident(raw: &str) -> String {
    let ident = to_camel_case(raw);
    match ident.as_str() {
        "arguments" | "await" | "break" | "case" | "catch" | "class" | "const" | "continue"
        | "debugger" | "default" | "delete" | "do" | "else" | "enum" | "eval" | "export"
        | "extends" | "false" | "finally" | "for" | "function" | "if" | "implements" | "import"
        | "in" | "instanceof" | "interface" | "let" | "new" | "null" | "package" | "private"
        | "protected" | "public" | "return" | "static" | "super" | "switch" | "this" | "throw"
        | "true" | "try" | "typeof" | "undefined" | "var" | "void" | "while" | "with" | "yield" => {
            format!("{ident}_")
        }
        _ => ident,
    }
}

pub(super) fn ts_type(ty: &HybridType, imports: &mut TsImports) -> String {
    match ty {
        HybridType::Void => "void".to_string(),
        HybridType::Bool => "boolean".to_string(),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::F32
        | HybridType::F64
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_) => "number".to_string(),
        HybridType::I64 | HybridType::U64 => "bigint".to_string(),
        HybridType::String => "string".to_string(),
        HybridType::Bytes => "Uint8Array".to_string(),
        HybridType::Optional(inner) => format!("{} | null", ts_type(inner, imports)),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            format!("Array<{}>", ts_type(inner, imports))
        }
        HybridType::Box(inner) => ts_type(inner, imports),
        HybridType::Result { ok, .. } => ts_type(ok, imports),
        HybridType::Struct(name)
        | HybridType::Enum(name)
        | HybridType::TaggedEnum(name)
        | HybridType::Handle(name) => name.clone(),
        HybridType::Value => {
            imports.ty("DynamicValue");
            "DynamicValue".to_string()
        }
        HybridType::ModStatus => "number".to_string(),
    }
}

/// TypeScript parameter type for client / batch / spec entry points: widens `HybridType::Bytes`
/// to `Uint8Array | string` (`Uint8Array | string | null` when optional) and structs to
/// `<Struct>Input` so callers may omit defaulted fields.
pub(super) fn ts_param_type(ty: &HybridType, imports: &mut TsImports) -> String {
    match ty {
        HybridType::Bytes => "Uint8Array | string".to_string(),
        HybridType::Optional(inner) if matches!(inner.as_ref(), HybridType::Bytes) => {
            "Uint8Array | string | null".to_string()
        }
        other => super::defaults::ts_input_type(other, imports),
    }
}

pub(super) fn emit_ts_bin_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
) {
    let d = indent.len();
    match ty {
        HybridType::Bool => writeln!(out, "{indent}{w}.writeBool({expr});"),
        HybridType::U8 => writeln!(out, "{indent}_nv.writeIntInRange({w}, {expr}, 0, 255);"),
        HybridType::U16 => writeln!(out, "{indent}_nv.writeIntInRange({w}, {expr}, 0, 65535);"),
        HybridType::I32 | HybridType::ModStatus => {
            writeln!(
                out,
                "{indent}_nv.writeIntInRange({w}, {expr}, -2147483648, 2147483647);"
            );
        }
        HybridType::U32
        | HybridType::Usize
        | HybridType::Enum(_)
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_) => {
            writeln!(
                out,
                "{indent}_nv.writeIntInRange({w}, {expr}, 0, 0xffff_ffff);"
            );
        }
        HybridType::I64 => writeln!(out, "{indent}_nv.writeI64Checked({w}, {expr});"),
        HybridType::U64 => writeln!(out, "{indent}_nv.writeU64Checked({w}, {expr});"),
        HybridType::F32 | HybridType::F64 => writeln!(out, "{indent}{w}.writeF64({expr});"),
        HybridType::String => writeln!(out, "{indent}{w}.writeStr({expr});"),
        HybridType::Bytes => writeln!(out, "{indent}{w}.writeBytes({expr});"),
        HybridType::Struct(s) => writeln!(out, "{indent}encode{s}({w}, {expr});"),
        // Preserves the true `NvValue` tag directly (never double-wrapped in `Bytes`).
        HybridType::Value => writeln!(out, "{indent}{expr}.writeTo({w});"),
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if ({expr} !== null && {expr} !== void 0) {{");
            emit_ts_bin_write(out, &format!("{indent}  "), w, expr, inner);
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}  {w}.writeNull();");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{indent}{{");
            writeln!(
                out,
                "{indent}  const _mark{d} = {w}.beginArray({expr}.length);"
            );
            writeln!(out, "{indent}  for (const _el{d} of {expr}) {{");
            emit_ts_bin_write(out, &format!("{indent}    "), w, &format!("_el{d}"), inner);
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {w}.end(_mark{d});");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem: inner, len } => {
            writeln!(out, "{indent}{{");
            writeln!(
                out,
                "{indent}  if ({expr}.length !== {len}) throw new RangeError(`expected fixed array of length {len}, got ${{{expr}.length}}`);"
            );
            writeln!(out, "{indent}  const _mark{d} = {w}.beginArray({len});");
            writeln!(out, "{indent}  for (const _el{d} of {expr}) {{");
            emit_ts_bin_write(out, &format!("{indent}    "), w, &format!("_el{d}"), inner);
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {w}.end(_mark{d});");
            writeln!(out, "{indent}}}");
        }
        HybridType::Void
        | HybridType::Handle(_)
        | HybridType::TaggedEnum(_)
        | HybridType::Box(_)
        | HybridType::Result { .. } => {
            writeln!(out, "{indent}{w}.writeNull();");
        }
    }
}

pub(super) fn emit_ts_bin_read(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    indent: &str,
    r: &str,
    dst: &str,
    ty: &HybridType,
) {
    let d = indent.len();
    match ty {
        HybridType::Bool => writeln!(out, "{indent}{dst} = {r}.readBool();"),
        HybridType::U8 => writeln!(out, "{indent}{dst} = _nv.readIntInRange({r}, 0, 255);"),
        HybridType::U16 => writeln!(out, "{indent}{dst} = _nv.readIntInRange({r}, 0, 65535);"),
        HybridType::I32 | HybridType::ModStatus => {
            writeln!(
                out,
                "{indent}{dst} = _nv.readIntInRange({r}, -2147483648, 2147483647);"
            );
        }
        HybridType::U32 | HybridType::Usize | HybridType::ConstPtr(_) | HybridType::MutPtr(_) => {
            writeln!(
                out,
                "{indent}{dst} = _nv.readIntInRange({r}, 0, 0xffff_ffff);"
            );
        }
        HybridType::I64 => writeln!(out, "{indent}{dst} = {r}.readI64();"),
        HybridType::U64 => writeln!(out, "{indent}{dst} = {r}.readI64Bits().toBigInt();"),
        HybridType::F32 | HybridType::F64 => writeln!(out, "{indent}{dst} = {r}.readF64();"),
        HybridType::Enum(e) => writeln!(out, "{indent}{dst} = decode{e}({r});"),
        HybridType::String => writeln!(out, "{indent}{dst} = {r}.readStr();"),
        HybridType::Bytes => writeln!(out, "{indent}{dst} = {r}.readBytes().slice();"),
        HybridType::Struct(s) => writeln!(out, "{indent}{dst} = decode{s}({r});"),
        // Validates and preserves the true `NvValue` tag directly (never unwrapping `Bytes`).
        HybridType::Value => writeln!(out, "{indent}{dst} = _nv.DynamicValue.read({r});"),
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if ({r}.readNull()) {{");
            writeln!(out, "{indent}  {dst} = null;");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}  let _ov{d}!: {};", ts_type(inner, imports));
            emit_ts_bin_read(
                out,
                imports,
                &format!("{indent}  "),
                r,
                &format!("_ov{d}"),
                inner,
            );
            writeln!(out, "{indent}  {dst} = _ov{d};");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            let elem_ty = ts_type(inner, imports);
            writeln!(out, "{indent}{dst} = {r}.readArray((_n{d}) => {{");
            writeln!(out, "{indent}  const _arr{d}: Array<{elem_ty}> = [];");
            writeln!(
                out,
                "{indent}  for (let _i{d} = 0; _i{d} < _n{d}; _i{d} += 1) {{"
            );
            writeln!(out, "{indent}    let _el{d}!: {elem_ty};");
            emit_ts_bin_read(
                out,
                imports,
                &format!("{indent}    "),
                r,
                &format!("_el{d}"),
                inner,
            );
            writeln!(out, "{indent}    _arr{d}.push(_el{d});");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  return _arr{d};");
            writeln!(out, "{indent}}});");
        }
        HybridType::FixedArray { elem: inner, len } => {
            let elem_ty = ts_type(inner, imports);
            writeln!(out, "{indent}{dst} = {r}.readArray((_n{d}) => {{");
            writeln!(
                out,
                "{indent}  if (_n{d} !== {len}) throw new _nv.BinCodecError(_n{d} < {len} ? 'truncated' : 'tooLarge', `expected fixed array of length {len}, got ${{_n{d}}}`);"
            );
            writeln!(out, "{indent}  const _arr{d}: Array<{elem_ty}> = [];");
            writeln!(
                out,
                "{indent}  for (let _i{d} = 0; _i{d} < _n{d}; _i{d} += 1) {{"
            );
            writeln!(out, "{indent}    let _el{d}!: {elem_ty};");
            emit_ts_bin_read(
                out,
                imports,
                &format!("{indent}    "),
                r,
                &format!("_el{d}"),
                inner,
            );
            writeln!(out, "{indent}    _arr{d}.push(_el{d});");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  return _arr{d};");
            writeln!(out, "{indent}}});");
        }
        HybridType::Void
        | HybridType::Handle(_)
        | HybridType::TaggedEnum(_)
        | HybridType::Box(_)
        | HybridType::Result { .. } => {
            writeln!(out, "{indent}{r}.skipValue();");
        }
    }
}
