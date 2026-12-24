//! Unified Dart `<Pascal>Client` emitter over transport (`NvServiceTransport`, in-process
//! `<Pascal>LocalProvider` / `<Pascal>Provider`, or direct `dart:ffi` for `impl = "rust"`) +
//! structured [`GeneratedApi`] recording. Pure Dart (web-safe, zero `dart:ffi`) when emitted into
//! `<stem>_hybrid_types.generated.dart`, with an optional native `<Pascal>Provider.toClient()`
//! adapter emitted in `<stem>_hybrid.generated.dart`.

use crate::naming::{dart_ident, to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_triple_slash_doc};
use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::{
    DirectClientEvent, DirectClientMethod, DirectClientModel, WirePayloadShape, handle_closed_by,
    type_has_bound_handle,
};
use crate::writer::CodeWriter;

use super::super::type_helpers::{
    dart_key64_const, dart_param_type, dart_type, emit_dart_bytes_param_doc,
};
use super::codec::{emit_dart_wire_read, emit_dart_wire_write};
use super::host::async_request_id_param;

fn emit_dart_bind_returned_handles(
    out: &mut CodeWriter,
    ind: &str,
    expr: &str,
    ty: &HybridType,
    model: &DirectClientModel<'_>,
    spec: &HybridFileSpec,
) {
    if !type_has_bound_handle(ty, model, spec) {
        return;
    }
    match ty {
        HybridType::Handle(name) => {
            writeln!(out, "{ind}_nvBind{name}({expr});");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{ind}if ({expr} != null) {{");
            emit_dart_bind_returned_handles(out, &format!("{ind}  "), expr, inner, model, spec);
            writeln!(out, "{ind}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{ind}for (final _nvBh in {expr}) {{");
            emit_dart_bind_returned_handles(out, &format!("{ind}  "), "_nvBh", inner, model, spec);
            writeln!(out, "{ind}}}");
        }
        _ => {}
    }
}

fn dart_cancel_token_param(cm: &DirectClientMethod<'_>) -> &'static str {
    if cm.spec.params.iter().any(|p| dart_ident(&p.name) == "cancelToken") {
        "nvCancelToken"
    } else {
        "cancelToken"
    }
}

fn dart_client_method_sig_inner(cm: &DirectClientMethod<'_>, widen_bytes: bool) -> String {
    let mname = dart_ident(&cm.camel_name);
    let mut params: Vec<String> = cm.spec.params.iter().map(|p| {
        let pty = if widen_bytes { dart_param_type(&p.ty) } else { dart_type(&p.ty) };
        format!("{pty} {}", dart_ident(&p.name))
    }).collect();
    let ok_ty = dart_type(cm.ok_ty);
    if cm.is_async {
        params.push(format!("{{NvCancelToken? {}}}", dart_cancel_token_param(cm)));
        format!("Future<{ok_ty}> {mname}({})", params.join(", "))
    } else {
        format!("{ok_ty} {mname}({})", params.join(", "))
    }
}

/// Renders the idiomatic Dart client method signature (`Future<T>` with optional `{NvCancelToken? cancelToken}` for async, `T` for sync).
pub(crate) fn dart_client_method_sig(cm: &DirectClientMethod<'_>) -> String { dart_client_method_sig_inner(cm, true) }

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
    let in_proc = format!("{pascal}LocalProvider");

    writeln!(out, "abstract final class {pascal}DirectConstants {{");
    writeln!(out, "  static const int serviceId = 0x{:08X};", model.service_id);
    writeln!(
        out,
        "  static const Key64 schemaHash = {};",
        dart_key64_const(model.schema_hash)
    );
    for cm in &model.methods {
        writeln!(out, "  static const int method{} = {};", to_pascal_case(&cm.spec.name), cm.method_id);
    }
    for ev in &model.events {
        writeln!(out, "  static const int event{} = {};", to_pascal_case(&ev.spec.name), ev.event_id);
    }
    writeln!(out, "}}");
    writeln!(out);

    if model.has_in_process_host {
        writeln!(
            out,
            "/// Pure-Dart in-process provider interface for [{client}.inProcess] (zero FFI hop, web-safe)."
        );
        writeln!(out, "abstract interface class {in_proc} {{");
        for cm in &model.methods {
            writeln!(out, "  {};", dart_client_method_sig_inner(cm, false));
        }
        writeln!(out, "}}");
        writeln!(out);
    }

    write_sdk_triple_slash_doc(out, "", model.module.doc.as_deref(), "dart");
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
    if !model.events.is_empty() {
        writeln!(out, "  final bool _useRegistryEvents;");
    }
    writeln!(out);

    let mut ctor_params = Vec::new();
    if model.has_in_process_host {
        ctor_params.push("this._inProcess");
    }
    if model.is_rust_impl {
        ctor_params.push("this._directFfi");
    }
    ctor_params.push("this._transport");
    if !model.events.is_empty() {
        ctor_params.push("this._useRegistryEvents");
    }
    writeln!(out, "  {client}._({});", ctor_params.join(", "));
    writeln!(out);

    let default_sig = format!("factory {client}()");
    let reg_ev_true = if model.events.is_empty() { "" } else { ", true" };
    let reg_ev_false = if model.events.is_empty() { "" } else { ", false" };
    let snake = to_snake_case(&model.module.name);
    let upper = snake.to_ascii_uppercase();
    writeln!(out, "  /// Uses the app's registered provider or default runtime transport.");
    writeln!(out, "  {default_sig} {{");
    writeln!(out, "    NvServiceRegistry.ensureModuleLoaded({pascal}DirectConstants.serviceId);");
    if model.is_rust_impl {
        writeln!(
            out,
            "    NvDefaultRuntimeTransport.ensureRustModuleLoaded(libStem: 'nativeview_{snake}', envVar: 'NV_{upper}_LIB', probeSymbol: 'nv_mod_{snake}_unregister_runtime');"
        );
    }
    match (model.has_in_process_host, model.is_rust_impl) {
        (true, true) => writeln!(
            out,
            "    return {client}._(NvServiceRegistry.provider<{in_proc}>({pascal}DirectConstants.serviceId), null, NvServiceRegistry.defaultTransport{reg_ev_true});"
        ),
        (true, false) => writeln!(
            out,
            "    return {client}._(NvServiceRegistry.provider<{in_proc}>({pascal}DirectConstants.serviceId), NvServiceRegistry.defaultTransport{reg_ev_true});"
        ),
        (false, true) => writeln!(
            out,
            "    return {client}._(null, NvServiceRegistry.defaultTransport{reg_ev_true});"
        ),
        (false, false) => writeln!(
            out,
            "    return {client}._(NvServiceRegistry.defaultTransport{reg_ev_true});"
        ),
    }
    writeln!(out, "  }}");
    writeln!(out);
    api.push_member(
        client,
        "new",
        GeneratedApiKind::Method,
        default_sig,
        Some("Uses the app's registered provider or default runtime transport."),
    );

    if model.has_in_process_host {
        let sig = if model.events.is_empty() {
            format!("factory {client}.inProcess({in_proc} provider)")
        } else {
            format!("factory {client}.inProcess({in_proc} provider, {{NvServiceTransport? events}})")
        };
        let ev_arg = if model.events.is_empty() { "null" } else { "events" };
        writeln!(out, "  /// Uses an explicit in-process provider (tests and custom setups).");
        writeln!(out, "  {sig} => {client}._(provider, {ev_arg}{reg_ev_false});");
        writeln!(out);
        api.push_member(
            client,
            "inProcess",
            GeneratedApiKind::Method,
            sig,
            Some("Uses an explicit in-process provider (tests and custom setups)."),
        );
    }

    if model.is_rust_impl {
        let resolve_sig = format!("factory {client}.resolve(ffi.DynamicLibrary library)");
        writeln!(out, "  /// Loads the bundled module from a dynamic library.");
        writeln!(out, "  {resolve_sig} => {client}._({pascal}DirectClient.resolve(library), NvServiceRegistry.defaultTransport{reg_ev_true});");
        writeln!(out);
        api.push_member(
            client,
            "resolve",
            GeneratedApiKind::Method,
            resolve_sig,
            Some("Loads the bundled module from a dynamic library."),
        );

        let sig = format!("factory {client}.direct({pascal}DirectClient directClient)");
        writeln!(out, "  /// Wraps an existing module connection.");
        writeln!(out, "  {sig} => {client}._(directClient, NvServiceRegistry.defaultTransport{reg_ev_true});");
        writeln!(out);
        api.push_member(
            client,
            "direct",
            GeneratedApiKind::Method,
            sig,
            Some("Wraps an existing module connection."),
        );

        let dispose_sig = "void dispose()".to_owned();
        writeln!(out, "  /// Releases resources held by this client.");
        writeln!(out, "  {dispose_sig} {{");
        writeln!(out, "    _directFfi?.dispose();");
        writeln!(out, "  }}");
        writeln!(out);
        api.push_member(
            client,
            "dispose",
            GeneratedApiKind::Method,
            dispose_sig,
            Some("Releases resources held by this client."),
        );
    }

    let transport_sig = format!("factory {client}.transport(NvServiceTransport transport)");
    writeln!(out, "  /// Calls through the Native View runtime.");
    if model.has_in_process_host || model.is_rust_impl {
        writeln!(out, "  {transport_sig} => {client}._(null, transport{reg_ev_false});");
    } else {
        writeln!(out, "  {transport_sig} => {client}._(transport{reg_ev_false});");
    }
    writeln!(out);
    api.push_member(
        client,
        "transport",
        GeneratedApiKind::Method,
        transport_sig,
        Some("Calls through the Native View runtime."),
    );

    for cm in &model.methods {
        emit_dart_client_method(out, api, model, cm, spec);
    }

    if let Some(batch) = model.batch.as_ref().filter(|_| model.is_rust_impl) {
        let batch_ty = format!("{pascal}Batch");
        let (ret, kw) = if batch.has_replies { ("BatchReplyTable", "return ") } else { ("void", "") };
        let sig = format!("{ret} submitBatch({batch_ty} batch)");
        writeln!(out, "  {sig} {{");
        writeln!(out, "    final _d = _directFfi;");
        writeln!(out, "    if (_d == null) throw BatchException(ModStatus.unsupported.code, null, 'submitBatch requires direct dart:ffi backend');");
        writeln!(out, "    {kw}_d.submitBatch(batch);");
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

    for alias in spec.serializable_handles() {
        let Some(close_name) = alias.close_method.as_deref() else {
            continue;
        };
        if !model.module.methods.iter().any(|mt| mt.name == close_name) {
            continue;
        }
        let hname = &alias.name;
        let close_camel = dart_ident(&to_camel_case(close_name));
        let close_pascal = to_pascal_case(close_name);
        writeln!(out, "  void _nvBind{hname}({hname} _h) {{");
        if model.is_rust_impl {
            writeln!(out, "    final _d = _directFfi;");
        }
        writeln!(out, "    final _t = _transport;");
        writeln!(out, "    _h.bindCloser((_id) {{");
        if model.is_rust_impl {
            writeln!(out, "      if (_d != null) {{ _d.{close_camel}({hname}(_id)); return; }}");
        }
        writeln!(out, "      if (_t != null) {{");
        writeln!(out, "        final _w = WireWriter(); _w.putU64(_id);");
        writeln!(out, "        _t.invokeSyncDecoded({pascal}DirectConstants.serviceId, {pascal}DirectConstants.method{close_pascal}, _w.asView(), (_, __) {{}});");
        writeln!(out, "      }}");
        writeln!(out, "    }});");
        writeln!(out, "  }}");
        writeln!(out);
    }

    writeln!(out, "}}");
    writeln!(out);
}

/// Emits the native `<Pascal>Provider.toClient()` / `registerDefault()` extension in `<stem>_hybrid.generated.dart`
/// so any `dart:ffi` `<Pascal>Provider` can be used in-process or registered for `<Pascal>Client()`.
pub(crate) fn emit_dart_host_to_client_adapter(
    out: &mut CodeWriter,
    model: &DirectClientModel<'_>,
) {
    if !model.has_in_process_host {
        return;
    }
    let pascal = &model.pascal;
    let client = &model.client_name;
    let provider = &model.provider_name;
    let in_proc = format!("{pascal}LocalProvider");

    writeln!(out, "final class _{pascal}ProviderClientAdapter implements {in_proc} {{");
    writeln!(out, "  _{pascal}ProviderClientAdapter(this._host, this._surface);");
    writeln!(out, "  final {provider} _host;");
    writeln!(out, "  final NvSurfaceToken _surface;");
    if model.methods.iter().any(|cm| cm.is_async) {
        // Shared by every instance: clients of one host must never reuse each other's ids.
        writeln!(out, "  static int _nextReqId = 1;");
    }
    for cm in &model.methods {
        let mname = dart_ident(&cm.camel_name);
        let sig = dart_client_method_sig_inner(cm, false);
        let mut args = vec!["_surface".to_owned()];
        for p in &cm.spec.params {
            args.push(dart_ident(&p.name));
        }
        writeln!(out, "  @override");
        if cm.is_async {
            let req_param = async_request_id_param(cm.spec);
            let tok = dart_cancel_token_param(cm);
            args.push(format!("{req_param}: _reqId"));
            writeln!(out, "  {sig} async {{");
            writeln!(out, "    if ({tok}?.isCancelled ?? false) throw DirectException(ModStatus.cancelled.code, 'cancelled');");
            writeln!(out, "    final _reqId = _nextReqId++;");
            writeln!(out, "    final _detach = {tok}?.onCancel(() => _host.cancel(_reqId));");
            writeln!(out, "    try {{");
            if cm.is_void_ok {
                writeln!(out, "      await _host.{mname}({});", args.join(", "));
            } else {
                writeln!(out, "      return await _host.{mname}({});", args.join(", "));
            }
            writeln!(out, "    }} finally {{");
            writeln!(out, "      _detach?.call();");
            writeln!(out, "    }}");
            writeln!(out, "  }}");
        } else {
            writeln!(out, "  {sig} => _host.{mname}({});", args.join(", "));
        }
    }
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "/// Adapts a native [{provider}] into a zero-FFI in-process [{client}].");
    writeln!(out, "extension {pascal}ProviderClientExt on {provider} {{");
    writeln!(out, "  {in_proc} toLocalProvider({{NvSurfaceToken? surface}}) {{");
    writeln!(out, "    final _tok = surface ?? (ffi.Struct.create<NvSurfaceToken>()..surfaceId = 0..reloadGen = 0);");
    writeln!(out, "    return _{pascal}ProviderClientAdapter(this, _tok);");
    writeln!(out, "  }}");
    writeln!(out, "  void registerDefault({{NvSurfaceToken? surface}}) {{");
    writeln!(out, "    NvServiceRegistry.registerProvider({pascal}DirectConstants.serviceId, toLocalProvider(surface: surface));");
    writeln!(out, "  }}");
    if model.events.is_empty() {
        writeln!(out, "  {client} toClient({{NvSurfaceToken? surface}}) => {client}.inProcess(toLocalProvider(surface: surface));");
    } else {
        writeln!(out, "  {client} toClient({{NvSurfaceToken? surface, NvServiceTransport? events}}) => {client}.inProcess(toLocalProvider(surface: surface), events: events);");
    }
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
    let closed_handle = handle_closed_by(cm, spec);
    let has_bound_ret = !cm.is_void_ok && type_has_bound_handle(cm.ok_ty, model, spec);

    write_sdk_triple_slash_doc(out, "  ", cm.spec.doc.as_deref(), "dart");
    emit_dart_bytes_param_doc(out, "  ", &cm.spec.params);
    let async_kw = if cm.is_async { " async" } else { "" };
    writeln!(out, "  {sig}{async_kw} {{");
    api.push_member(
        client,
        &cm.camel_name,
        GeneratedApiKind::Method,
        sig,
        cm.spec.doc.as_deref(),
    );

    let consumed_param = closed_handle.and_then(|alias| {
        cm.spec.params.first().map(|p| (dart_ident(&p.name), alias.name.clone()))
    });
    if let Some((ref pn, ref hname)) = consumed_param {
        writeln!(out, "    final _nvTakenId = {pn}.takeRawValue();");
        writeln!(out, "    final _nvUnmanagedH = {hname}(_nvTakenId);");
    }

    let call_args: Vec<String> = cm
        .spec
        .params
        .iter()
        .enumerate()
        .map(|(idx, p)| {
            if idx == 0 && consumed_param.is_some() {
                "_nvUnmanagedH".to_owned()
            } else {
                dart_ident(&p.name)
            }
        })
        .collect();
    if model.has_in_process_host {
        writeln!(out, "    final _h = _inProcess;");
        writeln!(out, "    if (_h != null) {{");
        let host_args: Vec<String> = cm.spec.params.iter().enumerate().map(|(idx, p)| {
            let a = &call_args[idx];
            match &p.ty {
                HybridType::Bytes => format!("nvWireBytes({a})"),
                HybridType::Optional(inner) if matches!(inner.as_ref(), HybridType::Bytes) => {
                    format!("{a} == null ? null : nvWireBytes({a})")
                }
                _ => a.clone(),
            }
        }).collect();
        if cm.is_async {
            let tok = dart_cancel_token_param(cm);
            let mut in_proc_args = host_args;
            in_proc_args.push(format!("{tok}: {tok}"));
            if cm.is_void_ok {
                writeln!(out, "      await _h.{mname}({});", in_proc_args.join(", "));
                writeln!(out, "      return;");
            } else {
                writeln!(out, "      return await _h.{mname}({});", in_proc_args.join(", "));
            }
        } else if cm.is_void_ok {
            writeln!(out, "      _h.{mname}({});", host_args.join(", "));
            writeln!(out, "      return;");
        } else {
            writeln!(out, "      return _h.{mname}({});", host_args.join(", "));
        }
        writeln!(out, "    }}");
    }

    if model.is_rust_impl {
        writeln!(out, "    final _d = _directFfi;");
        writeln!(out, "    if (_d != null) {{");
        if cm.is_async {
            let tok = dart_cancel_token_param(cm);
            let mut d_args = call_args.clone();
            d_args.push(format!("{tok}: {tok}"));
            if cm.is_void_ok {
                writeln!(out, "      await _d.{mname}({});", d_args.join(", "));
                writeln!(out, "      return;");
            } else if has_bound_ret {
                writeln!(out, "      final _res = await _d.{mname}({});", d_args.join(", "));
                emit_dart_bind_returned_handles(out, "      ", "_res", cm.ok_ty, model, spec);
                writeln!(out, "      return _res;");
            } else {
                writeln!(out, "      return await _d.{mname}({});", d_args.join(", "));
            }
        } else if cm.is_void_ok {
            writeln!(out, "      _d.{mname}({});", call_args.join(", "));
            writeln!(out, "      return;");
        } else if has_bound_ret {
            writeln!(out, "      final _res = _d.{mname}({});", call_args.join(", "));
            emit_dart_bind_returned_handles(out, "      ", "_res", cm.ok_ty, model, spec);
            writeln!(out, "      return _res;");
        } else {
            writeln!(out, "      return _d.{mname}({});", call_args.join(", "));
        }
        writeln!(out, "    }}");
    }

    let snake = to_snake_case(&model.module.name);
    writeln!(out, "    final _t = _transport;");
    writeln!(
        out,
        "    if (_t == null) throw DirectException(ModStatus.unsupported.code, '{pascal} is not available: add the nativeview_{snake}_flutter (or nativeview_{snake}_dart) dependency or attach a Native View runtime.');"
    );
    writeln!(
        out,
        "    _t.verifySchema({pascal}DirectConstants.serviceId, {pascal}DirectConstants.schemaHash, '{}');",
        model.module.name
    );
    if consumed_param.is_some() {
        writeln!(out, "    final _w = WireWriter(); _w.putU64(_nvTakenId);");
        writeln!(out, "    final _req = _w.asView();");
    } else {
        emit_dart_req_encode(out, "    ", cm, spec);
    }
    let m_pascal = to_pascal_case(&cm.spec.name);
    let ok_ty = dart_type(cm.ok_ty);
    let keep_owned_reply = matches!(
        cm.reply_wire_shape,
        WirePayloadShape::RawBytes | WirePayloadShape::OptRawBytes
    );
    if cm.is_async {
        let tok = dart_cancel_token_param(cm);
        let rel_arg = if keep_owned_reply {
            ", releaseAfterDecode: false"
        } else {
            ""
        };
        let ret_kw = if cm.is_void_ok { "await " } else { "return await " };
        writeln!(
            out,
            "    {ret_kw}_t.invokeAsyncDecoded<{ok_ty}>({pascal}DirectConstants.serviceId, {pascal}DirectConstants.method{m_pascal}, _req, (_reply, _borrowed) {{"
        );
        emit_dart_reply_decode(out, "      ", cm, model, spec);
        writeln!(out, "    }}, cancelToken: {tok}{rel_arg});");
    } else {
        let ret_kw = if cm.is_void_ok { "" } else { "return " };
        writeln!(
            out,
            "    {ret_kw}_t.invokeSyncDecoded<{ok_ty}>({pascal}DirectConstants.serviceId, {pascal}DirectConstants.method{m_pascal}, _req, (_reply, _borrowed) {{"
        );
        emit_dart_reply_decode(out, "      ", cm, model, spec);
        writeln!(out, "    }});");
    }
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
            writeln!(out, "{ind}final _req = emptyWireBytes;");
        }
        WirePayloadShape::RawStr => {
            let pn = dart_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}final _req = encodeUtf8Strict({pn});");
        }
        WirePayloadShape::RawBytes => {
            let pn = dart_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}final _req = nvWireBytes({pn});");
        }
        WirePayloadShape::OptRawStr => {
            let pn = dart_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}final _req = nvEncodeOptRawStr({pn});");
        }
        WirePayloadShape::OptRawBytes => {
            let pn = dart_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}final _req = nvEncodeOptRawBytes({pn});");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{ind}final _w = WireWriter();");
            for p in &cm.spec.params {
                let pn = dart_ident(&p.name);
                emit_dart_wire_write(out, ind, "_w", &pn, &p.ty, spec);
            }
            writeln!(out, "{ind}final _req = _w.asView();");
        }
    }
}

fn emit_dart_reply_decode(out: &mut CodeWriter, ind: &str, cm: &DirectClientMethod<'_>, model: &DirectClientModel<'_>, spec: &HybridFileSpec) {
    match &cm.reply_wire_shape {
        WirePayloadShape::Empty => writeln!(out, "{ind}if (_reply.isNotEmpty) throw DirectException(ModStatus.codec.code, 'expected empty reply');"),
        WirePayloadShape::RawStr => writeln!(out, "{ind}return nvDecodeRawStr(_reply);"),
        WirePayloadShape::RawBytes => writeln!(out, "{ind}return _borrowed && _reply.isNotEmpty ? Uint8List.fromList(_reply) : _reply;"),
        WirePayloadShape::OptRawStr => writeln!(out, "{ind}return nvDecodeOptRawStr(_reply);"),
        WirePayloadShape::OptRawBytes => writeln!(out, "{ind}return nvDecodeOptRawBytes(_reply, copy: _borrowed);"),
        WirePayloadShape::FixedScalar(_) | WirePayloadShape::FixedStruct { .. } | WirePayloadShape::Positional => {
            writeln!(out, "{ind}final _r = WireReader(_reply, borrowed: _borrowed);");
            writeln!(out, "{ind}final {} _val;", dart_type(cm.ok_ty));
            emit_dart_wire_read(out, ind, "_r", "_val", cm.ok_ty, spec);
            writeln!(out, "{ind}_r.requireEnd();");
            emit_dart_bind_returned_handles(out, ind, "_val", cm.ok_ty, model, spec);
            writeln!(out, "{ind}return _val;");
        }
    }
}

fn emit_dart_client_event(out: &mut CodeWriter, api: &mut GeneratedApi, model: &DirectClientModel<'_>, ev: &DirectClientEvent<'_>) {
    let (pascal, client, ename, ev_struct) = (&model.pascal, &model.client_name, dart_ident(&ev.camel_name), &ev.event_struct_name);
    let sig = format!("Stream<{ev_struct}> get {ename}");
    write_sdk_triple_slash_doc(out, "  ", ev.spec.doc.as_deref(), "dart");
    writeln!(out, "  {sig} {{");
    api.push_member(client, &ev.camel_name, GeneratedApiKind::Event, sig, ev.spec.doc.as_deref());
    let snake = to_snake_case(&model.module.name);
    writeln!(out, "    final _t = _transport ?? (_useRegistryEvents ? NvServiceRegistry.eventTransport({pascal}DirectConstants.serviceId) : null);");
    if model.has_in_process_host {
        writeln!(out, "    if (_t == null) return Stream<{ev_struct}>.error(DirectException(ModStatus.unsupported.code, _inProcess != null ? '{pascal} events are not available: no event source or Native View runtime attached.' : '{pascal} is not available: add the nativeview_{snake}_flutter (or nativeview_{snake}_dart) dependency or attach a Native View runtime.'));");
    } else {
        writeln!(out, "    if (_t == null) return Stream<{ev_struct}>.error(DirectException(ModStatus.unsupported.code, '{pascal} is not available: add the nativeview_{snake}_flutter (or nativeview_{snake}_dart) dependency or attach a Native View runtime.'));");
    }
    writeln!(out, "    return _t.events({pascal}DirectConstants.serviceId).where((_e) => _e.eventId == {pascal}DirectConstants.event{}).expand((_e) {{", to_pascal_case(&ev.spec.name));
    writeln!(out, "      try {{");
    writeln!(out, "        return <{ev_struct}>[{ev_struct}.decodeWire(_e.payload)];");
    writeln!(out, "      }} on DirectException {{");
    writeln!(out, "        return const <{ev_struct}>[];");
    writeln!(out, "      }} on WireCodecException {{");
    writeln!(out, "        return const <{ev_struct}>[];");
    writeln!(out, "      }} on ArgumentError {{");
    writeln!(out, "        return const <{ev_struct}>[];");
    writeln!(out, "      }}");
    writeln!(out, "    }});");
    writeln!(out, "  }}");
    writeln!(out);
}
