//! Typed pure-C11 Direct-First host-op reply, async-completion, `Vec<T>` parameter decode, and
//! `#[event]` push helpers emitted into `<Stem>HybridWire.generated.h`.

use crate::naming::{c_field_ident, to_snake_case};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::direct_model::{
    DirectOkKind, DirectParamKind, DirectReturnSpec, WirePayloadShape, classify_direct_param,
    classify_wire_params, wire_min_bytes,
};
use crate::writer::CodeWriter;

use super::direct_c11_wire::{
    ViewDir, c11_leaf_encode_call, c11_wire_leaf_type, emit_c11_leaf_decode, struct_view_name,
    type_supports_c11_wire,
};

pub(super) fn emit_c11_direct_host_helpers(
    out: &mut CodeWriter,
    ns: &str,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let mod_snake = to_snake_case(&m.name);

    for method in &m.methods {
        emit_c11_vec_param_decoders(out, ns, &mod_snake, method, spec);
        let ret = DirectReturnSpec::classify(method, spec);
        if method.is_async {
            emit_c11_async_complete_ok(out, ns, &mod_snake, method, &ret, spec);
        } else if ret.uses_sync_ok_sink() {
            emit_c11_sync_reply(out, ns, &mod_snake, method, &ret, spec);
        }
    }

    for ev in &m.events {
        emit_c11_event_push(out, ns, &mod_snake, ev, spec);
    }
}

/// Emits typed zero-alloc `Vec<T>` parameter validator/cursor-init helpers for any wire-encoded
/// `Vec<T>` input parameter on a direct host method (e.g., `desktop_menu::set_app_menu`).
fn emit_c11_vec_param_decoders(
    out: &mut CodeWriter,
    ns: &str,
    mod_snake: &str,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let m_snake = to_snake_case(&method.name);
    for p in &method.params {
        if classify_direct_param(&p.ty, spec) != DirectParamKind::WireEncoded {
            continue;
        }
        let HybridType::Vec(elem) = &p.ty else {
            continue;
        };
        if !type_supports_c11_wire(&p.ty, spec) {
            continue;
        }
        let pn = c_field_ident(&p.name);
        let elem_ty = c11_wire_leaf_type(elem, ViewDir::Decode, spec);
        let min_elem = wire_min_bytes(elem, spec);
        writeln!(
            out,
            "static inline bool nve_mod_{mod_snake}_{m_snake}_decode_{pn}(const uint8_t* ptr, size_t len, NveC11WireReader* out_r, uint32_t* out_count) {{"
        );
        writeln!(out, "  NveC11WireReader scan;");
        writeln!(out, "  uint32_t count = 0u;");
        writeln!(out, "  if (!out_r || !out_count || !nve_c11_reader_init(&scan, ptr, len)) return false;");
        writeln!(out, "  if (!nve_c11_reader_enter_depth(&scan)) return false;");
        writeln!(
            out,
            "  if (!nve_c11_reader_read_len(&scan, NVE_C11_WIRE_MAX_ITEMS, {min_elem}u, &count)) return false;"
        );
        writeln!(out, "  const size_t start = scan.pos;");
        writeln!(out, "  for (uint32_t i = 0u; i < count; ++i) {{");
        if min_elem == 0 {
            writeln!(out, "    const size_t before = scan.pos;");
        }
        writeln!(out, "    {elem_ty} skip;");
        emit_c11_leaf_decode(out, "    ", ns, "(&scan)", "skip", elem, spec);
        if min_elem == 0 {
            writeln!(out, "    if (scan.pos == before) {{");
            writeln!(out, "      const size_t rem_items = (size_t)(count - i);");
            writeln!(out, "      if (rem_items > scan.zero_byte_budget) return false;");
            writeln!(out, "      scan.zero_byte_budget -= 1u;");
            writeln!(out, "    }}");
        }
        writeln!(out, "  }}");
        writeln!(out, "  if (!nve_c11_reader_finish(&scan)) return false;");
        writeln!(out, "  NveC11WireSlice slice;");
        writeln!(out, "  slice.ptr = (scan.pos > start) ? (scan.data + start) : NULL;");
        writeln!(out, "  slice.len = scan.pos - start;");
        writeln!(out, "  slice.count = count;");
        writeln!(out, "  return nve_c11_reader_init_slice(out_r, slice, out_count);");
        writeln!(out, "}}");
        writeln!(out);
    }
}

fn emit_c11_sync_reply(
    out: &mut CodeWriter,
    ns: &str,
    mod_snake: &str,
    method: &HybridMethodSpec,
    ret: &DirectReturnSpec,
    spec: &HybridFileSpec,
) {
    let m_snake = to_snake_case(&method.name);
    let fn_name = format!("nve_mod_{mod_snake}_{m_snake}_reply");

    match &ret.ok {
        DirectOkKind::Str | DirectOkKind::OptStr => {
            writeln!(
                out,
                "static inline int32_t {fn_name}(NveBytesSink on_ok, void* ok_ctx, NveC11StrView value) {{"
            );
            writeln!(out, "  if (!on_ok) return NVE_MOD_INVALID_ARG;");
            writeln!(
                out,
                "  if (value.len > NVE_C11_WIRE_MAX_BYTES || !nve_c11_utf8_valid(value.ptr, value.len)) return NVE_MOD_CODEC;"
            );
            writeln!(out, "  on_ok(ok_ctx, value.len > 0u ? value.ptr : NULL, value.len);");
            writeln!(out, "  return NVE_MOD_OK;");
            writeln!(out, "}}");
        }
        DirectOkKind::Bytes | DirectOkKind::OptBytes => {
            writeln!(
                out,
                "static inline int32_t {fn_name}(NveBytesSink on_ok, void* ok_ctx, NveC11BytesView value) {{"
            );
            writeln!(out, "  if (!on_ok) return NVE_MOD_INVALID_ARG;");
            writeln!(
                out,
                "  if (value.len > NVE_C11_WIRE_MAX_BYTES || (value.len > 0u && !value.ptr)) return NVE_MOD_CODEC;"
            );
            writeln!(out, "  on_ok(ok_ctx, value.len > 0u ? value.ptr : NULL, value.len);");
            writeln!(out, "  return NVE_MOD_OK;");
            writeln!(out, "}}");
        }
        DirectOkKind::WireEncoded(ty) | DirectOkKind::OptWireEncoded(ty) => {
            if !type_supports_c11_wire(ty, spec) {
                return;
            }
            if !emit_c11_sync_wire_reply(out, ns, &fn_name, ty, spec) {
                return;
            }
        }
        _ => return,
    }

    if ret.is_option_ok() {
        writeln!(
            out,
            "static inline int32_t {fn_name}_none(void) {{ return NVE_MOD_OK_NONE; }}"
        );
    }
    writeln!(out);
}

fn emit_c11_sync_wire_reply(
    out: &mut CodeWriter,
    ns: &str,
    fn_name: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) -> bool {
    match ty {
        HybridType::Vec(elem) => {
            let elem_ty = c11_wire_leaf_type(elem, ViewDir::Encode, spec);
            writeln!(
                out,
                "static inline int32_t {fn_name}(NveBytesSink on_ok, void* ok_ctx, const {elem_ty}* items, uint32_t count) {{"
            );
            writeln!(out, "  if (!on_ok) return NVE_MOD_INVALID_ARG;");
            writeln!(
                out,
                "  if (count > NVE_C11_WIRE_MAX_ITEMS || (count > 0u && !items)) return NVE_MOD_INVALID_ARG;"
            );
            writeln!(out, "  NveC11WireWriter w;");
            writeln!(out, "  nve_c11_writer_init(&w);");
            writeln!(
                out,
                "  bool ok = nve_c11_writer_write_len_max(&w, (size_t)count, (size_t)NVE_C11_WIRE_MAX_ITEMS);"
            );
            writeln!(out, "  for (uint32_t i = 0u; ok && i < count; ++i) {{");
            emit_c11_leaf_encode_bool(out, "    ", ns, "(&w)", "items[i]", elem);
            writeln!(out, "  }}");
            writeln!(out, "  if (!ok || !nve_c11_writer_ok(&w)) {{ nve_c11_writer_free(&w); return NVE_MOD_CODEC; }}");
            writeln!(out, "  on_ok(ok_ctx, nve_c11_writer_data(&w), nve_c11_writer_len(&w));");
            writeln!(out, "  nve_c11_writer_free(&w);");
            writeln!(out, "  return NVE_MOD_OK;");
            writeln!(out, "}}");
            true
        }
        HybridType::Struct(name) => {
            let enc_ty = struct_view_name(name, ViewDir::Encode, spec);
            let s_snake = to_snake_case(name);
            writeln!(
                out,
                "static inline int32_t {fn_name}(NveBytesSink on_ok, void* ok_ctx, const {enc_ty}* value) {{"
            );
            writeln!(out, "  if (!on_ok || !value) return NVE_MOD_INVALID_ARG;");
            writeln!(out, "  NveC11WireWriter w;");
            writeln!(out, "  nve_c11_writer_init(&w);");
            writeln!(out, "  if (!nve_hybrid_{ns}_encode_{s_snake}(&w, value)) {{ nve_c11_writer_free(&w); return NVE_MOD_CODEC; }}");
            writeln!(out, "  on_ok(ok_ctx, nve_c11_writer_data(&w), nve_c11_writer_len(&w));");
            writeln!(out, "  nve_c11_writer_free(&w);");
            writeln!(out, "  return NVE_MOD_OK;");
            writeln!(out, "}}");
            true
        }
        HybridType::FixedArray { elem, len }
            if !matches!(elem.as_ref(), HybridType::FixedArray { .. }) =>
        {
            let elem_ty = c11_wire_leaf_type(elem, ViewDir::Encode, spec);
            writeln!(
                out,
                "static inline int32_t {fn_name}(NveBytesSink on_ok, void* ok_ctx, const {elem_ty} value[{len}]) {{"
            );
            writeln!(out, "  if (!on_ok || !value) return NVE_MOD_INVALID_ARG;");
            writeln!(out, "  NveC11WireWriter w;");
            writeln!(out, "  nve_c11_writer_init(&w);");
            writeln!(out, "  bool ok = true;");
            writeln!(out, "  for (size_t i = 0u; ok && i < {len}u; ++i) {{");
            emit_c11_leaf_encode_bool(out, "    ", ns, "(&w)", "value[i]", elem);
            writeln!(out, "  }}");
            writeln!(out, "  if (!ok || !nve_c11_writer_ok(&w)) {{ nve_c11_writer_free(&w); return NVE_MOD_CODEC; }}");
            writeln!(out, "  on_ok(ok_ctx, nve_c11_writer_data(&w), nve_c11_writer_len(&w));");
            writeln!(out, "  nve_c11_writer_free(&w);");
            writeln!(out, "  return NVE_MOD_OK;");
            writeln!(out, "}}");
            true
        }
        _ => false,
    }
}

fn emit_c11_async_complete_ok(
    out: &mut CodeWriter,
    ns: &str,
    mod_snake: &str,
    method: &HybridMethodSpec,
    ret: &DirectReturnSpec,
    spec: &HybridFileSpec,
) {
    let m_snake = to_snake_case(&method.name);
    let fn_name = format!("nve_mod_{mod_snake}_{m_snake}_complete_ok");

    match &ret.ok {
        DirectOkKind::Void => {
            writeln!(
                out,
                "static inline void {fn_name}(NveAsyncBytesDone on_done, void* ctx, uint64_t request_id) {{"
            );
            writeln!(out, "  if (on_done) on_done(ctx, request_id, NVE_MOD_OK, NULL, 0u);");
            writeln!(out, "}}");
            writeln!(out);
        }
        DirectOkKind::Str | DirectOkKind::OptStr => {
            writeln!(
                out,
                "static inline void {fn_name}(NveAsyncBytesDone on_done, void* ctx, uint64_t request_id, NveC11StrView value) {{"
            );
            writeln!(out, "  if (!on_done) return;");
            writeln!(
                out,
                "  if (value.len > NVE_C11_WIRE_MAX_BYTES || !nve_c11_utf8_valid(value.ptr, value.len)) {{ on_done(ctx, request_id, NVE_MOD_CODEC, NULL, 0u); return; }}"
            );
            writeln!(
                out,
                "  on_done(ctx, request_id, NVE_MOD_OK, value.len > 0u ? value.ptr : NULL, value.len);"
            );
            writeln!(out, "}}");
            writeln!(out);
        }
        DirectOkKind::Bytes | DirectOkKind::OptBytes => {
            writeln!(
                out,
                "static inline void {fn_name}(NveAsyncBytesDone on_done, void* ctx, uint64_t request_id, NveC11BytesView value) {{"
            );
            writeln!(out, "  if (!on_done) return;");
            writeln!(
                out,
                "  if (value.len > NVE_C11_WIRE_MAX_BYTES || (value.len > 0u && !value.ptr)) {{ on_done(ctx, request_id, NVE_MOD_CODEC, NULL, 0u); return; }}"
            );
            writeln!(
                out,
                "  on_done(ctx, request_id, NVE_MOD_OK, value.len > 0u ? value.ptr : NULL, value.len);"
            );
            writeln!(out, "}}");
            writeln!(out);
        }
        DirectOkKind::Scalar(ty)
        | DirectOkKind::OptPod { inner: ty, .. }
        | DirectOkKind::WireEncoded(ty)
        | DirectOkKind::OptWireEncoded(ty) => {
            if !type_supports_c11_wire(ty, spec) {
                return;
            }
            emit_c11_async_wire_complete_ok(out, ns, &fn_name, ty, spec);
        }
    }
}

fn emit_c11_async_wire_complete_ok(
    out: &mut CodeWriter,
    ns: &str,
    fn_name: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    match ty {
        HybridType::Vec(elem) => {
            let elem_ty = c11_wire_leaf_type(elem, ViewDir::Encode, spec);
            writeln!(
                out,
                "static inline void {fn_name}(NveAsyncBytesDone on_done, void* ctx, uint64_t request_id, const {elem_ty}* items, uint32_t count) {{"
            );
            writeln!(out, "  if (!on_done) return;");
            writeln!(
                out,
                "  if (count > NVE_C11_WIRE_MAX_ITEMS || (count > 0u && !items)) {{ on_done(ctx, request_id, NVE_MOD_CODEC, NULL, 0u); return; }}"
            );
            writeln!(out, "  NveC11WireWriter w;");
            writeln!(out, "  nve_c11_writer_init(&w);");
            writeln!(
                out,
                "  bool ok = nve_c11_writer_write_len_max(&w, (size_t)count, (size_t)NVE_C11_WIRE_MAX_ITEMS);"
            );
            writeln!(out, "  for (uint32_t i = 0u; ok && i < count; ++i) {{");
            emit_c11_leaf_encode_bool(out, "    ", ns, "(&w)", "items[i]", elem);
            writeln!(out, "  }}");
            writeln!(
                out,
                "  if (!ok || !nve_c11_writer_ok(&w)) {{ nve_c11_writer_free(&w); on_done(ctx, request_id, NVE_MOD_CODEC, NULL, 0u); return; }}"
            );
            writeln!(
                out,
                "  on_done(ctx, request_id, NVE_MOD_OK, nve_c11_writer_data(&w), nve_c11_writer_len(&w));"
            );
            writeln!(out, "  nve_c11_writer_free(&w);");
            writeln!(out, "}}");
            writeln!(out);
        }
        HybridType::Struct(name) => {
            let enc_ty = struct_view_name(name, ViewDir::Encode, spec);
            let s_snake = to_snake_case(name);
            writeln!(
                out,
                "static inline void {fn_name}(NveAsyncBytesDone on_done, void* ctx, uint64_t request_id, const {enc_ty}* value) {{"
            );
            writeln!(out, "  if (!on_done) return;");
            writeln!(out, "  if (!value) {{ on_done(ctx, request_id, NVE_MOD_CODEC, NULL, 0u); return; }}");
            writeln!(out, "  NveC11WireWriter w;");
            writeln!(out, "  nve_c11_writer_init(&w);");
            writeln!(
                out,
                "  if (!nve_hybrid_{ns}_encode_{s_snake}(&w, value)) {{ nve_c11_writer_free(&w); on_done(ctx, request_id, NVE_MOD_CODEC, NULL, 0u); return; }}"
            );
            writeln!(
                out,
                "  on_done(ctx, request_id, NVE_MOD_OK, nve_c11_writer_data(&w), nve_c11_writer_len(&w));"
            );
            writeln!(out, "  nve_c11_writer_free(&w);");
            writeln!(out, "}}");
            writeln!(out);
        }
        HybridType::FixedArray { elem, len }
            if !matches!(elem.as_ref(), HybridType::FixedArray { .. }) =>
        {
            let elem_ty = c11_wire_leaf_type(elem, ViewDir::Encode, spec);
            writeln!(
                out,
                "static inline void {fn_name}(NveAsyncBytesDone on_done, void* ctx, uint64_t request_id, const {elem_ty} value[{len}]) {{"
            );
            writeln!(out, "  if (!on_done) return;");
            writeln!(out, "  if (!value) {{ on_done(ctx, request_id, NVE_MOD_CODEC, NULL, 0u); return; }}");
            writeln!(out, "  NveC11WireWriter w;");
            writeln!(out, "  nve_c11_writer_init(&w);");
            writeln!(out, "  bool ok = true;");
            writeln!(out, "  for (size_t i = 0u; ok && i < {len}u; ++i) {{");
            emit_c11_leaf_encode_bool(out, "    ", ns, "(&w)", "value[i]", elem);
            writeln!(out, "  }}");
            writeln!(
                out,
                "  if (!ok || !nve_c11_writer_ok(&w)) {{ nve_c11_writer_free(&w); on_done(ctx, request_id, NVE_MOD_CODEC, NULL, 0u); return; }}"
            );
            writeln!(
                out,
                "  on_done(ctx, request_id, NVE_MOD_OK, nve_c11_writer_data(&w), nve_c11_writer_len(&w));"
            );
            writeln!(out, "  nve_c11_writer_free(&w);");
            writeln!(out, "}}");
            writeln!(out);
        }
        HybridType::Optional(_) | HybridType::FixedArray { .. } => {}
        other => {
            let val_ty = c11_wire_leaf_type(other, ViewDir::Encode, spec);
            writeln!(
                out,
                "static inline void {fn_name}(NveAsyncBytesDone on_done, void* ctx, uint64_t request_id, {val_ty} value) {{"
            );
            writeln!(out, "  if (!on_done) return;");
            writeln!(out, "  NveC11WireWriter w;");
            writeln!(out, "  nve_c11_writer_init(&w);");
            writeln!(out, "  bool ok = true;");
            emit_c11_leaf_encode_bool(out, "  ", ns, "(&w)", "value", other);
            writeln!(
                out,
                "  if (!ok || !nve_c11_writer_ok(&w)) {{ nve_c11_writer_free(&w); on_done(ctx, request_id, NVE_MOD_CODEC, NULL, 0u); return; }}"
            );
            writeln!(
                out,
                "  on_done(ctx, request_id, NVE_MOD_OK, nve_c11_writer_data(&w), nve_c11_writer_len(&w));"
            );
            writeln!(out, "  nve_c11_writer_free(&w);");
            writeln!(out, "}}");
            writeln!(out);
        }
    }
}

fn event_param_supported(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    if !type_supports_c11_wire(ty, spec) {
        return false;
    }
    !matches!(ty, HybridType::FixedArray { .. })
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
        "NveDirectEventSink sink".to_owned(),
        "NveSurfaceToken target".to_owned(),
    ];
    for p in &ev.params {
        let pn = c_field_ident(&p.name);
        push_c11_event_param(&mut sig_params, &pn, &p.ty, spec);
    }

    writeln!(
        out,
        "static inline int32_t {fn_name}({}) {{",
        sig_params.join(", ")
    );
    match shape {
        WirePayloadShape::Empty => {
            writeln!(out, "  return {raw_fn}(sink, target, NULL, 0u);");
        }
        WirePayloadShape::RawStr => {
            let pn = c_field_ident(&ev.params[0].name);
            writeln!(
                out,
                "  if ({pn}.len > NVE_C11_WIRE_MAX_BYTES || !nve_c11_utf8_valid({pn}.ptr, {pn}.len)) return NVE_MOD_CODEC;"
            );
            writeln!(
                out,
                "  return {raw_fn}(sink, target, {pn}.len > 0u ? {pn}.ptr : NULL, {pn}.len);"
            );
        }
        WirePayloadShape::RawBytes => {
            let pn = c_field_ident(&ev.params[0].name);
            writeln!(
                out,
                "  if ({pn}.len > NVE_C11_WIRE_MAX_BYTES || ({pn}.len > 0u && !{pn}.ptr)) return NVE_MOD_CODEC;"
            );
            writeln!(
                out,
                "  return {raw_fn}(sink, target, {pn}.len > 0u ? {pn}.ptr : NULL, {pn}.len);"
            );
        }
        WirePayloadShape::OptRawStr => {
            let pn = c_field_ident(&ev.params[0].name);
            writeln!(out, "  if (!has_{pn}) {{ const uint8_t none_tag = 0u; return {raw_fn}(sink, target, &none_tag, 1u); }}");
            writeln!(
                out,
                "  if ({pn}.len > NVE_C11_WIRE_MAX_BYTES || !nve_c11_utf8_valid({pn}.ptr, {pn}.len)) return NVE_MOD_CODEC;"
            );
            writeln!(out, "  NveC11WireWriter w;");
            writeln!(out, "  nve_c11_writer_init(&w);");
            writeln!(
                out,
                "  if (!nve_c11_writer_write_u8(&w, 1u) || !nve_c11_writer_write_raw(&w, {pn}.ptr, {pn}.len)) {{ nve_c11_writer_free(&w); return NVE_MOD_CODEC; }}"
            );
            writeln!(out, "  const int32_t rc = {raw_fn}(sink, target, nve_c11_writer_data(&w), nve_c11_writer_len(&w));");
            writeln!(out, "  nve_c11_writer_free(&w);");
            writeln!(out, "  return rc;");
        }
        WirePayloadShape::OptRawBytes => {
            let pn = c_field_ident(&ev.params[0].name);
            writeln!(out, "  if (!has_{pn}) {{ const uint8_t none_tag = 0u; return {raw_fn}(sink, target, &none_tag, 1u); }}");
            writeln!(
                out,
                "  if ({pn}.len > NVE_C11_WIRE_MAX_BYTES || ({pn}.len > 0u && !{pn}.ptr)) return NVE_MOD_CODEC;"
            );
            writeln!(out, "  NveC11WireWriter w;");
            writeln!(out, "  nve_c11_writer_init(&w);");
            writeln!(
                out,
                "  if (!nve_c11_writer_write_u8(&w, 1u) || !nve_c11_writer_write_raw(&w, {pn}.ptr, {pn}.len)) {{ nve_c11_writer_free(&w); return NVE_MOD_CODEC; }}"
            );
            writeln!(out, "  const int32_t rc = {raw_fn}(sink, target, nve_c11_writer_data(&w), nve_c11_writer_len(&w));");
            writeln!(out, "  nve_c11_writer_free(&w);");
            writeln!(out, "  return rc;");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "  NveC11WireWriter w;");
            writeln!(out, "  nve_c11_writer_init(&w);");
            writeln!(out, "  bool ok = true;");
            for p in &ev.params {
                let pn = c_field_ident(&p.name);
                emit_c11_event_param_encode(out, "  ", ns, "(&w)", &pn, &p.ty);
            }
            writeln!(out, "  if (!ok || !nve_c11_writer_ok(&w)) {{ nve_c11_writer_free(&w); return NVE_MOD_CODEC; }}");
            writeln!(out, "  const int32_t rc = {raw_fn}(sink, target, nve_c11_writer_data(&w), nve_c11_writer_len(&w));");
            writeln!(out, "  nve_c11_writer_free(&w);");
            writeln!(out, "  return rc;");
        }
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn push_c11_event_param(
    out: &mut Vec<String>,
    pn: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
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
        HybridType::Struct(name) => {
            let enc_ty = struct_view_name(name, ViewDir::Encode, spec);
            out.push(format!("const {enc_ty}* {pn}"));
        }
        other => {
            let leaf_ty = c11_wire_leaf_type(other, ViewDir::Encode, spec);
            out.push(format!("{leaf_ty} {pn}"));
        }
    }
}

fn emit_c11_event_param_encode(
    out: &mut CodeWriter,
    indent: &str,
    ns: &str,
    w: &str,
    pn: &str,
    ty: &HybridType,
) {
    match ty {
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}if (ok) ok = nve_c11_writer_write_bool({w}, has_{pn});");
            writeln!(out, "{indent}if (ok && has_{pn}) {{");
            emit_c11_event_param_encode(out, &format!("{indent}  "), ns, w, pn, inner);
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(elem) => {
            writeln!(out, "{indent}if (ok) {{");
            writeln!(
                out,
                "{indent}  if ({pn}_len > NVE_C11_WIRE_MAX_ITEMS || ({pn}_len > 0u && !{pn}_ptr)) {{ ok = false; }} else {{ ok = nve_c11_writer_write_len_max({w}, (size_t){pn}_len, (size_t)NVE_C11_WIRE_MAX_ITEMS); }}"
            );
            writeln!(out, "{indent}  for (uint32_t _ei = 0u; ok && _ei < {pn}_len; ++_ei) {{");
            emit_c11_leaf_encode_bool(out, &format!("{indent}    "), ns, w, &format!("{pn}_ptr[_ei]"), elem);
            writeln!(out, "{indent}  }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Struct(name) => {
            let s_snake = to_snake_case(name);
            writeln!(out, "{indent}if (ok) ok = ({pn} != NULL) && nve_hybrid_{ns}_encode_{s_snake}({w}, {pn});");
        }
        other => emit_c11_leaf_encode_bool(out, indent, ns, w, pn, other),
    }
}

/// Emits `if (ok) ok = ...;` encoding a leaf value without returning early (so caller frees `w`).
fn emit_c11_leaf_encode_bool(
    out: &mut CodeWriter,
    indent: &str,
    ns: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
) {
    let call = c11_leaf_encode_call(ns, w, expr, ty).unwrap_or_else(|| "false".to_owned());
    writeln!(out, "{indent}if (ok) ok = {call};");
}
