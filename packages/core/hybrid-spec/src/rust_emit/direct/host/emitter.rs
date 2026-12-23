//! Direct-First Rust `impl = "host"` emitter:
//! - `<Name>Backend` / `<Name>AsyncBackend` traits and `NvMod<Name>HostOps` table
//! - Thin `Direct<Name>Client` newtype over `nativeview_abi::DirectClientCore<NvMod<Name>HostOps, ...>`
//! - Delegates `box_<snake>_host_ops` and `wire_to_direct_<snake>` to sibling emitters.

use crate::naming::{rust_ident, to_pascal_case};
use crate::schema::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::model::batch::DirectBatchSpec;
use crate::model::direct::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
    mod_host_ops_name,
};
use crate::writer::CodeWriter;

use super::super::batch::emit_rust_batch_core;
use super::super::batch::transport::{
    emit_direct_client_batch_methods, emit_direct_client_execute_batch_impl,
};
use super::box_impl::emit_box_host_ops;
use super::ops::{emit_host_ops_struct, emit_host_traits};
use super::super::wire_bridge::emit_wire_to_direct_bridge;
use super::super::super::{GENERATED_ALLOW_ATTR, emit_doc_comments};
use super::super::super::type_map::{RESULT, raw_c_type, raw_decode_expr, raw_encode_expr, rust_concrete_param_type, rust_owned_type, rust_param_type};
use super::super::super::wire::codec_gen::wire_decode_exact_expr;

pub(crate) fn emit_direct_host_module(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let sync_methods: Vec<&HybridMethodSpec> = m.methods.iter().filter(|mt| !mt.is_async).collect();
    let async_methods: Vec<&HybridMethodSpec> = m.methods.iter().filter(|mt| mt.is_async).collect();
    emit_host_traits(out, m, &sync_methods, &async_methods, spec);
    if let Some(batch) = DirectBatchSpec::from_module(m, spec) {
        emit_rust_batch_core(out, &batch, spec);
    }
    emit_host_ops_struct(out, m, !async_methods.is_empty(), spec);
    emit_direct_client(out, m, &sync_methods, &async_methods, spec);
    emit_box_host_ops(out, m, &sync_methods, &async_methods, spec);
    super::service::emit_service(out, m, &sync_methods, &async_methods);
    emit_wire_to_direct_bridge(out, m, &sync_methods, &async_methods, spec);
    super::web::emit_web_host_macro(out, m, spec);
}

fn emit_direct_client(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    sync_methods: &[&HybridMethodSpec],
    async_methods: &[&HybridMethodSpec],
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let client = format!("Direct{pascal}Client");
    let ops = mod_host_ops_name(&m.name);
    let has_async = !async_methods.is_empty();
    let route_ty = if has_async {
        "nativeview_abi::DirectAsyncRoute"
    } else {
        "()"
    };

    if m.doc.as_deref().is_some_and(|d| !d.trim().is_empty()) {
        emit_doc_comments(out, "", m.doc.as_deref());
    } else {
        writeln!(
            out,
            "/// Client for the `{}` service provided by the app's host (the OS shell running the app).",
            m.name
        );
    }
    writeln!(out, "///");
    writeln!(
        out,
        "/// Inside a view, borrow one with `nativeview_app::use_direct_host().client::<{client}>()`, which binds it to the current window. Outside views, [`{client}::new`] connects app-wide."
    );
    writeln!(out, "pub struct {client}(nativeview_abi::DirectClientCore<{ops}, {route_ty}>);");
    writeln!(out);
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "impl {client} {{");
    writeln!(
        out,
        "    /// Connects to the service the running host registered, not tied to any window. Returns `None` when no host provides it (for example in a unit test without a host)."
    );
    writeln!(
        out,
        "    pub fn new() -> ::core::option::Option<Self> {{ Self::for_surface(nativeview_abi::SurfaceToken::NULL) }}"
    );
    writeln!(
        out,
        "    /// Connects to the service for one window of a multi-window app: work this client starts belongs to `surface` and ends when that window closes. Use [`Self::new`] for app-wide calls."
    );
    writeln!(
        out,
        "    pub fn for_surface(surface: nativeview_abi::SurfaceToken) -> ::core::option::Option<Self> {{ nativeview_abi::DirectClientCore::from_global(surface).map(Self) }}"
    );
    writeln!(
        out,
        "    /// *(Advanced / host-side)* Connects to a host-ops table the caller owns (for tests and custom host implementations). App code should use `nativeview_app::use_direct_host().client::<Self>()` or [`Self::new`]."
    );
    writeln!(
        out,
        "    pub fn from_owned_ops(owned: &nativeview_abi::OwnedHostOps<{ops}>, surface: nativeview_abi::SurfaceToken) -> ::core::option::Option<Self> {{ nativeview_abi::DirectClientCore::from_owned_ops(owned, surface).map(Self) }}"
    );
    writeln!(
        out,
        "    /// *(Advanced / host-side)* Connects to a static C-ABI host-ops table. App code should use `nativeview_app::use_direct_host().client::<Self>()` or [`Self::new`].\n    ///\n    /// # Safety\n    /// `ops` must point to a valid, aligned ops table that outlives the client."
    );
    writeln!(
        out,
        "    pub unsafe fn from_static_ops(ops: *const {ops}, surface: nativeview_abi::SurfaceToken) -> ::core::option::Option<Self> {{ unsafe {{ nativeview_abi::DirectClientCore::from_static_ops(ops, surface) }}.map(Self) }}"
    );
    writeln!(
        out,
        "    /// *(Advanced / host-side)* Connects through one surface's raw host environment; app code should use `DirectHostHandle::client` instead.\n    ///\n    /// # Safety\n    /// `env` must stay bound to the active host runtime for the lifetime of the client."
    );
    writeln!(
        out,
        "    pub unsafe fn from_env(env: nativeview_abi::NvDirectHostEnv, local_async: ::std::sync::Arc<nativeview_abi::LocalAsyncTable>) -> ::core::option::Option<Self> {{ unsafe {{ nativeview_abi::DirectClientCore::from_env(env, local_async) }}.map(Self) }}"
    );
    for method in sync_methods {
        let mn = rust_ident(&method.name);
        let mut sig_p = String::new();
        let mut call_p = if m.surface_scoped {
            String::from("self, self.0.surface()")
        } else {
            String::from("self")
        };
        for p in &method.params {
            let pn = rust_ident(&p.name);
            sig_p.push_str(&format!(", {pn}: {}", rust_concrete_param_type(&p.ty)));
            if matches!(p.ty, HybridType::Bytes) {
                call_p.push_str(&format!(", {pn}.as_ref()"));
            } else {
                call_p.push_str(&format!(", {pn}"));
            }
        }
        emit_doc_comments(out, "    ", method.doc.as_deref());
        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    pub fn {mn}(&self{sig_p}) -> {} {{ <Self as {pascal}Backend>::{mn}({call_p}) }}",
            rust_owned_type(&method.return_type)
        );
    }
    for method in async_methods {
        let mn = rust_ident(&method.name);
        let ret_ty = rust_owned_type(&method.return_type);
        let mut sig_p = String::new();
        let mut call_p = if m.surface_scoped {
            String::from("self, self.0.surface()")
        } else {
            String::from("self")
        };
        for p in &method.params {
            let pn = rust_ident(&p.name);
            sig_p.push_str(&format!(", {pn}: {}", rust_concrete_param_type(&p.ty)));
            if matches!(p.ty, HybridType::Bytes) {
                call_p.push_str(&format!(", {pn}.as_ref()"));
            } else {
                call_p.push_str(&format!(", {pn}"));
            }
        }
        emit_doc_comments(out, "    ", method.doc.as_deref());
        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    pub fn {mn}(&self{sig_p}, on_done: ::std::boxed::Box<dyn ::core::ops::FnOnce({ret_ty}) + ::core::marker::Send>) -> ::core::option::Option<u64> {{ <Self as {pascal}AsyncBackend>::{mn}({call_p}, on_done) }}"
        );
    }
    if has_async {
        writeln!(
            out,
            "    /// Cancels an in-flight async request identified by `request_id` (returned as `Some(request_id)` by an async method on this client)."
        );
        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    pub fn cancel(&self, request_id: u64) {{ <Self as {pascal}AsyncBackend>::cancel(self, request_id) }}"
        );
    }
    let batch = DirectBatchSpec::from_module(m, spec);
    if let Some(ref b) = batch {
        writeln!(out);
        emit_direct_client_batch_methods(out, b);
    }
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(
        out,
        "// SAFETY: The client is not `Clone`, and its methods return only owned results and request ids, never values that keep calling through `env`."
    );
    writeln!(out, "unsafe impl nativeview_abi::DirectClient for {client} {{");
    writeln!(
        out,
        "    fn for_surface(surface: nativeview_abi::SurfaceToken) -> ::core::option::Option<Self> {{ {client}::for_surface(surface) }}"
    );
    writeln!(
        out,
        "    unsafe fn from_env(env: nativeview_abi::NvDirectHostEnv, local_async: ::std::sync::Arc<nativeview_abi::LocalAsyncTable>) -> ::core::option::Option<Self> {{ unsafe {{ {client}::from_env(env, local_async) }} }}"
    );
    writeln!(out, "}}");
    writeln!(out);

    if !sync_methods.is_empty() {
        writeln!(out, "{GENERATED_ALLOW_ATTR}");
        writeln!(out, "impl {pascal}Backend for {client} {{");
        for method in sync_methods {
            emit_direct_client_sync_method(out, m.surface_scoped, method, spec);
        }
        if m.surface_scoped {
            writeln!(out, "    fn on_surface_teardown(&self, surface: nativeview_abi::SurfaceToken) {{ self.0.on_surface_teardown(surface); }}");
        }
        if let Some(ref b) = batch {
            emit_direct_client_execute_batch_impl(out, b);
        }
        writeln!(out, "}}");
        writeln!(out);
    }
    if has_async {
        writeln!(out, "{GENERATED_ALLOW_ATTR}");
        writeln!(out, "impl {pascal}AsyncBackend for {client} {{");
        for method in async_methods {
            emit_direct_client_async_method(out, m.surface_scoped, method, spec);
        }
        if m.surface_scoped && sync_methods.is_empty() {
            writeln!(out, "    fn on_surface_teardown(&self, surface: nativeview_abi::SurfaceToken) {{ self.0.on_surface_teardown(surface); }}");
        }
        writeln!(out, "    fn cancel(&self, request_id: u64) {{ self.0.cancel(request_id); }}");
        writeln!(out, "}}");
        writeln!(out);
    }
}

fn err_map_expr(err: &DirectErrKind, code_expr: &str) -> String {
    match err {
        DirectErrKind::ModStatus => format!("nativeview_abi::NvModStatus::from_i32({code_expr}).or_codec_err()"),
        DirectErrKind::CustomEnum(name) => format!("{name}::from_status_code({code_expr})"),
        DirectErrKind::String => format!("nativeview_abi::NvModStatus::from_i32({code_expr}).or_codec_err().to_string()"),
        DirectErrKind::None => "()".to_owned(),
    }
}

fn err_const_expr(err: &DirectErrKind, status_variant: &str) -> String {
    match err {
        DirectErrKind::ModStatus => format!("nativeview_abi::NvModStatus::{status_variant}"),
        DirectErrKind::CustomEnum(name) => {
            format!("{name}::from_status_code(nativeview_abi::NvModStatus::{status_variant}.as_i32())")
        }
        DirectErrKind::String => {
            format!("::std::string::String::from(nativeview_abi::NvModStatus::{status_variant}.label())")
        }
        DirectErrKind::None => "()".to_owned(),
    }
}

fn direct_ok_decode_expr(ok: &DirectOkKind, codec_e: &str) -> String {
    match ok {
        DirectOkKind::Void => {
            format!("if _nv_b.is_empty() {{ {RESULT}::Ok(()) }} else {{ {RESULT}::Err({codec_e}) }}")
        }
        DirectOkKind::Str | DirectOkKind::OptStr => format!(
            "::core::str::from_utf8(_nv_b).map(::std::string::String::from).map_err(|_| {codec_e})"
        ),
        DirectOkKind::Bytes | DirectOkKind::OptBytes => format!("{RESULT}::Ok(_nv_b.to_vec())"),
        DirectOkKind::Scalar(ty)
        | DirectOkKind::WireEncoded(ty)
        | DirectOkKind::OptPod { inner: ty, .. }
        | DirectOkKind::OptWireEncoded(ty) => {
            format!("{}.map_err(|_| {codec_e})", wire_decode_exact_expr("_nv_b", ty))
        }
    }
}

fn emit_direct_client_params(
    out: &mut CodeWriter,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
    call_args: &mut Vec<String>,
    codec_bail: &str,
) {
    for (idx, p) in method.params.iter().enumerate() {
        let pn = rust_ident(&p.name);
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => call_args.push(raw_encode_expr(&pn, &p.ty, spec)),
            DirectParamKind::OptPod { suffix, inner } => {
                writeln!(out, "        let _nv_p_{idx} = match {pn} {{ ::core::option::Option::Some(_nv_v) => NvHybridOpt{suffix} {{ is_some: 1, value: {} }}, ::core::option::Option::None => <NvHybridOpt{suffix} as ::core::default::Default>::default() }};", raw_encode_expr("_nv_v", &inner, spec));
                call_args.push(format!("_nv_p_{idx}"));
            }
            DirectParamKind::Str => {
                call_args.push(format!("nativeview_abi::slab_ptr({pn}.as_bytes())"));
                call_args.push(format!("{pn}.len()"));
            }
            DirectParamKind::Bytes => {
                call_args.push(format!("nativeview_abi::slab_ptr({pn})"));
                call_args.push(format!("{pn}.len()"));
            }
            DirectParamKind::OptStr => {
                writeln!(out, "        let (_nv_is_{idx}, _nv_ptr_{idx}, _nv_len_{idx}) = match &{pn} {{ ::core::option::Option::Some(_nv_s) => (1u8, nativeview_abi::slab_ptr(_nv_s.as_bytes()), _nv_s.len()), ::core::option::Option::None => (0u8, ::core::ptr::null(), 0usize) }};");
                call_args.push(format!("_nv_is_{idx}"));
                call_args.push(format!("_nv_ptr_{idx}"));
                call_args.push(format!("_nv_len_{idx}"));
            }
            DirectParamKind::OptBytes => {
                writeln!(out, "        let (_nv_is_{idx}, _nv_ptr_{idx}, _nv_len_{idx}) = match &{pn} {{ ::core::option::Option::Some(_nv_b) => (1u8, nativeview_abi::slab_ptr(_nv_b.as_slice()), _nv_b.len()), ::core::option::Option::None => (0u8, ::core::ptr::null(), 0usize) }};");
                call_args.push(format!("_nv_is_{idx}"));
                call_args.push(format!("_nv_ptr_{idx}"));
                call_args.push(format!("_nv_len_{idx}"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "        let mut _nv_sb_{idx} = [0u8; 512];");
                writeln!(out, "        let mut _nv_wb_{idx} = nativeview_abi::codec::StackWriter::new(&mut _nv_sb_{idx});");
                writeln!(out, "        if nativeview_abi::codec::NvEncode::encode(&{pn}, &mut _nv_wb_{idx}).is_err() {{ {codec_bail} }}");
                writeln!(out, "        let _nv_wp_{idx} = _nv_wb_{idx}.as_slice();");
                call_args.push(format!("nativeview_abi::slab_ptr(_nv_wp_{idx})"));
                call_args.push(format!("_nv_wp_{idx}.len()"));
            }
        }
    }
}

fn emit_direct_client_sync_method(
    out: &mut CodeWriter,
    surface_scoped: bool,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let mname = rust_ident(&method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    let codec_e = err_const_expr(&ret.err, "Codec");
    let map_st = err_map_expr(&ret.err, "_nv_code");
    write!(out, "    fn {mname}(&self");
    if surface_scoped {
        write!(out, ", surface: nativeview_abi::SurfaceToken");
    }
    for p in &method.params {
        write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
    }
    writeln!(out, ") -> {} {{", rust_owned_type(&method.return_type));
    writeln!(out, "        let _nv_ops = self.0.ops();");
    writeln!(
        out,
        "        let ::core::option::Option::Some(_nv_fn) = _nv_ops.{mname} else {{ return {RESULT}::Err({}); }};",
        err_const_expr(&ret.err, "Unsupported")
    );
    let surface_expr = if surface_scoped { "surface.canonicalize()" } else { "self.0.surface()" };
    let mut call_args = vec!["_nv_ops.host_ctx".to_owned(), surface_expr.to_owned()];
    emit_direct_client_params(
        out,
        method,
        spec,
        &mut call_args,
        &format!("return {RESULT}::Err({codec_e});"),
    );

    if ret.uses_sync_ok_sink() {
        let decode_expr = direct_ok_decode_expr(&ret.ok, &codec_e);
        if ret.err == DirectErrKind::String {
            let helper = if ret.is_option_ok() {
                "direct_call_opt_string_err_bytes_sink"
            } else {
                "direct_call_string_err_bytes_sink"
            };
            call_args.extend([
                "::core::option::Option::Some(_nv_ok_cb)".to_owned(),
                "_nv_ok_ctx".to_owned(),
                "::core::option::Option::Some(_nv_err_cb)".to_owned(),
                "_nv_err_ctx".to_owned(),
            ]);
            writeln!(
                out,
                "        nativeview_abi::{helper}(|_nv_ok_cb, _nv_ok_ctx, _nv_err_cb, _nv_err_ctx| unsafe {{ _nv_fn({}) }}, |_nv_b| {decode_expr})",
                call_args.join(", ")
            );
        } else {
            let helper = if ret.is_option_ok() {
                "direct_call_opt_bytes_sink"
            } else {
                "direct_call_bytes_sink"
            };
            call_args.extend([
                "::core::option::Option::Some(_nv_ok_cb)".to_owned(),
                "_nv_ok_ctx".to_owned(),
            ]);
            writeln!(
                out,
                "        nativeview_abi::{helper}(|_nv_ok_cb, _nv_ok_ctx| unsafe {{ _nv_fn({}) }}, |_nv_b| {decode_expr}, |_nv_code| {map_st}, || {codec_e})",
                call_args.join(", ")
            );
        }
    } else if let Some(pod) = ret.sync_out_pod() {
        let raw_ty = raw_c_type(pod, spec);
        writeln!(out, "        let mut _nv_out = <{raw_ty} as ::core::default::Default>::default();");
        call_args.push("&mut _nv_out".to_owned());
        if ret.err == DirectErrKind::String {
            call_args.extend([
                "::core::option::Option::Some(_nv_err_cb)".to_owned(),
                "_nv_err_ctx".to_owned(),
            ]);
            writeln!(
                out,
                "        let _nv_st = nativeview_abi::direct_call_string_err_status(|_nv_err_cb, _nv_err_ctx| unsafe {{ _nv_fn({}) }})?;",
                call_args.join(", ")
            );
        } else {
            writeln!(out, "        let _nv_st = unsafe {{ _nv_fn({}) }};", call_args.join(", "));
        }
        let decode_out = raw_decode_expr("_nv_out", pod, spec)
            .map(|e| format!("{e}.map_err(|_| {codec_e})"))
            .unwrap_or_else(|| format!("{RESULT}::Ok(_nv_out)"));
        if ret.is_option_ok() {
            writeln!(
                out,
                "        if nativeview_abi::direct_check_opt_status(_nv_st, |_nv_code| {map_st}, || {codec_e})? {{ {decode_out}.map(::core::option::Option::Some) }} else {{ {RESULT}::Ok(::core::option::Option::None) }}"
            );
        } else {
            writeln!(out, "        nativeview_abi::direct_check_status(_nv_st, |_nv_code| {map_st}, || {codec_e})?;");
            writeln!(out, "        {decode_out}");
        }
    } else if ret.err == DirectErrKind::String {
        call_args.extend([
            "::core::option::Option::Some(_nv_err_cb)".to_owned(),
            "_nv_err_ctx".to_owned(),
        ]);
        writeln!(
            out,
            "        let _nv_st = nativeview_abi::direct_call_string_err_status(|_nv_err_cb, _nv_err_ctx| unsafe {{ _nv_fn({}) }})?;",
            call_args.join(", ")
        );
        writeln!(out, "        nativeview_abi::direct_check_status(_nv_st, |_nv_code| {map_st}, || {codec_e})");
    } else {
        writeln!(out, "        nativeview_abi::direct_check_status(unsafe {{ _nv_fn({}) }}, |_nv_code| {map_st}, || {codec_e})", call_args.join(", "));
    }
    writeln!(out, "    }}");
}

fn emit_direct_client_async_method(
    out: &mut CodeWriter,
    surface_scoped: bool,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let mname = rust_ident(&method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    let ret_ty = rust_owned_type(&method.return_type);
    let codec_e = err_const_expr(&ret.err, "Codec");
    let map_st = err_map_expr(&ret.err, "_nv_st");
    let decode_body = direct_ok_decode_expr(&ret.ok, &codec_e);
    write!(out, "    fn {mname}(&self");
    if surface_scoped {
        write!(out, ", surface: nativeview_abi::SurfaceToken");
    }
    for p in &method.params {
        write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
    }
    writeln!(
        out,
        ", on_done: ::std::boxed::Box<dyn ::core::ops::FnOnce({ret_ty}) + ::core::marker::Send>) -> ::core::option::Option<u64> {{"
    );
    writeln!(out, "        let _nv_ops = self.0.ops();");
    writeln!(
        out,
        "        let ::core::option::Option::Some(_nv_fn) = _nv_ops.{mname} else {{ on_done({RESULT}::Err({})); return ::core::option::Option::None; }};",
        err_const_expr(&ret.err, "Unsupported")
    );
    let surface_expr = if surface_scoped { "surface.canonicalize()" } else { "self.0.surface()" };
    let mut call_args = vec![
        "_nv_ops.host_ctx".to_owned(),
        surface_expr.to_owned(),
        "_nv_req_id".to_owned(),
    ];
    emit_direct_client_params(
        out,
        method,
        spec,
        &mut call_args,
        &format!("on_done({RESULT}::Err({codec_e})); return ::core::option::Option::None;"),
    );
    call_args.push("::core::option::Option::Some(_nv_done_cb)".to_owned());
    call_args.push("_nv_done_ctx".to_owned());

    let complete_expr = if ret.err == DirectErrKind::String {
        let helper = if ret.is_option_ok() {
            "decode_async_opt_string_err_payload"
        } else {
            "decode_async_string_err_payload"
        };
        format!("nativeview_abi::{helper}(_nv_st, _nv_payload, |_nv_b| {decode_body})")
    } else {
        let helper = if ret.is_option_ok() {
            "decode_async_opt_payload"
        } else {
            "decode_async_payload"
        };
        format!(
            "nativeview_abi::{helper}(_nv_st, _nv_payload, |_nv_b| {decode_body}, |_nv_st| {map_st}, || {codec_e})"
        )
    };
    if surface_scoped {
        writeln!(
            out,
            "        self.0.call_async_on({surface_expr}, move |_nv_st, _nv_payload| on_done({complete_expr}), |_nv_req_id, _nv_done_cb, _nv_done_ctx| unsafe {{ _nv_fn({}) }})",
            call_args.join(", ")
        );
    } else {
        writeln!(
            out,
            "        self.0.call_async(move |_nv_st, _nv_payload| on_done({complete_expr}), |_nv_req_id, _nv_done_cb, _nv_done_ctx| unsafe {{ _nv_fn({}) }})",
            call_args.join(", ")
        );
    }
    writeln!(out, "    }}");
}
