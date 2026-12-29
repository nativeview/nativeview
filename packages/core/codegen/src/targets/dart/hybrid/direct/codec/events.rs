//! Dart Direct-First `#[event]` payload class, event emitter, and call-parameter staging helpers.

use std::collections::BTreeSet;

use crate::naming::{dart_ident, to_pascal_case};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::direct_model::{
    DirectParamKind, WirePayloadShape, classify_direct_param, classify_wire_params,
};
use crate::writer::CodeWriter;

use super::super::super::named_params;
use super::super::super::pod_abi::pod_opt_struct_name;
use super::super::super::type_helpers::dart_type;
use super::{emit_dart_wire_read, emit_dart_wire_write};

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
        WirePayloadShape::Empty => writeln!(out, "    return emptyWireBytes;"),
        WirePayloadShape::RawStr => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    return encodeUtf8Strict({f});");
        }
        WirePayloadShape::RawBytes => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    return {f};");
        }
        WirePayloadShape::OptRawStr => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    return nvEncodeOptRawStr({f});");
        }
        WirePayloadShape::OptRawBytes => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    return nvEncodeOptRawBytes({f});");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "    final _nvW = WireWriter();");
            for p in &ev.params {
                let f = dart_ident(&p.name);
                emit_dart_wire_write(out, "    ", "_nvW", &f, &p.ty, spec);
            }
            writeln!(out, "    return _nvW.asView();");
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
            writeln!(out, "    return {ev_class}({f}: nvDecodeRawStr(bytes));");
        }
        WirePayloadShape::RawBytes => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    return {ev_class}({f}: bytes);");
        }
        WirePayloadShape::OptRawStr => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    return {ev_class}({f}: nvDecodeOptRawStr(bytes));");
        }
        WirePayloadShape::OptRawBytes => {
            let f = dart_ident(&ev.params[0].name);
            writeln!(out, "    return {ev_class}({f}: nvDecodeOptRawBytes(bytes));");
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
                HybridType::Handle(_) => args.push(format!("{pn}.requireRawValue()")),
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
                    "{indent}final _nvB{pidx} = _nvArena.bufferSlice(_nvW{pidx}.asView());"
                );
                args.push(format!("_nvB{pidx}.ptr"));
                args.push(format!("_nvB{pidx}.len"));
            }
        }
    }
}
