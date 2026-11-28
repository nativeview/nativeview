//! TypeScript / WASM Direct-First Hybrid emitter (`<stem>_hybrid.generated.ts` additions):
//! - Erasable TS (`as const`, explicit class fields, 53-bit-safe `Key64`)
//! - `impl = "rust"`: `Hybrid<Pascal>Spec`, `<Pascal>DirectWasmClient`, optional `<Pascal>WireClient`
//! - `impl = "host"`: `Hybrid<Pascal>Host`, `create<Pascal>HostWireDispatcher(impl)`, `<Pascal>WireClient`,
//!   and typed `#[event]` codecs + `publish<Pascal><Event>(bus, ...)` helpers.

use crate::naming::{to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::direct_model::{
    DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param, classify_wire_params,
    classify_wire_single, mod_c_fn_name, mod_event_id_const, mod_method_id_const,
    mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::bin_emitter::{ts_param_ident, ts_type};
use super::direct_codec::{
    emit_ts_decode_params, emit_ts_decode_single_shape, emit_ts_encode_shape, emit_ts_wire_read,
    emit_ts_wire_write,
};
use super::{TsImports, format_key64};

pub(super) fn emit_ts_direct_module(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);

    writeln!(out, "export const {svc_const} = 0x{:08X} as const;", m.interface_id());
    writeln!(out, "export const {hash_const} = {};", format_key64(m.schema_hash(spec)));
    for (idx, method) in m.methods.iter().enumerate() {
        writeln!(
            out,
            "export const {} = {} as const;",
            mod_method_id_const(&m.name, &method.name),
            idx + 1
        );
    }
    for (idx, ev) in m.events.iter().enumerate() {
        writeln!(
            out,
            "export const {} = {} as const;",
            mod_event_id_const(&m.name, &ev.name),
            idx + 1
        );
    }
    writeln!(out);

    for ev in &m.events {
        emit_ts_module_event(out, imports, m, &pascal, ev, spec);
    }

    match m.implementation {
        HybridImpl::Rust => {
            emit_ts_direct_wasm_client(out, imports, m, &pascal, spec);
            if m.emit_wire {
                emit_ts_wire_client(out, imports, m, &pascal, spec);
            }
        }
        HybridImpl::Host => {
            emit_ts_direct_host_dispatcher(out, imports, m, &pascal, spec);
            if m.emit_wire {
                emit_ts_wire_client(out, imports, m, &pascal, spec);
            }
        }
    }
}

fn emit_ts_module_event(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    m: &HybridModuleSpec,
    pascal: &str,
    ev: &HybridEventSpec,
    spec: &HybridFileSpec,
) {
    imports.ty("DirectEventBus");
    let ev_pascal = to_pascal_case(&ev.name);
    let ev_name = format!("{pascal}{ev_pascal}Event");
    let svc_const = mod_service_id_const(&m.name);
    let ev_const = mod_event_id_const(&m.name, &ev.name);
    let retained = if ev.retained { "true" } else { "false" };

    writeln!(out, "export interface {ev_name} {{");
    for p in &ev.params {
        writeln!(out, "  {}: {};", to_camel_case(&p.name), ts_type(&p.ty, imports));
    }
    writeln!(out, "}}");
    writeln!(out);

    let shape = classify_wire_params(&ev.params, spec);
    let param_refs: Vec<(String, &HybridType)> = ev
        .params
        .iter()
        .map(|p| (format!("value.{}", to_camel_case(&p.name)), &p.ty))
        .collect();
    let item_slices: Vec<(&str, &HybridType)> =
        param_refs.iter().map(|(s, t)| (s.as_str(), *t)).collect();
    let val_param = if ev.params.is_empty() { "_value" } else { "value" };
    writeln!(out, "export function encode{ev_name}({val_param}: {ev_name}): Uint8Array {{");
    emit_ts_encode_shape(out, "  ", "_nveOut", &shape, &item_slices, spec);
    writeln!(out, "  return _nveOut;");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "export function decode{ev_name}(bytes: Uint8Array): {ev_name} {{");
    let locals = emit_ts_decode_params(out, imports, "  ", "bytes", &ev.params, spec);
    writeln!(out, "  return {{");
    for (p, loc) in ev.params.iter().zip(&locals) {
        writeln!(out, "    {}: {loc},", to_camel_case(&p.name));
    }
    writeln!(out, "  }};");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "export function publish{pascal}{ev_pascal}(bus: DirectEventBus, value: {ev_name}): void {{"
    );
    writeln!(
        out,
        "  bus.publish({svc_const}, {ev_const}, {retained}, encode{ev_name}(value));"
    );
    writeln!(out, "}}");
    writeln!(out);
}

fn ts_direct_method_sig(m: &HybridMethodSpec, imports: &mut TsImports, async_promise: bool) -> String {
    let mname = to_camel_case(&m.name);
    let params: Vec<String> = m
        .params
        .iter()
        .map(|p| format!("{}: {}", ts_param_ident(&p.name), ts_type(&p.ty, imports)))
        .collect();
    let ok_ty = match &m.return_type {
        HybridType::Result { ok, .. } => ts_type(ok, imports),
        other => ts_type(other, imports),
    };
    let ret = if m.is_async && async_promise {
        format!("Promise<{ok_ty}>")
    } else if m.is_async {
        format!("{ok_ty} | Promise<{ok_ty}>")
    } else {
        ok_ty
    };
    format!("{mname}({}): {ret}", params.join(", "))
}

fn ts_wasm_scalar_type(ty: &HybridType) -> &'static str {
    match ty {
        HybridType::I64 | HybridType::U64 => "bigint",
        _ => "number",
    }
}

fn emit_ts_direct_wasm_client(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    m: &HybridModuleSpec,
    pascal: &str,
    spec: &HybridFileSpec,
) {
    imports.ty("HybridWasmExports");
    let snake = to_snake_case(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);

    writeln!(out, "export interface Hybrid{pascal}Spec {{");
    for method in &m.methods {
        writeln!(out, "  {};", ts_direct_method_sig(method, imports, true));
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "export interface {pascal}DirectWasmExports extends HybridWasmExports {{");
    writeln!(out, "  nve_mod_{snake}_abi_version(): number;");
    writeln!(out, "  nve_mod_{snake}_schema_hash(): bigint;");
    if !m.stateless {
        writeln!(out, "  nve_mod_{snake}_create(): number;");
        writeln!(out, "  nve_mod_{snake}_destroy(handle: number): void;");
    }
    for method in &m.methods {
        let c_fn = mod_c_fn_name(&m.name, &method.name);
        let ret = DirectReturnSpec::classify(method, spec);
        let mut params = Vec::new();
        if !m.stateless {
            params.push("handle: number".to_owned());
        }
        for (idx, p) in method.params.iter().enumerate() {
            match classify_direct_param(&p.ty, spec) {
                DirectParamKind::Scalar if !matches!(p.ty, HybridType::Struct(_)) => {
                    params.push(format!("p{idx}: {}", ts_wasm_scalar_type(&p.ty)));
                }
                DirectParamKind::OptStr | DirectParamKind::OptBytes => {
                    params.push(format!("p{idx}IsSome: number"));
                    params.push(format!("p{idx}Ptr: number"));
                    params.push(format!("p{idx}Len: number"));
                }
                _ => {
                    params.push(format!("p{idx}Ptr: number"));
                    params.push(format!("p{idx}Len: number"));
                }
            }
        }
        if ret.sync_out_pod().is_some() {
            params.push("outOkPtr: number".to_owned());
        }
        if ret.uses_sync_ok_sink() {
            params.push("onOk: (ptr: number, len: number) => void".to_owned());
        }
        if ret.uses_sync_err_sink() {
            params.push("onErr: (ptr: number, len: number) => void".to_owned());
        }
        let wasm_ret = if ret.returns_status_i32() {
            "number"
        } else {
            match &ret.ok {
                DirectOkKind::Void => "void",
                DirectOkKind::Scalar(ty) if !matches!(ty, HybridType::Struct(_)) => ts_wasm_scalar_type(ty),
                _ => "number",
            }
        };
        writeln!(out, "  {c_fn}({}): {wasm_ret};", params.join(", "));
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "export class {pascal}DirectWasmClient implements Hybrid{pascal}Spec {{");
    writeln!(out, "  static readonly SERVICE_ID = {svc_const};");
    writeln!(out, "  static readonly SCHEMA_HASH = {hash_const};");
    writeln!(out, "  private readonly wasm: {pascal}DirectWasmExports;");
    if !m.stateless {
        writeln!(out, "  private handle: number;");
    }
    writeln!(out);
    writeln!(out, "  constructor(wasm: {pascal}DirectWasmExports) {{");
    writeln!(out, "    this.wasm = wasm;");
    writeln!(out, "    const ver = wasm.nve_mod_{snake}_abi_version();");
    writeln!(out, "    if (ver !== _nve.NVE_DIRECT_ABI_VERSION) throw new _nve.DirectError(_nve.ModStatus.SchemaMismatch, `ABI version mismatch: ${{ver}}`);");
    writeln!(out, "    _nve.DirectError.checkSchema({hash_const}, _nve.Key64.fromBigInt(wasm.nve_mod_{snake}_schema_hash()));");
    if !m.stateless {
        writeln!(out, "    this.handle = wasm.nve_mod_{snake}_create();");
        writeln!(out, "    if (this.handle === 0) throw new _nve.DirectError(_nve.ModStatus.NullHandle, 'failed to create {pascal}');");
    }
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  dispose(): void {{");
    if !m.stateless {
        writeln!(out, "    const h = this.handle;");
        writeln!(out, "    this.handle = 0;");
        writeln!(out, "    if (h !== 0) this.wasm.nve_mod_{snake}_destroy(h);");
    }
    writeln!(out, "  }}");
    writeln!(out);

    for method in &m.methods {
        emit_ts_direct_wasm_method(out, imports, m, method, spec);
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_ts_direct_wasm_method(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let c_fn = mod_c_fn_name(&m.name, &method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    writeln!(out, "  {} {{", ts_direct_method_sig(method, imports, true));
    let mut allocs: Vec<(String, String)> = Vec::new();
    let mut args = Vec::new();
    if !m.stateless {
        args.push("this.handle".to_owned());
    }
    writeln!(out, "    try {{");
    for (idx, p) in method.params.iter().enumerate() {
        let pn = ts_param_ident(&p.name);
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar if !matches!(p.ty, HybridType::Struct(_)) => {
                if p.ty == HybridType::Bool {
                    args.push(format!("{pn} ? 1 : 0"));
                } else {
                    args.push(pn);
                }
            }
            DirectParamKind::Str => {
                writeln!(out, "      const _w{idx} = new _nve.WireWriter(); _w{idx}.putStr({pn}); const _b{idx} = _w{idx}.toBytes().subarray(4);");
                writeln!(out, "      const _p{idx} = _b{idx}.byteLength > 0 ? this.wasm.nve_hybrid_alloc(_b{idx}.byteLength) : 0;");
                writeln!(out, "      if (_b{idx}.byteLength > 0) new Uint8Array(this.wasm.memory.buffer, _p{idx}, _b{idx}.byteLength).set(_b{idx});");
                allocs.push((format!("_p{idx}"), format!("_b{idx}.byteLength")));
                args.push(format!("_p{idx}"));
                args.push(format!("_b{idx}.byteLength"));
            }
            DirectParamKind::Bytes => {
                writeln!(out, "      const _p{idx} = {pn}.byteLength > 0 ? this.wasm.nve_hybrid_alloc({pn}.byteLength) : 0;");
                writeln!(out, "      if ({pn}.byteLength > 0) new Uint8Array(this.wasm.memory.buffer, _p{idx}, {pn}.byteLength).set({pn});");
                allocs.push((format!("_p{idx}"), format!("{pn}.byteLength")));
                args.push(format!("_p{idx}"));
                args.push(format!("{pn}.byteLength"));
            }
            DirectParamKind::OptStr | DirectParamKind::OptBytes => {
                writeln!(out, "      let _p{idx} = 0; let _l{idx} = 0;");
                writeln!(out, "      if ({pn} !== null && {pn} !== void 0) {{");
                if matches!(classify_direct_param(&p.ty, spec), DirectParamKind::OptStr) {
                    writeln!(out, "        const _w{idx} = new _nve.WireWriter(); _w{idx}.putStr({pn}); const _b{idx} = _w{idx}.toBytes().subarray(4);");
                    writeln!(out, "        _l{idx} = _b{idx}.byteLength; _p{idx} = _l{idx} > 0 ? this.wasm.nve_hybrid_alloc(_l{idx}) : 0;");
                    writeln!(out, "        if (_l{idx} > 0) new Uint8Array(this.wasm.memory.buffer, _p{idx}, _l{idx}).set(_b{idx});");
                } else {
                    writeln!(out, "        _l{idx} = {pn}.byteLength; _p{idx} = _l{idx} > 0 ? this.wasm.nve_hybrid_alloc(_l{idx}) : 0;");
                    writeln!(out, "        if (_l{idx} > 0) new Uint8Array(this.wasm.memory.buffer, _p{idx}, _l{idx}).set({pn});");
                }
                writeln!(out, "      }}");
                allocs.push((format!("_p{idx}"), format!("_l{idx}")));
                args.push(format!("{pn} !== null && {pn} !== void 0 ? 1 : 0"));
                args.push(format!("_p{idx}"));
                args.push(format!("_l{idx}"));
            }
            _ => {
                writeln!(out, "      const _w{idx} = new _nve.WireWriter();");
                emit_ts_wire_write(out, "      ", &format!("_w{idx}"), &pn, &p.ty, spec);
                writeln!(out, "      const _b{idx} = _w{idx}.toBytes();");
                writeln!(out, "      const _p{idx} = _b{idx}.byteLength > 0 ? this.wasm.nve_hybrid_alloc(_b{idx}.byteLength) : 0;");
                writeln!(out, "      if (_b{idx}.byteLength > 0) new Uint8Array(this.wasm.memory.buffer, _p{idx}, _b{idx}.byteLength).set(_b{idx});");
                allocs.push((format!("_p{idx}"), format!("_b{idx}.byteLength")));
                args.push(format!("_p{idx}"));
                args.push(format!("_b{idx}.byteLength"));
            }
        }
    }

    if !ret.returns_status_i32() {
        match &ret.ok {
            DirectOkKind::Void => writeln!(out, "      this.wasm.{c_fn}({});", args.join(", ")),
            DirectOkKind::Scalar(HybridType::Bool) => {
                writeln!(out, "      return this.wasm.{c_fn}({}) !== 0;", args.join(", "));
            }
            DirectOkKind::Scalar(HybridType::Enum(e)) => {
                writeln!(out, "      return this.wasm.{c_fn}({}) as {e};", args.join(", "));
            }
            DirectOkKind::Scalar(_) => {
                writeln!(out, "      return this.wasm.{c_fn}({});", args.join(", "));
            }
            _ => {
                writeln!(out, "      const _raw = this.wasm.{c_fn}({});", args.join(", "));
                writeln!(out, "      return _raw as never;");
            }
        }
    } else {
        if let Some(pod) = ret.sync_out_pod() {
            let sz = crate::targets::direct_model::fixed_wire_size(pod, spec).unwrap_or(8);
            writeln!(out, "      const _outPtr = this.wasm.nve_hybrid_alloc({sz});");
            allocs.push(("_outPtr".to_owned(), format!("{sz}")));
            args.push("_outPtr".to_owned());
        }
        if ret.uses_sync_ok_sink() {
            writeln!(out, "      let _okCalled = false; let _okViolated = false; let _okBytes = new Uint8Array(0);");
            writeln!(out, "      const _onOk = (ptr: number, len: number): void => {{ if (_okCalled || (len > 0 && ptr === 0)) {{ _okViolated = true; return; }} _okCalled = true; _okBytes = len === 0 ? new Uint8Array(0) : new Uint8Array(this.wasm.memory.buffer, ptr, len).slice(); }};");
            args.push("_onOk".to_owned());
        }
        if ret.uses_sync_err_sink() {
            writeln!(out, "      let _errMsg = '';");
            writeln!(out, "      const _onErr = (ptr: number, len: number): void => {{ if (len > 0 && ptr !== 0) _errMsg = new TextDecoder('utf-8', {{ fatal: true }}).decode(new Uint8Array(this.wasm.memory.buffer, ptr, len)); }};");
            args.push("_onErr".to_owned());
        }
        writeln!(out, "      const _st = this.wasm.{c_fn}({});", args.join(", "));
        if ret.uses_sync_ok_sink() {
            writeln!(out, "      if (_okViolated) throw new _nve.DirectError(_nve.ModStatus.Codec, 'sink protocol violation');");
        }
        if ret.uses_sync_err_sink() {
            writeln!(out, "      if (_st < 0) throw new _nve.DirectError(_st, _errMsg || 'direct FFI error');");
        } else {
            writeln!(out, "      if (_st < 0) throw new _nve.DirectError(_st, `direct FFI error ${{_st}}`);");
        }
        if ret.is_option_ok() {
            writeln!(out, "      if (_st === _nve.ModStatus.OkNone) return null;");
        }
        writeln!(out, "      if (_st !== _nve.ModStatus.Ok) throw new _nve.DirectError(_nve.ModStatus.Codec, `unexpected status ${{_st}}`);");
        if ret.uses_sync_ok_sink() {
            writeln!(out, "      if (!_okCalled) throw new _nve.DirectError(_nve.ModStatus.Codec, 'Ok without sink call');");
        }
        match &ret.ok {
            DirectOkKind::Void => {}
            DirectOkKind::Scalar(ty) | DirectOkKind::OptPod { inner: ty, .. } => {
                let sz = crate::targets::direct_model::fixed_wire_size(ty, spec).unwrap_or(8);
                writeln!(out, "      const _outR = new _nve.WireReader(new Uint8Array(this.wasm.memory.buffer, _outPtr, {sz}).slice());");
                writeln!(out, "      let _outVal!: {};", ts_type(ty, imports));
                emit_ts_wire_read(out, imports, "      ", "_outR", "_outVal", ty, spec);
                writeln!(out, "      _outR.requireEnd();");
                writeln!(out, "      return _outVal;");
            }
            DirectOkKind::Str | DirectOkKind::OptStr => {
                writeln!(out, "      return new TextDecoder('utf-8', {{ fatal: true }}).decode(_okBytes);");
            }
            DirectOkKind::Bytes | DirectOkKind::OptBytes => writeln!(out, "      return _okBytes;"),
            DirectOkKind::WireEncoded(ty) | DirectOkKind::OptWireEncoded(ty) => {
                writeln!(out, "      const _outR = new _nve.WireReader(_okBytes);");
                writeln!(out, "      let _outVal!: {};", ts_type(ty, imports));
                emit_ts_wire_read(out, imports, "      ", "_outR", "_outVal", ty, spec);
                writeln!(out, "      _outR.requireEnd();");
                writeln!(out, "      return _outVal;");
            }
        }
    }
    writeln!(out, "    }} finally {{");
    for (p, l) in allocs {
        writeln!(out, "      if ({p} !== 0) this.wasm.nve_hybrid_free({p}, {l});");
    }
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);
}

fn emit_ts_direct_host_dispatcher(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    m: &HybridModuleSpec,
    pascal: &str,
    spec: &HybridFileSpec,
) {
    let has_async = m.methods.iter().any(|mt| mt.is_async);
    writeln!(out, "export interface Hybrid{pascal}Host {{");
    for method in &m.methods {
        writeln!(out, "  {};", ts_direct_method_sig(method, imports, false));
    }
    if has_async {
        writeln!(out, "  cancel?(requestId: bigint): void;");
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "export interface {pascal}HostWireDispatcher {{");
    writeln!(out, "  dispatchSync(methodId: number, request: Uint8Array): Uint8Array;");
    writeln!(out, "  dispatchAsync(methodId: number, request: Uint8Array): Promise<Uint8Array>;");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "export function create{pascal}HostWireDispatcher(impl: Hybrid{pascal}Host): {pascal}HostWireDispatcher {{"
    );
    writeln!(out, "  const dispatchSync = (methodId: number, request: Uint8Array): Uint8Array => {{");
    writeln!(out, "    switch (methodId) {{");
    for method in m.methods.iter().filter(|mt| !mt.is_async) {
        let mconst = mod_method_id_const(&m.name, &method.name);
        let mname = to_camel_case(&method.name);
        let ok_ty = match &method.return_type {
            HybridType::Result { ok, .. } => ok.as_ref(),
            other => other,
        };
        let reply_shape = classify_wire_single(ok_ty, spec);
        writeln!(out, "      case {mconst}: {{");
        let locals = emit_ts_decode_params(out, imports, "        ", "request", &method.params, spec);
        if matches!(ok_ty, HybridType::Void) {
            writeln!(out, "        impl.{mname}({});", locals.join(", "));
            writeln!(out, "        return new Uint8Array(0);");
        } else {
            writeln!(out, "        const _nveRes = impl.{mname}({});", locals.join(", "));
            emit_ts_encode_shape(out, "        ", "_nveReply", &reply_shape, &[("_nveRes", ok_ty)], spec);
            writeln!(out, "        return _nveReply;");
        }
        writeln!(out, "      }}");
    }
    writeln!(out, "      default: throw new _nve.DirectError(_nve.ModStatus.Unsupported, `unknown sync method ${{methodId}}`);");
    writeln!(out, "    }}");
    writeln!(out, "  }};");

    writeln!(out, "  const dispatchAsync = async (methodId: number, request: Uint8Array): Promise<Uint8Array> => {{");
    writeln!(out, "    switch (methodId) {{");
    for method in m.methods.iter().filter(|mt| mt.is_async) {
        let mconst = mod_method_id_const(&m.name, &method.name);
        let mname = to_camel_case(&method.name);
        let ok_ty = match &method.return_type {
            HybridType::Result { ok, .. } => ok.as_ref(),
            other => other,
        };
        let reply_shape = classify_wire_single(ok_ty, spec);
        writeln!(out, "      case {mconst}: {{");
        let locals = emit_ts_decode_params(out, imports, "        ", "request", &method.params, spec);
        if matches!(ok_ty, HybridType::Void) {
            writeln!(out, "        await impl.{mname}({});", locals.join(", "));
            writeln!(out, "        return new Uint8Array(0);");
        } else {
            writeln!(out, "        const _nveRes = await impl.{mname}({});", locals.join(", "));
            emit_ts_encode_shape(out, "        ", "_nveReply", &reply_shape, &[("_nveRes", ok_ty)], spec);
            writeln!(out, "        return _nveReply;");
        }
        writeln!(out, "      }}");
    }
    writeln!(out, "      default: return dispatchSync(methodId, request);");
    writeln!(out, "    }}");
    writeln!(out, "  }};");
    writeln!(out, "  return {{ dispatchSync, dispatchAsync }};");
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_ts_wire_client(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    m: &HybridModuleSpec,
    pascal: &str,
    spec: &HybridFileSpec,
) {
    imports.ty("DirectByteTransport");
    let svc_const = mod_service_id_const(&m.name);
    writeln!(out, "export class {pascal}WireClient {{");
    writeln!(out, "  private readonly transport: DirectByteTransport;");
    writeln!(out, "  constructor(transport: DirectByteTransport) {{ this.transport = transport; }}");
    for method in &m.methods {
        let mconst = mod_method_id_const(&m.name, &method.name);
        let req_shape = classify_wire_params(&method.params, spec);
        let ok_ty = match &method.return_type {
            HybridType::Result { ok, .. } => ok.as_ref(),
            other => other,
        };
        let reply_shape = classify_wire_single(ok_ty, spec);
        let prefix = if method.is_async { "async " } else { "" };
        writeln!(out, "  {prefix}{} {{", ts_direct_method_sig(method, imports, true));
        let param_refs: Vec<(String, &HybridType)> = method
            .params
            .iter()
            .map(|p| (ts_param_ident(&p.name), &p.ty))
            .collect();
        let item_slices: Vec<(&str, &HybridType)> =
            param_refs.iter().map(|(s, t)| (s.as_str(), *t)).collect();
        emit_ts_encode_shape(out, "    ", "_nveReq", &req_shape, &item_slices, spec);
        if method.is_async {
            writeln!(out, "    if (!this.transport.callAsync) throw new _nve.DirectError(_nve.ModStatus.Unsupported, 'transport has no callAsync');");
            writeln!(out, "    const _nveResp = await this.transport.callAsync({svc_const}, {mconst}, _nveReq);");
        } else {
            writeln!(out, "    const _nveResp = this.transport.callSync({svc_const}, {mconst}, _nveReq);");
        }
        if matches!(ok_ty, HybridType::Void) {
            emit_ts_decode_single_shape(out, imports, "    ", "_nveResp", "_nveVoid", &reply_shape, ok_ty, spec);
        } else {
            writeln!(out, "    let _nveOut!: {};", ts_type(ok_ty, imports));
            emit_ts_decode_single_shape(out, imports, "    ", "_nveResp", "_nveOut", &reply_shape, ok_ty, spec);
            writeln!(out, "    return _nveOut;");
        }
        writeln!(out, "  }}");
    }
    writeln!(out, "}}");
    writeln!(out);
}
