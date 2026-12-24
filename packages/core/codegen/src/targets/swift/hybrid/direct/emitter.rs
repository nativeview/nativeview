//! Swift 6 Direct-First Hybrid emitter (`binding = "direct"`):
//! - Module constants & `#[event]` / `#[event(retained)]` structs (`Equatable, Sendable`)
//! - `impl = "rust"`: `protocol Hybrid<Name>Spec: Sendable` + `<Name>DirectClient`
//! - Delegates `impl = "host"` to [`super::host`].

use crate::naming::{swift_ident, to_camel_case, to_pascal_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_triple_slash_doc};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectClientModel, DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec,
    classify_direct_param, enum_repr, enum_repr_swift_type, mod_c_fn_name,
};
use crate::writer::CodeWriter;

use super::super::codec_emitter::{emit_swift_borrowing_method_open, swift_default_value, swift_param_type, swift_type};
use super::super::swift_label;
use super::super::types_emitter::swift_type_has_default;
use super::batch::{emit_swift_batch_builder, emit_swift_direct_client_submit_batch};
use super::client::emit_swift_unified_client;
use super::host::emit_swift_direct_host;
use super::codec::{
    emit_swift_wire_read, emit_swift_wire_write, swift_wire_write_can_throw,
};

pub(crate) fn emit_swift_direct_module(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    writeln!(out, "public enum {pascal}DirectConstants {{");
    writeln!(
        out,
        "    public static let serviceId: UInt32 = 0x{:08X}",
        m.interface_id().raw()
    );
    writeln!(
        out,
        "    public static let schemaHash: UInt64 = 0x{:016X}",
        m.schema_hash(spec)
    );
    for (idx, mt) in m.methods.iter().enumerate() {
        writeln!(
            out,
            "    public static let method{}: UInt32 = {}",
            to_pascal_case(&mt.name),
            idx + 1
        );
    }
    for (idx, ev) in m.events.iter().enumerate() {
        writeln!(
            out,
            "    public static let event{}: UInt32 = {}",
            to_pascal_case(&ev.name),
            idx + 1
        );
    }
    writeln!(out, "}}");
    writeln!(out);

    for ev in &m.events {
        emit_swift_module_event(out, api, &pascal, ev, spec);
    }

    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_swift_batch_builder(out, b, spec);
    }

    match m.implementation {
        HybridImpl::Rust => emit_swift_direct_rust_client(out, m, spec),
        HybridImpl::Host => {
            emit_swift_direct_host(out, m, spec);
            api.push(
                format!("{pascal}Provider"),
                GeneratedApiKind::HostProtocol,
                format!("public protocol {pascal}Provider: Sendable"),
                m.doc.as_deref(),
            );
        }
    }

    if let Some(model) = DirectClientModel::from_module(m, spec) {
        emit_swift_unified_client(out, api, &model, spec);
    }
}

fn emit_swift_module_event(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    pascal: &str,
    ev: &HybridEventSpec,
    spec: &HybridFileSpec,
) {
    let ev_name = format!("{pascal}{}Event", to_pascal_case(&ev.name));
    write_triple_slash_doc(out, "", ev.doc.as_deref());
    writeln!(out, "public struct {ev_name}: Equatable, Sendable {{");
    api.push(
        &ev_name,
        GeneratedApiKind::Struct,
        format!("public struct {ev_name}: Equatable, Sendable"),
        ev.doc.as_deref(),
    );
    for p in &ev.params {
        let pname = swift_ident(&p.name);
        let pty = swift_type(&p.ty);
        writeln!(out, "    public var {pname}: {pty}");
        api.push_member(
            &ev_name,
            &pname,
            GeneratedApiKind::Field,
            format!("public var {pname}: {pty}"),
            None,
        );
    }
    write!(out, "    public init(");
    for (idx, p) in ev.params.iter().enumerate() {
        if idx > 0 {
            write!(out, ", ");
        }
        if swift_type_has_default(&p.ty, spec) {
            write!(
                out,
                "{}: {} = {}",
                swift_ident(&p.name),
                swift_type(&p.ty),
                swift_default_value(&p.ty, None, spec)
            );
        } else {
            write!(out, "{}: {}", swift_ident(&p.name), swift_type(&p.ty));
        }
    }
    writeln!(out, ") {{");
    for p in &ev.params {
        let pn = swift_ident(&p.name);
        writeln!(out, "        self.{pn} = {pn}");
    }
    writeln!(out, "    }}");
    writeln!(out, "    public func encodeWire(into w: inout WireWriter) throws(WireCodecError) {{");
    for p in &ev.params {
        emit_swift_wire_write(out, "        ", "w", &format!("self.{}", swift_ident(&p.name)), &p.ty, spec, 0);
    }
    writeln!(out, "    }}");
    writeln!(out, "    public static func decodeWire(from r: inout WireReader) throws(WireCodecError) -> {ev_name} {{");
    if ev.params.is_empty() {
        writeln!(out, "        {ev_name}()");
    } else {
        let mut args = Vec::with_capacity(ev.params.len());
        for (idx, p) in ev.params.iter().enumerate() {
            let var = format!("_nvP{idx}");
            writeln!(out, "        let {var}: {}", swift_type(&p.ty));
            emit_swift_wire_read(out, "        ", "r", &var, &p.ty, spec, 0);
            args.push(format!("{}: {var}", swift_label(&p.name)));
        }
        writeln!(out, "        return {ev_name}({})", args.join(", "));
    }
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}

pub(crate) fn swift_direct_sync_sig(method: &HybridMethodSpec, with_surface: bool) -> String {
    let mname = swift_ident(&to_camel_case(&method.name));
    let mut params = Vec::new();
    if with_surface {
        params.push("surface: NvSurfaceToken".to_owned());
    }
    for p in &method.params {
        let pty = if with_surface {
            swift_type(&p.ty)
        } else {
            swift_param_type(&p.ty)
        };
        params.push(format!("{}: {pty}", swift_ident(&p.name)));
    }
    let ret = swift_type(&method.return_type);
    let ret_part = if ret == "Void" {
        String::new()
    } else {
        format!(" -> {ret}")
    };
    format!("func {mname}({}) throws{ret_part}", params.join(", "))
}

pub(crate) fn swift_direct_async_sig(method: &HybridMethodSpec, with_surface: bool) -> String {
    let mname = swift_ident(&to_camel_case(&method.name));
    let mut params = Vec::new();
    if with_surface {
        params.push("surface: NvSurfaceToken".to_owned());
    }
    params.push("requestId: UInt64".to_owned());
    for p in &method.params {
        let pty = if with_surface {
            swift_type(&p.ty)
        } else {
            swift_param_type(&p.ty)
        };
        params.push(format!("{}: {pty}", swift_ident(&p.name)));
    }
    let ok_ty = swift_type(&method.return_type);
    params.push(format!("completion: @escaping @Sendable (Result<{ok_ty}, DirectError>) -> Void"));
    format!("func {mname}({})", params.join(", "))
}

pub(crate) fn swift_c_scalar_type(ty: &HybridType, spec: &HybridFileSpec) -> String {
    match ty {
        HybridType::Bool => "UInt8".to_owned(),
        HybridType::ModStatus => "Int32".to_owned(),
        HybridType::Handle(_) => "UInt64".to_owned(),
        HybridType::Enum(e) => enum_repr_swift_type(enum_repr(spec, e)).to_owned(),
        HybridType::Struct(s) => format!("NvHybrid{s}"),
        other => swift_type(other),
    }
}

pub(crate) fn swift_c_zero(ty: &HybridType) -> String {
    match ty {
        HybridType::Struct(s) => format!("NvHybrid{s}()"),
        HybridType::F32 | HybridType::F64 => "0.0".to_owned(),
        _ => "0".to_owned(),
    }
}

pub(crate) fn swift_to_c_scalar(expr: &str, ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => format!("({expr} ? UInt8(1) : UInt8(0))"),
        HybridType::Enum(_) | HybridType::ModStatus => format!("{expr}.rawValue"),
        HybridType::Handle(_) => format!("try {expr}.requireRawValue()"),
        HybridType::Struct(_) => format!("try {expr}.toAbi()"),
        _ => expr.to_owned(),
    }
}

pub(crate) fn swift_from_c_scalar_throws(ty: &HybridType) -> bool {
    matches!(
        ty,
        HybridType::Bool
            | HybridType::ModStatus
            | HybridType::Handle(_)
            | HybridType::Enum(_)
            | HybridType::Struct(_)
    )
}

pub(crate) fn swift_from_c_scalar(expr: &str, ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => format!("try decodeBoolAbi({expr})"),
        HybridType::ModStatus => format!("try ModStatus.decodeRaw({expr})"),
        HybridType::Handle(h) => format!(
            "try {{ let _nvH = {expr}; guard _nvH != 0 else {{ throw DirectError.status(ModStatus.codec.rawValue) }}; return {h}(rawValue: _nvH) }}()"
        ),
        HybridType::Enum(e) => format!("try {e}.decodeRaw({expr})"),
        HybridType::Struct(s) => format!("try {s}.fromAbi({expr})"),
        _ => expr.to_owned(),
    }
}

fn emit_swift_direct_rust_client(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    writeln!(out, "public protocol Hybrid{pascal}Spec: Sendable {{");
    for method in &m.methods {
        if method.is_async {
            writeln!(out, "    {}", swift_direct_async_sig(method, false));
        } else {
            writeln!(out, "    {}", swift_direct_sync_sig(method, false));
        }
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "#if !NV_NO_DIRECT_C_CLIENT");
    writeln!(
        out,
        "public final class {pascal}DirectClient: Hybrid{pascal}Spec, @unchecked Sendable {{"
    );
    if !m.stateless {
        writeln!(out, "    private var handle: NvAppHandle?");
    }
    writeln!(out, "    public init() throws {{");
    writeln!(
        out,
        "        guard {}() == UInt32(NV_DIRECT_ABI_VERSION), {}() == {pascal}DirectConstants.schemaHash else {{ throw DirectError.status(ModStatus.schemaMismatch.rawValue) }}",
        mod_c_fn_name(&m.name, "abi_version"),
        mod_c_fn_name(&m.name, "schema_hash")
    );
    if !m.stateless {
        writeln!(out, "        guard let _h = {}() else {{ throw DirectError.status(ModStatus.nullHandle.rawValue) }}", mod_c_fn_name(&m.name, "create"));
        writeln!(out, "        self.handle = _h");
    }
    writeln!(out, "    }}");
    if !m.stateless {
        writeln!(out, "    deinit {{ if let _h = handle {{ {}(_h); handle = nil }} }}", mod_c_fn_name(&m.name, "destroy"));
    }

    for method in &m.methods {
        emit_swift_direct_client_method(out, m, method, spec);
    }
    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_swift_direct_client_submit_batch(out, b);
    }
    writeln!(out, "}}");
    writeln!(out, "#endif");
    writeln!(out);
}

fn emit_swift_direct_client_method(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let c_fn = mod_c_fn_name(&m.name, &method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    if method.is_async {
        let ok_ty = swift_type(&method.return_type);
        let mname_camel = swift_ident(&to_camel_case(&method.name));
        writeln!(out, "    public {} {{", swift_direct_async_sig(method, false));
        let mut base_args = Vec::new();
        if !m.stateless {
            writeln!(out, "        guard let _h = self.handle else {{ completion(.failure(.status(ModStatus.nullHandle.rawValue))); return }}");
            base_args.push("_h".to_owned());
        }
        base_args.push("requestId".to_owned());
        let invoke_throws = method
            .params
            .iter()
            .any(|p| swift_param_encode_throws(&p.ty, spec));
        writeln!(out, "        let _tramp: @convention(c) (UnsafeMutableRawPointer?, UInt64, Int32, UnsafePointer<UInt8>?, Int) -> Void = {{ ctx, _, st, ptr, len in");
        writeln!(out, "            guard let ctx, let b = DirectAsyncBox<{ok_ty}>.takeFromRaw(ctx) else {{ return }}");
        writeln!(out, "            if len < 0 || (len > 0 && ptr == nil) {{ b.resolve(.failure(.status(ModStatus.codec.rawValue))); return }}");
        writeln!(out, "            let _bytes: [UInt8] = (len > 0 && ptr != nil) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []");
        if ret.err == DirectErrKind::String {
            writeln!(out, "            if st < 0 {{ if !_bytes.isEmpty && Utf8.isValid(_bytes) {{ b.resolve(.failure(.remote(String(decoding: _bytes, as: UTF8.self)))) }} else {{ b.resolve(.failure(.status(st))) }}; return }}");
        } else {
            writeln!(out, "            if st < 0 {{ b.resolve(.failure(.status(st))); return }}");
        }
        if ret.is_option_ok() {
            writeln!(out, "            if st == ModStatus.okNone.rawValue {{");
            writeln!(out, "                if len != 0 {{ b.resolve(.failure(.status(ModStatus.codec.rawValue))); return }}");
            writeln!(out, "                b.resolve(.success(nil))");
            writeln!(out, "                return");
            writeln!(out, "            }}");
        }
        writeln!(out, "            guard st == ModStatus.ok.rawValue else {{ b.resolve(.failure(.status(ModStatus.codec.rawValue))); return }}");
        match &ret.ok {
            DirectOkKind::Void => {
                writeln!(out, "            guard len == 0 else {{ b.resolve(.failure(.status(ModStatus.codec.rawValue))); return }}");
                writeln!(out, "            b.resolve(.success(()))");
            }
            DirectOkKind::Str | DirectOkKind::OptStr => {
                writeln!(out, "            guard Utf8.isValid(_bytes) else {{ b.resolve(.failure(.status(ModStatus.codec.rawValue))); return }}");
                writeln!(out, "            b.resolve(.success(String(decoding: _bytes, as: UTF8.self)))");
            }
            DirectOkKind::Bytes | DirectOkKind::OptBytes => writeln!(out, "            b.resolve(.success(_bytes))"),
            DirectOkKind::Scalar(ty)
            | DirectOkKind::WireEncoded(ty)
            | DirectOkKind::OptPod { inner: ty, .. }
            | DirectOkKind::OptWireEncoded(ty) => {
                writeln!(out, "            do {{");
                writeln!(out, "                var _r = WireReader(_bytes)");
                writeln!(out, "                let _v: {}", swift_type(ty));
                emit_swift_wire_read(out, "                ", "_r", "_v", ty, spec, 0);
                writeln!(out, "                try _r.requireEnd()");
                writeln!(out, "                b.resolve(.success(_v))");
                writeln!(out, "            }} catch {{ b.resolve(.failure(.status(ModStatus.codec.rawValue))) }}");
            }
        }
        writeln!(out, "        }}");
        if invoke_throws {
            writeln!(out, "        do {{");
        }
        let ii = if invoke_throws { "            " } else { "        " };
        emit_swift_direct_invoke(
            out,
            ii,
            &method.params,
            base_args,
            spec,
            invoke_throws,
            false,
            false,
            |out, indent, mut call_args| {
                writeln!(out, "{indent}let _box = DirectAsyncBox<{ok_ty}>(completion)");
                writeln!(out, "{indent}let _rawCtx = _box.retainRaw()");
                call_args.push("_tramp".to_owned());
                call_args.push("_rawCtx".to_owned());
                writeln!(out, "{indent}let _st = {c_fn}({})", call_args.join(", "));
                writeln!(out, "{indent}_box.finishStart(rawCtx: _rawCtx, status: _st)");
            },
        );
        if invoke_throws {
            writeln!(out, "        }} catch {{ completion(.failure(.codec(\"direct async argument encode failed\"))) }}");
        }
        writeln!(out, "    }}");
        writeln!(out, "    public func {mname_camel}Cancel(requestId: UInt64) {{");
        if m.stateless {
            writeln!(out, "        {c_fn}_cancel(requestId)");
        } else {
            writeln!(out, "        if let _h = self.handle {{ {c_fn}_cancel(_h, requestId) }}");
        }
        writeln!(out, "    }}");
        return;
    }

    emit_swift_borrowing_method_open(out, &swift_direct_sync_sig(method, false), &method.params, false, true);
    let mut base_args = Vec::new();
    if !m.stateless {
        writeln!(out, "        guard let _h = self.handle else {{ throw DirectError.status(ModStatus.nullHandle.rawValue) }}");
        base_args.push("_h".to_owned());
    }
    if !ret.returns_status_i32() {
        let ret_decode_throws = match &ret.ok {
            DirectOkKind::Scalar(ty) => swift_from_c_scalar_throws(ty),
            DirectOkKind::OptPod { .. } => true,
            _ => false,
        };
        emit_swift_direct_invoke(
            out,
            "        ",
            &method.params,
            base_args,
            spec,
            true,
            ret_decode_throws,
            !matches!(ret.ok, DirectOkKind::Void),
            |out, indent, call_args| {
                match &ret.ok {
                    DirectOkKind::Void => writeln!(out, "{indent}{c_fn}({})", call_args.join(", ")),
                    DirectOkKind::Scalar(ty) => {
                        writeln!(out, "{indent}let _raw = {c_fn}({})", call_args.join(", "));
                        writeln!(out, "{indent}return {}", swift_from_c_scalar("_raw", ty));
                    }
                    DirectOkKind::OptPod { inner, .. } => {
                        writeln!(out, "{indent}let _raw = {c_fn}({})", call_args.join(", "));
                        writeln!(out, "{indent}guard _raw.is_some <= 1 else {{ throw DirectError.status(ModStatus.codec.rawValue) }}");
                        writeln!(out, "{indent}if _raw.is_some == 0 {{ return nil }}");
                        writeln!(out, "{indent}return {}", swift_from_c_scalar("_raw.value", inner));
                    }
                    _ => {}
                }
            },
        );
        writeln!(out, "    }}");
        return;
    }

    if let Some(pod) = ret.sync_out_pod() {
        writeln!(out, "        var _outRaw: {} = {}", swift_c_scalar_type(pod, spec), swift_c_zero(pod));
    }
    let uses_ok = ret.uses_sync_ok_sink();
    let uses_err = ret.uses_sync_err_sink();
    let invoke_throws = method
        .params
        .iter()
        .any(|p| swift_param_encode_throws(&p.ty, spec));
    let try_kw = if invoke_throws { "try " } else { "" };

    let emit_call = |out: &mut CodeWriter, indent: &str| {
        emit_swift_direct_invoke(out, indent, &method.params, base_args, spec, invoke_throws, false, true, |out, ind, mut call_args| {
            if ret.sync_out_pod().is_some() { call_args.push("&_outRaw".to_owned()); }
            if uses_ok { call_args.push("_okCb".to_owned()); call_args.push("_okCtx".to_owned()); }
            if uses_err { call_args.push("_errCb".to_owned()); call_args.push("_errCtx".to_owned()); }
            writeln!(out, "{ind}return {c_fn}({})", call_args.join(", "));
        });
    };

    if let DirectOkKind::WireEncoded(ty) | DirectOkKind::OptWireEncoded(ty) = &ret.ok {
        writeln!(out, "        return try withDirectBufferedBytes(prefix: nil, {{ _okCb, _okCtx in");
        if uses_err {
            writeln!(out, "            {try_kw}withDirectStringBytes {{ _errCb, _errCtx in");
            emit_call(out, "                ");
            writeln!(out, "            }}");
        } else {
            emit_call(out, "            ");
        }
        writeln!(out, "        }}, finish: {{ _rawRes, _okSink, _okBuf in");
        writeln!(out, "            {}", if uses_err { "let (_st, _errSink, _errMsg, _errBadUtf8) = _rawRes" } else { "let _st = _rawRes" });
        writeln!(out, "            if _okSink.violated {{ throw DirectError.status(ModStatus.codec.rawValue) }}");
        if uses_err {
            writeln!(out, "            if _errSink.violated {{ throw DirectError.status(ModStatus.codec.rawValue) }}");
            writeln!(out, "            if _st < 0 {{ if _errSink.called {{ if _errBadUtf8 {{ throw DirectError.codec(\"direct FFI sink returned invalid UTF-8\") }}; throw DirectError.remote(_errMsg) }}; throw DirectError.status(_st) }}");
        } else {
            writeln!(out, "            if _st < 0 {{ throw DirectError.status(_st) }}");
        }
        if ret.is_option_ok() {
            writeln!(out, "            if _st == ModStatus.okNone.rawValue {{ if _okSink.called {{ throw DirectError.status(ModStatus.codec.rawValue) }}; return nil }}");
        }
        writeln!(out, "            guard _st == ModStatus.ok.rawValue, _okSink.called else {{ throw DirectError.status(ModStatus.codec.rawValue) }}");
        writeln!(out, "            var _r = WireReader(unsafeBuffer: _okBuf); let _val: {}", swift_type(ty));
        emit_swift_wire_read(out, "            ", "_r", "_val", ty, spec, 0);
        writeln!(out, "            try _r.requireEnd(); return _val");
        writeln!(out, "        }})");
        writeln!(out, "    }}");
        return;
    }

    let ok_is_str = matches!(&ret.ok, DirectOkKind::Str | DirectOkKind::OptStr);
    let helper = if ok_is_str { "withDirectStringBytes" } else { "withDirectOwnedBytes" };
    if uses_ok && uses_err {
        let ok_bind = if ok_is_str { "(_rawRes, _okSink, _okStr, _okBadUtf8)" } else { "(_rawRes, _okSink, _okBytes)" };
        writeln!(out, "        let {ok_bind} = {try_kw}{helper} {{ _okCb, _okCtx in");
        writeln!(out, "            {try_kw}withDirectStringBytes {{ _errCb, _errCtx in");
        emit_call(out, "                ");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
        writeln!(out, "        let (_st, _errSink, _errMsg, _errBadUtf8) = _rawRes");
    } else if uses_ok {
        let ok_bind = if ok_is_str { "(_st, _okSink, _okStr, _okBadUtf8)" } else { "(_st, _okSink, _okBytes)" };
        writeln!(out, "        let {ok_bind} = {try_kw}{helper} {{ _okCb, _okCtx in");
        emit_call(out, "            ");
        writeln!(out, "        }}");
    } else if uses_err {
        writeln!(out, "        let (_st, _errSink, _errMsg, _errBadUtf8) = {try_kw}withDirectStringBytes {{ _errCb, _errCtx in");
        emit_call(out, "            ");
        writeln!(out, "        }}");
    } else {
        writeln!(out, "        let _st: Int32 = {try_kw}{{ () {}-> Int32 in", if invoke_throws { "throws " } else { "" });
        emit_call(out, "            ");
        writeln!(out, "        }}()");
    }
    if uses_ok { writeln!(out, "        if _okSink.violated {{ throw DirectError.status(ModStatus.codec.rawValue) }}"); }
    if uses_err {
        writeln!(out, "        if _errSink.violated {{ throw DirectError.status(ModStatus.codec.rawValue) }}");
        writeln!(out, "        if _st < 0 {{ if _errSink.called {{ if _errBadUtf8 {{ throw DirectError.codec(\"direct FFI sink returned invalid UTF-8\") }}; throw DirectError.remote(_errMsg) }}; throw DirectError.status(_st) }}");
    } else {
        writeln!(out, "        if _st < 0 {{ throw DirectError.status(_st) }}");
    }
    if ret.is_option_ok() {
        writeln!(out, "        if _st == ModStatus.okNone.rawValue {{ {}return nil }}", if uses_ok { "if _okSink.called { throw DirectError.status(ModStatus.codec.rawValue) }; " } else { "" });
    }
    writeln!(out, "        guard _st == ModStatus.ok.rawValue{} else {{ throw DirectError.status(ModStatus.codec.rawValue) }}", if uses_ok { ", _okSink.called" } else { "" });
    match &ret.ok {
        DirectOkKind::Void | DirectOkKind::WireEncoded(_) | DirectOkKind::OptWireEncoded(_) => {}
        DirectOkKind::Scalar(ty) | DirectOkKind::OptPod { inner: ty, .. } => writeln!(out, "        return {}", swift_from_c_scalar("_outRaw", ty)),
        DirectOkKind::Str | DirectOkKind::OptStr => writeln!(out, "        if _okBadUtf8 {{ throw DirectError.codec(\"direct FFI sink returned invalid UTF-8\") }}; return _okStr"),
        DirectOkKind::Bytes | DirectOkKind::OptBytes => writeln!(out, "        return _okBytes"),
    }
    writeln!(out, "    }}");
}

pub(crate) fn swift_param_encode_throws(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    match classify_direct_param(ty, spec) {
        DirectParamKind::Scalar => matches!(ty, HybridType::Struct(_) | HybridType::Handle(_)),
        DirectParamKind::OptPod { inner, .. } => matches!(inner, HybridType::Struct(_)),
        DirectParamKind::WireEncoded => swift_wire_write_can_throw(ty),
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_swift_direct_invoke(
    out: &mut CodeWriter,
    indent: &str,
    params: &[crate::schema::hybrid::HybridParamSpec],
    mut args: Vec<String>,
    spec: &HybridFileSpec,
    can_throw: bool,
    body_throws: bool,
    returns_value: bool,
    emit_call: impl FnOnce(&mut CodeWriter, &str, Vec<String>),
) {
    let mut closes = Vec::new();
    let mut cur_indent = indent.to_owned();
    let ret_kw = if returns_value { "return " } else { "" };
    for (idx, p) in params.iter().enumerate() {
        let pn = swift_ident(&p.name);
        let prior_scalar_throws = params[..idx].iter().any(|q| {
            matches!(classify_direct_param(&q.ty, spec), DirectParamKind::Scalar)
                && swift_param_encode_throws(&q.ty, spec)
        });
        let inner_throws = (can_throw
            && (prior_scalar_throws
                || params[idx + 1..]
                    .iter()
                    .any(|q| swift_param_encode_throws(&q.ty, spec))))
            || body_throws;
        let try_kw = if inner_throws { "try " } else { "" };
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => {
                args.push(swift_to_c_scalar(&pn, &p.ty));
            }
            DirectParamKind::OptPod { suffix, inner } => {
                writeln!(out, "{cur_indent}var _opt{idx} = NvHybridOpt{suffix}()");
                writeln!(out, "{cur_indent}if let _v{idx} = {pn} {{ _opt{idx}.is_some = 1; _opt{idx}.value = {} }}", swift_to_c_scalar(&format!("_v{idx}"), &inner));
                args.push(format!("_opt{idx}"));
            }
            DirectParamKind::Str => {
                writeln!(out, "{cur_indent}var _s{idx} = {pn}");
                writeln!(out, "{cur_indent}{ret_kw}{try_kw}_s{idx}.withUTF8 {{ _b{idx} in");
                cur_indent.push_str("    ");
                closes.push(cur_indent.len() - 4);
                args.push(format!("_b{idx}.isEmpty ? nil : _b{idx}.baseAddress"));
                args.push(format!("_b{idx}.count"));
            }
            DirectParamKind::Bytes => {
                writeln!(out, "{cur_indent}{ret_kw}{try_kw}{pn}.withWireByteBuffer {{ _b{idx} in");
                cur_indent.push_str("    ");
                closes.push(cur_indent.len() - 4);
                args.push(format!("_b{idx}.isEmpty ? nil : _b{idx}.baseAddress"));
                args.push(format!("_b{idx}.count"));
            }
            DirectParamKind::OptStr => {
                writeln!(out, "{cur_indent}let _is{idx}: UInt8 = {pn} == nil ? 0 : 1");
                writeln!(out, "{cur_indent}var _s{idx} = {pn} ?? \"\"");
                writeln!(out, "{cur_indent}{ret_kw}{try_kw}_s{idx}.withUTF8 {{ _b{idx} in");
                cur_indent.push_str("    ");
                closes.push(cur_indent.len() - 4);
                args.push(format!("_is{idx}"));
                args.push(format!("(_is{idx} != 0 && !_b{idx}.isEmpty) ? _b{idx}.baseAddress : nil"));
                args.push(format!("_is{idx} != 0 ? _b{idx}.count : 0"));
            }
            DirectParamKind::OptBytes => {
                writeln!(out, "{cur_indent}let _is{idx}: UInt8 = {pn} == nil ? 0 : 1");
                writeln!(out, "{cur_indent}let _arr{idx}: [UInt8] = {pn} ?? []");
                writeln!(out, "{cur_indent}{ret_kw}{try_kw}_arr{idx}.withUnsafeBufferPointer {{ _b{idx} in");
                cur_indent.push_str("    ");
                closes.push(cur_indent.len() - 4);
                args.push(format!("_is{idx}"));
                args.push(format!("(_is{idx} != 0 && !_b{idx}.isEmpty) ? _b{idx}.baseAddress : nil"));
                args.push(format!("_is{idx} != 0 ? _b{idx}.count : 0"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "{cur_indent}var _w{idx} = WireWriter()");
                emit_swift_wire_write(out, &cur_indent, &format!("_w{idx}"), &pn, &p.ty, spec, 0);
                writeln!(out, "{cur_indent}{ret_kw}{try_kw}_w{idx}.bytes.withUnsafeBufferPointer {{ _b{idx} in");
                cur_indent.push_str("    ");
                closes.push(cur_indent.len() - 4);
                args.push(format!("_b{idx}.isEmpty ? nil : _b{idx}.baseAddress"));
                args.push(format!("_b{idx}.count"));
            }
        }
    }
    emit_call(out, &cur_indent, args);
    for col in closes.into_iter().rev() {
        writeln!(out, "{}}}", " ".repeat(col));
    }
}
