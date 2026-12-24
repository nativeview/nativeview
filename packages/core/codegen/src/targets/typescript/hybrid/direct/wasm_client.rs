//! Internal `_Nv<Pascal>WasmBackend` emitter (`impl = "rust"`: JS calls Rust `wasm32` exports
//! behind `<Pascal>Client.fromWasm(...)`) over the `@nativeview/host` `DirectWasmHost` runtime:
//! - scalars cross as typed wasm values; a fallible scalar's Ok value lands in a scratch slot;
//! - strings / bytes / wire arguments go into the host's stack scratch (`mark` / `release`),
//!   bytes already in wasm memory by pointer;
//! - sink results decode inside the import into a per-call result frame (`enter` / `leave`),
//!   with module-level wire decoders, so no closure, `Map` entry, or intermediate copy per call.

use crate::naming::{to_pascal_case, to_snake_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
    fixed_wire_size, mod_c_fn_name, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::super::TsImports;
use super::super::bin_emitter::{ts_param_ident, ts_type};
use super::batch::{emit_ts_direct_wasm_submit_batch, emit_ts_wasm_submit_batch_export};
use super::codec::{emit_ts_wire_read, emit_ts_wire_write};
use super::host::{ts_async_options_param, ts_direct_method_sig};

/// True when a parameter crosses as one typed wasm value.
fn is_wasm_scalar(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    matches!(classify_direct_param(ty, spec), DirectParamKind::Scalar)
        && !matches!(ty, HybridType::Struct(_))
}

fn ts_wasm_scalar_type(ty: &HybridType) -> &'static str {
    match ty {
        HybridType::I64 | HybridType::U64 | HybridType::Handle(_) => "bigint",
        _ => "number",
    }
}

/// The wire-decoded type of a synchronous ok sink payload, `None` for raw strings / bytes.
fn sink_wire_type(ret: &DirectReturnSpec) -> Option<&HybridType> {
    match &ret.ok {
        DirectOkKind::Scalar(ty)
        | DirectOkKind::OptPod { inner: ty, .. }
        | DirectOkKind::WireEncoded(ty)
        | DirectOkKind::OptWireEncoded(ty) => Some(ty),
        _ => None,
    }
}

/// `(WasmOut kind, decoder expression)` of a synchronous ok sink.
fn sink_out(ret: &DirectReturnSpec, decoder: &str) -> (&'static str, String) {
    match &ret.ok {
        DirectOkKind::Str | DirectOkKind::OptStr => ("Str", "null".to_owned()),
        DirectOkKind::Bytes | DirectOkKind::OptBytes | DirectOkKind::Void => {
            ("Bytes", "null".to_owned())
        }
        _ => (
            "Wire",
            if decoder.is_empty() {
                "null".to_owned()
            } else {
                decoder.to_owned()
            },
        ),
    }
}

fn decoder_name(pascal: &str, method: &HybridMethodSpec, ty: &HybridType) -> String {
    match ty {
        HybridType::Struct(s) | HybridType::TaggedEnum(s) => format!("decode{s}Wire"),
        _ => format!("_nvDecode{pascal}{}", to_pascal_case(&method.name)),
    }
}

pub(crate) fn emit_ts_direct_wasm_client(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    m: &HybridModuleSpec,
    pascal: &str,
    spec: &HybridFileSpec,
) {
    imports.ty("HybridWasmExports");
    imports.ty("DirectWasmHost");
    let snake = to_snake_case(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);
    let has_async = m.methods.iter().any(|mt| mt.is_async);
    let batch = DirectBatchSpec::from_module(m, spec);

    writeln!(out, "export interface Hybrid{pascal}Spec {{");
    for method in &m.methods {
        writeln!(out, "  {};", ts_direct_method_sig(method, imports, true));
    }
    writeln!(out, "}}");
    writeln!(out);

    emit_exports_interface(out, m, &snake, spec, batch.as_ref());
    for method in m.methods.iter().filter(|mt| !mt.is_async) {
        let ret = DirectReturnSpec::classify(method, spec);
        if !ret.wasm_uses_sync_ok_sink() {
            continue;
        }
        if let Some(ty) =
            sink_wire_type(&ret).filter(|ty| !matches!(ty, HybridType::Struct(_) | HybridType::TaggedEnum(_)))
        {
            let name = decoder_name(pascal, method, ty);
            let ts = ts_type(ty, imports);
            imports.ty("WireReader");
            writeln!(out, "function {name}(r: WireReader): {ts} {{");
            writeln!(out, "  let v!: {ts};");
            emit_ts_wire_read(out, imports, "  ", "r", "v", ty, spec);
            writeln!(out, "  return v;");
            writeln!(out, "}}");
            writeln!(out);
        }
    }

    writeln!(out, "class _Nv{pascal}WasmBackend implements Hybrid{pascal}Spec {{");
    writeln!(out, "  static readonly SERVICE_ID = {svc_const};");
    writeln!(out, "  static readonly SCHEMA_HASH = {hash_const};");
    writeln!(out, "  private readonly wasm: {pascal}DirectWasmExports;");
    writeln!(out, "  private readonly host: DirectWasmHost;");
    if !m.stateless {
        writeln!(out, "  private handle: number;");
    }
    if has_async {
        writeln!(out, "  private nextRequestId = 1n;");
    }
    writeln!(out);
    writeln!(out, "  constructor(wasm: {pascal}DirectWasmExports, host: DirectWasmHost) {{");
    writeln!(out, "    host.attach(wasm);");
    writeln!(out, "    this.wasm = wasm;");
    writeln!(out, "    this.host = host;");
    writeln!(out, "    const ver = wasm.nv_mod_{snake}_abi_version() >>> 0;");
    writeln!(out, "    if (ver !== _nv.NV_DIRECT_ABI_VERSION) throw new _nv.DirectError(_nv.ModStatus.SchemaMismatch, `ABI version mismatch: ${{ver}}`);");
    writeln!(out, "    _nv.DirectError.checkSchema({hash_const}, _nv.Key64.fromBigInt(wasm.nv_mod_{snake}_schema_hash()));");
    if !m.stateless {
        writeln!(out, "    this.handle = wasm.nv_mod_{snake}_create() >>> 0;");
        writeln!(out, "    if (this.handle === 0) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'failed to create {pascal}');");
    }
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  dispose(): void {{");
    if !m.stateless {
        writeln!(out, "    const h = this.handle;");
        writeln!(out, "    this.handle = 0;");
        writeln!(out, "    if (h !== 0) this.wasm.nv_mod_{snake}_destroy(h);");
    }
    writeln!(out, "  }}");
    writeln!(out);

    for method in &m.methods {
        emit_method(out, imports, m, pascal, method, spec);
    }
    if let Some(ref b) = batch {
        emit_ts_direct_wasm_submit_batch(out, imports, b);
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_exports_interface(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    snake: &str,
    spec: &HybridFileSpec,
    batch: Option<&DirectBatchSpec<'_>>,
) {
    let pascal = to_pascal_case(&m.name);
    writeln!(out, "export interface {pascal}DirectWasmExports extends HybridWasmExports {{");
    writeln!(out, "  nv_mod_{snake}_abi_version(): number;");
    writeln!(out, "  nv_mod_{snake}_schema_hash(): bigint;");
    if !m.stateless {
        writeln!(out, "  nv_mod_{snake}_create(): number;");
        writeln!(out, "  nv_mod_{snake}_destroy(handle: number): void;");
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
            if is_wasm_scalar(&p.ty, spec) {
                params.push(format!("p{idx}: {}", ts_wasm_scalar_type(&p.ty)));
                continue;
            }
            if matches!(classify_direct_param(&p.ty, spec), DirectParamKind::OptStr | DirectParamKind::OptBytes) {
                params.push(format!("p{idx}IsSome: number"));
            }
            params.push(format!("p{idx}Ptr: number"));
            params.push(format!("p{idx}Len: number"));
        }
        if method.is_async {
            params.push("onDoneCb: number".to_owned());
            writeln!(out, "  {c_fn}({}): number;", params.join(", "));
            let cancel = if m.stateless { "requestId: bigint" } else { "handle: number, requestId: bigint" };
            writeln!(out, "  {c_fn}_cancel({cancel}): void;");
            continue;
        }
        if ret.wasm_sync_out_scalar().is_some() {
            params.push("outOkPtr: number".to_owned());
        }
        if ret.wasm_uses_sync_ok_sink() {
            params.push("onOkCb: number".to_owned());
        }
        if ret.uses_sync_err_sink() {
            params.push("onErrCb: number".to_owned());
        }
        let wasm_ret = match &ret.ok {
            DirectOkKind::Void if ret.wasm_direct_scalar_ok() => "void",
            DirectOkKind::Scalar(ty) if ret.wasm_direct_scalar_ok() => ts_wasm_scalar_type(ty),
            _ => "number",
        };
        writeln!(out, "  {c_fn}({}): {wasm_ret};", params.join(", "));
    }
    if let Some(b) = batch {
        emit_ts_wasm_submit_batch_export(out, b);
    }
    writeln!(out, "}}");
    writeln!(out);
}

/// Emits argument staging into `DirectWasmHost` scratch and returns the wasm call arguments
/// plus whether any argument claimed scratch.
fn emit_args(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) -> (Vec<String>, bool) {
    let mut args = Vec::new();
    let mut claims = false;
    if !m.stateless {
        args.push("this.handle".to_owned());
    }
    if method.is_async {
        args.push("_reqId".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        let pn = ts_param_ident(&p.name);
        if is_wasm_scalar(&p.ty, spec) {
            args.push(match &p.ty {
                HybridType::Bool => format!("{pn} ? 1 : 0"),
                HybridType::Usize => format!("_nv.checkedWasmUsizeArg({pn})"),
                HybridType::Handle(_) => format!("{pn}.requireRawValue()"),
                _ => pn,
            });
            continue;
        }
        claims = true;
        let (ptr, len) = (format!("_p{idx}"), format!("_l{idx}"));
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Str => {
                writeln!(out, "      const {ptr} = _h.str({pn}); const {len} = _h.len;");
            }
            DirectParamKind::Bytes => {
                writeln!(out, "      const {ptr} = _h.bytes({pn}); const {len} = _h.len;");
            }
            kind @ (DirectParamKind::OptStr | DirectParamKind::OptBytes) => {
                let put = if matches!(kind, DirectParamKind::OptStr) { "str" } else { "bytes" };
                writeln!(out, "      const _s{idx} = {pn} !== null && {pn} !== void 0;");
                writeln!(out, "      const {ptr} = _s{idx} ? _h.{put}({pn}) : 0; const {len} = _s{idx} ? _h.len : 0;");
                args.push(format!("_s{idx} ? 1 : 0"));
            }
            _ => {
                writeln!(out, "      const _w{idx} = _h.writer();");
                emit_ts_wire_write(out, "      ", &format!("_w{idx}"), &pn, &p.ty, spec);
                writeln!(out, "      const {ptr} = _h.bytes(_w{idx}.asView()); const {len} = _h.len;");
            }
        }
        args.push(ptr);
        args.push(len);
    }
    (args, claims)
}

fn emit_method(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    m: &HybridModuleSpec,
    pascal: &str,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let c_fn = mod_c_fn_name(&m.name, &method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    let async_kw = if method.is_async { "async " } else { "" };
    writeln!(out, "  {async_kw}{} {{", ts_direct_method_sig(method, imports, true));
    if !m.stateless {
        writeln!(out, "    if (this.handle === 0) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'client disposed');");
    }
    if method.is_async {
        writeln!(out, "    const _reqId = this.nextRequestId;");
        writeln!(out, "    this.nextRequestId = _reqId + 1n;");
    }
    let out_scalar = (!method.is_async).then(|| ret.wasm_sync_out_scalar()).flatten();
    let uses_frame = !method.is_async && (ret.wasm_uses_sync_ok_sink() || ret.uses_sync_err_sink());

    // Scalar-only fast path: one typed export call, nothing staged.
    let mut staged = CodeWriter::with_capacity(512);
    let (mut args, claims) = emit_args(&mut staged, m, method, spec);
    if !claims && out_scalar.is_none() && !uses_frame && !method.is_async {
        if ret.wasm_direct_scalar_ok() {
            emit_direct_return(out, &c_fn, &args, &ret);
        } else {
            emit_sync_status_body(out, imports, &c_fn, &args, &ret, None, false, spec);
        }
        writeln!(out, "  }}");
        writeln!(out);
        return;
    }

    writeln!(out, "    const _h = this.host;");
    if method.is_async {
        let cancel = if m.stateless {
            format!("this.wasm.{c_fn}_cancel(_reqId)")
        } else {
            format!("if (this.handle !== 0) this.wasm.{c_fn}_cancel(this.handle, _reqId)")
        };
        emit_async_body(out, imports, &c_fn, &args, &staged, &ret, method, spec, &cancel);
        writeln!(out, "  }}");
        writeln!(out);
        return;
    }
    writeln!(out, "    const _m = _h.mark();");
    if uses_frame {
        let (kind, decoder) = if ret.wasm_uses_sync_ok_sink() {
            let decoder = sink_wire_type(&ret).map_or_else(String::new, |ty| decoder_name(pascal, method, ty));
            sink_out(&ret, &decoder)
        } else {
            ("Bytes", "null".to_owned())
        };
        writeln!(out, "    const _f = _h.enter(_nv.WasmOut.{kind}, {decoder});");
    }
    writeln!(out, "    try {{");
    out.push_str(&staged);
    if ret.wasm_direct_scalar_ok() {
        emit_direct_return(out, &c_fn, &args, &ret);
    } else {
        if let Some(pod) = out_scalar {
            let sz = fixed_wire_size(pod, spec).unwrap_or(8);
            writeln!(out, "      const _o = _h.claim({sz});");
            args.push("_o".to_owned());
        }
        if ret.wasm_uses_sync_ok_sink() {
            args.push("_nv.okSink(_f)".to_owned());
        }
        if ret.uses_sync_err_sink() {
            args.push("_nv.errSink(_f)".to_owned());
        }
        emit_sync_status_body(out, imports, &c_fn, &args, &ret, out_scalar, uses_frame, spec);
    }
    writeln!(out, "    }} finally {{");
    if uses_frame {
        writeln!(out, "      _h.leave(_f);");
    }
    writeln!(out, "      _h.release(_m);");
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);
}

/// `return <typed export result>` for `wasm_direct_scalar_ok` methods (void or one scalar).
fn emit_direct_return(out: &mut CodeWriter, c_fn: &str, args: &[String], ret: &DirectReturnSpec) {
    let call = format!("this.wasm.{c_fn}({})", args.join(", "));
    match &ret.ok {
        DirectOkKind::Void => writeln!(out, "      {call};"),
        DirectOkKind::Scalar(HybridType::Bool) => writeln!(out, "      return _nv.decodeBoolAbi({call});"),
        DirectOkKind::Scalar(HybridType::Enum(e)) => writeln!(out, "      return decode{e}Raw({call});"),
        DirectOkKind::Scalar(HybridType::ModStatus) => writeln!(out, "      return _nv.decodeModStatus({call});"),
        DirectOkKind::Scalar(HybridType::U8 | HybridType::U16 | HybridType::U32 | HybridType::Usize) => {
            writeln!(out, "      return {call} >>> 0;");
        }
        DirectOkKind::Scalar(HybridType::U64) => writeln!(out, "      return BigInt.asUintN(64, {call});"),
        DirectOkKind::Scalar(HybridType::Handle(h)) => {
            writeln!(out, "      const _hv = BigInt.asUintN(64, {call});");
            writeln!(out, "      if (_hv === 0n) throw new _nv.DirectError(_nv.ModStatus.Codec, 'zero {h} returned from WASM');");
            writeln!(out, "      return new {h}(_hv);");
        }
        _ => writeln!(out, "      return {call};"),
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_sync_status_body(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    c_fn: &str,
    args: &[String],
    ret: &DirectReturnSpec,
    out_scalar: Option<&HybridType>,
    uses_frame: bool,
    spec: &HybridFileSpec,
) {
    let uses_ok_sink = ret.wasm_uses_sync_ok_sink();
    writeln!(out, "      const _st = this.wasm.{c_fn}({}) | 0;", args.join(", "));
    if uses_frame {
        writeln!(out, "      _h.checkFrame(_f);");
    }
    if ret.uses_sync_err_sink() {
        writeln!(out, "      if (_st < 0) throw new _nv.DirectError(_st, _h.errMessage(_f, _st));");
    } else {
        writeln!(out, "      if (_st < 0) throw new _nv.DirectError(_st, `direct FFI error ${{_st}}`);");
    }
    if ret.is_option_ok() {
        writeln!(out, "      if (_st === _nv.ModStatus.OkNone) {{");
        if uses_ok_sink {
            writeln!(out, "        if (_h.okCalled(_f)) throw new _nv.DirectError(_nv.ModStatus.Codec, 'OkNone with sink call');");
        }
        writeln!(out, "        return null;");
        writeln!(out, "      }}");
    }
    writeln!(out, "      if (_st !== _nv.ModStatus.Ok) throw new _nv.DirectError(_nv.ModStatus.Codec, `unexpected status ${{_st}}`);");
    if let Some(ty) = out_scalar {
        let sz = fixed_wire_size(ty, spec).unwrap_or(8);
        writeln!(out, "      const _r = _h.readAt(_o, {sz});");
        writeln!(out, "      let _v!: {};", ts_type(ty, imports));
        emit_ts_wire_read(out, imports, "      ", "_r", "_v", ty, spec);
        writeln!(out, "      _r.requireEnd();");
        writeln!(out, "      return _v;");
    } else if uses_ok_sink {
        writeln!(out, "      if (!_h.okCalled(_f)) throw new _nv.DirectError(_nv.ModStatus.Codec, 'Ok without sink call');");
        writeln!(out, "      return _h.ok(_f) as {};", ts_type(ok_type(ret), imports));
    }
}

/// The non-optional Ok type a sink delivers (the `Option` `None` case returns before).
fn ok_type(ret: &DirectReturnSpec) -> &HybridType {
    match &ret.ok {
        DirectOkKind::Str | DirectOkKind::OptStr => &HybridType::String,
        DirectOkKind::Bytes | DirectOkKind::OptBytes => &HybridType::Bytes,
        DirectOkKind::Scalar(ty)
        | DirectOkKind::OptPod { inner: ty, .. }
        | DirectOkKind::WireEncoded(ty)
        | DirectOkKind::OptWireEncoded(ty) => ty,
        DirectOkKind::Void => &HybridType::Void,
    }
}

/// Async methods stage arguments and start the call inside the `Promise` executor, so scratch is
/// released as soon as the start export returns (never held across the `await`).
#[allow(clippy::too_many_arguments)]
fn emit_async_body(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    c_fn: &str,
    base_args: &[String],
    staged: &str,
    ret: &DirectReturnSpec,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
    cancel: &str,
) {
    let ok_ts = ts_type(ret.ok_hybrid_type(method), imports);
    writeln!(out, "    return await new Promise<{ok_ts}>((resolve, reject) => {{");
    let opt = ts_async_options_param(method);
    writeln!(out, "        const _signal = {opt}?.signal;");
    writeln!(out, "        if (_signal?.aborted) {{ reject(new _nv.DirectError(_nv.ModStatus.Cancelled, 'aborted before start')); return; }}");
    writeln!(out, "        let _settled = false;");
    writeln!(out, "        let _unwatch = (): void => {{}};");
    writeln!(out, "        const _cbId = _h.registerAsync((_doneReqId, _st, _ptr, _len) => {{");
    writeln!(out, "          if (_settled) return;");
    writeln!(out, "          _settled = true;");
    writeln!(out, "          _unwatch();");
    writeln!(out, "          try {{");
    writeln!(out, "            if (_doneReqId !== _reqId) {{ reject(new _nv.DirectError(_nv.ModStatus.Codec, 'async request_id mismatch')); return; }}");
    writeln!(out, "            if (_st < 0) {{");
    if ret.err == DirectErrKind::String {
        writeln!(out, "              reject(new _nv.DirectError(_st, _len > 0 ? _h.readStr(_ptr, _len) : `direct async error ${{_st}}`)); return;");
    } else {
        writeln!(out, "              reject(new _nv.DirectError(_st, `direct async error ${{_st}}`)); return;");
    }
    writeln!(out, "            }}");
    if ret.is_option_ok() {
        writeln!(out, "            if (_st === _nv.ModStatus.OkNone) {{");
        writeln!(out, "              if (_len !== 0) {{ reject(new _nv.DirectError(_nv.ModStatus.Codec, 'OkNone with non-empty payload')); return; }}");
        writeln!(out, "              resolve(null as {ok_ts}); return;");
        writeln!(out, "            }}");
    }
    writeln!(out, "            if (_st !== _nv.ModStatus.Ok) {{ reject(new _nv.DirectError(_nv.ModStatus.Codec, `unexpected async status ${{_st}}`)); return; }}");
    match &ret.ok {
        DirectOkKind::Void => {
            writeln!(out, "            if (_len !== 0) {{ reject(new _nv.DirectError(_nv.ModStatus.Codec, 'Void async reply has trailing bytes')); return; }}");
            writeln!(out, "            resolve(undefined as {ok_ts});");
        }
        DirectOkKind::Str | DirectOkKind::OptStr => writeln!(out, "            resolve(_h.readStr(_ptr, _len));"),
        DirectOkKind::Bytes | DirectOkKind::OptBytes => writeln!(out, "            resolve(_h.readBytes(_ptr, _len));"),
        DirectOkKind::Scalar(ty)
        | DirectOkKind::OptPod { inner: ty, .. }
        | DirectOkKind::WireEncoded(ty)
        | DirectOkKind::OptWireEncoded(ty) => {
            writeln!(out, "            const _r = _h.readAt(_ptr, _len);");
            writeln!(out, "            let _val!: {};", ts_type(ty, imports));
            emit_ts_wire_read(out, imports, "            ", "_r", "_val", ty, spec);
            writeln!(out, "            _r.requireEnd();");
            writeln!(out, "            resolve(_val);");
        }
    }
    writeln!(out, "          }} catch (_err) {{");
    writeln!(out, "            reject(_err instanceof _nv.DirectError ? _err : new _nv.DirectError(_nv.ModStatus.Codec, String(_err)));");
    writeln!(out, "          }}");
    writeln!(out, "        }});");
    let mut call_args = base_args.to_vec();
    call_args.push("_cbId".to_owned());
    writeln!(out, "        const _m = _h.mark();");
    writeln!(out, "        let _startSt: number;");
    writeln!(out, "        try {{");
    out.push_str(staged);
    writeln!(out, "          _startSt = this.wasm.{c_fn}({}) | 0;", call_args.join(", "));
    writeln!(out, "        }} catch (_err) {{");
    writeln!(out, "          _h.removeAsync(_cbId);");
    writeln!(out, "          if (!_settled) {{ _settled = true; reject(_err); }}");
    writeln!(out, "          return;");
    writeln!(out, "        }} finally {{");
    writeln!(out, "          _h.release(_m);");
    writeln!(out, "        }}");
    writeln!(out, "        if (_startSt !== _nv.ModStatus.Ok) {{");
    writeln!(out, "          _h.removeAsync(_cbId);");
    writeln!(out, "          if (!_settled) {{ _settled = true; reject(new _nv.DirectError(_startSt < 0 ? _startSt : _nv.ModStatus.Codec, `direct async start error ${{_startSt}}`)); }}");
    writeln!(out, "          return;");
    writeln!(out, "        }}");
    writeln!(out, "        if (!_settled) _unwatch = _nv.onAbort(_signal, () => {{");
    writeln!(out, "          if (_settled) return;");
    writeln!(out, "          _settled = true;");
    writeln!(out, "          _h.removeAsync(_cbId);");
    writeln!(out, "          {cancel};");
    writeln!(out, "          reject(new _nv.DirectError(_nv.ModStatus.Cancelled, 'aborted'));");
    writeln!(out, "        }});");
    writeln!(out, "    }});");
}
