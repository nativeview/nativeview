//! Unified Dart `<Pascal>Client` emitter over transport (`NvServiceTransport`, in-process
//! `<Pascal>HostApi` / `Hybrid<Pascal>Host`, or direct `dart:ffi` for `impl = "rust"`) +
//! structured [`GeneratedApi`] recording. Pure Dart (web-safe, zero `dart:ffi`) when emitted into
//! `<stem>_hybrid_types.generated.dart`, with an optional native `Hybrid<Pascal>Host.toClient()`
//! adapter emitted in `<stem>_hybrid.generated.dart`.

use crate::naming::dart_ident;
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_triple_slash_doc};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::direct_model::{
    DirectClientEvent, DirectClientMethod, DirectClientModel, WirePayloadShape,
};
use crate::writer::CodeWriter;

use super::super::type_helpers::{dart_key64_const, dart_type};
use super::codec::{emit_dart_wire_read, emit_dart_wire_write};
use super::host::async_request_id_param;

/// Renders the idiomatic Dart client method signature (`Future<T>` for async, `T` for sync).
pub(crate) fn dart_client_method_sig(cm: &DirectClientMethod<'_>) -> String {
    let mname = dart_ident(&cm.camel_name);
    let params: Vec<String> = cm
        .spec
        .params
        .iter()
        .map(|p| format!("{} {}", dart_type(&p.ty), dart_ident(&p.name)))
        .collect();
    let ok_ty = dart_type(cm.ok_ty);
    if cm.is_async {
        format!("Future<{ok_ty}> {mname}({})", params.join(", "))
    } else {
        format!("{ok_ty} {mname}({})", params.join(", "))
    }
}

/// Emits pure-Dart `<Pascal>DirectConstants`, `<Pascal>InProcessHost` (web-safe in-process host
/// interface), and the unified `<Pascal>Client` class (works on both Dart VM/Flutter and Dart Web)
/// while recording every public API item into `api`.
pub(crate) fn emit_dart_unified_client(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = &model.pascal;
    let client = &model.client_name;
    let in_proc = format!("{pascal}InProcessHost");

    writeln!(out, "abstract final class {pascal}DirectConstants {{");
    writeln!(out, "  static const int serviceId = 0x{:08X};", model.service_id);
    writeln!(
        out,
        "  static const Key64 schemaHash = {};",
        dart_key64_const(model.schema_hash)
    );
    for cm in &model.methods {
        writeln!(out, "  static const int method_{} = {};", cm.camel_name, cm.method_id);
    }
    for ev in &model.events {
        writeln!(out, "  static const int event_{} = {};", ev.camel_name, ev.event_id);
    }
    writeln!(out, "}}");
    writeln!(out);

    if model.has_in_process_host {
        writeln!(
            out,
            "/// Pure-Dart in-process host interface for [{client}.inProcess] (zero FFI hop, web-safe)."
        );
        writeln!(out, "abstract interface class {in_proc} {{");
        for cm in &model.methods {
            writeln!(out, "  {};", dart_client_method_sig(cm));
        }
        writeln!(out, "}}");
        writeln!(out);
    }

    write_triple_slash_doc(out, "", model.module.doc.as_deref());
    writeln!(out, "final class {client} {{");
    api.push(
        client,
        GeneratedApiKind::Client,
        format!("final class {client}"),
        model.module.doc.as_deref(),
    );

    if model.has_in_process_host {
        writeln!(out, "  final {in_proc}? _inProcess;");
    }
    if model.is_rust_impl {
        writeln!(out, "  final {pascal}DirectClient? _directFfi;");
    }
    writeln!(out, "  final NvServiceTransport? _transport;");
    writeln!(out);

    let mut ctor_params = Vec::new();
    if model.has_in_process_host {
        ctor_params.push("this._inProcess");
    }
    if model.is_rust_impl {
        ctor_params.push("this._directFfi");
    }
    ctor_params.push("this._transport");
    writeln!(out, "  {client}._({});", ctor_params.join(", "));
    writeln!(out);

    if model.has_in_process_host {
        let sig = format!("factory {client}.inProcess({in_proc} host)");
        writeln!(out, "  /// Calls [host] directly in process with zero FFI overhead.");
        writeln!(out, "  {sig} => {client}._(host, null);");
        writeln!(out);
        api.push_member(
            client,
            "inProcess",
            GeneratedApiKind::Method,
            sig,
            Some("Calls a same-language Dart host directly in process with zero FFI hop."),
        );
    }

    if model.is_rust_impl {
        let resolve_sig = format!("factory {client}.resolve(ffi.DynamicLibrary library)");
        writeln!(out, "  /// Resolves the linked Rust module symbols from [library] via `dart:ffi`.");
        writeln!(out, "  {resolve_sig} => {client}._({pascal}DirectClient.resolve(library), null);");
        writeln!(out);
        api.push_member(
            client,
            "resolve",
            GeneratedApiKind::Method,
            resolve_sig,
            Some("Resolves the linked Rust module symbols from a dynamic library via dart:ffi."),
        );

        let sig = format!("factory {client}.direct({pascal}DirectClient directClient)");
        writeln!(out, "  /// Wraps an already-resolved direct `dart:ffi` client (`{pascal}DirectClient`).");
        writeln!(out, "  {sig} => {client}._(directClient, null);");
        writeln!(out);
        api.push_member(
            client,
            "direct",
            GeneratedApiKind::Method,
            sig,
            Some("Wraps a resolved direct dart:ffi Rust module client."),
        );

        let dispose_sig = "void dispose()".to_owned();
        writeln!(out, "  /// Releases any underlying direct `dart:ffi` module handle.");
        writeln!(out, "  {dispose_sig} {{");
        writeln!(out, "    _directFfi?.dispose();");
        writeln!(out, "  }}");
        writeln!(out);
        api.push_member(
            client,
            "dispose",
            GeneratedApiKind::Method,
            dispose_sig,
            Some("Releases any underlying direct dart:ffi module handle."),
        );
    }

    let transport_sig = format!("factory {client}.transport(NvServiceTransport transport)");
    writeln!(out, "  /// Routes calls through [transport] (e.g. `NvRuntimeRouterTransport`).");
    if model.has_in_process_host || model.is_rust_impl {
        writeln!(out, "  {transport_sig} => {client}._(null, transport);");
    } else {
        writeln!(out, "  {transport_sig} => {client}._(transport);");
    }
    writeln!(out);
    api.push_member(
        client,
        "transport",
        GeneratedApiKind::Method,
        transport_sig,
        Some("Routes calls through an NvServiceTransport."),
    );

    for cm in &model.methods {
        emit_dart_client_method(out, api, model, cm, spec);
    }

    if model.is_rust_impl && model.batch.is_some() {
        let batch_ty = format!("{pascal}Batch");
        let sig = format!("BatchReplyTable submitBatch({batch_ty} batch)");
        writeln!(out, "  {sig} {{");
        writeln!(out, "    final _d = _directFfi;");
        writeln!(out, "    if (_d == null) throw BatchException(ModStatus.unsupported.code, null, 'submitBatch requires direct dart:ffi backend');");
        writeln!(out, "    return _d.submitBatch(batch);");
        writeln!(out, "  }}");
        writeln!(out);
        api.push_member(
            client,
            "submitBatch",
            GeneratedApiKind::Method,
            sig,
            Some("Submits a coalesced batch directly to the linked Rust module."),
        );
    }

    for ev in &model.events {
        emit_dart_client_event(out, api, model, ev);
    }

    writeln!(out, "}}");
    writeln!(out);
}

/// Emits the native `Hybrid<Pascal>Host.toClient()` extension in `<stem>_hybrid.generated.dart`
/// so any `dart:ffi` `Hybrid<Pascal>Host` can be wrapped into `<Pascal>Client` with zero FFI hop.
pub(crate) fn emit_dart_host_to_client_adapter(
    out: &mut CodeWriter,
    model: &DirectClientModel<'_>,
) {
    if !model.has_in_process_host {
        return;
    }
    let pascal = &model.pascal;
    let client = &model.client_name;
    let host = &model.host_name;
    let in_proc = format!("{pascal}InProcessHost");

    writeln!(out, "final class _{pascal}HostClientAdapter implements {in_proc} {{");
    writeln!(out, "  _{pascal}HostClientAdapter(this._host, this._surface);");
    writeln!(out, "  final {host} _host;");
    writeln!(out, "  final NvSurfaceToken _surface;");
    for cm in &model.methods {
        let mname = dart_ident(&cm.camel_name);
        let sig = dart_client_method_sig(cm);
        let mut args = vec!["_surface".to_owned()];
        for p in &cm.spec.params {
            args.push(dart_ident(&p.name));
        }
        if cm.is_async {
            let req_param = async_request_id_param(cm.spec);
            args.push(format!("{req_param}: 0"));
        }
        writeln!(out, "  @override");
        writeln!(out, "  {sig} => _host.{mname}({});", args.join(", "));
    }
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "/// Adapts a native [{host}] into a zero-FFI in-process [{client}].");
    writeln!(out, "extension {pascal}HostClientExt on {host} {{");
    writeln!(out, "  {client} toClient({{NvSurfaceToken? surface}}) {{");
    writeln!(out, "    final _tok = surface ?? (ffi.Struct.create<NvSurfaceToken>()..surfaceId = 0..reloadGen = 0);");
    writeln!(out, "    return {client}.inProcess(_{pascal}HostClientAdapter(this, _tok));");
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_dart_client_method(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = &model.pascal;
    let client = &model.client_name;
    let mname = dart_ident(&cm.camel_name);
    let sig = dart_client_method_sig(cm);

    write_triple_slash_doc(out, "  ", cm.spec.doc.as_deref());
    let async_kw = if cm.is_async { " async" } else { "" };
    writeln!(out, "  {sig}{async_kw} {{");
    api.push_member(
        client,
        &cm.camel_name,
        GeneratedApiKind::Method,
        sig,
        cm.spec.doc.as_deref(),
    );

    let call_args: Vec<String> = cm.spec.params.iter().map(|p| dart_ident(&p.name)).collect();
    if model.has_in_process_host {
        writeln!(out, "    final _h = _inProcess;");
        writeln!(out, "    if (_h != null) {{");
        if cm.is_async {
            if cm.is_void_ok {
                writeln!(out, "      await _h.{mname}({});", call_args.join(", "));
                writeln!(out, "      return;");
            } else {
                writeln!(out, "      return await _h.{mname}({});", call_args.join(", "));
            }
        } else if cm.is_void_ok {
            writeln!(out, "      _h.{mname}({});", call_args.join(", "));
            writeln!(out, "      return;");
        } else {
            writeln!(out, "      return _h.{mname}({});", call_args.join(", "));
        }
        writeln!(out, "    }}");
    }

    if model.is_rust_impl {
        writeln!(out, "    final _d = _directFfi;");
        writeln!(out, "    if (_d != null) {{");
        if cm.is_async {
            if cm.is_void_ok {
                writeln!(out, "      await _d.{mname}({});", call_args.join(", "));
                writeln!(out, "      return;");
            } else {
                writeln!(out, "      return await _d.{mname}({});", call_args.join(", "));
            }
        } else if cm.is_void_ok {
            writeln!(out, "      _d.{mname}({});", call_args.join(", "));
            writeln!(out, "      return;");
        } else {
            writeln!(out, "      return _d.{mname}({});", call_args.join(", "));
        }
        writeln!(out, "    }}");
    }

    writeln!(out, "    final _t = _transport;");
    writeln!(
        out,
        "    if (_t == null) throw DirectException(ModStatus.nullHandle.code, '{client} has no transport');"
    );
    emit_dart_req_encode(out, "    ", cm, spec);
    if cm.is_async {
        writeln!(
            out,
            "    final _reply = await _t.invokeAsync({pascal}DirectConstants.serviceId, {pascal}DirectConstants.method_{}, _req);",
            cm.camel_name
        );
    } else {
        writeln!(
            out,
            "    final _reply = _t.invokeSync({pascal}DirectConstants.serviceId, {pascal}DirectConstants.method_{}, _req);",
            cm.camel_name
        );
    }
    emit_dart_reply_decode(out, "    ", cm, spec);
    writeln!(out, "  }}");
    writeln!(out);
}

fn emit_dart_req_encode(
    out: &mut CodeWriter,
    ind: &str,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    match &cm.req_wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{ind}final _req = Uint8List(0);");
        }
        WirePayloadShape::RawStr => {
            let pn = dart_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}final _req = encodeUtf8Strict({pn});");
        }
        WirePayloadShape::RawBytes => {
            let pn = dart_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}final _req = {pn};");
        }
        WirePayloadShape::OptRawStr => {
            let pn = dart_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}final Uint8List _req;");
            writeln!(out, "{ind}if ({pn} == null) {{ _req = Uint8List.fromList(const <int>[0]); }} else {{ final _b = encodeUtf8Strict({pn}); _req = Uint8List(1 + _b.length)..[0] = 1..setRange(1, 1 + _b.length, _b); }}");
        }
        WirePayloadShape::OptRawBytes => {
            let pn = dart_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}final Uint8List _req;");
            writeln!(out, "{ind}if ({pn} == null) {{ _req = Uint8List.fromList(const <int>[0]); }} else {{ _req = Uint8List(1 + {pn}.length)..[0] = 1..setRange(1, 1 + {pn}.length, {pn}); }}");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{ind}final _w = WireWriter();");
            for p in &cm.spec.params {
                let pn = dart_ident(&p.name);
                emit_dart_wire_write(out, ind, "_w", &pn, &p.ty, spec);
            }
            writeln!(out, "{ind}final _req = _w.toBytes();");
        }
    }
}

fn emit_dart_reply_decode(
    out: &mut CodeWriter,
    ind: &str,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    match &cm.reply_wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{ind}if (_reply.isNotEmpty) throw DirectException(ModStatus.codec.code, 'expected empty reply');");
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "{ind}return decodeUtf8PreserveBom(_reply);");
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "{ind}return _reply;");
        }
        WirePayloadShape::OptRawStr => {
            writeln!(out, "{ind}if (_reply.isEmpty) throw DirectException(ModStatus.codec.code, 'empty Option<String> reply');");
            writeln!(out, "{ind}if (_reply[0] == 0) {{ if (_reply.length != 1) throw DirectException(ModStatus.codec.code, 'trailing bytes'); return null; }}");
            writeln!(out, "{ind}if (_reply[0] != 1) throw DirectException(ModStatus.codec.code, 'invalid Option tag');");
            writeln!(out, "{ind}return decodeUtf8PreserveBom(Uint8List.sublistView(_reply, 1));");
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "{ind}if (_reply.isEmpty) throw DirectException(ModStatus.codec.code, 'empty Option<Bytes> reply');");
            writeln!(out, "{ind}if (_reply[0] == 0) {{ if (_reply.length != 1) throw DirectException(ModStatus.codec.code, 'trailing bytes'); return null; }}");
            writeln!(out, "{ind}if (_reply[0] != 1) throw DirectException(ModStatus.codec.code, 'invalid Option tag');");
            writeln!(out, "{ind}return Uint8List.fromList(Uint8List.sublistView(_reply, 1));");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            let ok_ty = dart_type(cm.ok_ty);
            writeln!(out, "{ind}final _r = WireReader(_reply);");
            writeln!(out, "{ind}final {ok_ty} _val;");
            emit_dart_wire_read(out, ind, "_r", "_val", cm.ok_ty, spec);
            writeln!(out, "{ind}_r.requireEnd();");
            writeln!(out, "{ind}return _val;");
        }
    }
}

fn emit_dart_client_event(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    ev: &DirectClientEvent<'_>,
) {
    let pascal = &model.pascal;
    let client = &model.client_name;
    let ename = dart_ident(&ev.camel_name);
    let ev_struct = &ev.event_struct_name;
    let sig = format!("Stream<{ev_struct}> get {ename}");

    write_triple_slash_doc(out, "  ", ev.spec.doc.as_deref());
    writeln!(out, "  {sig} {{");
    api.push_member(
        client,
        &ev.camel_name,
        GeneratedApiKind::Event,
        sig,
        ev.spec.doc.as_deref(),
    );
    writeln!(out, "    final _t = _transport;");
    writeln!(out, "    if (_t == null) return const Stream<{ev_struct}>.empty();");
    writeln!(
        out,
        "    return _t.events({pascal}DirectConstants.serviceId).where((_e) => _e.eventId == {pascal}DirectConstants.event_{}).map((_e) {{",
        ev.camel_name
    );
    match &ev.wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "      return const {ev_struct}();");
        }
        WirePayloadShape::RawStr => {
            let f = dart_ident(&ev.spec.params[0].name);
            writeln!(out, "      return {ev_struct}({f}: decodeUtf8PreserveBom(_e.payload));");
        }
        WirePayloadShape::RawBytes => {
            let f = dart_ident(&ev.spec.params[0].name);
            writeln!(out, "      return {ev_struct}({f}: _e.payload);");
        }
        WirePayloadShape::OptRawStr => {
            let f = dart_ident(&ev.spec.params[0].name);
            writeln!(out, "      if (_e.payload.length == 1 && _e.payload[0] == 0) return const {ev_struct}({f}: null);");
            writeln!(out, "      return {ev_struct}({f}: decodeUtf8PreserveBom(Uint8List.sublistView(_e.payload, 1)));");
        }
        WirePayloadShape::OptRawBytes => {
            let f = dart_ident(&ev.spec.params[0].name);
            writeln!(out, "      if (_e.payload.length == 1 && _e.payload[0] == 0) return const {ev_struct}({f}: null);");
            writeln!(out, "      return {ev_struct}({f}: Uint8List.fromList(Uint8List.sublistView(_e.payload, 1)));");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "      final _r = WireReader(_e.payload);");
            writeln!(out, "      final _v = {ev_struct}.decodeWire(_r);");
            writeln!(out, "      _r.requireEnd();");
            writeln!(out, "      return _v;");
        }
    }
    writeln!(out, "    }});");
    writeln!(out, "  }}");
    writeln!(out);
}
