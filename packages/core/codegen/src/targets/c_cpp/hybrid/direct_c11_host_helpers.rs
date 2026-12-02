//! Typed pure-C11 Direct-First host-op init, reply, streaming writer reply, error reply,
//! async-completion, `Vec<T>` parameter decode, and `#[event]` push helpers emitted into
//! `<Stem>HybridWire.generated.h`.

use crate::naming::{c_field_ident, to_snake_case};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, WirePayloadShape,
    classify_direct_param, classify_wire_params, mod_host_ops_name, mod_schema_hash_const,
    mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::direct_c11_wire::{
    ViewDir, c11_leaf_decode_call, c11_leaf_encode_call, c11_wire_leaf_type,
    emit_c11_vec_scan_into_slice, struct_view_name, type_supports_c11_wire,
};

pub(super) fn emit_c11_direct_host_helpers(
    out: &mut CodeWriter,
    ns: &str,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let mod_snake = to_snake_case(&m.name);
    emit_c11_init_host_ops(out, &mod_snake, m);

    for method in &m.methods {
        emit_c11_vec_param_decoders(out, ns, &mod_snake, method, spec);
        let ret = DirectReturnSpec::classify(method, spec);
        if method.is_async {
            emit_c11_async_complete_ok(out, ns, &mod_snake, method, &ret, spec);
            if ret.err == DirectErrKind::String {
                emit_c11_async_complete_err_msg(out, &mod_snake, method);
            }
        } else {
            if ret.uses_sync_ok_sink() {
                emit_c11_sync_reply(out, ns, &mod_snake, method, &ret, spec);
            }
            if ret.uses_sync_err_sink() {
                emit_c11_sync_reply_err(out, &mod_snake, method);
            }
        }
    }

    for ev in &m.events {
        emit_c11_event_push(out, ns, &mod_snake, ev, spec);
    }
}

fn emit_c11_init_host_ops(out: &mut CodeWriter, mod_snake: &str, m: &HybridModuleSpec) {
    let ops = mod_host_ops_name(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);
    writeln!(
        out,
        "static inline void nve_mod_{mod_snake}_init_host_ops({ops}* _nve_ops, void* _nve_host_ctx) {{"
    );
    writeln!(out, "  if (!_nve_ops) return;");
    writeln!(out, "  memset(_nve_ops, 0, sizeof(*_nve_ops));");
    writeln!(out, "  _nve_ops->abi_version = NVE_DIRECT_ABI_VERSION;");
    writeln!(out, "  _nve_ops->struct_size = (uint32_t)sizeof(*_nve_ops);");
    writeln!(out, "  _nve_ops->interface_id = {svc_const};");
    let reserved_expr = if m.surface_scoped {
        "NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED"
    } else {
        "0u"
    };
    writeln!(out, "  _nve_ops->reserved = {reserved_expr};");
    writeln!(out, "  _nve_ops->schema_hash = {hash_const};");
    writeln!(out, "  _nve_ops->host_ctx = _nve_host_ctx;");
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_c11_sync_reply_err(out: &mut CodeWriter, mod_snake: &str, method: &HybridMethodSpec) {
    let m_snake = to_snake_case(&method.name);
    writeln!(
        out,
        "static inline int32_t nve_mod_{mod_snake}_{m_snake}_reply_err(NveBytesSink _nve_on_err, void* _nve_err_ctx, int32_t _nve_err_code, NveC11StrView _nve_message) {{"
    );
    writeln!(out, "  const int32_t _nve_st = (_nve_err_code < 0) ? _nve_err_code : NVE_MOD_ERR_MESSAGE;");
    writeln!(
        out,
        "  if (_nve_on_err && _nve_message.len <= NVE_C11_WIRE_MAX_FIELD_BYTES && nve_c11_utf8_valid(_nve_message.ptr, _nve_message.len)) {{"
    );
    writeln!(out, "    _nve_on_err(_nve_err_ctx, _nve_message.len > 0u ? _nve_message.ptr : NULL, _nve_message.len);");
    writeln!(out, "  }}");
    writeln!(out, "  return _nve_st;");
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_c11_async_complete_err_msg(out: &mut CodeWriter, mod_snake: &str, method: &HybridMethodSpec) {
    let m_snake = to_snake_case(&method.name);
    writeln!(
        out,
        "static inline void nve_mod_{mod_snake}_{m_snake}_complete_err_msg(NveAsyncBytesDone _nve_on_done, void* _nve_ctx, uint64_t _nve_request_id, int32_t _nve_err_code, NveC11StrView _nve_message) {{"
    );
    writeln!(out, "  if (!_nve_on_done) return;");
    writeln!(out, "  const int32_t _nve_st = (_nve_err_code < 0) ? _nve_err_code : NVE_MOD_ERR_MESSAGE;");
    writeln!(
        out,
        "  if (_nve_message.len <= NVE_C11_WIRE_MAX_FIELD_BYTES && nve_c11_utf8_valid(_nve_message.ptr, _nve_message.len)) {{"
    );
    writeln!(
        out,
        "    _nve_on_done(_nve_ctx, _nve_request_id, _nve_st, _nve_message.len > 0u ? _nve_message.ptr : NULL, _nve_message.len);"
    );
    writeln!(out, "  }} else {{");
    writeln!(out, "    _nve_on_done(_nve_ctx, _nve_request_id, _nve_st, NULL, 0u);");
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);
}

fn c11_raw_view_invalid(is_str: bool, var: &str) -> String {
    if is_str {
        format!("{var}.len > NVE_C11_WIRE_MAX_FIELD_BYTES || !nve_c11_utf8_valid({var}.ptr, {var}.len)")
    } else {
        format!("{var}.len > NVE_C11_WIRE_MAX_FIELD_BYTES || ({var}.len > 0u && !{var}.ptr)")
    }
}

/// Emits typed zero-alloc `Vec<T>` parameter validator/cursor-init + `_next` item decoder helpers.
fn emit_c11_vec_param_decoders(out: &mut CodeWriter, ns: &str, mod_snake: &str, method: &HybridMethodSpec, spec: &HybridFileSpec) {
    let m_snake = to_snake_case(&method.name);
    for p in &method.params {
        if classify_direct_param(&p.ty, spec) != DirectParamKind::WireEncoded || !type_supports_c11_wire(&p.ty, spec) {
            continue;
        }
        let HybridType::Vec(elem) = &p.ty else { continue; };
        let pn = c_field_ident(&p.name);
        let elem_ty = c11_wire_leaf_type(elem, ViewDir::Decode, spec);
        let fn_base = format!("nve_mod_{mod_snake}_{m_snake}_decode_{pn}");

        writeln!(out, "static inline bool {fn_base}(const uint8_t* _nve_ptr, size_t _nve_len, NveC11WireReader* _nve_out_r, uint32_t* _nve_out_count) {{");
        writeln!(out, "  NveC11WireReader _nve_scan;\n  NveC11WireReader* _nve_r = &_nve_scan;");
        writeln!(out, "  NveC11WireSlice _nve_slice = {{NULL, 0u, 0u}};\n  bool _nve_ok = true;");
        writeln!(out, "  if (!_nve_out_r || !_nve_out_count || !nve_c11_reader_init(_nve_r, _nve_ptr, _nve_len)) return false;");
        emit_c11_vec_scan_into_slice(out, "  ", "_nve_r", "_nve_slice", "_nve_ok", elem, spec);
        writeln!(out, "  if (!_nve_ok || !nve_c11_reader_finish(_nve_r)) return false;");
        writeln!(out, "  return nve_c11_reader_init_slice(_nve_out_r, _nve_slice, _nve_out_count);\n}}");

        let dec = c11_leaf_decode_call(ns, "_nve_r", "_nve_out", elem).unwrap_or_else(|| "false".to_owned());
        writeln!(out, "static inline bool {fn_base}_next(NveC11WireReader* _nve_r, {elem_ty}* _nve_out) {{");
        writeln!(out, "  return (_nve_r && _nve_out) ? {dec} : false;\n}}\n");
    }
}

fn emit_c11_sync_reply(out: &mut CodeWriter, ns: &str, mod_snake: &str, method: &HybridMethodSpec, ret: &DirectReturnSpec, spec: &HybridFileSpec) {
    let fn_name = format!("nve_mod_{mod_snake}_{}_reply", to_snake_case(&method.name));
    match &ret.ok {
        DirectOkKind::Str | DirectOkKind::OptStr | DirectOkKind::Bytes | DirectOkKind::OptBytes => {
            let is_str = matches!(ret.ok, DirectOkKind::Str | DirectOkKind::OptStr);
            let view_ty = if is_str { "NveC11StrView" } else { "NveC11BytesView" };
            let invalid = c11_raw_view_invalid(is_str, "_nve_value");
            writeln!(out, "static inline int32_t {fn_name}(NveBytesSink _nve_on_ok, void* _nve_ok_ctx, {view_ty} _nve_value) {{");
            writeln!(out, "  if (!_nve_on_ok) return NVE_MOD_INVALID_ARG;");
            writeln!(out, "  if ({invalid}) return NVE_MOD_CODEC;");
            writeln!(out, "  _nve_on_ok(_nve_ok_ctx, _nve_value.len > 0u ? _nve_value.ptr : NULL, _nve_value.len);");
            writeln!(out, "  return NVE_MOD_OK;\n}}");
        }
        DirectOkKind::WireEncoded(ty) | DirectOkKind::OptWireEncoded(ty) => {
            if !type_supports_c11_wire(ty, spec) || !emit_c11_sync_wire_reply(out, ns, &fn_name, ty, spec) {
                return;
            }
            writeln!(out, "static inline int32_t {fn_name}_writer(NveBytesSink _nve_on_ok, void* _nve_ok_ctx, const NveC11WireWriter* _nve_w) {{");
            writeln!(out, "  if (!_nve_on_ok) return NVE_MOD_INVALID_ARG;");
            writeln!(out, "  if (!nve_c11_writer_ok(_nve_w)) return NVE_MOD_CODEC;");
            writeln!(out, "  _nve_on_ok(_nve_ok_ctx, nve_c11_writer_data(_nve_w), nve_c11_writer_len(_nve_w));");
            writeln!(out, "  return NVE_MOD_OK;\n}}");
        }
        _ => return,
    }
    if ret.is_option_ok() {
        writeln!(out, "static inline int32_t {fn_name}_none(void) {{ return NVE_MOD_OK_NONE; }}");
    }
    writeln!(out);
}

fn emit_c11_wire_vec_encode(out: &mut CodeWriter, ns: &str, items: &str, count: &str, elem: &HybridType) {
    let call = c11_leaf_encode_call(ns, "&_nve_w", &format!("{items}[_nve_i]"), elem).unwrap_or_else(|| "false".to_owned());
    writeln!(out, "  bool _nve_ok = nve_c11_writer_write_len_max(&_nve_w, (size_t){count}, (size_t)NVE_C11_WIRE_MAX_ITEMS);");
    writeln!(out, "  for (uint32_t _nve_i = 0u; _nve_ok && _nve_i < {count}; ++_nve_i) {{ _nve_ok = {call}; }}");
}

fn emit_c11_wire_fixed_array_encode(out: &mut CodeWriter, ns: &str, val: &str, len: usize, elem: &HybridType) {
    let call = c11_leaf_encode_call(ns, "&_nve_w", &format!("{val}[_nve_i]"), elem).unwrap_or_else(|| "false".to_owned());
    writeln!(out, "  bool _nve_ok = true;");
    writeln!(out, "  for (size_t _nve_i = 0u; _nve_ok && _nve_i < {len}u; ++_nve_i) {{ _nve_ok = {call}; }}");
}

fn emit_c11_sync_wire_finish(out: &mut CodeWriter) {
    writeln!(out, "  if (!_nve_ok || !nve_c11_writer_ok(&_nve_w)) {{ nve_c11_writer_free(&_nve_w); return NVE_MOD_CODEC; }}");
    writeln!(out, "  _nve_on_ok(_nve_ok_ctx, nve_c11_writer_data(&_nve_w), nve_c11_writer_len(&_nve_w));");
    writeln!(out, "  nve_c11_writer_free(&_nve_w);\n  return NVE_MOD_OK;\n}}");
}

fn emit_c11_sync_wire_reply(out: &mut CodeWriter, ns: &str, fn_name: &str, ty: &HybridType, spec: &HybridFileSpec) -> bool {
    match ty {
        HybridType::Vec(elem) => {
            let elem_ty = c11_wire_leaf_type(elem, ViewDir::Encode, spec);
            writeln!(out, "static inline int32_t {fn_name}(NveBytesSink _nve_on_ok, void* _nve_ok_ctx, const {elem_ty}* _nve_items, uint32_t _nve_count) {{");
            writeln!(out, "  if (!_nve_on_ok || _nve_count > NVE_C11_WIRE_MAX_ITEMS || (_nve_count > 0u && !_nve_items)) return NVE_MOD_INVALID_ARG;");
            writeln!(out, "  NveC11WireWriter _nve_w;\n  nve_c11_writer_init(&_nve_w);");
            emit_c11_wire_vec_encode(out, ns, "_nve_items", "_nve_count", elem);
            emit_c11_sync_wire_finish(out);
            true
        }
        HybridType::Struct(name) => {
            let enc_ty = struct_view_name(name, ViewDir::Encode, spec);
            let s_snake = to_snake_case(name);
            writeln!(out, "static inline int32_t {fn_name}(NveBytesSink _nve_on_ok, void* _nve_ok_ctx, const {enc_ty}* _nve_value) {{");
            writeln!(out, "  if (!_nve_on_ok || !_nve_value) return NVE_MOD_INVALID_ARG;");
            writeln!(out, "  NveC11WireWriter _nve_w;\n  nve_c11_writer_init(&_nve_w);");
            writeln!(out, "  const bool _nve_ok = nve_hybrid_{ns}_encode_{s_snake}(&_nve_w, _nve_value);");
            emit_c11_sync_wire_finish(out);
            true
        }
        HybridType::FixedArray { elem, len } if !matches!(elem.as_ref(), HybridType::FixedArray { .. }) => {
            let elem_ty = c11_wire_leaf_type(elem, ViewDir::Encode, spec);
            writeln!(out, "static inline int32_t {fn_name}(NveBytesSink _nve_on_ok, void* _nve_ok_ctx, const {elem_ty} _nve_value[{len}]) {{");
            writeln!(out, "  if (!_nve_on_ok || !_nve_value) return NVE_MOD_INVALID_ARG;");
            writeln!(out, "  NveC11WireWriter _nve_w;\n  nve_c11_writer_init(&_nve_w);");
            emit_c11_wire_fixed_array_encode(out, ns, "_nve_value", *len, elem);
            emit_c11_sync_wire_finish(out);
            true
        }
        _ => false,
    }
}

fn emit_c11_async_complete_ok(out: &mut CodeWriter, ns: &str, mod_snake: &str, method: &HybridMethodSpec, ret: &DirectReturnSpec, spec: &HybridFileSpec) {
    let fn_name = format!("nve_mod_{mod_snake}_{}_complete_ok", to_snake_case(&method.name));
    match &ret.ok {
        DirectOkKind::Void => {
            writeln!(out, "static inline void {fn_name}(NveAsyncBytesDone _nve_on_done, void* _nve_ctx, uint64_t _nve_request_id) {{");
            writeln!(out, "  if (_nve_on_done) _nve_on_done(_nve_ctx, _nve_request_id, NVE_MOD_OK, NULL, 0u);\n}}\n");
        }
        DirectOkKind::Str | DirectOkKind::OptStr | DirectOkKind::Bytes | DirectOkKind::OptBytes => {
            let is_str = matches!(ret.ok, DirectOkKind::Str | DirectOkKind::OptStr);
            let view_ty = if is_str { "NveC11StrView" } else { "NveC11BytesView" };
            let invalid = c11_raw_view_invalid(is_str, "_nve_value");
            writeln!(out, "static inline void {fn_name}(NveAsyncBytesDone _nve_on_done, void* _nve_ctx, uint64_t _nve_request_id, {view_ty} _nve_value) {{");
            writeln!(out, "  if (!_nve_on_done) return;");
            writeln!(out, "  if ({invalid}) {{ _nve_on_done(_nve_ctx, _nve_request_id, NVE_MOD_CODEC, NULL, 0u); return; }}");
            writeln!(out, "  _nve_on_done(_nve_ctx, _nve_request_id, NVE_MOD_OK, _nve_value.len > 0u ? _nve_value.ptr : NULL, _nve_value.len);\n}}\n");
        }
        DirectOkKind::Scalar(ty) | DirectOkKind::OptPod { inner: ty, .. } | DirectOkKind::WireEncoded(ty) | DirectOkKind::OptWireEncoded(ty) => {
            if !type_supports_c11_wire(ty, spec) || !emit_c11_async_wire_complete_ok(out, ns, &fn_name, ty, spec) {
                return;
            }
            writeln!(out, "static inline void {fn_name}_writer(NveAsyncBytesDone _nve_on_done, void* _nve_ctx, uint64_t _nve_request_id, const NveC11WireWriter* _nve_w) {{");
            writeln!(out, "  if (!_nve_on_done) return;");
            writeln!(out, "  if (!nve_c11_writer_ok(_nve_w)) {{ _nve_on_done(_nve_ctx, _nve_request_id, NVE_MOD_CODEC, NULL, 0u); return; }}");
            writeln!(out, "  _nve_on_done(_nve_ctx, _nve_request_id, NVE_MOD_OK, nve_c11_writer_data(_nve_w), nve_c11_writer_len(_nve_w));\n}}\n");
        }
    }
}

fn emit_c11_async_wire_finish(out: &mut CodeWriter) {
    writeln!(out, "  if (!_nve_ok || !nve_c11_writer_ok(&_nve_w)) {{ nve_c11_writer_free(&_nve_w); _nve_on_done(_nve_ctx, _nve_request_id, NVE_MOD_CODEC, NULL, 0u); return; }}");
    writeln!(out, "  _nve_on_done(_nve_ctx, _nve_request_id, NVE_MOD_OK, nve_c11_writer_data(&_nve_w), nve_c11_writer_len(&_nve_w));");
    writeln!(out, "  nve_c11_writer_free(&_nve_w);\n}}");
}

fn emit_c11_async_wire_complete_ok(out: &mut CodeWriter, ns: &str, fn_name: &str, ty: &HybridType, spec: &HybridFileSpec) -> bool {
    match ty {
        HybridType::Vec(elem) => {
            let elem_ty = c11_wire_leaf_type(elem, ViewDir::Encode, spec);
            writeln!(out, "static inline void {fn_name}(NveAsyncBytesDone _nve_on_done, void* _nve_ctx, uint64_t _nve_request_id, const {elem_ty}* _nve_items, uint32_t _nve_count) {{");
            writeln!(out, "  if (!_nve_on_done) return;");
            writeln!(out, "  if (_nve_count > NVE_C11_WIRE_MAX_ITEMS || (_nve_count > 0u && !_nve_items)) {{ _nve_on_done(_nve_ctx, _nve_request_id, NVE_MOD_CODEC, NULL, 0u); return; }}");
            writeln!(out, "  NveC11WireWriter _nve_w;\n  nve_c11_writer_init(&_nve_w);");
            emit_c11_wire_vec_encode(out, ns, "_nve_items", "_nve_count", elem);
            emit_c11_async_wire_finish(out);
            true
        }
        HybridType::Struct(name) => {
            let enc_ty = struct_view_name(name, ViewDir::Encode, spec);
            let s_snake = to_snake_case(name);
            writeln!(out, "static inline void {fn_name}(NveAsyncBytesDone _nve_on_done, void* _nve_ctx, uint64_t _nve_request_id, const {enc_ty}* _nve_value) {{");
            writeln!(out, "  if (!_nve_on_done) return;");
            writeln!(out, "  if (!_nve_value) {{ _nve_on_done(_nve_ctx, _nve_request_id, NVE_MOD_CODEC, NULL, 0u); return; }}");
            writeln!(out, "  NveC11WireWriter _nve_w;\n  nve_c11_writer_init(&_nve_w);");
            writeln!(out, "  const bool _nve_ok = nve_hybrid_{ns}_encode_{s_snake}(&_nve_w, _nve_value);");
            emit_c11_async_wire_finish(out);
            true
        }
        HybridType::FixedArray { elem, len } if !matches!(elem.as_ref(), HybridType::FixedArray { .. }) => {
            let elem_ty = c11_wire_leaf_type(elem, ViewDir::Encode, spec);
            writeln!(out, "static inline void {fn_name}(NveAsyncBytesDone _nve_on_done, void* _nve_ctx, uint64_t _nve_request_id, const {elem_ty} _nve_value[{len}]) {{");
            writeln!(out, "  if (!_nve_on_done) return;");
            writeln!(out, "  if (!_nve_value) {{ _nve_on_done(_nve_ctx, _nve_request_id, NVE_MOD_CODEC, NULL, 0u); return; }}");
            writeln!(out, "  NveC11WireWriter _nve_w;\n  nve_c11_writer_init(&_nve_w);");
            emit_c11_wire_fixed_array_encode(out, ns, "_nve_value", *len, elem);
            emit_c11_async_wire_finish(out);
            true
        }
        HybridType::Optional(_) | HybridType::FixedArray { .. } => false,
        other => {
            let val_ty = c11_wire_leaf_type(other, ViewDir::Encode, spec);
            let call = c11_leaf_encode_call(ns, "&_nve_w", "_nve_value", other).unwrap_or_else(|| "false".to_owned());
            writeln!(out, "static inline void {fn_name}(NveAsyncBytesDone _nve_on_done, void* _nve_ctx, uint64_t _nve_request_id, {val_ty} _nve_value) {{");
            writeln!(out, "  if (!_nve_on_done) return;");
            writeln!(out, "  NveC11WireWriter _nve_w;\n  nve_c11_writer_init(&_nve_w);");
            writeln!(out, "  const bool _nve_ok = {call};");
            emit_c11_async_wire_finish(out);
            true
        }
    }
}

fn event_param_supported(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    if !type_supports_c11_wire(ty, spec) {
        return false;
    }
    match ty {
        HybridType::FixedArray { .. } => false,
        HybridType::Optional(inner) => !matches!(inner.as_ref(), HybridType::FixedArray { .. }),
        _ => true,
    }
}

fn emit_c11_event_push(
    out: &mut CodeWriter,
    ns: &str,
    mod_snake: &str,
    ev: &HybridEventSpec,
    spec: &HybridFileSpec,
) {
    if !ev.params.iter().all(|p| event_param_supported(&p.ty, spec)) {
        return;
    }
    let ev_snake = to_snake_case(&ev.name);
    let fn_name = format!("nve_mod_{mod_snake}_push_{ev_snake}");
    let raw_fn = format!("nve_mod_{mod_snake}_push_{ev_snake}_raw");
    let shape = classify_wire_params(&ev.params, spec);

    let mut sig_params = vec![
        "NveDirectEventSink _nve_sink".to_owned(),
        "NveSurfaceToken _nve_target".to_owned(),
    ];
    for p in &ev.params {
        push_c11_event_param(&mut sig_params, &c_field_ident(&p.name), &p.ty, spec);
    }

    writeln!(out, "static inline int32_t {fn_name}({}) {{", sig_params.join(", "));
    match shape {
        WirePayloadShape::Empty => {
            writeln!(out, "  return {raw_fn}(_nve_sink, _nve_target, NULL, 0u);");
        }
        WirePayloadShape::RawStr | WirePayloadShape::RawBytes => {
            let pn = c_field_ident(&ev.params[0].name);
            let check = c11_raw_view_invalid(matches!(shape, WirePayloadShape::RawStr), &pn);
            writeln!(out, "  if ({check}) return NVE_MOD_CODEC;");
            writeln!(out, "  return {raw_fn}(_nve_sink, _nve_target, {pn}.len > 0u ? {pn}.ptr : NULL, {pn}.len);");
        }
        WirePayloadShape::OptRawStr | WirePayloadShape::OptRawBytes => {
            let pn = c_field_ident(&ev.params[0].name);
            let check = c11_raw_view_invalid(matches!(shape, WirePayloadShape::OptRawStr), &pn);
            writeln!(out, "  if (!has_{pn}) {{ const uint8_t _nve_none_tag = 0u; return {raw_fn}(_nve_sink, _nve_target, &_nve_none_tag, 1u); }}");
            writeln!(out, "  if ({check}) return NVE_MOD_CODEC;");
            writeln!(out, "  NveC11WireWriter _nve_w;\n  nve_c11_writer_init(&_nve_w);");
            writeln!(out, "  if (!nve_c11_writer_write_u8(&_nve_w, 1u) || !nve_c11_writer_write_raw(&_nve_w, {pn}.ptr, {pn}.len)) {{ nve_c11_writer_free(&_nve_w); return NVE_MOD_CODEC; }}");
            writeln!(out, "  const int32_t _nve_rc = {raw_fn}(_nve_sink, _nve_target, nve_c11_writer_data(&_nve_w), nve_c11_writer_len(&_nve_w));");
            writeln!(out, "  nve_c11_writer_free(&_nve_w);\n  return _nve_rc;");
        }
        WirePayloadShape::FixedScalar(_) | WirePayloadShape::FixedStruct { .. } | WirePayloadShape::Positional => {
            writeln!(out, "  NveC11WireWriter _nve_w;\n  nve_c11_writer_init(&_nve_w);");
            for (idx, p) in ev.params.iter().enumerate() {
                emit_c11_event_param_encode(out, "  ", ns, "&_nve_w", &c_field_ident(&p.name), &p.ty, idx == 0);
            }
            writeln!(out, "  if (!_nve_ok || !nve_c11_writer_ok(&_nve_w)) {{ nve_c11_writer_free(&_nve_w); return NVE_MOD_CODEC; }}");
            writeln!(out, "  const int32_t _nve_rc = {raw_fn}(_nve_sink, _nve_target, nve_c11_writer_data(&_nve_w), nve_c11_writer_len(&_nve_w));");
            writeln!(out, "  nve_c11_writer_free(&_nve_w);\n  return _nve_rc;");
        }
    }
    writeln!(out, "}}\n");
}

fn push_c11_event_param(out: &mut Vec<String>, pn: &str, ty: &HybridType, spec: &HybridFileSpec) {
    match ty {
        HybridType::Optional(inner) => {
            out.push(format!("bool has_{pn}"));
            push_c11_event_param(out, pn, inner, spec);
        }
        HybridType::Vec(elem) => {
            let elem_ty = c11_wire_leaf_type(elem, ViewDir::Encode, spec);
            out.push(format!("const {elem_ty}* {pn}_ptr"));
            out.push(format!("uint32_t {pn}_len"));
        }
        HybridType::Struct(name) => out.push(format!("const {}* {pn}", struct_view_name(name, ViewDir::Encode, spec))),
        other => out.push(format!("{} {pn}", c11_wire_leaf_type(other, ViewDir::Encode, spec))),
    }
}

fn emit_c11_event_param_encode(out: &mut CodeWriter, indent: &str, ns: &str, w: &str, pn: &str, ty: &HybridType, first: bool) {
    let assign = if first { "bool _nve_ok =" } else { "if (_nve_ok) _nve_ok =" };
    match ty {
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}{assign} nve_c11_writer_write_bool({w}, has_{pn});");
            writeln!(out, "{indent}if (_nve_ok && has_{pn}) {{");
            emit_c11_event_param_encode(out, &format!("{indent}  "), ns, w, pn, inner, false);
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(elem) => {
            let call = c11_leaf_encode_call(ns, w, &format!("{pn}_ptr[_nve_ei]"), elem).unwrap_or_else(|| "false".to_owned());
            if first {
                writeln!(out, "{indent}bool _nve_ok = ({pn}_len <= NVE_C11_WIRE_MAX_ITEMS && ({pn}_len == 0u || {pn}_ptr != NULL)) && nve_c11_writer_write_len_max({w}, (size_t){pn}_len, (size_t)NVE_C11_WIRE_MAX_ITEMS);");
            } else {
                writeln!(out, "{indent}if (_nve_ok) _nve_ok = ({pn}_len <= NVE_C11_WIRE_MAX_ITEMS && ({pn}_len == 0u || {pn}_ptr != NULL)) && nve_c11_writer_write_len_max({w}, (size_t){pn}_len, (size_t)NVE_C11_WIRE_MAX_ITEMS);");
            }
            writeln!(out, "{indent}for (uint32_t _nve_ei = 0u; _nve_ok && _nve_ei < {pn}_len; ++_nve_ei) {{ _nve_ok = {call}; }}");
        }
        HybridType::Struct(name) => {
            writeln!(out, "{indent}{assign} ({pn} != NULL) && nve_hybrid_{ns}_encode_{}({w}, {pn});", to_snake_case(name));
        }
        other => {
            let call = c11_leaf_encode_call(ns, w, pn, other).unwrap_or_else(|| "false".to_owned());
            writeln!(out, "{indent}{assign} {call};");
        }
    }
}
