//! Struct default-value classification, `<Struct>Input` partial interfaces, `create<Struct>`
//! materializers, and zero-allocation default-filling encoders for TypeScript hybrid codegen.

use std::collections::BTreeSet;

use crate::naming::to_camel_case;
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_block_doc};
use crate::schema::hybrid::{HybridFileSpec, HybridStructSpec, HybridType};
use crate::writer::CodeWriter;

use super::TsImports;
use super::bin_emitter::{emit_ts_bin_write, ts_type};
use super::direct::codec::emit_ts_wire_write;

/// Matches Swift/Kotlin/Dart defaultability: every scalar, string, bytes, enum, optional, vec,
/// value, fixed array of defaultables, and struct of defaultables has a default; tagged enums,
/// handles, and recursive `Box<Self>` cycles remain required.
pub(super) fn ts_type_has_default(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    ts_type_has_default_inner(ty, spec, &mut BTreeSet::new())
}

fn ts_type_has_default_inner<'a>(
    ty: &'a HybridType,
    spec: &'a HybridFileSpec,
    visited: &mut BTreeSet<&'a str>,
) -> bool {
    match ty {
        HybridType::TaggedEnum(_) | HybridType::Handle(_) => false,
        HybridType::Box(inner) | HybridType::FixedArray { elem: inner, .. } => {
            ts_type_has_default_inner(inner, spec, visited)
        }
        HybridType::Struct(name) => {
            if !visited.insert(name.as_str()) {
                return false;
            }
            let ok = spec.find_struct(name).is_some_and(|s| {
                s.fields
                    .iter()
                    .all(|f| ts_type_has_default_inner(&f.ty, spec, visited))
            });
            visited.remove(name.as_str());
            ok
        }
        _ => true,
    }
}

/// Input-position TypeScript type allowing nested structs and tagged-enum payloads to omit
/// defaulted fields.
pub(super) fn ts_input_type(ty: &HybridType, imports: &mut TsImports) -> String {
    match ty {
        HybridType::Struct(name) | HybridType::TaggedEnum(name) => format!("{name}Input"),
        HybridType::Optional(inner) => format!("{} | null", ts_input_type(inner, imports)),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            format!("Array<{}>", ts_input_type(inner, imports))
        }
        HybridType::Box(inner) => ts_input_type(inner, imports),
        HybridType::Result { ok, .. } => ts_input_type(ok, imports),
        other => ts_type(other, imports),
    }
}

/// Whether `ty` contains any struct or tagged enum whose `<Name>Input` must be normalized into a
/// complete `<Name>` value (directly or inside `Option`/`Vec`/`FixedArray`/`Box`).
pub(super) fn ts_type_contains_struct(ty: &HybridType) -> bool {
    match ty {
        HybridType::Struct(_) | HybridType::TaggedEnum(_) => true,
        HybridType::Optional(inner)
        | HybridType::Vec(inner)
        | HybridType::Box(inner)
        | HybridType::FixedArray { elem: inner, .. } => ts_type_contains_struct(inner),
        HybridType::Result { ok, .. } => ts_type_contains_struct(ok),
        _ => false,
    }
}

/// Normalizes a non-`undefined` `<T>Input` expression into a complete `<T>` value.
pub(super) fn ts_normalize_expr(expr: &str, ty: &HybridType, depth: usize) -> String {
    match ty {
        HybridType::Struct(name) | HybridType::TaggedEnum(name) => format!("create{name}({expr})"),
        HybridType::Optional(inner) if ts_type_contains_struct(inner) => format!(
            "({expr} !== null && {expr} !== void 0 ? {} : null)",
            ts_normalize_expr(expr, inner, depth + 1)
        ),
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. }
            if ts_type_contains_struct(inner) =>
        {
            format!(
                "{expr}.map((_el{depth}) => {})",
                ts_normalize_expr(&format!("_el{depth}"), inner, depth + 1)
            )
        }
        HybridType::Box(inner) => ts_normalize_expr(expr, inner, depth),
        _ => expr.to_string(),
    }
}

/// Materializes one potentially-omitted input field expression `src` of type `ty` into its
/// complete output value (shared by both struct and tagged-enum struct-variant factories).
pub(super) fn ts_materialize_field_expr(
    src: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) -> String {
    if !ts_type_has_default(ty, spec) {
        ts_normalize_expr(src, ty, 0)
    } else if matches!(ty, HybridType::Optional(_)) {
        if ts_type_contains_struct(ty) {
            ts_normalize_expr(src, ty, 0)
        } else {
            format!("{src} ?? null")
        }
    } else if let HybridType::Struct(nested) = ty {
        format!("create{nested}({src})")
    } else if ts_type_contains_struct(ty) {
        format!(
            "{src} !== void 0 ? {} : {}",
            ts_normalize_expr(src, ty, 0),
            ts_default_value(ty, spec, false)
        )
    } else {
        format!("{src} ?? {}", ts_default_value(ty, spec, false))
    }
}

/// Default expression for `ty`. When `for_wire_readonly` is true, avoids allocating temporary
/// empty byte buffers (`_nv.EMPTY_BYTES`) and nested struct objects (`{}`).
pub(super) fn ts_default_value(
    ty: &HybridType,
    spec: &HybridFileSpec,
    for_wire_readonly: bool,
) -> String {
    match ty {
        HybridType::Bool => "false".to_string(),
        HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::F32
        | HybridType::F64
        | HybridType::ModStatus
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_) => "0".to_string(),
        HybridType::I64 | HybridType::U64 => "0n".to_string(),
        HybridType::String => "''".to_string(),
        HybridType::Bytes => {
            if for_wire_readonly {
                "_nv.EMPTY_BYTES".to_string()
            } else {
                "new Uint8Array(0)".to_string()
            }
        }
        HybridType::Optional(_) => "null".to_string(),
        HybridType::Vec(_) => "[]".to_string(),
        HybridType::FixedArray { elem, len } => format!(
            "Array.from({{ length: {len} }}, () => ({}))",
            ts_default_value(elem, spec, for_wire_readonly)
        ),
        HybridType::Enum(name) => spec
            .find_enum(name)
            .and_then(|e| e.variants.first())
            .map_or_else(|| "0".to_string(), |v| format!("{name}.{}", v.name)),
        HybridType::Struct(name) => {
            if for_wire_readonly {
                "_NV_EMPTY_OBJ".to_string()
            } else {
                format!("create{name}()")
            }
        }
        HybridType::Value => "_nv.DynamicValue.NULL".to_string(),
        HybridType::Box(inner) => ts_default_value(inner, spec, for_wire_readonly),
        HybridType::Void
        | HybridType::Handle(_)
        | HybridType::TaggedEnum(_)
        | HybridType::Result { .. } => "undefined".to_string(),
    }
}

/// Emits `export interface <Name>Input` (with optional defaulted fields) and
/// `export function create<Name>(init: <Name>Input [= {}]): <Name>`.
pub(super) fn emit_ts_struct_input_and_factory(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    s: &HybridStructSpec,
    spec: &HybridFileSpec,
) {
    let name = &s.name;
    let all_have_default = s.fields.iter().all(|f| ts_type_has_default(&f.ty, spec));

    writeln!(out, "export interface {name}Input {{");
    for f in &s.fields {
        let fname = to_camel_case(&f.name);
        let fty = ts_input_type(&f.ty, imports);
        write_block_doc(out, "  ", f.doc.as_deref());
        if ts_type_has_default(&f.ty, spec) {
            writeln!(out, "  {fname}?: {fty} | undefined;");
        } else {
            writeln!(out, "  {fname}: {fty};");
        }
    }
    writeln!(out, "}}");
    writeln!(out);

    let param = if s.fields.is_empty() { "_init" } else { "init" };
    let default_arg = if all_have_default { " = {}" } else { "" };
    let sig = format!("export function create{name}({param}: {name}Input{default_arg}): {name}");
    writeln!(out, "{sig} {{");
    api.push(
        format!("create{name}"),
        GeneratedApiKind::Method,
        sig,
        s.doc.as_deref(),
    );
    if s.fields.is_empty() {
        writeln!(out, "  return {{}};");
        writeln!(out, "}}");
        writeln!(out);
        return;
    }
    writeln!(out, "  return {{");
    for f in &s.fields {
        let fname = to_camel_case(&f.name);
        let src = format!("init.{fname}");
        let rhs = ts_materialize_field_expr(&src, &f.ty, spec);
        writeln!(out, "    {fname}: {rhs},");
    }
    writeln!(out, "  }};");
    writeln!(out, "}}");
    writeln!(out);
}

/// Emits wire-encoding statements for one field of a `<Struct>Input` without allocating temporary
/// arrays or byte buffers when optional/defaulted fields are omitted.
pub(super) fn emit_ts_struct_field_wire_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    if let HybridType::Box(inner) = ty {
        emit_ts_struct_field_wire_write(out, indent, w, expr, inner, spec);
        return;
    }
    if !ts_type_has_default(ty, spec) || matches!(ty, HybridType::Optional(_)) {
        emit_ts_wire_write(out, indent, w, expr, ty, spec);
        return;
    }
    let d = indent.len();
    match ty {
        HybridType::Vec(inner) => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const _seq{d} = {expr};");
            writeln!(out, "{indent}  if (_seq{d} !== void 0) {{");
            writeln!(out, "{indent}    {w}.putLen(_seq{d}.length);");
            writeln!(out, "{indent}    for (const _el{d} of _seq{d}) {{");
            emit_ts_wire_write(
                out,
                &format!("{indent}      "),
                w,
                &format!("_el{d}"),
                inner,
                spec,
            );
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}  }} else {{");
            writeln!(out, "{indent}    {w}.putLen(0);");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, len } => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const _fa{d} = {expr};");
            writeln!(out, "{indent}  if (_fa{d} !== void 0) {{");
            emit_ts_wire_write(
                out,
                &format!("{indent}    "),
                w,
                &format!("_fa{d}"),
                ty,
                spec,
            );
            writeln!(out, "{indent}  }} else {{");
            writeln!(
                out,
                "{indent}    for (let _fi{d} = 0; _fi{d} < {len}; _fi{d} += 1) {{"
            );
            emit_ts_default_wire_write(out, &format!("{indent}      "), w, elem, spec);
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        _ => {
            let def = ts_default_value(ty, spec, true);
            emit_ts_wire_write(out, indent, w, &format!("({expr} ?? {def})"), ty, spec);
        }
    }
}

/// Emits wire-encoding statements for the default value of `ty` without allocating temporary arrays.
fn emit_ts_default_wire_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    let d = indent.len();
    match ty {
        HybridType::Box(inner) => emit_ts_default_wire_write(out, indent, w, inner, spec),
        HybridType::Optional(_) => writeln!(out, "{indent}{w}.putBool(false);"),
        HybridType::Vec(_) => writeln!(out, "{indent}{w}.putLen(0);"),
        HybridType::FixedArray { elem, len } => {
            writeln!(
                out,
                "{indent}for (let _fi{d} = 0; _fi{d} < {len}; _fi{d} += 1) {{"
            );
            emit_ts_default_wire_write(out, &format!("{indent}  "), w, elem, spec);
            writeln!(out, "{indent}}}");
        }
        _ => {
            let def = ts_default_value(ty, spec, true);
            emit_ts_wire_write(out, indent, w, &def, ty, spec);
        }
    }
}

/// Emits `BinWriter` encoding statements for one field of a `<Struct>Input`.
pub(super) fn emit_ts_struct_field_bin_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    if let HybridType::Box(inner) = ty {
        emit_ts_struct_field_bin_write(out, indent, w, expr, inner, spec);
        return;
    }
    if !ts_type_has_default(ty, spec) || matches!(ty, HybridType::Optional(_)) {
        emit_ts_bin_write(out, indent, w, expr, ty);
        return;
    }
    let d = indent.len();
    match ty {
        HybridType::Vec(inner) => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const _seq{d} = {expr};");
            writeln!(out, "{indent}  if (_seq{d} !== void 0) {{");
            writeln!(
                out,
                "{indent}    const _mark{d} = {w}.beginArray(_seq{d}.length);"
            );
            writeln!(out, "{indent}    for (const _el{d} of _seq{d}) {{");
            emit_ts_bin_write(
                out,
                &format!("{indent}      "),
                w,
                &format!("_el{d}"),
                inner,
            );
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {w}.end(_mark{d});");
            writeln!(out, "{indent}  }} else {{");
            writeln!(out, "{indent}    const _mark{d} = {w}.beginArray(0);");
            writeln!(out, "{indent}    {w}.end(_mark{d});");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, len } => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const _fa{d} = {expr};");
            writeln!(out, "{indent}  if (_fa{d} !== void 0) {{");
            emit_ts_bin_write(out, &format!("{indent}    "), w, &format!("_fa{d}"), ty);
            writeln!(out, "{indent}  }} else {{");
            writeln!(out, "{indent}    const _mark{d} = {w}.beginArray({len});");
            writeln!(
                out,
                "{indent}    for (let _fi{d} = 0; _fi{d} < {len}; _fi{d} += 1) {{"
            );
            emit_ts_default_bin_write(out, &format!("{indent}      "), w, elem, spec);
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {w}.end(_mark{d});");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        _ => {
            let def = ts_default_value(ty, spec, true);
            emit_ts_bin_write(out, indent, w, &format!("({expr} ?? {def})"), ty);
        }
    }
}

fn emit_ts_default_bin_write(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    let d = indent.len();
    match ty {
        HybridType::Box(inner) => emit_ts_default_bin_write(out, indent, w, inner, spec),
        HybridType::Optional(_) => writeln!(out, "{indent}{w}.writeNull();"),
        HybridType::Vec(_) => {
            writeln!(
                out,
                "{indent}{{ const _m{d} = {w}.beginArray(0); {w}.end(_m{d}); }}"
            );
        }
        HybridType::FixedArray { elem, len } => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  const _m{d} = {w}.beginArray({len});");
            writeln!(
                out,
                "{indent}  for (let _fi{d} = 0; _fi{d} < {len}; _fi{d} += 1) {{"
            );
            emit_ts_default_bin_write(out, &format!("{indent}    "), w, elem, spec);
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {w}.end(_m{d});");
            writeln!(out, "{indent}}}");
        }
        _ => {
            let def = ts_default_value(ty, spec, true);
            emit_ts_bin_write(out, indent, w, &def, ty);
        }
    }
}
