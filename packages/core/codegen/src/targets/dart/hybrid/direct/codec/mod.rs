//! Shared Dart (`dart:ffi`) Direct-First helpers:
//! - Positional `WireWriter` / `WireReader` codecs (`emit_dart_wire_write` / `emit_dart_wire_read`)
//! - Shared C-ABI scalar / parameter-list type helpers used by both client and host emitters
//! - Typed `#[event]` payload classes and `emit<Module><Event>` helpers.

mod events;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::{
    DirectParamKind, camel_enum_wire_write_method, camel_wire_write_method, classify_direct_param,
    enum_repr, wire_min_bytes,
};
use crate::writer::CodeWriter;

use super::super::pod_abi::pod_opt_struct_name;
use super::super::type_helpers::{dart_ffi_call_param_type, dart_native_value_type, dart_type};
pub(crate) use events::{
    emit_dart_direct_call_params, emit_dart_module_event, emit_dart_module_event_class,
    emit_dart_module_event_emitter,
};

/// Emits Dart statements writing `expr` of type `ty` into `WireWriter` `w`.
pub(crate) fn emit_dart_wire_write(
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
            writeln!(out, "{indent}{w}.{method}({expr}.rawValue);");
        }
        HybridType::Struct(_) | HybridType::TaggedEnum(_) => {
            writeln!(out, "{indent}{expr}.encodeWire({w});")
        }
        HybridType::Box(inner) => {
            emit_dart_wire_write(out, indent, w, expr, inner, spec);
        }
        HybridType::Handle(name) if spec.is_serializable_handle(name) => {
            writeln!(out, "{indent}{w}.putU64({expr}.requireRawValue());");
        }
        HybridType::Value => writeln!(out, "{indent}{w}.putBytes({expr}.bytes);"),
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  final _nvOv{d} = {expr};");
            writeln!(out, "{indent}  if (_nvOv{d} != null) {{");
            writeln!(out, "{indent}    {w}.putBool(true);");
            emit_dart_wire_write(
                out,
                &format!("{indent}    "),
                w,
                &format!("_nvOv{d}"),
                inner,
                spec,
            );
            writeln!(out, "{indent}  }} else {{");
            writeln!(out, "{indent}    {w}.putBool(false);");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  {w}.putU32({expr}.length);");
            writeln!(out, "{indent}  for (final _nvEl{d} in {expr}) {{");
            emit_dart_wire_write(
                out,
                &format!("{indent}    "),
                w,
                &format!("_nvEl{d}"),
                inner,
                spec,
            );
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem: inner, len } => {
            writeln!(out, "{indent}{{");
            writeln!(
                out,
                "{indent}  if ({expr}.length != {len}) throw RangeError.value({expr}.length, null, 'expected fixed length {len}');"
            );
            writeln!(out, "{indent}  for (final _nvEl{d} in {expr}) {{");
            emit_dart_wire_write(
                out,
                &format!("{indent}    "),
                w,
                &format!("_nvEl{d}"),
                inner,
                spec,
            );
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        _ => {}
    }
}

/// Emits Dart statements reading a `ty` from `WireReader` `r` into `dst`.
pub(crate) fn emit_dart_wire_read(
    out: &mut CodeWriter,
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
        HybridType::ModStatus => {
            writeln!(out, "{indent}{dst} = ModStatus.decodeCode({r}.readI32()).code;");
        }
        HybridType::U64 | HybridType::Usize => writeln!(out, "{indent}{dst} = {r}.readU64();"),
        HybridType::I64 => writeln!(out, "{indent}{dst} = {r}.readI64();"),
        HybridType::F32 => writeln!(out, "{indent}{dst} = {r}.readF32();"),
        HybridType::F64 => writeln!(out, "{indent}{dst} = {r}.readF64();"),
        HybridType::Enum(name) => {
            let method = match enum_repr(spec, name) {
                "u8" => "readU8",
                "u16" => "readU16",
                "i32" => "readI32",
                _ => "readU32",
            };
            writeln!(out, "{indent}{dst} = {name}.fromRaw({r}.{method}());");
        }
        HybridType::String => writeln!(out, "{indent}{dst} = {r}.readStr();"),
        HybridType::Bytes => writeln!(out, "{indent}{dst} = {r}.readBytes();"),
        HybridType::Struct(name) | HybridType::TaggedEnum(name) => {
            writeln!(out, "{indent}{dst} = {name}.decodeWire({r});")
        }
        HybridType::Box(inner) => {
            writeln!(out, "{indent}{r}.enterDepth();");
            writeln!(out, "{indent}try {{");
            emit_dart_wire_read(out, &format!("{indent}  "), r, dst, inner, spec);
            writeln!(out, "{indent}}} finally {{");
            writeln!(out, "{indent}  {r}.leaveDepth();");
            writeln!(out, "{indent}}}");
        }
        HybridType::Handle(name) if spec.is_serializable_handle(name) => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  final _nvH{d} = {r}.readU64();");
            writeln!(
                out,
                "{indent}  if (_nvH{d} == 0) throw const WireCodecException('zero {name} on wire', WireCodecErrorKind.invalidHandle);"
            );
            writeln!(out, "{indent}  {dst} = {name}(_nvH{d});");
            writeln!(out, "{indent}}}");
        }
        HybridType::Value => writeln!(out, "{indent}{dst} = DynamicValue({r}.readBytes());"),
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if (!{r}.readBool()) {{");
            writeln!(out, "{indent}  {dst} = null;");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}  {r}.enterDepth();");
            writeln!(out, "{indent}  try {{");
            writeln!(out, "{indent}    late final {} _nvOv{d};", dart_type(inner));
            emit_dart_wire_read(
                out,
                &format!("{indent}    "),
                r,
                &format!("_nvOv{d}"),
                inner,
                spec,
            );
            writeln!(out, "{indent}    {dst} = _nvOv{d};");
            writeln!(out, "{indent}  }} finally {{");
            writeln!(out, "{indent}    {r}.leaveDepth();");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            let elem_ty = dart_type(inner);
            let min_elem = wire_min_bytes(inner, spec);
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  final _nvN{d} = {r}.readU32();");
            writeln!(
                out,
                "{indent}  if (_nvN{d} > maxWireVecItems) throw WireCodecException('vec length $_nvN{d} exceeds cap', WireCodecErrorKind.lenOverflow);"
            );
            if min_elem > 0 {
                writeln!(
                    out,
                    "{indent}  if (_nvN{d} > {r}.remaining ~/ {min_elem}) throw WireCodecException('truncated vec: $_nvN{d}', WireCodecErrorKind.truncated);"
                );
            }
            writeln!(out, "{indent}  {r}.enterDepth();");
            writeln!(out, "{indent}  try {{");
            writeln!(out, "{indent}    final _nvList{d} = <{elem_ty}>[];");
            writeln!(
                out,
                "{indent}    for (var _nvI{d} = 0; _nvI{d} < _nvN{d}; _nvI{d}++) {{"
            );
            writeln!(out, "{indent}      late final {elem_ty} _nvEl{d};");
            emit_dart_wire_read(
                out,
                &format!("{indent}      "),
                r,
                &format!("_nvEl{d}"),
                inner,
                spec,
            );
            writeln!(out, "{indent}      _nvList{d}.add(_nvEl{d});");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    {dst} = _nvList{d};");
            writeln!(out, "{indent}  }} finally {{");
            writeln!(out, "{indent}    {r}.leaveDepth();");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem: inner, len } => {
            let elem_ty = dart_type(inner);
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  final _nvList{d} = <{elem_ty}>[];");
            writeln!(
                out,
                "{indent}  for (var _nvI{d} = 0; _nvI{d} < {len}; _nvI{d}++) {{"
            );
            writeln!(out, "{indent}    late final {elem_ty} _nvEl{d};");
            emit_dart_wire_read(
                out,
                &format!("{indent}    "),
                r,
                &format!("_nvEl{d}"),
                inner,
                spec,
            );
            writeln!(out, "{indent}    _nvList{d}.add(_nvEl{d});");
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}  {dst} = _nvList{d};");
            writeln!(out, "{indent}}}");
        }
        HybridType::Void
        | HybridType::Result { .. }
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_)
        | HybridType::Handle(_) => {}
    }
}

pub(crate) fn dart_direct_c_scalar_native(ty: &HybridType, spec: &HybridFileSpec) -> String {
    match ty {
        HybridType::Bool => "ffi.Uint8".to_owned(),
        other => dart_native_value_type(other, spec),
    }
}

pub(crate) fn dart_direct_c_scalar_dart(ty: &HybridType, spec: &HybridFileSpec) -> String {
    match ty {
        HybridType::Bool => "int".to_owned(),
        other => dart_ffi_call_param_type(other, spec),
    }
}

/// Appends the native (and optionally Dart-side) FFI parameter types for a Direct-First param.
pub(crate) fn push_dart_direct_param_types(
    ty: &HybridType,
    spec: &HybridFileSpec,
    native_params: &mut Vec<String>,
    mut dart_params: Option<&mut Vec<String>>,
    used_opt_pods: &mut BTreeSet<String>,
) {
    match classify_direct_param(ty, spec) {
        DirectParamKind::Scalar => {
            native_params.push(dart_direct_c_scalar_native(ty, spec));
            if let Some(dp) = dart_params.as_mut() {
                dp.push(dart_direct_c_scalar_dart(ty, spec));
            }
        }
        DirectParamKind::OptPod { suffix, .. } => {
            let s = pod_opt_struct_name(&suffix, used_opt_pods);
            native_params.push(s.clone());
            if let Some(dp) = dart_params.as_mut() {
                dp.push(s);
            }
        }
        DirectParamKind::Str | DirectParamKind::Bytes | DirectParamKind::WireEncoded => {
            native_params.push("ffi.Pointer<ffi.Uint8>".to_owned());
            native_params.push("ffi.Size".to_owned());
            if let Some(dp) = dart_params.as_mut() {
                dp.push("ffi.Pointer<ffi.Uint8>".to_owned());
                dp.push("int".to_owned());
            }
        }
        DirectParamKind::OptStr | DirectParamKind::OptBytes => {
            native_params.push("ffi.Uint8".to_owned());
            native_params.push("ffi.Pointer<ffi.Uint8>".to_owned());
            native_params.push("ffi.Size".to_owned());
            if let Some(dp) = dart_params.as_mut() {
                dp.push("int".to_owned());
                dp.push("ffi.Pointer<ffi.Uint8>".to_owned());
                dp.push("int".to_owned());
            }
        }
    }
}

pub(crate) fn emit_dart_scalar_return(out: &mut CodeWriter, indent: &str, var: &str, ty: &HybridType) {
    match ty {
        HybridType::Bool => writeln!(out, "{indent}return decodeBoolAbi({var});"),
        HybridType::ModStatus => writeln!(out, "{indent}return ModStatus.decodeCode({var}).code;"),
        HybridType::Handle(h) => {
            writeln!(out, "{indent}if ({var} == 0) throw DirectException(ModStatus.codec.code, 'zero {h} returned from FFI');");
            writeln!(out, "{indent}return {h}({var});");
        }
        HybridType::Enum(e) => writeln!(out, "{indent}return {e}.fromRaw({var});"),
        HybridType::Struct(_) => writeln!(out, "{indent}return {var}.toDart();"),
        _ => writeln!(out, "{indent}return {var};"),
    }
}
