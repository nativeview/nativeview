//! Shared Kotlin binary `NvBinValue` (`BinWriter` / `BinReader`) type & codec emitters
//! shared across `compose.rs` (`export_compose`) and Kotlin targets.

use crate::naming::{escape_kotlin_string, format_float_literal, kotlin_ident, to_camel_case};
use crate::schema::hybrid::{
    HybridDefaultValue, HybridEnumSpec, HybridFileSpec, HybridStructSpec, HybridType,
    HybridViewSpec,
};
use crate::targets::export_common::view_type_matches;
use crate::writer::CodeWriter;

pub(crate) fn view_uses_dynamic_value(file: &HybridFileSpec, view: &HybridViewSpec) -> bool {
    view_type_matches(file, view, |t| matches!(t, HybridType::Value))
}

pub(crate) fn unwrap_opt(ty: &HybridType) -> &HybridType {
    match ty {
        HybridType::Optional(inner) => inner,
        other => other,
    }
}

pub(crate) fn kotlin_type(ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => "Boolean".to_owned(),
        HybridType::U8 | HybridType::U16 | HybridType::Usize | HybridType::I32
        | HybridType::U32 | HybridType::ModStatus => "Int".to_owned(),
        HybridType::I64 | HybridType::U64 => "Long".to_owned(),
        HybridType::F32 => "Float".to_owned(),
        HybridType::F64 => "Double".to_owned(),
        HybridType::String => "String".to_owned(),
        HybridType::Bytes => "ByteArray".to_owned(),
        HybridType::Optional(inner) => format!("{}?", kotlin_type(inner)),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            format!("List<{}>", kotlin_type(inner))
        }
        HybridType::Struct(name) | HybridType::Enum(name) | HybridType::TaggedEnum(name) => {
            name.clone()
        }
        HybridType::Box(inner) => kotlin_type(inner),
        HybridType::Value => "HybridRuntime.DynamicValue".to_owned(),
        HybridType::Result { ok, .. } => kotlin_type(ok),
        HybridType::Void => "Unit".to_owned(),
        HybridType::ConstPtr(_) | HybridType::MutPtr(_) | HybridType::Handle(_) => "Long".to_owned(),
    }
}

pub(crate) fn kotlin_zero_default(file: &HybridFileSpec, ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => "false".to_owned(),
        HybridType::U8 | HybridType::U16 | HybridType::Usize | HybridType::I32
        | HybridType::U32 | HybridType::ModStatus => "0".to_owned(),
        HybridType::I64 | HybridType::U64 => "0L".to_owned(),
        HybridType::F32 => "0.0f".to_owned(),
        HybridType::F64 => "0.0".to_owned(),
        HybridType::String => "\"\"".to_owned(),
        HybridType::Bytes => "ByteArray(0)".to_owned(),
        HybridType::Optional(_) => "null".to_owned(),
        HybridType::Vec(_) | HybridType::FixedArray { .. } => "emptyList()".to_owned(),
        HybridType::Enum(name) => {
            let first = file
                .find_enum(name)
                .and_then(|e| e.variants.first())
                .map(|v| v.name.as_str())
                .unwrap_or("values()[0]");
            format!("{name}.{first}")
        }
        HybridType::Struct(name) => format!("{name}()"),
        HybridType::Value => "HybridRuntime.DynamicValue.NULL".to_owned(),
        _ => "0L".to_owned(),
    }
}

pub(crate) fn kotlin_default_expr(
    ty: &HybridType,
    def: &HybridDefaultValue,
) -> Option<String> {
    let inner = unwrap_opt(ty);
    match (inner, def) {
        (_, HybridDefaultValue::None) => Some("null".to_owned()),
        (HybridType::Bool, HybridDefaultValue::Bool(b)) => {
            Some(if *b { "true" } else { "false" }.to_owned())
        }
        (
            HybridType::U8
            | HybridType::U16
            | HybridType::Usize
            | HybridType::I32
            | HybridType::U32
            | HybridType::ModStatus,
            HybridDefaultValue::Int(i),
        ) => Some(i.to_string()),
        (
            HybridType::U8
            | HybridType::U16
            | HybridType::Usize
            | HybridType::I32
            | HybridType::U32
            | HybridType::ModStatus,
            HybridDefaultValue::UInt(u),
        ) => Some(u.to_string()),
        (HybridType::I64 | HybridType::U64, HybridDefaultValue::Int(i)) => Some(format!("{i}L")),
        (HybridType::I64 | HybridType::U64, HybridDefaultValue::UInt(u)) => Some(format!("{u}L")),
        (HybridType::F32, HybridDefaultValue::Int(i)) => Some(format!("{i}.0f")),
        (HybridType::F32, HybridDefaultValue::UInt(u)) => Some(format!("{u}.0f")),
        (HybridType::F32, HybridDefaultValue::Float(f)) => {
            Some(format!("{}f", format_float_literal(*f)))
        }
        (HybridType::F64, HybridDefaultValue::Int(i)) => Some(format!("{i}.0")),
        (HybridType::F64, HybridDefaultValue::UInt(u)) => Some(format!("{u}.0")),
        (HybridType::F64, HybridDefaultValue::Float(f)) => Some(format_float_literal(*f)),
        (HybridType::String, HybridDefaultValue::String(s)) => {
            Some(format!("\"{}\"", escape_kotlin_string(s)))
        }
        (HybridType::Enum(ename), HybridDefaultValue::EnumVariant { enum_name, variant })
            if ename == enum_name =>
        {
            Some(format!("{ename}.{variant}"))
        }
        _ => None,
    }
}

pub(crate) fn emit_kotlin_enum(out: &mut CodeWriter, e: &HybridEnumSpec) {
    writeln!(out, "enum class {}(val rawValue: Int) {{", e.name);
    for (i, v) in e.variants.iter().enumerate() {
        let sep = if i + 1 == e.variants.len() { ";" } else { "," };
        writeln!(out, "    {}({}){sep}", v.name, v.value);
    }
    writeln!(out);
    writeln!(out, "    companion object {{");
    writeln!(
        out,
        "        fun fromRaw(raw: Int): {} = entries.firstOrNull {{ it.rawValue == raw }} ?: entries.first()",
        e.name
    );
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}

pub(crate) fn emit_kotlin_struct(
    out: &mut CodeWriter,
    file: &HybridFileSpec,
    s: &HybridStructSpec,
    immutable_attr: bool,
) {
    if immutable_attr {
        writeln!(out, "@Immutable");
    }
    writeln!(out, "data class {}(", s.name);
    for f in &s.fields {
        let fname = kotlin_ident(&to_camel_case(&f.name));
        let fty = kotlin_type(&f.ty);
        let def = kotlin_zero_default(file, &f.ty);
        writeln!(out, "    val {fname}: {fty} = {def},");
    }
    writeln!(out, ") {{");
    writeln!(out, "    fun writeTo(_w: BinWriter) {{");
    writeln!(out, "        val _m = _w.beginMap({})", s.fields.len());
    for f in &s.fields {
        let fname = kotlin_ident(&to_camel_case(&f.name));
        let key = escape_kotlin_string(&f.name);
        writeln!(out, "        _w.writeMapKey(\"{key}\")");
        emit_kotlin_bin_write_value(out, "        ", "_w", &fname, &f.ty, 0);
    }
    writeln!(out, "        _w.end(_m)");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    companion object {{");
    writeln!(out, "        fun fromBinReader(_r: BinReader): {} {{", s.name);
    for f in &s.fields {
        let fname = kotlin_ident(&to_camel_case(&f.name));
        let fty = kotlin_type(&f.ty);
        let def = kotlin_zero_default(file, &f.ty);
        writeln!(out, "            var {fname}: {fty} = {def}");
    }
    writeln!(out, "            if (_r.peekTag() == BinTag.MAP) {{");
    writeln!(out, "                val _mark = _r.beginMap()");
    writeln!(out, "                for (_i in 0 until _mark.count) {{");
    writeln!(out, "                    when (_r.readMapKey()) {{");
    for f in &s.fields {
        let fname = kotlin_ident(&to_camel_case(&f.name));
        let key = escape_kotlin_string(&f.name);
        writeln!(out, "                        \"{key}\" -> {{");
        emit_kotlin_bin_read_value(out, "                            ", "_r", &fname, false, &f.ty, 0);
        writeln!(out, "                        }}");
    }
    writeln!(out, "                        else -> _r.skipValue()");
    writeln!(out, "                    }}");
    writeln!(out, "                }}");
    writeln!(out, "                _r.end(_mark)");
    writeln!(out, "            }} else {{");
    writeln!(out, "                _r.skipValue()");
    writeln!(out, "            }}");
    writeln!(out, "            return {}(", s.name);
    for f in &s.fields {
        let fname = kotlin_ident(&to_camel_case(&f.name));
        writeln!(out, "                {fname} = {fname},");
    }
    writeln!(out, "            )");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}

pub(crate) fn emit_kotlin_bin_write_value(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    var: &str,
    ty: &HybridType,
    depth: usize,
) {
    match ty {
        HybridType::Optional(inner) => {
            let tmp = format!("_opt{depth}");
            let sub = format!("{indent}        ");
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val {tmp} = {var}");
            writeln!(out, "{indent}    if ({tmp} == null) {{");
            writeln!(out, "{sub}{w}.writeNull()");
            writeln!(out, "{indent}    }} else {{");
            emit_kotlin_bin_write_value(out, &sub, w, &tmp, inner, depth + 1);
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Bool => writeln!(out, "{indent}{w}.writeBool({var})"),
        HybridType::U8 => writeln!(out, "{indent}{w}.writeI64(({var} and 0xFF).toLong())"),
        HybridType::U16 => writeln!(out, "{indent}{w}.writeI64(({var} and 0xFFFF).toLong())"),
        HybridType::U32 => writeln!(out, "{indent}{w}.writeI64({var}.toLong() and 0xFFFFFFFFL)"),
        HybridType::Usize | HybridType::I32 | HybridType::ModStatus => {
            writeln!(out, "{indent}{w}.writeI64({var}.toLong())");
        }
        HybridType::I64 | HybridType::U64 => writeln!(out, "{indent}{w}.writeI64({var})"),
        HybridType::F32 => writeln!(out, "{indent}{w}.writeF64({var}.toDouble())"),
        HybridType::F64 => writeln!(out, "{indent}{w}.writeF64({var})"),
        HybridType::String => writeln!(out, "{indent}{w}.writeStr({var})"),
        HybridType::Bytes => writeln!(out, "{indent}{w}.writeBytes({var})"),
        HybridType::Enum(_) => writeln!(out, "{indent}{w}.writeI64({var}.rawValue.toLong())"),
        HybridType::Struct(_) | HybridType::Value => writeln!(out, "{indent}{var}.writeTo({w})"),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            let mark = format!("_arrMark{depth}");
            let elem = format!("_item{depth}");
            let sub = format!("{indent}        ");
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val {mark} = {w}.beginArray({var}.size)");
            writeln!(out, "{indent}    for ({elem} in {var}) {{");
            emit_kotlin_bin_write_value(out, &sub, w, &elem, inner, depth + 1);
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {w}.end({mark})");
            writeln!(out, "{indent}}}");
        }
        _ => writeln!(out, "{indent}{w}.writeNull()"),
    }
}

pub(crate) fn emit_kotlin_bin_read_value(
    out: &mut CodeWriter,
    indent: &str,
    r: &str,
    target: &str,
    is_list_add: bool,
    ty: &HybridType,
    depth: usize,
) {
    if let HybridType::Optional(inner) = ty {
        let sub = format!("{indent}    ");
        writeln!(out, "{indent}if ({r}.peekTag() == BinTag.NULL) {{");
        writeln!(out, "{sub}{r}.readNull()");
        if is_list_add {
            writeln!(out, "{sub}{target}.add(null)");
        } else {
            writeln!(out, "{sub}{target} = null");
        }
        writeln!(out, "{indent}}} else {{");
        emit_kotlin_bin_read_value(out, &sub, r, target, is_list_add, inner, depth);
        writeln!(out, "{indent}}}");
        return;
    }

    let assign = |expr: &str| {
        if is_list_add {
            format!("{target}.add({expr})")
        } else {
            format!("{target} = {expr}")
        }
    };

    match ty {
        HybridType::Bool => {
            let a = assign(&format!("{r}.readBool()"));
            writeln!(out, "{indent}if ({r}.peekTag() == BinTag.BOOL) {a} else {r}.skipValue()");
        }
        HybridType::U8 | HybridType::U16 | HybridType::Usize | HybridType::I32
        | HybridType::U32 | HybridType::ModStatus => {
            let a_i = assign(&format!("{r}.readI64().toInt()"));
            let a_f = assign(&format!("{r}.readF64().toInt()"));
            writeln!(
                out,
                "{indent}when ({r}.peekTag()) {{ BinTag.I64 -> {a_i}; BinTag.F64 -> {a_f}; else -> {r}.skipValue() }}"
            );
        }
        HybridType::I64 | HybridType::U64 => {
            let a_i = assign(&format!("{r}.readI64()"));
            let a_f = assign(&format!("{r}.readF64().toLong()"));
            writeln!(
                out,
                "{indent}when ({r}.peekTag()) {{ BinTag.I64 -> {a_i}; BinTag.F64 -> {a_f}; else -> {r}.skipValue() }}"
            );
        }
        HybridType::F32 => {
            let a = assign(&format!("{r}.readF64().toFloat()"));
            writeln!(
                out,
                "{indent}if ({r}.peekTag() == BinTag.F64 || {r}.peekTag() == BinTag.I64) {a} else {r}.skipValue()"
            );
        }
        HybridType::F64 => {
            let a = assign(&format!("{r}.readF64()"));
            writeln!(
                out,
                "{indent}if ({r}.peekTag() == BinTag.F64 || {r}.peekTag() == BinTag.I64) {a} else {r}.skipValue()"
            );
        }
        HybridType::String => {
            let a = assign(&format!("{r}.readStr()"));
            writeln!(out, "{indent}if ({r}.peekTag() == BinTag.STR) {a} else {r}.skipValue()");
        }
        HybridType::Bytes => {
            let a = assign(&format!("{r}.readBytes()"));
            writeln!(out, "{indent}if ({r}.peekTag() == BinTag.BYTES) {a} else {r}.skipValue()");
        }
        HybridType::Enum(e) => {
            let a = assign(&format!("{e}.fromRaw({r}.readI64().toInt())"));
            writeln!(out, "{indent}if ({r}.peekTag() == BinTag.I64) {a} else {r}.skipValue()");
        }
        HybridType::Struct(s) => {
            let a = assign(&format!("{s}.fromBinReader({r})"));
            writeln!(out, "{indent}{a}");
        }
        HybridType::Value => {
            let a = assign(&format!("HybridRuntime.DynamicValue.read({r})"));
            writeln!(out, "{indent}{a}");
        }
        HybridType::Vec(item) | HybridType::FixedArray { elem: item, .. } => {
            let am = format!("_am{depth}");
            let list = format!("_list{depth}");
            let idx = format!("_j{depth}");
            let elem_ty = kotlin_type(item);
            let inner = format!("{indent}    ");
            let loop_inner = format!("{indent}        ");
            let a = assign(&list);
            writeln!(out, "{indent}if ({r}.peekTag() == BinTag.ARRAY) {{");
            writeln!(out, "{inner}val {am} = {r}.beginArray()");
            writeln!(out, "{inner}val {list} = ArrayList<{elem_ty}>({am}.count)");
            writeln!(out, "{inner}for ({idx} in 0 until {am}.count) {{");
            emit_kotlin_bin_read_value(out, &loop_inner, r, &list, true, item, depth + 1);
            writeln!(out, "{inner}}}");
            writeln!(out, "{inner}{r}.end({am})");
            writeln!(out, "{inner}{a}");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{inner}{r}.skipValue()");
            writeln!(out, "{indent}}}");
        }
        _ => writeln!(out, "{indent}{r}.skipValue()"),
    }
}
