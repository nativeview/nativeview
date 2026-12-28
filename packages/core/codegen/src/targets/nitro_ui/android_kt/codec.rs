//! Kotlin `BinWriter`/`BinReader` codec and type/default helpers for `export_nitro_ui`.

use crate::naming::{escape_kotlin_string, format_float_literal, kotlin_ident, to_camel_case};
use crate::schema::hybrid::{HybridDefaultValue, HybridFileSpec, HybridStructSpec, HybridType};
use crate::writer::CodeWriter;

pub(super) fn emit_nitro_kt_struct_codec(
    out: &mut CodeWriter,
    file: &HybridFileSpec,
    s: &HybridStructSpec,
) {
    writeln!(out);
    writeln!(
        out,
        "    private fun encodeStruct{}(_w: BinWriter, _val: {}) {{",
        s.name, s.name
    );
    writeln!(out, "        val _m = _w.beginMap({})", s.fields.len());
    for f in &s.fields {
        let key = escape_kotlin_string(&f.name);
        let field = kotlin_ident(&to_camel_case(&f.name));
        writeln!(out, "        _w.writeMapKey(\"{key}\")");
        emit_nitro_kt_write(out, "        ", "_w", &format!("_val.{field}"), &f.ty, 0);
    }
    writeln!(out, "        _w.end(_m)");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(
        out,
        "    private fun decodeStruct{}(_r: BinReader): {} {{",
        s.name, s.name
    );
    for f in &s.fields {
        let raw = to_camel_case(&f.name);
        let ty = nitro_kt_type(&f.ty);
        let def = nitro_kt_zero_default(file, &f.ty);
        writeln!(out, "        var _f_{raw}: {ty} = {def}");
    }
    writeln!(out, "        if (_r.peekTag() == BinTag.MAP) {{");
    writeln!(out, "            val _mark = _r.beginMap()");
    writeln!(out, "            for (_i in 0 until _mark.count) {{");
    writeln!(out, "                when (_r.readMapKey()) {{");
    for f in &s.fields {
        let key = escape_kotlin_string(&f.name);
        let raw = to_camel_case(&f.name);
        writeln!(out, "                    \"{key}\" -> {{");
        emit_nitro_kt_read(
            out,
            file,
            "                        ",
            "_r",
            &format!("_f_{raw}"),
            &f.ty,
            0,
        );
        writeln!(out, "                    }}");
    }
    writeln!(out, "                    else -> _r.skipValue()");
    writeln!(out, "                }}");
    writeln!(out, "            }}");
    writeln!(out, "            _r.end(_mark)");
    writeln!(out, "        }} else {{");
    writeln!(out, "            _r.skipValue()");
    writeln!(out, "        }}");
    let args: Vec<String> = s
        .fields
        .iter()
        .map(|f| {
            let raw = to_camel_case(&f.name);
            let field = kotlin_ident(&raw);
            format!("{field} = _f_{raw}")
        })
        .collect();
    writeln!(out, "        return {}({})", s.name, args.join(", "));
    writeln!(out, "    }}");
}

pub(super) fn emit_nitro_kt_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    depth: usize,
) {
    match ty {
        HybridType::Optional(inner) => {
            let tmp = format!("_opt{depth}");
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val {tmp} = {expr}");
            writeln!(out, "{indent}    if ({tmp} == null) {{");
            writeln!(out, "{indent}        {w}.writeNull()");
            writeln!(out, "{indent}    }} else {{");
            emit_nitro_kt_write(out, &format!("{indent}        "), w, &tmp, inner, depth + 1);
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Bool => writeln!(out, "{indent}{w}.writeBool({expr})"),
        HybridType::U8 => writeln!(
            out,
            "{indent}{w}.writeI64(if ({expr}.isFinite()) ({expr}.toLong() and 0xFFL) else 0L)"
        ),
        HybridType::U16 => writeln!(
            out,
            "{indent}{w}.writeI64(if ({expr}.isFinite()) ({expr}.toLong() and 0xFFFFL) else 0L)"
        ),
        HybridType::U32 => writeln!(
            out,
            "{indent}{w}.writeI64(if ({expr}.isFinite()) ({expr}.toLong() and 0xFFFFFFFFL) else 0L)"
        ),
        HybridType::Usize | HybridType::I32 | HybridType::ModStatus => writeln!(
            out,
            "{indent}{w}.writeI64(if ({expr}.isFinite()) {expr}.toLong() else 0L)"
        ),
        HybridType::I64 | HybridType::U64 => writeln!(out, "{indent}{w}.writeI64({expr})"),
        HybridType::F32 | HybridType::F64 => writeln!(out, "{indent}{w}.writeF64({expr})"),
        HybridType::String => writeln!(out, "{indent}{w}.writeStr({expr})"),
        HybridType::Bytes => {
            let bb = format!("_bb{depth}");
            let ba = format!("_ba{depth}");
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val {bb} = {expr}.getBuffer(false)");
            writeln!(out, "{indent}    val {ba} = ByteArray({bb}.remaining())");
            writeln!(out, "{indent}    {bb}.get({ba})");
            writeln!(out, "{indent}    {w}.writeBytes({ba})");
            writeln!(out, "{indent}}}");
        }
        HybridType::Value => {
            let bb = format!("_bb{depth}");
            let ba = format!("_ba{depth}");
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val {bb} = {expr}.getBuffer(false)");
            writeln!(out, "{indent}    val {ba} = ByteArray({bb}.remaining())");
            writeln!(out, "{indent}    {bb}.get({ba})");
            writeln!(
                out,
                "{indent}    if ({ba}.isEmpty()) {{ {w}.writeNull() }} else {{ BinReader.validate({ba}); {w}.raw({ba}, 0, {ba}.size) }}"
            );
            writeln!(out, "{indent}}}");
        }
        HybridType::Enum(_) => writeln!(out, "{indent}{w}.writeI64({expr}.value.toLong())"),
        HybridType::Struct(s) => writeln!(out, "{indent}encodeStruct{s}({w}, {expr})"),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            let m = format!("_am{depth}");
            let el = format!("_el{depth}");
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val {m} = {w}.beginArray({expr}.size)");
            writeln!(out, "{indent}    for ({el} in {expr}) {{");
            emit_nitro_kt_write(out, &format!("{indent}        "), w, &el, inner, depth + 1);
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {w}.end({m})");
            writeln!(out, "{indent}}}");
        }
        _ => writeln!(out, "{indent}{w}.writeNull()"),
    }
}

pub(super) fn emit_nitro_kt_read(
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
            writeln!(out, "{indent}if ({r}.peekTag() == BinTag.NULL) {{");
            writeln!(out, "{indent}    {r}.readNull()");
            writeln!(out, "{indent}    {dst} = null");
            writeln!(out, "{indent}}} else {{");
            emit_nitro_kt_read(
                out,
                file,
                &format!("{indent}    "),
                r,
                dst,
                inner,
                depth + 1,
            );
            writeln!(out, "{indent}}}");
        }
        HybridType::Bool => {
            writeln!(
                out,
                "{indent}if ({r}.peekTag() == BinTag.BOOL) {dst} = {r}.readBool() else {r}.skipValue()"
            );
        }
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
                "{indent}when ({r}.peekTag()) {{ BinTag.I64 -> {dst} = {r}.readI64().toDouble(); BinTag.F64 -> {dst} = {r}.readF64(); else -> {r}.skipValue() }}"
            );
        }
        HybridType::I64 | HybridType::U64 => {
            writeln!(
                out,
                "{indent}when ({r}.peekTag()) {{ BinTag.I64 -> {dst} = {r}.readI64(); BinTag.F64 -> {dst} = {r}.readF64().toLong(); else -> {r}.skipValue() }}"
            );
        }
        HybridType::String => {
            writeln!(
                out,
                "{indent}if ({r}.peekTag() == BinTag.STR) {dst} = {r}.readStr() else {r}.skipValue()"
            );
        }
        HybridType::Bytes => {
            writeln!(
                out,
                "{indent}if ({r}.peekTag() == BinTag.BYTES) {dst} = ArrayBuffer.copy(java.nio.ByteBuffer.wrap({r}.readBytes())) else {r}.skipValue()"
            );
        }
        HybridType::Value => {
            writeln!(
                out,
                "{indent}{dst} = ArrayBuffer.copy(java.nio.ByteBuffer.wrap({r}.readRawValue()))"
            );
        }
        HybridType::Enum(e) => {
            writeln!(
                out,
                "{indent}if ({r}.peekTag() == BinTag.I64) {{ val _raw = {r}.readI64().toInt(); {e}.entries.firstOrNull {{ it.value == _raw }}?.let {{ {dst} = it }} }} else {r}.skipValue()"
            );
        }
        HybridType::Struct(s) => {
            writeln!(out, "{indent}{dst} = decodeStruct{s}({r})");
        }
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            let am = format!("_am{depth}");
            let list = format!("_list{depth}");
            let idx = format!("_j{depth}");
            let el = format!("_el{depth}");
            let elem_ty = nitro_kt_type(inner);
            writeln!(out, "{indent}if ({r}.peekTag() == BinTag.ARRAY) {{");
            writeln!(out, "{indent}    val {am} = {r}.beginArray()");
            writeln!(
                out,
                "{indent}    val {list} = ArrayList<{elem_ty}>({am}.count)"
            );
            let el_def = nitro_kt_zero_default(file, inner);
            writeln!(out, "{indent}    for ({idx} in 0 until {am}.count) {{");
            writeln!(out, "{indent}        var {el}: {elem_ty} = {el_def}");
            emit_nitro_kt_read(
                out,
                file,
                &format!("{indent}        "),
                r,
                &el,
                inner,
                depth + 1,
            );
            writeln!(out, "{indent}        {list}.add({el})");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {r}.end({am})");
            writeln!(out, "{indent}    {dst} = {list}.toTypedArray()");
            writeln!(out, "{indent}}} else {{ {r}.skipValue() }}");
        }
        _ => writeln!(out, "{indent}{r}.skipValue()"),
    }
}

pub(super) fn nitro_kt_type(ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => "Boolean".to_owned(),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::F32
        | HybridType::F64
        | HybridType::ModStatus => "Double".to_owned(),
        HybridType::I64 | HybridType::U64 => "Long".to_owned(),
        HybridType::String => "String".to_owned(),
        HybridType::Bytes | HybridType::Value => "ArrayBuffer".to_owned(),
        HybridType::Optional(inner) => format!("{}?", nitro_kt_type(inner)),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            format!("Array<{}>", nitro_kt_type(inner))
        }
        HybridType::Struct(name) | HybridType::Enum(name) | HybridType::TaggedEnum(name) => {
            name.clone()
        }
        HybridType::Box(inner) => nitro_kt_type(inner),
        HybridType::Result { ok, .. } => nitro_kt_type(ok),
        HybridType::Void => "Unit".to_owned(),
        HybridType::ConstPtr(_) | HybridType::MutPtr(_) | HybridType::Handle(_) => {
            "Double".to_owned()
        }
    }
}

pub(super) fn nitro_kt_zero_default(file: &HybridFileSpec, ty: &HybridType) -> String {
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
        HybridType::I64 | HybridType::U64 => "0L".to_owned(),
        HybridType::String => "\"\"".to_owned(),
        HybridType::Bytes | HybridType::Value => "ArrayBuffer.allocate(0)".to_owned(),
        HybridType::Optional(_) => "null".to_owned(),
        HybridType::Vec(_) | HybridType::FixedArray { .. } => "emptyArray()".to_owned(),
        HybridType::Enum(name) => {
            let first = file
                .find_enum(name)
                .and_then(|e| e.variants.first())
                .map(|v| v.name.to_ascii_uppercase())
                .unwrap_or_else(|| "entries.first()".to_owned());
            format!("{name}.{first}")
        }
        HybridType::Struct(name) => {
            if let Some(s) = file.find_struct(name) {
                let args: Vec<String> = s
                    .fields
                    .iter()
                    .map(|f| {
                        format!(
                            "{} = {}",
                            kotlin_ident(&to_camel_case(&f.name)),
                            nitro_kt_zero_default(file, &f.ty)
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

pub(super) fn nitro_kt_default_expr(ty: &HybridType, def: &HybridDefaultValue) -> Option<String> {
    let inner = match ty {
        HybridType::Optional(i) => i,
        o => o,
    };
    match (inner, def) {
        (_, HybridDefaultValue::None) => Some("null".to_owned()),
        (HybridType::Bool, HybridDefaultValue::Bool(b)) => {
            Some(if *b { "true" } else { "false" }.to_owned())
        }
        (HybridType::I64 | HybridType::U64, HybridDefaultValue::Int(i)) => Some(format!("{i}L")),
        (HybridType::I64 | HybridType::U64, HybridDefaultValue::UInt(u)) => Some(format!("{u}L")),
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
            Some(format!("\"{}\"", escape_kotlin_string(s)))
        }
        (HybridType::Enum(e), HybridDefaultValue::EnumVariant { enum_name, variant })
            if e == enum_name =>
        {
            Some(format!("{e}.{}", variant.to_ascii_uppercase()))
        }
        _ => None,
    }
}
