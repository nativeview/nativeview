use crate::naming::to_camel_case;
use crate::writer::CodeWriter;

use super::*;

pub(super) fn kotlin_bytes_overload_masks(
    params: &[crate::schema::hybrid::HybridParamSpec],
) -> Vec<Vec<bool>> {
    let bytes_indices: Vec<usize> = params
        .iter()
        .enumerate()
        .filter_map(|(idx, p)| match &p.ty {
            HybridType::Bytes => Some(idx),
            HybridType::Optional(inner) if matches!(inner.as_ref(), HybridType::Bytes) => Some(idx),
            _ => None,
        })
        .collect();
    let k = bytes_indices.len();
    let mut out = Vec::with_capacity(1usize << k);
    for bits in 0..(1usize << k) {
        let mut mask = vec![false; params.len()];
        for (bit, &param_idx) in bytes_indices.iter().enumerate() {
            if (bits & (1usize << bit)) != 0 {
                mask[param_idx] = true;
            }
        }
        out.push(mask);
    }
    out
}

pub(super) fn kotlin_param_type_for_mask(ty: &HybridType, as_string: bool) -> String {
    if as_string {
        "String".to_string()
    } else {
        kotlin_type(ty)
    }
}

pub(super) fn kotlin_method_sig_with_mask(m: &HybridMethodSpec, mask: &[bool]) -> String {
    let mname = kotlin_ident(&to_camel_case(&m.name));
    let params: Vec<String> = m
        .params
        .iter()
        .enumerate()
        .map(|(idx, p)| {
            format!(
                "{}: {}",
                kotlin_ident(&p.name),
                kotlin_param_type_for_mask(&p.ty, mask.get(idx).copied().unwrap_or(false))
            )
        })
        .collect();
    let ret = match &m.return_type {
        HybridType::Result { ok, .. } => kotlin_type(ok),
        other => kotlin_type(other),
    };
    if ret == "Unit" {
        format!("fun {mname}({})", params.join(", "))
    } else {
        format!("fun {mname}({}): {ret}", params.join(", "))
    }
}

/// The decode local of struct field `name`: `_f_` + the unescaped Kotlin name.
pub(super) fn field_local(name: &str) -> String {
    format!("_f_{}", kotlin_ident(name).trim_matches('`'))
}

/// Rejects types the Kotlin / JNI target cannot carry: raw pointers and non-u64 opaque aliases.
pub(super) fn check_kotlin_supported(spec: &HybridFileSpec) -> Result<(), CodegenError> {
    fn check(ty: &HybridType, spec: &HybridFileSpec, at: &str) -> Result<(), CodegenError> {
        match ty {
            HybridType::ConstPtr(_) | HybridType::MutPtr(_) => Err(CodegenError::validation(
                format!(
                    "hybrid Kotlin target: `{at}` has type `{}`, which Kotlin / JNI cannot carry",
                    ty.canonical_signature()
                ),
            )),
            HybridType::Handle(name) if !spec.is_serializable_handle(name) => {
                Err(CodegenError::validation(format!(
                    "hybrid Kotlin target: `{at}` has type `{}`, which Kotlin / JNI cannot carry",
                    ty.canonical_signature()
                )))
            }
            HybridType::FixedArray { elem, .. } => check(elem, spec, at),
            HybridType::Optional(inner) | HybridType::Vec(inner) | HybridType::Box(inner) => {
                check(inner, spec, at)
            }
            HybridType::Result { ok, .. } => check(ok, spec, at),
            _ => Ok(()),
        }
    }
    let check_methods = |owner: &str, methods: &[HybridMethodSpec]| {
        methods.iter().try_for_each(|m| {
            let at = format!("{owner}::{}", m.name);
            m.params
                .iter()
                .try_for_each(|p| check(&p.ty, spec, &at))?;
            check(&m.return_type, spec, &at)
        })
    };
    for te in &spec.tagged_enums {
        for v in &te.variants {
            for ft in v.field_types() {
                check(ft, spec, &format!("{}::{}", te.name, v.name))?;
            }
        }
    }
    for s in &spec.structs {
        for f in &s.fields {
            check(&f.ty, spec, &format!("{}.{}", s.name, f.name))?;
        }
    }
    for m in &spec.modules {
        for e in &m.events {
            for p in &e.params {
                check(&p.ty, spec, &format!("{}::{}", m.name, e.name))?;
            }
        }
        check_methods(&m.name, &m.methods)?;
    }
    for v in &spec.views {
        for p in &v.props {
            check(&p.ty, spec, &format!("{}.{}", v.name, p.name))?;
        }
        for e in &v.events {
            for p in &e.params {
                check(&p.ty, spec, &format!("{}::{}", v.name, e.name))?;
            }
        }
        check_methods(&v.name, &v.methods)?;
    }
    Ok(())
}

pub(super) fn kotlin_type_has_default(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    match ty {
        HybridType::TaggedEnum(_) => false,
        HybridType::Handle(name) => !spec.is_serializable_handle(name),
        HybridType::Box(inner) | HybridType::FixedArray { elem: inner, .. } => {
            kotlin_type_has_default(inner, spec)
        }
        HybridType::Struct(name) => spec
            .find_struct(name)
            .is_some_and(|s| s.fields.iter().all(|f| kotlin_type_has_default(&f.ty, spec))),
        _ => true,
    }
}

/// A `const val` initializer of an enum/u32/i32 discriminant as a Kotlin `Int`.
pub(super) fn kotlin_int_literal(bits: u32) -> String {
    match bits.cast_signed() {
        i32::MIN => "Int.MIN_VALUE".to_string(),
        v => v.to_string(),
    }
}

/// A `const val` initializer of an `i64` hybrid enum discriminant as a Kotlin `Int`.
pub(super) fn kotlin_enum_literal(value: i64) -> String {
    kotlin_int_literal(value as u32)
}

/// A `const val` initializer of the `u64` bits as a Kotlin `Long`.
pub(super) fn kotlin_long_literal(bits: u64) -> String {
    match bits.cast_signed() {
        i64::MIN => "Long.MIN_VALUE".to_string(),
        v => format!("{v}L"),
    }
}

pub(super) fn kotlin_type(ty: &HybridType) -> String {
    match ty {
        HybridType::Void => "Unit".to_string(),
        HybridType::Bool => "Boolean".to_string(),
        HybridType::U8 | HybridType::U16 | HybridType::I32 | HybridType::U32 | HybridType::ModStatus => "Int".to_string(),
        HybridType::Usize | HybridType::I64 | HybridType::U64 => "Long".to_string(),
        HybridType::F32 => "Float".to_string(),
        HybridType::F64 => "Double".to_string(),
        HybridType::String => "String".to_string(),
        HybridType::Bytes => "ByteArray".to_string(),
        HybridType::Optional(inner) => format!("{}?", kotlin_type(inner)),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            format!("List<{}>", kotlin_type(inner))
        }
        HybridType::Result { ok, .. } => kotlin_type(ok),
        HybridType::Box(inner) => kotlin_type(inner),
        HybridType::Struct(name)
        | HybridType::Enum(name)
        | HybridType::TaggedEnum(name)
        | HybridType::Handle(name) => name.clone(),
        HybridType::Value => "DynamicValue".to_string(),
        // Rejected up front by `check_kotlin_supported`; `Nothing` would fail `kotlinc` loudly.
        HybridType::ConstPtr(_) | HybridType::MutPtr(_) => "Nothing".to_string(),
    }
}

/// Fully-qualified Kotlin type spelling for use inside `sealed interface` scopes where a nested
/// variant class (e.g. `Block.List` or `Block.CodeBlock`) could shadow `List` or a top-level type.
pub(super) fn kotlin_qualified_type(ty: &HybridType) -> String {
    match ty {
        HybridType::Optional(inner) => format!("{}?", kotlin_qualified_type(inner)),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            format!("kotlin.collections.List<{}>", kotlin_qualified_type(inner))
        }
        HybridType::Result { ok, .. } => kotlin_qualified_type(ok),
        HybridType::Box(inner) => kotlin_qualified_type(inner),
        HybridType::Struct(name)
        | HybridType::Enum(name)
        | HybridType::TaggedEnum(name)
        | HybridType::Handle(name) => format!("{KOTLIN_PACKAGE}.{name}"),
        other => kotlin_type(other),
    }
}

fn jni_scalar_types(ty: &HybridType) -> Option<(&'static str, &'static str)> {
    Some(match ty {
        HybridType::Bool => ("Boolean", "jboolean"),
        HybridType::U8
        | HybridType::U16
        | HybridType::I32
        | HybridType::U32
        | HybridType::ModStatus
        | HybridType::Enum(_) => ("Int", "jint"),
        HybridType::Usize | HybridType::I64 | HybridType::U64 | HybridType::Handle(_) => {
            ("Long", "jlong")
        }
        HybridType::F32 => ("Float", "jfloat"),
        HybridType::F64 => ("Double", "jdouble"),
        HybridType::String => ("String", "jstring"),
        _ => return None,
    })
}

fn unwrap_result_ok(ty: &HybridType) -> &HybridType {
    match ty {
        HybridType::Result { ok, .. } => ok.as_ref(),
        other => other,
    }
}

pub(super) fn kotlin_jni_param_type(ty: &HybridType) -> &'static str {
    jni_scalar_types(ty).map_or("ByteBuffer", |(kt, _)| kt)
}

pub(super) fn kotlin_jni_return_type(ty: &HybridType) -> &'static str {
    let eff = unwrap_result_ok(ty);
    if matches!(eff, HybridType::Void) {
        return "Unit";
    }
    jni_scalar_types(eff).map_or("ByteArray", |(kt, _)| kt)
}

pub(super) fn jni_cpp_param_type(ty: &HybridType) -> &'static str {
    jni_scalar_types(ty).map_or("jobject", |(_, cpp)| cpp)
}

pub(super) fn jni_cpp_return_type(ty: &HybridType) -> &'static str {
    let eff = unwrap_result_ok(ty);
    if matches!(eff, HybridType::Void) {
        return "void";
    }
    jni_scalar_types(eff).map_or("jbyteArray", |(_, cpp)| cpp)
}

pub(super) fn jni_cpp_zero_return(ty: &HybridType) -> &'static str {
    let eff = match ty {
        HybridType::Result { ok, .. } => ok.as_ref(),
        other => other,
    };
    match eff {
        HybridType::Void => "",
        HybridType::Bool => " JNI_FALSE",
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::ModStatus
        | HybridType::I64
        | HybridType::U64
        | HybridType::Handle(_)
        | HybridType::Enum(_) => " 0",
        HybridType::F32 | HybridType::F64 => " 0.0",
        _ => " nullptr",
    }
}

pub(super) fn kotlin_default_value(
    ty: &HybridType,
    def: Option<&HybridDefaultValue>,
    spec: &HybridFileSpec,
) -> String {
    if let Some(d) = def {
        if let HybridType::Optional(inner) = ty {
            return match d {
                HybridDefaultValue::None => "null".to_string(),
                other => kotlin_default_value(inner, Some(other), spec),
            };
        }
        return match (d, ty) {
            (HybridDefaultValue::Bool(b), _) => b.to_string(),
            // Integers keep their bits: `u32` / `u64` above the signed range and `i64::MIN` are
            // not Kotlin literals, so they go through the signed `const` spellings.
            (HybridDefaultValue::Int(i), HybridType::I64 | HybridType::U64 | HybridType::Usize) => {
                kotlin_long_literal(i.cast_unsigned())
            }
            (HybridDefaultValue::Int(i), HybridType::F32) => format!("{i}.0f"),
            (HybridDefaultValue::Int(i), HybridType::F64) => format!("{i}.0"),
            (HybridDefaultValue::Int(i), _) => kotlin_int_literal(*i as u32),
            (HybridDefaultValue::UInt(u), HybridType::I64 | HybridType::U64 | HybridType::Usize) => {
                kotlin_long_literal(*u)
            }
            (HybridDefaultValue::UInt(u), HybridType::F32) => format!("{u}.0f"),
            (HybridDefaultValue::UInt(u), HybridType::F64) => format!("{u}.0"),
            (HybridDefaultValue::UInt(u), _) => kotlin_int_literal(*u as u32),
            (HybridDefaultValue::Float(f), HybridType::F32) => {
                format!("{}f", format_float_literal(*f))
            }
            (HybridDefaultValue::Float(f), _) => format_float_literal(*f),
            (HybridDefaultValue::String(s), _) => format!("\"{}\"", escape_kotlin_string(s)),
            (HybridDefaultValue::EnumVariant { enum_name, variant }, _) => {
                format!("{enum_name}.{variant}")
            }
            (HybridDefaultValue::None, _) => "null".to_string(),
        };
    }

    match ty {
        HybridType::Bool => "false".to_string(),
        HybridType::U8 | HybridType::U16 | HybridType::I32 | HybridType::U32 | HybridType::ModStatus => "0".to_string(),
        HybridType::Usize | HybridType::I64 | HybridType::U64 => "0L".to_string(),
        HybridType::F32 => "0.0f".to_string(),
        HybridType::F64 => "0.0".to_string(),
        HybridType::String => "\"\"".to_string(),
        HybridType::Bytes => "ByteArray(0)".to_string(),
        HybridType::Optional(_) => "null".to_string(),
        HybridType::Vec(_) => "emptyList()".to_string(),
        HybridType::FixedArray { elem, len } => {
            format!("List({len}) {{ {} }}", kotlin_default_value(elem, None, spec))
        }
        HybridType::Struct(name) => format!("{name}()"),
        HybridType::Enum(name) => {
            if let Some(e) = spec.find_enum(name) {
                format!("{name}.{}", e.variants[0].name)
            } else {
                format!("{name}.fromRaw(0)")
            }
        }
        HybridType::Value => "DynamicValue.NULL".to_string(),
        HybridType::Handle(name) => format!("{name}(0L)"),
        HybridType::Box(inner) => kotlin_default_value(inner, None, spec),
        // Never a field / prop type, or rejected up front by `check_kotlin_supported`.
        HybridType::Void
        | HybridType::TaggedEnum(_)
        | HybridType::Result { .. }
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_) => "Unit".to_string(),
    }
}

/// Writes `expr` (of type `ty`) to `io.github.nativeview.host.BinWriter` `w`. Locals carry the nesting `depth`,
/// so nested sequences never shadow each other.
pub(super) fn emit_kotlin_bin_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    depth: usize,
) {
    match ty {
        HybridType::Bool => writeln!(out, "{indent}{w}.writeBool({expr})"),
        HybridType::U8 | HybridType::U16 | HybridType::I32 | HybridType::ModStatus => {
            writeln!(out, "{indent}{w}.writeI64({expr}.toLong())")
        }
        // `u32` bits live in an `Int`: zero-extend, like Rust and C++ (`0xFFFFFFFF`, never `-1`).
        HybridType::U32 => writeln!(out, "{indent}{w}.writeI64({expr}.toLong() and 0xFFFFFFFFL)"),
        HybridType::Usize | HybridType::I64 | HybridType::U64 => {
            writeln!(out, "{indent}{w}.writeI64({expr})")
        }
        HybridType::F32 => writeln!(out, "{indent}{w}.writeF64({expr}.toDouble())"),
        HybridType::F64 => writeln!(out, "{indent}{w}.writeF64({expr})"),
        HybridType::Enum(_) => {
            writeln!(out, "{indent}{w}.writeI64({expr}.rawValue.toLong() and 0xFFFFFFFFL)")
        }
        HybridType::String => writeln!(out, "{indent}{w}.writeStr({expr})"),
        HybridType::Bytes => writeln!(out, "{indent}{w}.writeBytes({expr})"),
        HybridType::Struct(_) => writeln!(out, "{indent}{expr}.encodeBin({w})"),
        HybridType::Value => writeln!(out, "{indent}{expr}.writeTo({w})"),
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val _nvOv{depth} = {expr}");
            writeln!(out, "{indent}    if (_nvOv{depth} != null) {{");
            emit_kotlin_bin_write(
                out,
                &format!("{indent}        "),
                w,
                &format!("_nvOv{depth}"),
                inner,
                depth + 1,
            );
            writeln!(out, "{indent}    }} else {{");
            writeln!(out, "{indent}        {w}.writeNull()");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val _nvA{depth} = {w}.beginArray({expr}.size)");
            writeln!(out, "{indent}    for (_nvE{depth} in {expr}) {{");
            emit_kotlin_bin_write(
                out,
                &format!("{indent}        "),
                w,
                &format!("_nvE{depth}"),
                inner,
                depth + 1,
            );
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {w}.end(_nvA{depth})");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, len } => {
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val _nvArr{depth} = {expr}");
            writeln!(
                out,
                "{indent}    if (_nvArr{depth}.size != {len}) throw IllegalArgumentException(\"expected fixed array of length {len}, got ${{_nvArr{depth}.size}}\")"
            );
            writeln!(out, "{indent}    val _nvA{depth} = {w}.beginArray({len})");
            writeln!(out, "{indent}    for (_nvE{depth} in _nvArr{depth}) {{");
            emit_kotlin_bin_write(
                out,
                &format!("{indent}        "),
                w,
                &format!("_nvE{depth}"),
                elem,
                depth + 1,
            );
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {w}.end(_nvA{depth})");
            writeln!(out, "{indent}}}");
        }
        // Never values (`Void`, `Result` is unwrapped by callers) or rejected up front by
        // `check_kotlin_supported`.
        HybridType::Void
        | HybridType::Result { .. }
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_)
        | HybridType::Handle(_)
        | HybridType::TaggedEnum(_)
        | HybridType::Box(_) => {}
    }
}

/// Reads a `ty` from `io.github.nativeview.host.BinReader` `r` into `dst` (a declared `val` or `var`).
pub(super) fn emit_kotlin_bin_read(
    out: &mut CodeWriter,
    indent: &str,
    r: &str,
    dst: &str,
    ty: &HybridType,
    depth: usize,
) {
    match ty {
        HybridType::Bool => writeln!(out, "{indent}{dst} = {r}.readBool()"),
        HybridType::U8 | HybridType::U16 | HybridType::I32 | HybridType::U32 | HybridType::ModStatus => {
            writeln!(out, "{indent}{dst} = {r}.readI64().toInt()")
        }
        HybridType::Usize | HybridType::I64 | HybridType::U64 => {
            writeln!(out, "{indent}{dst} = {r}.readI64()")
        }
        HybridType::F32 => writeln!(out, "{indent}{dst} = {r}.readF64().toFloat()"),
        HybridType::F64 => writeln!(out, "{indent}{dst} = {r}.readF64()"),
        HybridType::Enum(e) => writeln!(out, "{indent}{dst} = {e}.fromRaw({r}.readI64().toInt())"),
        HybridType::String => writeln!(out, "{indent}{dst} = {r}.readStr()"),
        HybridType::Bytes => writeln!(out, "{indent}{dst} = {r}.readBytes()"),
        HybridType::Struct(s) => writeln!(out, "{indent}{dst} = {s}.decodeBin({r})"),
        HybridType::Value => writeln!(out, "{indent}{dst} = DynamicValue.read({r})"),
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}{dst} = if ({r}.readNull()) null else {{");
            writeln!(out, "{indent}    val _nvOv{depth}: {}", kotlin_type(inner));
            emit_kotlin_bin_read(
                out,
                &format!("{indent}    "),
                r,
                &format!("_nvOv{depth}"),
                inner,
                depth + 1,
            );
            writeln!(out, "{indent}    _nvOv{depth}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            // The reserve is capped (C++ `MAX_DECODE_RESERVE`): a crafted count cannot force a huge
            // allocation before the payload proves its entries exist.
            let elem = kotlin_type(inner);
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val _nvA{depth} = {r}.beginArray()");
            writeln!(
                out,
                "{indent}    val _nvList{depth} = ArrayList<{elem}>(minOf(_nvA{depth}.count, 1024))"
            );
            writeln!(out, "{indent}    repeat(_nvA{depth}.count) {{");
            writeln!(out, "{indent}        val _nvEl{depth}: {elem}");
            emit_kotlin_bin_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nvEl{depth}"),
                inner,
                depth + 1,
            );
            writeln!(out, "{indent}        _nvList{depth}.add(_nvEl{depth})");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {r}.end(_nvA{depth})");
            writeln!(out, "{indent}    {dst} = _nvList{depth}");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, len } => {
            let elem_kt = kotlin_type(elem);
            writeln!(out, "{indent}run {{");
            writeln!(out, "{indent}    val _nvA{depth} = {r}.beginArray()");
            writeln!(
                out,
                "{indent}    if (_nvA{depth}.count != {len}) throw IllegalArgumentException(\"expected fixed array of length {len}, got ${{_nvA{depth}.count}}\")"
            );
            writeln!(
                out,
                "{indent}    val _nvList{depth} = ArrayList<{elem_kt}>({len})"
            );
            writeln!(out, "{indent}    repeat({len}) {{");
            writeln!(out, "{indent}        val _nvEl{depth}: {elem_kt}");
            emit_kotlin_bin_read(
                out,
                &format!("{indent}        "),
                r,
                &format!("_nvEl{depth}"),
                elem,
                depth + 1,
            );
            writeln!(out, "{indent}        _nvList{depth}.add(_nvEl{depth})");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {r}.end(_nvA{depth})");
            writeln!(out, "{indent}    {dst} = _nvList{depth}");
            writeln!(out, "{indent}}}");
        }
        // Never values, or rejected up front by `check_kotlin_supported`.
        HybridType::Void
        | HybridType::Result { .. }
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_)
        | HybridType::Handle(_)
        | HybridType::TaggedEnum(_)
        | HybridType::Box(_) => {}
    }
}
