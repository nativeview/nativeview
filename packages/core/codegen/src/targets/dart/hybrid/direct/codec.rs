//! Shared Dart (`dart:ffi`) Direct-First helpers:
//! - Positional `WireWriter` / `WireReader` codecs (`emit_dart_wire_write` / `emit_dart_wire_read`)
//! - Shared C-ABI scalar / parameter-list type helpers used by both client and host emitters
//! - Typed `#[event]` payload classes and `emit<Module><Event>` helpers.

use crate::naming::{dart_ident, to_pascal_case};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::direct_model::{
    DirectParamKind, WirePayloadShape, camel_enum_wire_write_method, camel_wire_write_method,
    classify_direct_param, classify_wire_params, enum_repr, wire_min_bytes,
};
use crate::writer::CodeWriter;

use super::super::named_params;
use std::collections::BTreeSet;

use super::super::pod_abi::pod_opt_struct_name;
use super::super::type_helpers::{dart_ffi_call_param_type, dart_native_value_type, dart_type};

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
        HybridType::Struct(_) => writeln!(out, "{indent}{expr}.encodeWire({w});"),
        HybridType::Value => {
            writeln!(out, "{indent}{{");
            writeln!(out, "{indent}  final _nvBw{d} = BinWriter();");
            writeln!(out, "{indent}  _nvBw{d}.raw({expr}.bytes);");
            writeln!(out, "{indent}  {w}.putBytes(_nvBw{d}.bytes);");
            writeln!(out, "{indent}}}");
        }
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
        HybridType::Struct(name) => writeln!(out, "{indent}{dst} = {name}.decodeWire({r});"),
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
        HybridType::Enum(e) => writeln!(out, "{indent}return {e}.fromRaw({var});"),
        HybridType::Struct(_) => writeln!(out, "{indent}return {var}.toDart();"),
        _ => writeln!(out, "{indent}return {var};"),
    }
}

pub(crate) fn emit_dart_module_event(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    pascal: &str,
    event_id: usize,
    ev: &HybridEventSpec,
    spec: &HybridFileSpec,
) {
    emit_dart_module_event_class(out, pascal, event_id, ev, spec);
    emit_dart_module_event_emitter(out, m, pascal, ev);
}

pub(crate) fn emit_dart_module_event_class(
    out: &mut CodeWriter,
    pascal: &str,
    event_id: usize,
    ev: &HybridEventSpec,
    spec: &HybridFileSpec,
) {
    let ev_pascal = to_pascal_case(&ev.name);
    let ev_class = format!("{pascal}{ev_pascal}Event");
    let shape = classify_wire_params(&ev.params, spec);

    writeln!(out, "final class {ev_class} {{");
    writeln!(out, "  /// Direct-FFI `event_id` of this push event within its service.");
    writeln!(out, "  static const int eventId = {event_id};");
    writeln!(out);
    for p in &ev.params {
        writeln!(out, "  final {} {};", dart_type(&p.ty), dart_ident(&p.name));
    }
    let (open, close) = named_params(ev.params.is_empty());
    write!(out, "  const {ev_class}({open}");
    for p in &ev.params {
        write!(out, "required this.{}, ", dart_ident(&p.name));
    }
    writeln!(out, "{close});");
    writeln!(out);

    writeln!(out, "  Uint8List encodeWire() {{");
    match &shape {
        WirePayloadShape::Empty => writeln!(out, "    return Uint8List(0);"),
        WirePayloadShape::RawStr => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    return encodeUtf8Strict({f});");
        }
        WirePayloadShape::RawBytes => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    return Uint8List.fromList({f});");
        }
        WirePayloadShape::OptRawStr => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    final _v = {f};");
            writeln!(out, "    if (_v == null) return Uint8List.fromList(const <int>[0]);");
            writeln!(out, "    final _raw = encodeUtf8Strict(_v);");
            writeln!(out, "    final _w = WireWriter(1 + _raw.length);");
            writeln!(out, "    _w.putU8(1);");
            writeln!(out, "    _w.putRaw(_raw);");
            writeln!(out, "    return _w.toBytes();");
        }
        WirePayloadShape::OptRawBytes => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    final _v = {f};");
            writeln!(out, "    if (_v == null) return Uint8List.fromList(const <int>[0]);");
            writeln!(out, "    final _w = WireWriter(1 + _v.length);");
            writeln!(out, "    _w.putU8(1);");
            writeln!(out, "    _w.putRaw(_v);");
            writeln!(out, "    return _w.toBytes();");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "    final _nvW = WireWriter();");
            for p in &ev.params {
                let f = dart_ident(&p.name);
                emit_dart_wire_write(out, "    ", "_nvW", &f, &p.ty, spec);
            }
            writeln!(out, "    return _nvW.toBytes();");
        }
    }
    writeln!(out, "  }}");
    writeln!(out);

    writeln!(out, "  factory {ev_class}.decodeWire(Uint8List bytes) {{");
    match &shape {
        WirePayloadShape::Empty => {
            writeln!(out, "    if (bytes.isNotEmpty) throw WireCodecException('trailing bytes: ${{bytes.length}}');");
            writeln!(out, "    return const {ev_class}();");
        }
        WirePayloadShape::RawStr => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    if (bytes.isNotEmpty && !isValidUtf8(bytes)) throw const WireCodecException('invalid UTF-8');");
            writeln!(out, "    return {ev_class}({f}: bytes.isEmpty ? '' : decodeUtf8PreserveBom(bytes));");
        }
        WirePayloadShape::RawBytes => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    return {ev_class}({f}: Uint8List.fromList(bytes));");
        }
        WirePayloadShape::OptRawStr => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    if (bytes.isEmpty) throw const WireCodecException('truncated opt tag');");
            writeln!(out, "    final _tag = bytes[0];");
            writeln!(out, "    if (_tag == 0) {{");
            writeln!(out, "      if (bytes.length != 1) throw WireCodecException('trailing bytes: ${{bytes.length - 1}}');");
            writeln!(out, "      return const {ev_class}({f}: null);");
            writeln!(out, "    }}");
            writeln!(out, "    if (_tag != 1) throw WireCodecException('invalid opt tag: $_tag');");
            writeln!(out, "    final _tail = Uint8List.sublistView(bytes, 1);");
            writeln!(out, "    if (_tail.isNotEmpty && !isValidUtf8(_tail)) throw const WireCodecException('invalid UTF-8');");
            writeln!(out, "    return {ev_class}({f}: _tail.isEmpty ? '' : decodeUtf8PreserveBom(_tail));");
        }
        WirePayloadShape::OptRawBytes => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    if (bytes.isEmpty) throw const WireCodecException('truncated opt tag');");
            writeln!(out, "    final _tag = bytes[0];");
            writeln!(out, "    if (_tag == 0) {{");
            writeln!(out, "      if (bytes.length != 1) throw WireCodecException('trailing bytes: ${{bytes.length - 1}}');");
            writeln!(out, "      return const {ev_class}({f}: null);");
            writeln!(out, "    }}");
            writeln!(out, "    if (_tag != 1) throw WireCodecException('invalid opt tag: $_tag');");
            writeln!(out, "    return {ev_class}({f}: Uint8List.fromList(Uint8List.sublistView(bytes, 1)));");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "    final _nvR = WireReader(bytes);");
            for (idx, p) in ev.params.iter().enumerate() {
                writeln!(out, "    late final {} _nvP{idx};", dart_type(&p.ty));
                emit_dart_wire_read(out, "    ", "_nvR", &format!("_nvP{idx}"), &p.ty, spec);
            }
            writeln!(out, "    _nvR.requireEnd();");
            writeln!(out, "    return {ev_class}(");
            for (idx, p) in ev.params.iter().enumerate() {
                writeln!(out, "      {}: _nvP{idx},", dart_ident(&p.name));
            }
            writeln!(out, "    );");
        }
    }
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);
}

pub(crate) fn emit_dart_module_event_emitter(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    pascal: &str,
    ev: &HybridEventSpec,
) {
    let ev_pascal = to_pascal_case(&ev.name);
    let ev_class = format!("{pascal}{ev_pascal}Event");
    let retained = if ev.retained { "true" } else { "false" };
    writeln!(
        out,
        "int emit{pascal}{ev_pascal}(NvDirectEventSink sink, NvSurfaceToken target, {ev_class} event) =>"
    );
    writeln!(
        out,
        "    directEmitEventBytes(sink, target, 0x{:08X}, {ev_class}.eventId, {retained}, event.encodeWire());",
        m.interface_id()
    );
    writeln!(out);
}

pub(crate) fn emit_dart_direct_call_params(
    out: &mut CodeWriter,
    indent: &str,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
    args: &mut Vec<String>,
    used_opt_pods: &mut BTreeSet<String>,
) {
    for (pidx, p) in method.params.iter().enumerate() {
        let pn = dart_ident(&p.name);
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => match &p.ty {
                HybridType::Bool => args.push(format!("{pn} ? 1 : 0")),
                HybridType::Enum(_) => args.push(format!("{pn}.rawValue")),
                HybridType::Struct(_) => args.push(format!("{pn}.toAbi()")),
                _ => args.push(pn),
            },
            DirectParamKind::OptPod { suffix, inner } => {
                let opt_ty = pod_opt_struct_name(&suffix, used_opt_pods);
                writeln!(
                    out,
                    "{indent}final _nvOpt{pidx} = ffi.Struct.create<{opt_ty}>();"
                );
                writeln!(out, "{indent}if ({pn} != null) {{");
                writeln!(out, "{indent}  _nvOpt{pidx}.isSome = 1;");
                match inner {
                    HybridType::Bool => {
                        writeln!(out, "{indent}  _nvOpt{pidx}.value = {pn} ? 1 : 0;");
                    }
                    HybridType::Enum(_) => {
                        writeln!(out, "{indent}  _nvOpt{pidx}.value = {pn}.rawValue;");
                    }
                    HybridType::Struct(_) => {
                        writeln!(out, "{indent}  {pn}._writeAbi(_nvOpt{pidx}.value);");
                    }
                    _ => writeln!(out, "{indent}  _nvOpt{pidx}.value = {pn};"),
                }
                writeln!(out, "{indent}}}");
                args.push(format!("_nvOpt{pidx}"));
            }
            DirectParamKind::Str => {
                writeln!(out, "{indent}final _nvS{pidx} = _nvArena.strSlice({pn});");
                args.push(format!("_nvS{pidx}.ptr"));
                args.push(format!("_nvS{pidx}.len"));
            }
            DirectParamKind::Bytes => {
                writeln!(out, "{indent}final _nvB{pidx} = _nvArena.bufferSlice({pn});");
                args.push(format!("_nvB{pidx}.ptr"));
                args.push(format!("_nvB{pidx}.len"));
            }
            DirectParamKind::OptStr => {
                writeln!(
                    out,
                    "{indent}final _nvS{pidx} = {pn} == null ? ffi.Struct.create<NvStrSlice>() : _nvArena.strSlice({pn});"
                );
                args.push(format!("{pn} != null ? 1 : 0"));
                args.push(format!("_nvS{pidx}.ptr"));
                args.push(format!("_nvS{pidx}.len"));
            }
            DirectParamKind::OptBytes => {
                writeln!(
                    out,
                    "{indent}final _nvB{pidx} = {pn} == null ? ffi.Struct.create<NvBufferSlice>() : _nvArena.bufferSlice({pn});"
                );
                args.push(format!("{pn} != null ? 1 : 0"));
                args.push(format!("_nvB{pidx}.ptr"));
                args.push(format!("_nvB{pidx}.len"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "{indent}final _nvW{pidx} = WireWriter();");
                emit_dart_wire_write(out, indent, &format!("_nvW{pidx}"), &pn, &p.ty, spec);
                writeln!(
                    out,
                    "{indent}final _nvB{pidx} = _nvArena.bufferSlice(_nvW{pidx}.toBytes());"
                );
                args.push(format!("_nvB{pidx}.ptr"));
                args.push(format!("_nvB{pidx}.len"));
            }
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
        emit_dart_wire_read(
            &mut out,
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
        assert!(zst_code.contains("maxWireVecItems"));
        assert!(
            !zst_code.contains("_r.remaining ~/"),
            "zero-size Vec must not emit remaining ~/ min_elem division:\n{zst_code}"
        );

        let mut out_u32 = CodeWriter::new();
        emit_dart_wire_read(
            &mut out_u32,
            "  ",
            "_r",
            "_dst",
            &HybridType::Vec(Box::new(HybridType::U32)),
            &spec,
        );
        assert!(out_u32.into_string().contains("_r.remaining ~/ 4"));
    }
}
