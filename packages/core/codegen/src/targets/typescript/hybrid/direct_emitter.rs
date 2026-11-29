//! TypeScript / WASM Direct-First Hybrid emitter (`<stem>_hybrid.generated.ts` additions):
//! - Erasable TS (`as const`, explicit class fields, 53-bit-safe `Key64`)
//! - `impl = "rust"`: `Hybrid<Pascal>Spec`, `<Pascal>DirectWasmExports`, `<Pascal>DirectWasmClient`
//!   using real `wasm32` integer callback IDs via `DirectWasmSinkTable` (zero JS closure params!)
//! - Delegates host wire dispatchers, wire clients, and event helpers to [`super::direct_host`].

use crate::naming::{to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::hybrid::{
    HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
    fixed_wire_size, mod_c_fn_name, mod_event_id_const, mod_method_id_const,
    mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::bin_emitter::{ts_param_ident, ts_type};
use super::direct_batch::{
    emit_ts_batch_builder, emit_ts_direct_wasm_submit_batch, emit_ts_wasm_submit_batch_export,
};
use super::direct_codec::{emit_ts_wire_read, emit_ts_wire_write};
use super::direct_host::{
    emit_ts_direct_host_dispatcher, emit_ts_module_event, emit_ts_wire_client, ts_direct_method_sig,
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

    let batch = DirectBatchSpec::from_module(m, spec);
    if let Some(ref b) = batch {
        emit_ts_batch_builder(out, imports, b, spec);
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
    imports.ty("DirectWasmSinkTable");
    let snake = to_snake_case(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);
    let has_async = m.methods.iter().any(|mt| mt.is_async);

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
        if method.is_async {
            params.push("requestId: bigint".to_owned());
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
        if method.is_async {
            params.push("onDoneCb: number".to_owned());
            writeln!(out, "  {c_fn}({}): number;", params.join(", "));
            let cancel_params = if m.stateless {
                "requestId: bigint"
            } else {
                "handle: number, requestId: bigint"
            };
            writeln!(out, "  {c_fn}_cancel({cancel_params}): void;");
            continue;
        }
        let direct_scalar_ok = ret.wasm_direct_scalar_ok();
        if ret.wasm_sync_out_scalar().is_some() {
            params.push("outOkPtr: number".to_owned());
        }
        if ret.wasm_uses_sync_ok_sink() {
            params.push("onOkCb: number".to_owned());
        }
        if ret.uses_sync_err_sink() {
            params.push("onErrCb: number".to_owned());
        }
        let wasm_ret = if direct_scalar_ok {
            match &ret.ok {
                DirectOkKind::Void => "void",
                DirectOkKind::Scalar(ty) => ts_wasm_scalar_type(ty),
                _ => "number",
            }
        } else {
            "number"
        };
        writeln!(out, "  {c_fn}({}): {wasm_ret};", params.join(", "));
    }
    let batch = DirectBatchSpec::from_module(m, spec);
    if let Some(ref b) = batch {
        emit_ts_wasm_submit_batch_export(out, b);
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "export class {pascal}DirectWasmClient implements Hybrid{pascal}Spec {{");
    writeln!(out, "  static readonly SERVICE_ID = {svc_const};");
    writeln!(out, "  static readonly SCHEMA_HASH = {hash_const};");
    writeln!(out, "  private readonly wasm: {pascal}DirectWasmExports;");
    writeln!(out, "  private readonly sinks: DirectWasmSinkTable;");
    if !m.stateless {
        writeln!(out, "  private handle: number;");
    }
    if has_async {
        writeln!(out, "  private nextRequestId = 1n;");
    }
    writeln!(out);
    writeln!(
        out,
        "  constructor(wasm: {pascal}DirectWasmExports, sinks: DirectWasmSinkTable) {{"
    );
    writeln!(out, "    this.wasm = wasm;");
    writeln!(out, "    this.sinks = sinks;");
    writeln!(out, "    const ver = wasm.nve_mod_{snake}_abi_version() >>> 0;");
    writeln!(out, "    if (ver !== _nve.NVE_DIRECT_ABI_VERSION) throw new _nve.DirectError(_nve.ModStatus.SchemaMismatch, `ABI version mismatch: ${{ver}}`);");
    writeln!(out, "    _nve.DirectError.checkSchema({hash_const}, _nve.Key64.fromBigInt(wasm.nve_mod_{snake}_schema_hash()));");
    if !m.stateless {
        writeln!(out, "    this.handle = wasm.nve_mod_{snake}_create() >>> 0;");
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
    if let Some(ref b) = batch {
        emit_ts_direct_wasm_submit_batch(out, imports, b);
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_ts_wasm_alloc_copy(out: &mut CodeWriter, indent: &str, p_var: &str, l_var: &str, bytes_expr: &str) {
    writeln!(out, "{indent}{l_var} = {bytes_expr}.byteLength;");
    writeln!(out, "{indent}if ({l_var} > 0) {{");
    writeln!(out, "{indent}  {p_var} = this.wasm.nve_hybrid_alloc({l_var}) >>> 0;");
    writeln!(out, "{indent}  if ({p_var} === 0) throw new _nve.DirectError(_nve.ModStatus.InternalError, 'WASM allocation failed');");
    writeln!(out, "{indent}  new Uint8Array(this.wasm.memory.buffer, {p_var}, {l_var}).set({bytes_expr});");
    writeln!(out, "{indent}}}");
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
    let async_kw = if method.is_async { "async " } else { "" };
    writeln!(out, "  {async_kw}{} {{", ts_direct_method_sig(method, imports, true));
    if !m.stateless {
        writeln!(out, "    if (this.handle === 0) throw new _nve.DirectError(_nve.ModStatus.NullHandle, 'client disposed');");
    }
    let mut allocs: Vec<(String, String)> = Vec::new();
    let mut args = Vec::new();
    if !m.stateless {
        args.push("this.handle".to_owned());
    }
    if method.is_async {
        writeln!(out, "    const _reqId = this.nextRequestId;");
        writeln!(out, "    this.nextRequestId = _reqId + 1n;");
        args.push("_reqId".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        if !matches!(classify_direct_param(&p.ty, spec), DirectParamKind::Scalar if !matches!(p.ty, HybridType::Struct(_)))
        {
            writeln!(out, "    let _p{idx} = 0; let _l{idx} = 0;");
            allocs.push((format!("_p{idx}"), format!("_l{idx}")));
        }
    }
    if let Some(pod) = ret.wasm_sync_out_scalar() {
        let sz = fixed_wire_size(pod, spec).unwrap_or(8);
        writeln!(out, "    let _outPtr = 0;");
        allocs.push(("_outPtr".to_owned(), format!("{sz}")));
    }
    writeln!(out, "    try {{");
    for (idx, p) in method.params.iter().enumerate() {
        let pn = ts_param_ident(&p.name);
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar if !matches!(p.ty, HybridType::Struct(_)) => match &p.ty {
                HybridType::Bool => args.push(format!("{pn} ? 1 : 0")),
                HybridType::Usize => args.push(format!("_nve.checkedWasmUsizeArg({pn})")),
                _ => args.push(pn),
            },
            DirectParamKind::Str => {
                writeln!(out, "      const _b{idx} = _nve.encodeUtf8Strict({pn});");
                emit_ts_wasm_alloc_copy(out, "      ", &format!("_p{idx}"), &format!("_l{idx}"), &format!("_b{idx}"));
                args.push(format!("_p{idx}"));
                args.push(format!("_l{idx}"));
            }
            DirectParamKind::Bytes => {
                emit_ts_wasm_alloc_copy(out, "      ", &format!("_p{idx}"), &format!("_l{idx}"), &pn);
                args.push(format!("_p{idx}"));
                args.push(format!("_l{idx}"));
            }
            DirectParamKind::OptStr | DirectParamKind::OptBytes => {
                writeln!(out, "      if ({pn} !== null && {pn} !== void 0) {{");
                if matches!(classify_direct_param(&p.ty, spec), DirectParamKind::OptStr) {
                    writeln!(out, "        const _b{idx} = _nve.encodeUtf8Strict({pn});");
                    emit_ts_wasm_alloc_copy(out, "        ", &format!("_p{idx}"), &format!("_l{idx}"), &format!("_b{idx}"));
                } else {
                    emit_ts_wasm_alloc_copy(out, "        ", &format!("_p{idx}"), &format!("_l{idx}"), &pn);
                }
                writeln!(out, "      }}");
                args.push(format!("{pn} !== null && {pn} !== void 0 ? 1 : 0"));
                args.push(format!("_p{idx}"));
                args.push(format!("_l{idx}"));
            }
            _ => {
                writeln!(out, "      const _w{idx} = new _nve.WireWriter();");
                emit_ts_wire_write(out, "      ", &format!("_w{idx}"), &pn, &p.ty, spec);
                writeln!(out, "      const _b{idx} = _w{idx}.toBytes();");
                emit_ts_wasm_alloc_copy(out, "      ", &format!("_p{idx}"), &format!("_l{idx}"), &format!("_b{idx}"));
                args.push(format!("_p{idx}"));
                args.push(format!("_l{idx}"));
            }
        }
    }

    if method.is_async {
        emit_ts_direct_wasm_async_body(out, imports, &c_fn, &args, &ret, method, spec);
    } else {
        emit_ts_direct_wasm_sync_body(out, imports, &c_fn, &args, &ret, spec);
    }

    writeln!(out, "    }} finally {{");
    for (p, l) in allocs {
        writeln!(out, "      if ({p} !== 0) this.wasm.nve_hybrid_free({p}, {l});");
    }
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);

    if method.is_async {
        let cancel_name = format!("{}Cancel", to_camel_case(&method.name));
        writeln!(out, "  {cancel_name}(requestId: bigint): void {{");
        if m.stateless {
            writeln!(out, "    this.wasm.{c_fn}_cancel(requestId);");
        } else {
            writeln!(out, "    if (this.handle !== 0) this.wasm.{c_fn}_cancel(this.handle, requestId);");
        }
        writeln!(out, "  }}");
        writeln!(out);
    }
}

fn emit_ts_direct_wasm_async_body(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    c_fn: &str,
    base_args: &[String],
    ret: &DirectReturnSpec,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let ok_ts = ts_type(ret.ok_hybrid_type(method), imports);
    writeln!(out, "      return await new Promise<{ok_ts}>((resolve, reject) => {{");
    writeln!(out, "        let _settled = false;");
    writeln!(out, "        const _cbId = this.sinks.registerAsyncSink((_doneReqId, _stRaw, _ptr, _len) => {{");
    writeln!(out, "          if (_settled) return;");
    writeln!(out, "          _settled = true;");
    writeln!(out, "          try {{");
    writeln!(out, "            const _st = _stRaw | 0;");
    writeln!(out, "            if (_doneReqId !== _reqId) {{ reject(new _nve.DirectError(_nve.ModStatus.Codec, 'async request_id mismatch')); return; }}");
    writeln!(out, "            const _bytes = _nve.checkedWasmSlice(this.wasm.memory, _ptr, _len);");
    writeln!(out, "            if (_st < 0) {{");
    if ret.err == DirectErrKind::String {
        writeln!(out, "              const _msg = _bytes.byteLength > 0 ? _nve.decodeUtf8Strict(_bytes) : `direct async error ${{_st}}`;");
        writeln!(out, "              reject(new _nve.DirectError(_st, _msg)); return;");
    } else {
        writeln!(out, "              reject(new _nve.DirectError(_st, `direct async error ${{_st}}`)); return;");
    }
    writeln!(out, "            }}");
    if ret.is_option_ok() {
        writeln!(out, "            if (_st === _nve.ModStatus.OkNone) {{");
        writeln!(out, "              if (_bytes.byteLength !== 0) {{ reject(new _nve.DirectError(_nve.ModStatus.Codec, 'OkNone with non-empty payload')); return; }}");
        writeln!(out, "              resolve(null as {ok_ts}); return;");
        writeln!(out, "            }}");
    }
    writeln!(out, "            if (_st !== _nve.ModStatus.Ok) {{ reject(new _nve.DirectError(_nve.ModStatus.Codec, `unexpected async status ${{_st}}`)); return; }}");
    match &ret.ok {
        DirectOkKind::Void => {
            writeln!(out, "            if (_bytes.byteLength !== 0) {{ reject(new _nve.DirectError(_nve.ModStatus.Codec, 'Void async reply has trailing bytes')); return; }}");
            writeln!(out, "            resolve(undefined as {ok_ts});");
        }
        DirectOkKind::Str | DirectOkKind::OptStr => {
            writeln!(out, "            resolve(_nve.decodeUtf8Strict(_bytes));");
        }
        DirectOkKind::Bytes | DirectOkKind::OptBytes => writeln!(out, "            resolve(_bytes);"),
        DirectOkKind::Scalar(ty)
        | DirectOkKind::OptPod { inner: ty, .. }
        | DirectOkKind::WireEncoded(ty)
        | DirectOkKind::OptWireEncoded(ty) => {
            writeln!(out, "            const _r = new _nve.WireReader(_bytes);");
            writeln!(out, "            let _val!: {};", ts_type(ty, imports));
            emit_ts_wire_read(out, imports, "            ", "_r", "_val", ty, spec);
            writeln!(out, "            _r.requireEnd();");
            writeln!(out, "            resolve(_val);");
        }
    }
    writeln!(out, "          }} catch (_err) {{");
    writeln!(out, "            reject(_err instanceof _nve.DirectError ? _err : new _nve.DirectError(_nve.ModStatus.Codec, String(_err)));");
    writeln!(out, "          }}");
    writeln!(out, "        }});");
    let mut call_args = base_args.to_vec();
    call_args.push("_cbId".to_owned());
    writeln!(out, "        let _startSt: number;");
    writeln!(out, "        try {{");
    writeln!(out, "          _startSt = this.wasm.{c_fn}({}) | 0;", call_args.join(", "));
    writeln!(out, "        }} catch (_err) {{");
    writeln!(out, "          this.sinks.removeAsyncSink(_cbId);");
    writeln!(out, "          if (!_settled) {{ _settled = true; reject(_err); }}");
    writeln!(out, "          return;");
    writeln!(out, "        }}");
    writeln!(out, "        if (_startSt !== _nve.ModStatus.Ok) {{");
    writeln!(out, "          this.sinks.removeAsyncSink(_cbId);");
    writeln!(out, "          if (!_settled) {{ _settled = true; reject(new _nve.DirectError(_startSt < 0 ? _startSt : _nve.ModStatus.Codec, `direct async start error ${{_startSt}}`)); }}");
    writeln!(out, "        }}");
    writeln!(out, "      }});");
}

fn emit_ts_direct_wasm_sync_body(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    c_fn: &str,
    base_args: &[String],
    ret: &DirectReturnSpec,
    spec: &HybridFileSpec,
) {
    if ret.wasm_direct_scalar_ok() {
        match &ret.ok {
            DirectOkKind::Void => writeln!(out, "      this.wasm.{c_fn}({});", base_args.join(", ")),
            DirectOkKind::Scalar(HybridType::Bool) => {
                writeln!(out, "      return _nve.decodeBoolAbi(this.wasm.{c_fn}({}));", base_args.join(", "));
            }
            DirectOkKind::Scalar(HybridType::Enum(e)) => {
                writeln!(out, "      return decode{e}Raw(this.wasm.{c_fn}({}));", base_args.join(", "));
            }
            DirectOkKind::Scalar(HybridType::ModStatus) => {
                writeln!(out, "      return _nve.decodeModStatus(this.wasm.{c_fn}({}));", base_args.join(", "));
            }
            DirectOkKind::Scalar(HybridType::U8 | HybridType::U16 | HybridType::U32 | HybridType::Usize) => {
                writeln!(out, "      return this.wasm.{c_fn}({}) >>> 0;", base_args.join(", "));
            }
            DirectOkKind::Scalar(HybridType::U64) => {
                writeln!(out, "      return BigInt.asUintN(64, this.wasm.{c_fn}({}));", base_args.join(", "));
            }
            DirectOkKind::Scalar(_) => {
                writeln!(out, "      return this.wasm.{c_fn}({});", base_args.join(", "));
            }
            _ => {}
        }
        return;
    }

    let mut args = base_args.to_vec();
    if let Some(pod) = ret.wasm_sync_out_scalar() {
        let sz = fixed_wire_size(pod, spec).unwrap_or(8);
        writeln!(out, "      _outPtr = this.wasm.nve_hybrid_alloc({sz}) >>> 0;");
        writeln!(out, "      if (_outPtr === 0) throw new _nve.DirectError(_nve.ModStatus.InternalError, 'WASM out allocation failed');");
        args.push("_outPtr".to_owned());
    }
    let uses_ok_sink = ret.wasm_uses_sync_ok_sink();
    let uses_err_sink = ret.uses_sync_err_sink();
    if uses_ok_sink {
        writeln!(out, "      let _okCalled = false; let _okViolated = false; let _okBytes = new Uint8Array(0);");
        writeln!(out, "      const _okCbId = this.sinks.registerSyncSink((ptr, len) => {{ if (_okCalled) {{ _okViolated = true; return; }} _okCalled = true; try {{ _okBytes = _nve.checkedWasmSlice(this.wasm.memory, ptr, len); }} catch {{ _okViolated = true; }} }});");
        args.push("_okCbId".to_owned());
    }
    if uses_err_sink {
        writeln!(out, "      let _errCalled = false; let _errViolated = false; let _errBytes = new Uint8Array(0);");
        writeln!(out, "      const _errCbId = this.sinks.registerSyncSink((ptr, len) => {{ if (_errCalled) {{ _errViolated = true; return; }} _errCalled = true; try {{ _errBytes = _nve.checkedWasmSlice(this.wasm.memory, ptr, len); }} catch {{ _errViolated = true; }} }});");
        args.push("_errCbId".to_owned());
    }
    if uses_ok_sink || uses_err_sink {
        writeln!(out, "      let _st: number;");
        writeln!(out, "      try {{");
        writeln!(out, "        _st = this.wasm.{c_fn}({}) | 0;", args.join(", "));
        writeln!(out, "      }} finally {{");
        if uses_ok_sink {
            writeln!(out, "        this.sinks.removeSyncSink(_okCbId);");
        }
        if uses_err_sink {
            writeln!(out, "        this.sinks.removeSyncSink(_errCbId);");
        }
        writeln!(out, "      }}");
    } else {
        writeln!(out, "      const _st = this.wasm.{c_fn}({}) | 0;", args.join(", "));
    }
    if uses_ok_sink {
        writeln!(out, "      if (_okViolated) throw new _nve.DirectError(_nve.ModStatus.Codec, 'sink protocol violation');");
    }
    if uses_err_sink {
        writeln!(out, "      if (_errViolated) throw new _nve.DirectError(_nve.ModStatus.Codec, 'err sink protocol violation');");
        writeln!(out, "      if (_st < 0) throw new _nve.DirectError(_st, _errCalled && _errBytes.byteLength > 0 ? _nve.decodeUtf8Strict(_errBytes) : `direct FFI error ${{_st}}`);");
    } else {
        writeln!(out, "      if (_st < 0) throw new _nve.DirectError(_st, `direct FFI error ${{_st}}`);");
    }
    if ret.is_option_ok() {
        writeln!(out, "      if (_st === _nve.ModStatus.OkNone) {{");
        if uses_ok_sink {
            writeln!(out, "        if (_okCalled) throw new _nve.DirectError(_nve.ModStatus.Codec, 'OkNone with sink call');");
        }
        writeln!(out, "        return null;");
        writeln!(out, "      }}");
    }
    writeln!(out, "      if (_st !== _nve.ModStatus.Ok) throw new _nve.DirectError(_nve.ModStatus.Codec, `unexpected status ${{_st}}`);");
    if uses_ok_sink {
        writeln!(out, "      if (!_okCalled) throw new _nve.DirectError(_nve.ModStatus.Codec, 'Ok without sink call');");
    }
    match &ret.ok {
        DirectOkKind::Void => {}
        DirectOkKind::Scalar(ty) | DirectOkKind::OptPod { inner: ty, .. } if ret.wasm_sync_out_scalar().is_some() => {
            let sz = fixed_wire_size(ty, spec).unwrap_or(8);
            writeln!(out, "      const _outR = new _nve.WireReader(new Uint8Array(this.wasm.memory.buffer, _outPtr, {sz}).slice());");
            writeln!(out, "      let _outVal!: {};", ts_type(ty, imports));
            emit_ts_wire_read(out, imports, "      ", "_outR", "_outVal", ty, spec);
            writeln!(out, "      _outR.requireEnd();");
            writeln!(out, "      return _outVal;");
        }
        DirectOkKind::Str | DirectOkKind::OptStr => {
            writeln!(out, "      return _nve.decodeUtf8Strict(_okBytes);");
        }
        DirectOkKind::Bytes | DirectOkKind::OptBytes => writeln!(out, "      return _okBytes;"),
        DirectOkKind::Scalar(ty)
        | DirectOkKind::OptPod { inner: ty, .. }
        | DirectOkKind::WireEncoded(ty)
        | DirectOkKind::OptWireEncoded(ty) => {
            writeln!(out, "      const _outR = new _nve.WireReader(_okBytes);");
            writeln!(out, "      let _outVal!: {};", ts_type(ty, imports));
            emit_ts_wire_read(out, imports, "      ", "_outR", "_outVal", ty, spec);
            writeln!(out, "      _outR.requireEnd();");
            writeln!(out, "      return _outVal;");
        }
    }
}
