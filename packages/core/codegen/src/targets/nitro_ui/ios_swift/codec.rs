//! Swift `BinWriter`/`BinReader` codec and type/default helpers for `export_nitro_ui`.

use crate::naming::{escape_c_like_string, format_float_literal, swift_ident, to_camel_case};
use crate::schema::hybrid::{HybridDefaultValue, HybridFileSpec, HybridStructSpec, HybridType};
use crate::writer::CodeWriter;

pub(super) fn emit_nitro_swift_struct_codec(
    out: &mut CodeWriter,
    file: &HybridFileSpec,
    s: &HybridStructSpec,
) {
    writeln!(out);
    writeln!(
        out,
        "  private func encodeStruct{}(_ val: {}, into _w: inout BinWriter) throws {{",
        s.name, s.name
    );
    writeln!(out, "    let _m = _w.beginMap({})", s.fields.len());
    for f in &s.fields {
        let key = escape_c_like_string(&f.name);
        let field = swift_ident(&to_camel_case(&f.name));
        writeln!(out, "    try _w.writeMapKey(\"{key}\")");
        emit_nitro_swift_write(out, "    ", "_w", &format!("val.{field}"), &f.ty, 0);
    }
    writeln!(out, "    try _w.end(_m)");
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(
        out,
        "  private func decodeStruct{}(from _r: inout BinReader) throws -> {} {{",
        s.name, s.name
    );
    for f in &s.fields {
        let raw = to_camel_case(&f.name);
        let ty = nitro_swift_type(&f.ty);
        let def = nitro_swift_zero_default(file, &f.ty);
        writeln!(out, "    var _f_{raw}: {ty} = {def}");
    }
    writeln!(out, "    if try _r.peekTag() == .map {{");
    writeln!(out, "      let _count = try _r.beginMap()");
    writeln!(out, "      for _ in 0..<_count {{");
    writeln!(out, "        switch try _r.readMapKey() {{");
    for f in &s.fields {
        let key = escape_c_like_string(&f.name);
        let raw = to_camel_case(&f.name);
        writeln!(out, "        case \"{key}\":");
        emit_nitro_swift_read(
            out,
            file,
            "          ",
            "_r",
            &format!("_f_{raw}"),
            &f.ty,
            0,
        );
    }
    writeln!(out, "        default:");
    writeln!(out, "          try _r.skipValue()");
    writeln!(out, "        }}");
    writeln!(out, "      }}");
    writeln!(out, "    }} else {{");
    writeln!(out, "      try _r.skipValue()");
    writeln!(out, "    }}");
    let args: Vec<String> = s
        .fields
        .iter()
        .map(|f| {
            let raw = to_camel_case(&f.name);
            let field = swift_ident(&raw);
            format!("{field}: _f_{raw}")
        })
        .collect();
    writeln!(out, "    return {}({})", s.name, args.join(", "));
    writeln!(out, "  }}");
}

pub(super) fn emit_nitro_swift_write(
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
            writeln!(out, "{indent}if let {v} = {expr} {{");
            emit_nitro_swift_write(out, &format!("{indent}  "), w, &v, inner, depth + 1);
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}  {w}.writeNull()");
            writeln!(out, "{indent}}}");
        }
        HybridType::Bool => writeln!(out, "{indent}{w}.writeBool({expr})"),
        HybridType::U32 => writeln!(out, "{indent}{w}.writeI64(Self.safeUInt32({expr}))"),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::ModStatus => writeln!(out, "{indent}{w}.writeI64(Self.safeInt64({expr}))"),
        HybridType::I64 | HybridType::U64 => writeln!(out, "{indent}{w}.writeI64({expr})"),
        HybridType::F32 | HybridType::F64 => writeln!(out, "{indent}{w}.writeF64({expr})"),
        HybridType::String => writeln!(out, "{indent}try {w}.writeStr({expr})"),
        HybridType::Bytes => {
            writeln!(
                out,
                "{indent}try {w}.writeBytes(Array({expr}.toData(copyIfNeeded: false)))"
            );
        }
        HybridType::Value => {
            let raw = format!("_raw{depth}");
            writeln!(
                out,
                "{indent}let {raw} = Array({expr}.toData(copyIfNeeded: false))"
            );
            writeln!(
                out,
                "{indent}if {raw}.isEmpty {{ {w}.writeNull() }} else {{ try BinReader.validate({raw}); {w}.raw({raw}) }}"
            );
        }
        HybridType::Enum(_) => writeln!(out, "{indent}{w}.writeI64(Int64({expr}.rawValue))"),
        HybridType::Struct(s) => {
            writeln!(out, "{indent}try encodeStruct{s}({expr}, into: &{w})");
        }
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            let m = format!("_am{depth}");
            let el = format!("_el{depth}");
            writeln!(
                out,
                "{indent}let {m} = try {w}.beginArray(count: {expr}.count)"
            );
            writeln!(out, "{indent}for {el} in {expr} {{");
            emit_nitro_swift_write(out, &format!("{indent}  "), w, &el, inner, depth + 1);
            writeln!(out, "{indent}}}");
            writeln!(out, "{indent}try {w}.end({m})");
        }
        _ => writeln!(out, "{indent}{w}.writeNull()"),
    }
}

pub(super) fn emit_nitro_swift_read(
    out: &mut CodeWriter,
    file: &HybridFileSpec,
    indent: &str,
    r: &str,
    dst: &str,
    ty: &HybridType,
    depth: usize,
) {
    match ty {
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if try {r}.peekTag() == .null {{");
            writeln!(out, "{indent}  _ = try {r}.readNull()");
            writeln!(out, "{indent}  {dst} = nil");
            writeln!(out, "{indent}}} else {{");
            let tmp = format!("_val{depth}");
            let def = nitro_swift_zero_default(file, inner);
            writeln!(
                out,
                "{indent}  var {tmp}: {} = {def}",
                nitro_swift_type(inner)
            );
            emit_nitro_swift_read(out, file, &format!("{indent}  "), r, &tmp, inner, depth + 1);
            writeln!(out, "{indent}  {dst} = {tmp}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Bool => writeln!(out, "{indent}{dst} = try {r}.readBool()"),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::F32
        | HybridType::F64
        | HybridType::ModStatus => {
            writeln!(
                out,
                "{indent}{dst} = (try {r}.peekTag() == .i64) ? Double(try {r}.readI64()) : try {r}.readF64()"
            );
        }
        HybridType::I64 | HybridType::U64 => writeln!(out, "{indent}{dst} = try {r}.readI64()"),
        HybridType::String => writeln!(out, "{indent}{dst} = try {r}.readStr()"),
        HybridType::Bytes => {
            writeln!(
                out,
                "{indent}{dst} = ArrayBuffer.copy(data: Data(try {r}.readBytes()))"
            );
        }
        HybridType::Value => {
            writeln!(
                out,
                "{indent}{dst} = ArrayBuffer.copy(data: Data(try {r}.readRawValue()))"
            );
        }
        HybridType::Enum(e) => {
            writeln!(
                out,
                "{indent}if let _e = {e}(rawValue: Int32(truncatingIfNeeded: try {r}.readI64())) {{ {dst} = _e }}"
            );
        }
        HybridType::Struct(s) => {
            writeln!(out, "{indent}{dst} = try decodeStruct{s}(from: &{r})");
        }
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            let n = format!("_an{depth}");
            let arr = format!("_arr{depth}");
            let el = format!("_el{depth}");
            let elem_ty = nitro_swift_type(inner);
            writeln!(out, "{indent}if try {r}.peekTag() == .array {{");
            writeln!(out, "{indent}  let {n} = try {r}.beginArray()");
            writeln!(out, "{indent}  var {arr}: [{elem_ty}] = []");
            writeln!(out, "{indent}  {arr}.reserveCapacity({n})");
            let el_def = nitro_swift_zero_default(file, inner);
            writeln!(out, "{indent}  for _ in 0..<{n} {{");
            writeln!(out, "{indent}    var {el}: {elem_ty} = {el_def}");
            emit_nitro_swift_read(
                out,
                file,
                &format!("{indent}    "),
                r,
                &el,
                inner,
                depth + 1,
            );
            writeln!(out, "{indent}    {arr}.append({el})");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {dst} = {arr}");
            writeln!(out, "{indent}}} else {{ try {r}.skipValue() }}");
        }
        _ => writeln!(out, "{indent}try {r}.skipValue()"),
    }
}

pub(super) fn nitro_swift_type(ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => "Bool".to_owned(),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::F32
        | HybridType::F64
        | HybridType::ModStatus => "Double".to_owned(),
        HybridType::I64 | HybridType::U64 => "Int64".to_owned(),
        HybridType::String => "String".to_owned(),
        HybridType::Bytes | HybridType::Value => "ArrayBuffer".to_owned(),
        HybridType::Optional(inner) => format!("{}?", nitro_swift_type(inner)),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            format!("[{}]", nitro_swift_type(inner))
        }
        HybridType::Struct(name) | HybridType::Enum(name) | HybridType::TaggedEnum(name) => {
            name.clone()
        }
        HybridType::Box(inner) => nitro_swift_type(inner),
        HybridType::Result { ok, .. } => nitro_swift_type(ok),
        HybridType::Void => "Void".to_owned(),
        HybridType::ConstPtr(_) | HybridType::MutPtr(_) | HybridType::Handle(_) => {
            "Double".to_owned()
        }
    }
}

pub(super) fn nitro_swift_zero_default(file: &HybridFileSpec, ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => "false".to_owned(),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::F32
        | HybridType::F64
        | HybridType::ModStatus => "0.0".to_owned(),
        HybridType::I64 | HybridType::U64 => "0".to_owned(),
        HybridType::String => "\"\"".to_owned(),
        HybridType::Bytes | HybridType::Value => "ArrayBuffer.allocate(size: 0)".to_owned(),
        HybridType::Optional(_) => "nil".to_owned(),
        HybridType::Vec(_) | HybridType::FixedArray { .. } => "[]".to_owned(),
        HybridType::Enum(name) => {
            let first = file
                .find_enum(name)
                .and_then(|e| e.variants.first())
                .map(|v| swift_ident(&to_camel_case(&v.name)))
                .unwrap_or_else(|| "init(rawValue: 0)!".to_owned());
            format!(".{first}")
        }
        HybridType::Struct(name) => {
            if let Some(s) = file.find_struct(name) {
                let args: Vec<String> = s
                    .fields
                    .iter()
                    .map(|f| {
                        format!(
                            "{}: {}",
                            swift_ident(&to_camel_case(&f.name)),
                            nitro_swift_zero_default(file, &f.ty)
                        )
                    })
                    .collect();
                format!("{name}({})", args.join(", "))
            } else {
                format!("{name}()")
            }
        }
        _ => "0.0".to_owned(),
    }
}

pub(super) fn nitro_swift_default_expr(
    _file: &HybridFileSpec,
    ty: &HybridType,
    def: &HybridDefaultValue,
) -> Option<String> {
    let inner = match ty {
        HybridType::Optional(i) => i,
        o => o,
    };
    match (inner, def) {
        (_, HybridDefaultValue::None) => Some("nil".to_owned()),
        (HybridType::Bool, HybridDefaultValue::Bool(b)) => {
            Some(if *b { "true" } else { "false" }.to_owned())
        }
        (HybridType::I64 | HybridType::U64, HybridDefaultValue::Int(i)) => Some(i.to_string()),
        (HybridType::I64 | HybridType::U64, HybridDefaultValue::UInt(u)) => Some(u.to_string()),
        (
            HybridType::U8
            | HybridType::U16
            | HybridType::Usize
            | HybridType::I32
            | HybridType::U32
            | HybridType::F32
            | HybridType::F64
            | HybridType::ModStatus,
            HybridDefaultValue::Int(i),
        ) => Some(format!("{i}.0")),
        (
            HybridType::U8
            | HybridType::U16
            | HybridType::Usize
            | HybridType::I32
            | HybridType::U32
            | HybridType::F32
            | HybridType::F64
            | HybridType::ModStatus,
            HybridDefaultValue::UInt(u),
        ) => Some(format!("{u}.0")),
        (HybridType::F32 | HybridType::F64, HybridDefaultValue::Float(f)) => {
            Some(format_float_literal(*f))
        }
        (HybridType::String, HybridDefaultValue::String(s)) => {
            Some(format!("\"{}\"", escape_c_like_string(s)))
        }
        (HybridType::Enum(e), HybridDefaultValue::EnumVariant { enum_name, variant })
            if e == enum_name =>
        {
            Some(format!(".{}", swift_ident(&to_camel_case(variant))))
        }
        _ => None,
    }
}
