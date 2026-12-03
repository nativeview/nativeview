//! React Native Android bridge (`ReadableArray` / `ReadableMap` / `WritableArray` /
//! `WritableMap`) binary `NveBinValue` codec helpers for `export_rn_android.rs`.

use crate::naming::{escape_kotlin_string, format_float_literal, to_camel_case};
use crate::schema::hybrid::{
    HybridDefaultValue, HybridFileSpec, HybridPropSpec, HybridStructSpec, HybridType,
    HybridViewSpec,
};
use crate::targets::export_common::{resolve_enum_discriminant, view_type_matches};
use crate::writer::CodeWriter;

use super::kotlin_bin_codec::unwrap_opt;

pub(super) fn view_uses_rn_dynamic_value(file: &HybridFileSpec, view: &HybridViewSpec) -> bool {
    view_type_matches(file, view, |t| matches!(t, HybridType::Value))
}

pub(super) fn view_uses_rn_readable_map(file: &HybridFileSpec, view: &HybridViewSpec) -> bool {
    view_type_matches(file, view, |t| matches!(t, HybridType::Struct(_) | HybridType::Value))
}

fn is_rn_array_or_dynamic(t: &HybridType) -> bool {
    matches!(
        t,
        HybridType::Vec(_) | HybridType::FixedArray { .. } | HybridType::Bytes | HybridType::Value
    )
}

pub(super) fn view_uses_rn_readable_array(file: &HybridFileSpec, view: &HybridViewSpec) -> bool {
    !view.methods.is_empty() || view_type_matches(file, view, is_rn_array_or_dynamic)
}

pub(super) fn view_uses_rn_writable_helpers(file: &HybridFileSpec, view: &HybridViewSpec) -> bool {
    view_type_matches(file, view, is_rn_array_or_dynamic)
}

pub(super) fn rn_prop_signature(file: &HybridFileSpec, prop: &HybridPropSpec) -> (String, String) {
    let key = escape_kotlin_string(&to_camel_case(&prop.name));
    let is_opt = matches!(prop.ty, HybridType::Optional(_));
    match unwrap_opt(&prop.ty) {
        HybridType::Bool if !is_opt => {
            let def = match prop.default_value {
                Some(HybridDefaultValue::Bool(true)) => "true",
                _ => "false",
            };
            ("Boolean".to_owned(), format!("@ReactProp(name = \"{key}\", defaultBoolean = {def})"))
        }
        HybridType::Bool => ("Boolean?".to_owned(), format!("@ReactProp(name = \"{key}\")")),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::ModStatus
        | HybridType::Enum(_)
            if !is_opt =>
        {
            let def = match &prop.default_value {
                Some(HybridDefaultValue::Int(i)) => *i as i32,
                Some(HybridDefaultValue::UInt(u)) => *u as i32,
                Some(HybridDefaultValue::EnumVariant { enum_name, variant }) => {
                    resolve_enum_discriminant(file, enum_name, variant).unwrap_or(0) as i32
                }
                _ => 0,
            };
            ("Int".to_owned(), format!("@ReactProp(name = \"{key}\", defaultInt = {def})"))
        }
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::ModStatus
        | HybridType::Enum(_) => ("Int?".to_owned(), format!("@ReactProp(name = \"{key}\")")),
        HybridType::F32 if !is_opt => {
            let def = match prop.default_value {
                Some(HybridDefaultValue::Float(f)) => format!("{}f", format_float_literal(f)),
                Some(HybridDefaultValue::Int(i)) => format!("{i}.0f"),
                Some(HybridDefaultValue::UInt(u)) => format!("{u}.0f"),
                _ => "0.0f".to_owned(),
            };
            ("Float".to_owned(), format!("@ReactProp(name = \"{key}\", defaultFloat = {def})"))
        }
        HybridType::F32 => ("Float?".to_owned(), format!("@ReactProp(name = \"{key}\")")),
        HybridType::F64 | HybridType::I64 | HybridType::U64 if !is_opt => {
            let def = match prop.default_value {
                Some(HybridDefaultValue::Float(f)) => format_float_literal(f),
                Some(HybridDefaultValue::Int(i)) => format!("{i}.0"),
                Some(HybridDefaultValue::UInt(u)) => format!("{u}.0"),
                _ => "0.0".to_owned(),
            };
            ("Double".to_owned(), format!("@ReactProp(name = \"{key}\", defaultDouble = {def})"))
        }
        HybridType::F64 | HybridType::I64 | HybridType::U64 => {
            ("Double?".to_owned(), format!("@ReactProp(name = \"{key}\")"))
        }
        HybridType::Vec(_) | HybridType::FixedArray { .. } | HybridType::Bytes => {
            ("ReadableArray?".to_owned(), format!("@ReactProp(name = \"{key}\")"))
        }
        HybridType::Struct(_) | HybridType::Value => {
            ("ReadableMap?".to_owned(), format!("@ReactProp(name = \"{key}\")"))
        }
        _ => ("String?".to_owned(), format!("@ReactProp(name = \"{key}\")")),
    }
}

pub(super) fn emit_rn_write_prop_value(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    val_expr: &str,
    ty: &HybridType,
    depth: usize,
) {
    if let HybridType::Optional(inner) = ty {
        let tmp = format!("_opt{depth}");
        let sub = format!("{indent}    ");
        writeln!(out, "{indent}val {tmp} = {val_expr}");
        writeln!(out, "{indent}if ({tmp} == null) {{");
        writeln!(out, "{sub}{w}.writeNull()");
        writeln!(out, "{indent}}} else {{");
        emit_rn_write_prop_value(out, &sub, w, &tmp, inner, depth + 1);
        writeln!(out, "{indent}}}");
        return;
    }

    match ty {
        HybridType::Bool => writeln!(out, "{indent}{w}.writeBool({val_expr})"),
        HybridType::U8 => writeln!(out, "{indent}{w}.writeI64(({val_expr} and 0xFF).toLong())"),
        HybridType::U16 => writeln!(out, "{indent}{w}.writeI64(({val_expr} and 0xFFFF).toLong())"),
        HybridType::U32 => writeln!(out, "{indent}{w}.writeI64({val_expr}.toLong() and 0xFFFFFFFFL)"),
        HybridType::Usize
        | HybridType::I32
        | HybridType::I64
        | HybridType::U64
        | HybridType::ModStatus
        | HybridType::Enum(_) => writeln!(out, "{indent}{w}.writeI64({val_expr}.toLong())"),
        HybridType::F32 => writeln!(out, "{indent}{w}.writeF64({val_expr}.toDouble())"),
        HybridType::F64 => writeln!(out, "{indent}{w}.writeF64({val_expr})"),
        HybridType::Struct(s) => {
            writeln!(out, "{indent}writeStruct{s}({w}, {val_expr}, {depth})");
        }
        HybridType::Value => {
            writeln!(out, "{indent}writeReadableMap({w}, {val_expr}, {depth})");
        }
        HybridType::Bytes => {
            let arr = format!("_bytesArr{depth}");
            let buf = format!("_bytes{depth}");
            let idx = format!("_i{depth}");
            let sub = format!("{indent}    ");
            writeln!(out, "{indent}val {arr} = {val_expr}");
            writeln!(out, "{indent}if ({arr} == null) {{");
            writeln!(out, "{sub}{w}.writeNull()");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{sub}val {buf} = ByteArray({arr}.size())");
            writeln!(out, "{sub}for ({idx} in 0 until {arr}.size()) {buf}[{idx}] = ({arr}.getInt({idx}) and 0xFF).toByte()");
            writeln!(out, "{sub}{w}.writeBytes({buf})");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(item) | HybridType::FixedArray { elem: item, .. } => {
            let arr = format!("_arr{depth}");
            let mark = format!("_m{depth}");
            let idx = format!("_i{depth}");
            let inner = format!("{indent}    ");
            let loop_inner = format!("{indent}        ");
            let elem_inner = format!("{indent}            ");
            writeln!(out, "{indent}val {arr} = {val_expr}");
            writeln!(out, "{indent}if ({arr} == null) {{");
            writeln!(out, "{inner}{w}.writeNull()");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{inner}val {mark} = {w}.beginArray({arr}.size())");
            writeln!(out, "{inner}for ({idx} in 0 until {arr}.size()) {{");
            writeln!(out, "{loop_inner}if ({arr}.isNull({idx})) {{");
            writeln!(out, "{elem_inner}{w}.writeNull()");
            writeln!(out, "{loop_inner}}} else {{");
            emit_rn_write_readable_array_elem(out, &elem_inner, w, &arr, &idx, item, depth + 1);
            writeln!(out, "{loop_inner}}}");
            writeln!(out, "{inner}}}");
            writeln!(out, "{inner}{w}.end({mark})");
            writeln!(out, "{indent}}}");
        }
        _ => {
            writeln!(
                out,
                "{indent}if ({val_expr} != null) {w}.writeStr({val_expr}) else {w}.writeNull()"
            );
        }
    }
}

pub(super) fn emit_rn_write_readable_array_elem(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    arr_expr: &str,
    idx_expr: &str,
    ty: &HybridType,
    depth: usize,
) {
    match unwrap_opt(ty) {
        HybridType::Bool => writeln!(out, "{indent}{w}.writeBool({arr_expr}.getBoolean({idx_expr}))"),
        HybridType::U8 => writeln!(out, "{indent}{w}.writeI64(({arr_expr}.getInt({idx_expr}) and 0xFF).toLong())"),
        HybridType::U16 => writeln!(out, "{indent}{w}.writeI64(({arr_expr}.getInt({idx_expr}) and 0xFFFF).toLong())"),
        HybridType::U32 => writeln!(out, "{indent}{w}.writeI64({arr_expr}.getInt({idx_expr}).toLong() and 0xFFFFFFFFL)"),
        HybridType::Usize
        | HybridType::I32
        | HybridType::ModStatus
        | HybridType::Enum(_) => {
            writeln!(out, "{indent}{w}.writeI64({arr_expr}.getInt({idx_expr}).toLong())")
        }
        HybridType::I64 | HybridType::U64 => {
            writeln!(out, "{indent}{w}.writeI64({arr_expr}.getDouble({idx_expr}).toLong())")
        }
        HybridType::F32 | HybridType::F64 => {
            writeln!(out, "{indent}{w}.writeF64({arr_expr}.getDouble({idx_expr}))")
        }
        HybridType::Struct(s) => {
            writeln!(out, "{indent}writeStruct{s}({w}, {arr_expr}.getMap({idx_expr}), {depth})")
        }
        HybridType::Value => {
            writeln!(out, "{indent}writeReadableMap({w}, {arr_expr}.getMap({idx_expr}), {depth})")
        }
        HybridType::Vec(_) | HybridType::FixedArray { .. } | HybridType::Bytes => {
            let sub = format!("{arr_expr}.getArray({idx_expr})");
            emit_rn_write_prop_value(out, indent, w, &sub, unwrap_opt(ty), depth);
        }
        _ => {
            writeln!(
                out,
                "{indent}{arr_expr}.getString({idx_expr})?.let {{ {w}.writeStr(it) }} ?: {w}.writeNull()"
            );
        }
    }
}

pub(super) fn emit_rn_read_event_field(
    out: &mut CodeWriter,
    indent: &str,
    r: &str,
    event_map: &str,
    wire_key: &str,
    js_key: &str,
    ty: &HybridType,
) {
    match unwrap_opt(ty) {
        HybridType::Bool => writeln!(
            out,
            "{indent}\"{wire_key}\" -> when ({r}.peekTag()) {{ BinTag.BOOL -> {event_map}.putBoolean(\"{js_key}\", {r}.readBool()); BinTag.NULL -> {{ {r}.readNull(); {event_map}.putNull(\"{js_key}\") }}; else -> {r}.skipValue() }}"
        ),
        HybridType::U32 => writeln!(
            out,
            "{indent}\"{wire_key}\" -> when ({r}.peekTag()) {{ BinTag.I64 -> {{ val _v = {r}.readI64() and 0xFFFFFFFFL; if (_v <= Int.MAX_VALUE) {event_map}.putInt(\"{js_key}\", _v.toInt()) else {event_map}.putDouble(\"{js_key}\", _v.toDouble()) }}; BinTag.F64 -> {event_map}.putDouble(\"{js_key}\", {r}.readF64()); BinTag.NULL -> {{ {r}.readNull(); {event_map}.putNull(\"{js_key}\") }}; else -> {r}.skipValue() }}"
        ),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::ModStatus
        | HybridType::Enum(_) => writeln!(
            out,
            "{indent}\"{wire_key}\" -> when ({r}.peekTag()) {{ BinTag.I64 -> {event_map}.putInt(\"{js_key}\", {r}.readI64().toInt()); BinTag.F64 -> {event_map}.putInt(\"{js_key}\", {r}.readF64().toInt()); BinTag.NULL -> {{ {r}.readNull(); {event_map}.putNull(\"{js_key}\") }}; else -> {r}.skipValue() }}"
        ),
        HybridType::I64 | HybridType::U64 | HybridType::F32 | HybridType::F64 => writeln!(
            out,
            "{indent}\"{wire_key}\" -> when ({r}.peekTag()) {{ BinTag.F64, BinTag.I64 -> {event_map}.putDouble(\"{js_key}\", {r}.readF64()); BinTag.NULL -> {{ {r}.readNull(); {event_map}.putNull(\"{js_key}\") }}; else -> {r}.skipValue() }}"
        ),
        HybridType::Struct(s) => writeln!(
            out,
            "{indent}\"{wire_key}\" -> when ({r}.peekTag()) {{ BinTag.MAP -> {event_map}.putMap(\"{js_key}\", readStruct{s}({r}, 0)); BinTag.NULL -> {{ {r}.readNull(); {event_map}.putNull(\"{js_key}\") }}; else -> {r}.skipValue() }}"
        ),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            if let HybridType::Struct(s) = unwrap_opt(inner) {
                writeln!(
                    out,
                    "{indent}\"{wire_key}\" -> when ({r}.peekTag()) {{ BinTag.ARRAY -> {{ val _arr = Arguments.createArray(); val _am = {r}.beginArray(); for (_j in 0 until _am.count) {{ if ({r}.peekTag() == BinTag.NULL) {{ {r}.readNull(); _arr.pushNull() }} else _arr.pushMap(readStruct{s}({r}, 1)) }}; {r}.end(_am); {event_map}.putArray(\"{js_key}\", _arr) }}; BinTag.NULL -> {{ {r}.readNull(); {event_map}.putNull(\"{js_key}\") }}; else -> {r}.skipValue() }}"
                );
            } else {
                writeln!(
                    out,
                    "{indent}\"{wire_key}\" -> when ({r}.peekTag()) {{ BinTag.ARRAY -> {event_map}.putArray(\"{js_key}\", readBinToWritableArray({r}, 0)); BinTag.NULL -> {{ {r}.readNull(); {event_map}.putNull(\"{js_key}\") }}; else -> {r}.skipValue() }}"
                );
            }
        }
        HybridType::Value | HybridType::Bytes => writeln!(
            out,
            "{indent}\"{wire_key}\" -> putBinValue({event_map}, \"{js_key}\", {r}, 0)"
        ),
        _ => writeln!(
            out,
            "{indent}\"{wire_key}\" -> when ({r}.peekTag()) {{ BinTag.STR -> {event_map}.putString(\"{js_key}\", {r}.readStr()); BinTag.NULL -> {{ {r}.readNull(); {event_map}.putNull(\"{js_key}\") }}; else -> {r}.skipValue() }}"
        ),
    }
}

fn emit_rn_readable_type_switch(out: &mut CodeWriter, src: &str, key: &str) {
    writeln!(out, "            if ({src}.isNull({key})) {{");
    writeln!(out, "                _w.writeNull()");
    writeln!(out, "            }} else when ({src}.getType({key})) {{");
    writeln!(out, "                ReadableType.Null -> _w.writeNull()");
    writeln!(out, "                ReadableType.Boolean -> _w.writeBool({src}.getBoolean({key}))");
    writeln!(out, "                ReadableType.Number -> _w.writeF64({src}.getDouble({key}))");
    writeln!(out, "                ReadableType.String -> {src}.getString({key})?.let {{ _w.writeStr(it) }} ?: _w.writeNull()");
    writeln!(out, "                ReadableType.Array -> writeReadableArrayDynamic(_w, {src}.getArray({key}), _depth + 1)");
    writeln!(out, "                ReadableType.Map -> writeReadableMap(_w, {src}.getMap({key}), _depth + 1)");
    writeln!(out, "            }}");
}

fn emit_rn_bin_tag_writer(out: &mut CodeWriter, target: &str, verb: &str, key_arg: &str) {
    let ka = if key_arg.is_empty() { String::new() } else { format!("{key_arg}, ") };
    writeln!(out, "        when (_r.peekTag()) {{");
    writeln!(out, "            BinTag.NULL -> {{ _r.readNull(); {target}.{verb}Null({key_arg}) }}");
    writeln!(out, "            BinTag.BOOL -> {target}.{verb}Boolean({ka}_r.readBool())");
    writeln!(out, "            BinTag.I64 -> {{");
    writeln!(out, "                val _v = _r.readI64()");
    writeln!(out, "                if (_v in Int.MIN_VALUE..Int.MAX_VALUE) {target}.{verb}Int({ka}_v.toInt()) else {target}.{verb}Double({ka}_v.toDouble())");
    writeln!(out, "            }}");
    writeln!(out, "            BinTag.F64 -> {target}.{verb}Double({ka}_r.readF64())");
    writeln!(out, "            BinTag.STR -> {target}.{verb}String({ka}_r.readStr())");
    writeln!(out, "            BinTag.BYTES -> {{");
    writeln!(out, "                val _bytes = _r.readBytes()");
    writeln!(out, "                val _ba = Arguments.createArray()");
    writeln!(out, "                for (_b in _bytes) _ba.pushInt(_b.toInt() and 0xFF)");
    writeln!(out, "                {target}.{verb}Array({ka}_ba)");
    writeln!(out, "            }}");
    writeln!(out, "            BinTag.ARRAY -> {target}.{verb}Array({ka}readBinToWritableArray(_r, _depth))");
    writeln!(out, "            BinTag.MAP -> {target}.{verb}Map({ka}readBinToWritableMap(_r, _depth))");
    writeln!(out, "        }}");
}

pub(super) fn emit_rn_struct_codecs(out: &mut CodeWriter, structs: &[&HybridStructSpec]) {
    for s in structs {
        writeln!(out);
        writeln!(
            out,
            "    private fun writeStruct{}(_w: BinWriter, _map: ReadableMap?, _depth: Int) {{",
            s.name
        );
        writeln!(out, "        if (_map == null) {{ _w.writeNull(); return }}");
        writeln!(
            out,
            "        if (_depth >= BinTag.MAX_DEPTH) throw BinCodecException(BinCodecException.Kind.MAX_DEPTH, \"depth $_depth\")"
        );
        writeln!(out, "        val _m = _w.beginMap({})", s.fields.len());
        for f in &s.fields {
            let wire_key = escape_kotlin_string(&f.name);
            let js_key = escape_kotlin_string(&to_camel_case(&f.name));
            writeln!(out, "        _w.writeMapKey(\"{wire_key}\")");
            let lookup = if js_key == wire_key {
                format!("\"{wire_key}\"")
            } else {
                format!("if (_map.hasKey(\"{js_key}\")) \"{js_key}\" else \"{wire_key}\"")
            };
            writeln!(out, "        run {{");
            writeln!(out, "            val _fk = {lookup}");
            writeln!(out, "            if (!_map.hasKey(_fk) || _map.isNull(_fk)) {{");
            writeln!(out, "                _w.writeNull()");
            writeln!(out, "            }} else {{");
            emit_rn_write_map_field(out, "                ", "_w", "_map", "_fk", &f.ty);
            writeln!(out, "            }}");
            writeln!(out, "        }}");
        }
        writeln!(out, "        _w.end(_m)");
        writeln!(out, "    }}");
        writeln!(out);
        writeln!(
            out,
            "    private fun readStruct{}(_r: BinReader, _depth: Int): WritableMap {{",
            s.name
        );
        writeln!(
            out,
            "        if (_depth >= BinTag.MAX_DEPTH) throw BinCodecException(BinCodecException.Kind.MAX_DEPTH, \"depth $_depth\")"
        );
        writeln!(out, "        val _out = Arguments.createMap()");
        writeln!(out, "        if (_r.peekTag() != BinTag.MAP) {{ _r.skipValue(); return _out }}");
        writeln!(out, "        val _m = _r.beginMap()");
        writeln!(out, "        for (_i in 0 until _m.count) {{");
        writeln!(out, "            when (_r.readMapKey()) {{");
        for f in &s.fields {
            let wire_key = escape_kotlin_string(&f.name);
            let js_key = escape_kotlin_string(&to_camel_case(&f.name));
            emit_rn_read_event_field(out, "                ", "_r", "_out", &wire_key, &js_key, &f.ty);
        }
        writeln!(out, "                else -> _r.skipValue()");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
        writeln!(out, "        _r.end(_m)");
        writeln!(out, "        return _out");
        writeln!(out, "    }}");
    }
}

fn emit_rn_write_map_field(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    map: &str,
    key: &str,
    ty: &HybridType,
) {
    match unwrap_opt(ty) {
        HybridType::Bool => writeln!(out, "{indent}{w}.writeBool({map}.getBoolean({key}))"),
        HybridType::U8 => writeln!(out, "{indent}{w}.writeI64(({map}.getInt({key}) and 0xFF).toLong())"),
        HybridType::U16 => writeln!(out, "{indent}{w}.writeI64(({map}.getInt({key}) and 0xFFFF).toLong())"),
        HybridType::U32 => writeln!(out, "{indent}{w}.writeI64({map}.getDouble({key}).toLong() and 0xFFFFFFFFL)"),
        HybridType::Usize | HybridType::I32 | HybridType::ModStatus | HybridType::Enum(_) => {
            writeln!(out, "{indent}{w}.writeI64({map}.getInt({key}).toLong())");
        }
        HybridType::I64 | HybridType::U64 => {
            writeln!(out, "{indent}{w}.writeI64({map}.getDouble({key}).toLong())");
        }
        HybridType::F32 | HybridType::F64 => {
            writeln!(out, "{indent}{w}.writeF64({map}.getDouble({key}))");
        }
        HybridType::Struct(s) => {
            writeln!(out, "{indent}writeStruct{s}({w}, {map}.getMap({key}), _depth + 1)");
        }
        HybridType::Value => {
            writeln!(out, "{indent}writeReadableMap({w}, {map}.getMap({key}), _depth + 1)");
        }
        HybridType::Vec(_) | HybridType::FixedArray { .. } | HybridType::Bytes => {
            let sub = format!("{map}.getArray({key})");
            emit_rn_write_prop_value(out, indent, w, &sub, unwrap_opt(ty), 1);
        }
        _ => {
            writeln!(out, "{indent}{map}.getString({key})?.let {{ {w}.writeStr(it) }} ?: {w}.writeNull()");
        }
    }
}

pub(super) fn emit_rn_dynamic_helpers(
    out: &mut CodeWriter,
    emit_readable_writers: bool,
    emit_writable_readers: bool,
) {
    if emit_readable_writers {
        writeln!(out);
        writeln!(out, "    private fun writeReadableMap(_w: BinWriter, _map: ReadableMap?, _depth: Int) {{");
        writeln!(out, "        if (_map == null) {{ _w.writeNull(); return }}");
        writeln!(out, "        if (_depth >= BinTag.MAX_DEPTH) throw BinCodecException(BinCodecException.Kind.MAX_DEPTH, \"depth $_depth\")");
        writeln!(out, "        val _keys = ArrayList<String>()");
        writeln!(out, "        val _it = _map.keySetIterator()");
        writeln!(out, "        while (_it.hasNextKey()) _keys.add(_it.nextKey())");
        writeln!(out, "        val _m = _w.beginMap(_keys.size)");
        writeln!(out, "        for (_k in _keys) {{");
        writeln!(out, "            _w.writeMapKey(_k)");
        emit_rn_readable_type_switch(out, "_map", "_k");
        writeln!(out, "        }}");
        writeln!(out, "        _w.end(_m)");
        writeln!(out, "    }}");
        writeln!(out);
        writeln!(out, "    private fun writeReadableArrayDynamic(_w: BinWriter, _arr: ReadableArray?, _depth: Int) {{");
        writeln!(out, "        if (_arr == null) {{ _w.writeNull(); return }}");
        writeln!(out, "        if (_depth >= BinTag.MAX_DEPTH) throw BinCodecException(BinCodecException.Kind.MAX_DEPTH, \"depth $_depth\")");
        writeln!(out, "        val _m = _w.beginArray(_arr.size())");
        writeln!(out, "        for (_i in 0 until _arr.size()) {{");
        emit_rn_readable_type_switch(out, "_arr", "_i");
        writeln!(out, "        }}");
        writeln!(out, "        _w.end(_m)");
        writeln!(out, "    }}");
    }

    if emit_writable_readers {
        writeln!(out);
        writeln!(out, "    private fun readBinToWritableMap(_r: BinReader, _depth: Int): WritableMap {{");
        writeln!(out, "        if (_depth >= BinTag.MAX_DEPTH) throw BinCodecException(BinCodecException.Kind.MAX_DEPTH, \"depth $_depth\")");
        writeln!(out, "        val _out = Arguments.createMap()");
        writeln!(out, "        val _m = _r.beginMap()");
        writeln!(out, "        for (_i in 0 until _m.count) putBinValue(_out, _r.readMapKey(), _r, _depth + 1)");
        writeln!(out, "        _r.end(_m)");
        writeln!(out, "        return _out");
        writeln!(out, "    }}");
        writeln!(out);
        writeln!(out, "    private fun readBinToWritableArray(_r: BinReader, _depth: Int): WritableArray {{");
        writeln!(out, "        if (_depth >= BinTag.MAX_DEPTH) throw BinCodecException(BinCodecException.Kind.MAX_DEPTH, \"depth $_depth\")");
        writeln!(out, "        val _out = Arguments.createArray()");
        writeln!(out, "        val _m = _r.beginArray()");
        writeln!(out, "        for (_i in 0 until _m.count) pushBinValue(_out, _r, _depth + 1)");
        writeln!(out, "        _r.end(_m)");
        writeln!(out, "        return _out");
        writeln!(out, "    }}");
        writeln!(out);
        writeln!(out, "    private fun putBinValue(_map: WritableMap, _key: String, _r: BinReader, _depth: Int) {{");
        emit_rn_bin_tag_writer(out, "_map", "put", "_key");
        writeln!(out, "    }}");
        writeln!(out);
        writeln!(out, "    private fun pushBinValue(_arr: WritableArray, _r: BinReader, _depth: Int) {{");
        emit_rn_bin_tag_writer(out, "_arr", "push", "");
        writeln!(out, "    }}");
    }
}
