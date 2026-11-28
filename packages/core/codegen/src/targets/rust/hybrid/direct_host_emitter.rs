//! Direct-First Rust `impl = "host"` emitter:
//! - `<Name>Backend` (sync, object-safe `Send + Sync`) and/or `<Name>AsyncBackend` (async, object-safe)
//! - `#[repr(C)] pub struct NveMod<Name>HostOps` (locked 24-byte `DirectOpsHeader` prefix)
//! - `pub struct Direct<Name>Client` (`from_static_ops`, `from_global`, `from_env` with Delta 2.1
//!   strict sink validation and reload-safe `LocalAsyncTable` / `AsyncBytesDoneGuard` routing)
//! - Delta 3 `pub fn box_<snake>_host_ops` wrapping Rust `Arc<B>` as `nve_abi::OwnedHostOps`.

use crate::naming::{rust_ident, to_pascal_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec};
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
    mod_host_ops_name, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::direct_common::push_rust_direct_c_params;
use super::direct_host_box::emit_box_host_ops;
use super::direct_wire_bridge::emit_wire_to_direct_bridge;
use super::{emit_doc_comments, GENERATED_ALLOW_ATTR};
use super::type_map::{RESULT, raw_c_type, raw_decode_expr, raw_encode_expr, rust_owned_type, rust_param_type};
use super::wire_codec_gen::{ValAccess, emit_wire_encode_stmt, wire_decode_exact_expr};

pub(super) fn emit_direct_host_module(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let sync_methods: Vec<&HybridMethodSpec> = m.methods.iter().filter(|mt| !mt.is_async).collect();
    let async_methods: Vec<&HybridMethodSpec> = m.methods.iter().filter(|mt| mt.is_async).collect();
    emit_host_traits(out, m, &sync_methods, &async_methods);
    emit_host_ops_struct(out, m, !async_methods.is_empty(), spec);
    emit_direct_client(out, m, &sync_methods, &async_methods, spec);
    emit_box_host_ops(out, m, &sync_methods, &async_methods, spec);
    emit_wire_to_direct_bridge(out, m, &sync_methods, &async_methods, spec);
}

fn emit_host_traits(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    sync_methods: &[&HybridMethodSpec],
    async_methods: &[&HybridMethodSpec],
) {
    let pascal = to_pascal_case(&m.name);
    if !sync_methods.is_empty() {
        emit_doc_comments(out, "", m.doc.as_deref());
        writeln!(out, "pub trait {pascal}Backend: ::core::marker::Send + ::core::marker::Sync {{");
        for method in sync_methods {
            emit_doc_comments(out, "    ", method.doc.as_deref());
            write!(out, "    fn {}(&self", rust_ident(&method.name));
            for p in &method.params {
                write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
            }
            writeln!(out, ") -> {};", rust_owned_type(&method.return_type));
        }
        writeln!(out, "}}");
        writeln!(out);
    }
    if !async_methods.is_empty() {
        emit_doc_comments(out, "", m.doc.as_deref());
        writeln!(out, "pub trait {pascal}AsyncBackend: ::core::marker::Send + ::core::marker::Sync {{");
        for method in async_methods {
            emit_doc_comments(out, "    ", method.doc.as_deref());
            write!(out, "    fn {}(&self", rust_ident(&method.name));
            for p in &method.params {
                write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
            }
            writeln!(
                out,
                ", on_done: ::std::boxed::Box<dyn ::core::ops::FnOnce({}) + ::core::marker::Send>) -> ::core::option::Option<u64>;",
                rust_owned_type(&method.return_type)
            );
        }
        writeln!(out, "    fn cancel(&self, _request_id: u64) {{}}");
        writeln!(out, "}}");
        writeln!(out);
    }
}

fn emit_host_ops_struct(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    has_async: bool,
    spec: &HybridFileSpec,
) {
    let ops = mod_host_ops_name(&m.name);
    writeln!(out, "#[repr(C)]");
    writeln!(out, "#[derive(Clone, Copy)]");
    writeln!(out, "pub struct {ops} {{");
    writeln!(out, "    pub abi_version: u32,");
    writeln!(out, "    pub struct_size: u32,");
    writeln!(out, "    pub interface_id: nve_abi::InterfaceId,");
    writeln!(out, "    pub reserved: u32,");
    writeln!(out, "    pub schema_hash: u64,");
    writeln!(out, "    pub host_ctx: *mut ::core::ffi::c_void,");
    for method in &m.methods {
        let mut params = vec![
            "host_ctx: *mut ::core::ffi::c_void".to_owned(),
            "surface: nve_abi::SurfaceToken".to_owned(),
        ];
        if method.is_async {
            params.push("request_id: u64".to_owned());
        }
        for p in &method.params {
            push_rust_direct_c_params(&mut params, &p.name, &p.ty, spec, "");
        }
        let ret = DirectReturnSpec::classify(method, spec);
        if method.is_async {
            params.push("on_done: ::core::option::Option<nve_abi::NveAsyncBytesDone>".to_owned());
            params.push("done_ctx: *mut ::core::ffi::c_void".to_owned());
        } else {
            if let Some(pod) = ret.sync_out_pod() {
                params.push(format!("out_ok: *mut {}", raw_c_type(pod, spec)));
            }
            if ret.uses_sync_ok_sink() {
                params.push("on_ok: ::core::option::Option<nve_abi::NveBytesSink>".to_owned());
                params.push("ok_ctx: *mut ::core::ffi::c_void".to_owned());
            }
            if ret.uses_sync_err_sink() {
                params.push("on_err: ::core::option::Option<nve_abi::NveBytesSink>".to_owned());
                params.push("err_ctx: *mut ::core::ffi::c_void".to_owned());
            }
        }
        writeln!(
            out,
            "    pub {}: ::core::option::Option<unsafe extern \"C\" fn({}) -> i32>,",
            rust_ident(&method.name),
            params.join(", ")
        );
    }
    if has_async {
        writeln!(out, "    pub cancel: ::core::option::Option<nve_abi::NveDirectCancelFn>,");
    }
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "// SAFETY: Generated host-ops C ABI table carries thread-safe host context and static extern \"C\" function pointers.");
    writeln!(out, "unsafe impl ::core::marker::Send for {ops} {{}}");
    writeln!(out, "// SAFETY: Generated host-ops C ABI table is immutable after construction and safe to invoke concurrently.");
    writeln!(out, "unsafe impl ::core::marker::Sync for {ops} {{}}");
    writeln!(out, "const _: () = {{");
    writeln!(out, "    ::core::assert!(::core::mem::offset_of!({ops}, abi_version) == 0);");
    writeln!(out, "    ::core::assert!(::core::mem::offset_of!({ops}, struct_size) == 4);");
    writeln!(out, "    ::core::assert!(::core::mem::offset_of!({ops}, interface_id) == 8);");
    writeln!(out, "    ::core::assert!(::core::mem::offset_of!({ops}, reserved) == 12);");
    writeln!(out, "    ::core::assert!(::core::mem::offset_of!({ops}, schema_hash) == 16);");
    writeln!(out, "    ::core::assert!(::core::mem::offset_of!({ops}, host_ctx) == 24);");
    writeln!(out, "}};");
    writeln!(out);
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
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);
    let has_async = !async_methods.is_empty();

    if has_async {
        writeln!(out, "enum _Nve{pascal}AsyncRoute {{");
        writeln!(out, "    Static,");
        writeln!(out, "    Env {{");
        writeln!(out, "        env: nve_abi::NveDirectHostEnv,");
        writeln!(out, "        local_async: ::std::sync::Arc<nve_abi::LocalAsyncTable>,");
        writeln!(out, "    }},");
        writeln!(out, "}}");
        writeln!(out);
    }

    writeln!(out, "pub struct {client} {{");
    writeln!(out, "    ops: *const {ops},");
    writeln!(out, "    _keep_alive: ::core::option::Option<nve_abi::HostOpsKeepAlive>,");
    writeln!(out, "    surface: nve_abi::SurfaceToken,");
    if has_async {
        writeln!(out, "    async_route: _Nve{pascal}AsyncRoute,");
    }
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "// SAFETY: Direct client holds a validated host-ops pointer kept alive by `_keep_alive` or static host lifetime.");
    writeln!(out, "unsafe impl ::core::marker::Send for {client} {{}}");
    writeln!(out, "// SAFETY: Direct client invokes thread-safe C ABI host ops through an immutable pointer.");
    writeln!(out, "unsafe impl ::core::marker::Sync for {client} {{}}");
    writeln!(out);

    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "impl {client} {{");
    writeln!(out, "    fn validate_ops(ops: *const {ops}) -> bool {{");
    writeln!(out, "        if ops.is_null() || !ops.is_aligned() {{ return false; }}");
    writeln!(
        out,
        "        unsafe {{ nve_abi::DirectOpsHeader::validate_prefix(ops.cast(), nve_abi::InterfaceId({svc_const}.0), {hash_const}, ::core::mem::size_of::<{ops}>()) }}"
    );
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(
        out,
        "    pub unsafe fn from_static_ops(ops: *const {ops}, surface: nve_abi::SurfaceToken) -> ::core::option::Option<Self> {{"
    );
    writeln!(out, "        if !Self::validate_ops(ops) {{ return ::core::option::Option::None; }}");
    writeln!(out, "        ::core::option::Option::Some(Self {{");
    writeln!(out, "            ops,");
    writeln!(out, "            _keep_alive: ::core::option::Option::None,");
    writeln!(out, "            surface: surface.canonicalize(),");
    if has_async {
        writeln!(out, "            async_route: _Nve{pascal}AsyncRoute::Static,");
    }
    writeln!(out, "        }})");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(
        out,
        "    /// Safely constructs a client pinned to an owned Rust host-ops table (zero raw pointers)."
    );
    writeln!(
        out,
        "    pub fn from_owned_ops(owned: &nve_abi::OwnedHostOps<{ops}>, surface: nve_abi::SurfaceToken) -> ::core::option::Option<Self> {{"
    );
    writeln!(out, "        let (_nve_ptr, _nve_ka) = owned.lease().into_parts();");
    writeln!(out, "        if !Self::validate_ops(_nve_ptr) {{ return ::core::option::Option::None; }}");
    writeln!(out, "        ::core::option::Option::Some(Self {{");
    writeln!(out, "            ops: _nve_ptr,");
    writeln!(out, "            _keep_alive: ::core::option::Option::Some(_nve_ka),");
    writeln!(out, "            surface: surface.canonicalize(),");
    if has_async {
        writeln!(out, "            async_route: _Nve{pascal}AsyncRoute::Static,");
    }
    writeln!(out, "        }})");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(
        out,
        "    /// Resolves from the process-global registry with a ref-counted keep-alive lease."
    );
    writeln!(
        out,
        "    /// Hot-reloaded `cdylib` apps must use [`Self::from_env`] instead of `from_global`."
    );
    writeln!(
        out,
        "    pub fn from_global(surface: nve_abi::SurfaceToken) -> ::core::option::Option<Self> {{"
    );
    writeln!(
        out,
        "        let (_nve_ptr, _nve_ka) = nve_abi::DirectHostRegistry::global().acquire::<{ops}>(nve_abi::InterfaceId({svc_const}.0), {hash_const})?.into_parts();"
    );
    writeln!(out, "        if !Self::validate_ops(_nve_ptr) {{ return ::core::option::Option::None; }}");
    writeln!(out, "        ::core::option::Option::Some(Self {{");
    writeln!(out, "            ops: _nve_ptr,");
    writeln!(out, "            _keep_alive: ::core::option::Option::Some(_nve_ka),");
    writeln!(out, "            surface: surface.canonicalize(),");
    if has_async {
        writeln!(out, "            async_route: _Nve{pascal}AsyncRoute::Static,");
    }
    writeln!(out, "        }})");
    writeln!(out, "    }}");
    writeln!(out);
    let la_arg = if has_async { "local_async" } else { "_local_async" };
    writeln!(
        out,
        "    /// # Safety\n    /// `env` must be a valid [`nve_abi::NveDirectHostEnv`] bound to the active host runtime for\n    /// at least the lifetime of the returned client."
    );
    writeln!(
        out,
        "    pub unsafe fn from_env(env: nve_abi::NveDirectHostEnv, {la_arg}: ::std::sync::Arc<nve_abi::LocalAsyncTable>) -> ::core::option::Option<Self> {{"
    );
    writeln!(
        out,
        "        let _nve_ops = env.resolve_ops::<{ops}>(nve_abi::InterfaceId({svc_const}.0), {hash_const})?;"
    );
    writeln!(out, "        if !Self::validate_ops(_nve_ops) {{ return ::core::option::Option::None; }}");
    writeln!(out, "        ::core::option::Option::Some(Self {{");
    writeln!(out, "            ops: _nve_ops,");
    writeln!(out, "            _keep_alive: ::core::option::Option::None,");
    writeln!(out, "            surface: env.surface.canonicalize(),");
    if has_async {
        writeln!(out, "            async_route: _Nve{pascal}AsyncRoute::Env {{ env, local_async }},");
    }
    writeln!(out, "        }})");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);

    if !sync_methods.is_empty() {
        writeln!(out, "{GENERATED_ALLOW_ATTR}");
        writeln!(out, "impl {pascal}Backend for {client} {{");
        for method in sync_methods {
            emit_direct_client_sync_method(out, method, spec);
        }
        writeln!(out, "}}");
        writeln!(out);
    }
    if has_async {
        writeln!(out, "{GENERATED_ALLOW_ATTR}");
        writeln!(out, "impl {pascal}AsyncBackend for {client} {{");
        for method in async_methods {
            emit_direct_client_async_method(out, &pascal, method, spec);
        }
        writeln!(out, "    fn cancel(&self, request_id: u64) {{");
        writeln!(out, "        let _nve_ops = unsafe {{ &*self.ops }};");
        writeln!(out, "        match &self.async_route {{");
        writeln!(out, "            _Nve{pascal}AsyncRoute::Env {{ env, local_async }} => {{");
        writeln!(out, "                if let ::core::option::Option::Some(_nve_c) = env.cancel_async_slot {{ let _ = unsafe {{ _nve_c(env.env_ctx, request_id) }}; }}");
        writeln!(out, "                let _ = local_async.remove_by_slab_id(request_id);");
        writeln!(out, "            }}");
        writeln!(out, "            _Nve{pascal}AsyncRoute::Static => {{");
        writeln!(out, "                if let ::core::option::Option::Some(_nve_c) = _nve_ops.cancel {{ unsafe {{ _nve_c(_nve_ops.host_ctx, self.surface, request_id) }}; }}");
        writeln!(out, "                let _ = nve_abi::DirectStaticAsyncHub::global().cancel(request_id);");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
        writeln!(out, "    }}");
        writeln!(out, "}}");
        writeln!(out);
    }
}

fn err_map_expr(err: &DirectErrKind, code_expr: &str) -> String {
    match err {
        DirectErrKind::ModStatus => format!("nve_abi::NveModStatus::from_i32({code_expr}).or_codec_err()"),
        DirectErrKind::CustomEnum(name) => format!("{name}::from_status_code({code_expr})"),
        DirectErrKind::String => format!("nve_abi::NveModStatus::from_i32({code_expr}).or_codec_err().to_string()"),
        DirectErrKind::None => "()".to_owned(),
    }
}

fn err_const_expr(err: &DirectErrKind, status_variant: &str) -> String {
    match err {
        DirectErrKind::ModStatus => format!("nve_abi::NveModStatus::{status_variant}"),
        DirectErrKind::CustomEnum(name) => {
            format!("{name}::from_status_code(nve_abi::NveModStatus::{status_variant}.as_i32())")
        }
        DirectErrKind::String => {
            format!("::std::string::String::from(nve_abi::NveModStatus::{status_variant}.label())")
        }
        DirectErrKind::None => "()".to_owned(),
    }
}

fn direct_ok_decode_expr(ok: &DirectOkKind, codec_e: &str, spec: &HybridFileSpec) -> String {
    match ok {
        DirectOkKind::Void => {
            format!("if _nve_b.is_empty() {{ {RESULT}::Ok(()) }} else {{ {RESULT}::Err({codec_e}) }}")
        }
        DirectOkKind::Str | DirectOkKind::OptStr => format!(
            "::core::str::from_utf8(_nve_b).map(|_nve_s| ::std::string::String::from(_nve_s)).map_err(|_| {codec_e})"
        ),
        DirectOkKind::Bytes | DirectOkKind::OptBytes => format!("{RESULT}::Ok(_nve_b.to_vec())"),
        DirectOkKind::Scalar(ty)
        | DirectOkKind::WireEncoded(ty)
        | DirectOkKind::OptPod { inner: ty, .. }
        | DirectOkKind::OptWireEncoded(ty) => {
            format!("{}.map_err(|_| {codec_e})", wire_decode_exact_expr("_nve_b", ty, spec))
        }
    }
}

fn emit_direct_client_sync_method(
    out: &mut CodeWriter,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let mname = rust_ident(&method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    write!(out, "    fn {mname}(&self");
    for p in &method.params {
        write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
    }
    writeln!(out, ") -> {} {{", rust_owned_type(&method.return_type));
    writeln!(out, "        let _nve_ops = unsafe {{ &*self.ops }};");
    writeln!(
        out,
        "        let ::core::option::Option::Some(_nve_fn) = _nve_ops.{mname} else {{ return {RESULT}::Err({}); }};",
        err_const_expr(&ret.err, "Unsupported")
    );
    let mut call_args = vec!["_nve_ops.host_ctx".to_owned(), "self.surface".to_owned()];
    let mut wire_params = Vec::new();
    for (idx, p) in method.params.iter().enumerate() {
        let pn = rust_ident(&p.name);
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => call_args.push(raw_encode_expr(&pn, &p.ty, spec)),
            DirectParamKind::OptPod { suffix, inner } => {
                writeln!(out, "        let _nve_p_{idx} = match {pn} {{ ::core::option::Option::Some(_nve_v) => NveHybridOpt{suffix} {{ is_some: 1, value: {} }}, ::core::option::Option::None => <NveHybridOpt{suffix} as ::core::default::Default>::default() }};", raw_encode_expr("_nve_v", &inner, spec));
                call_args.push(format!("_nve_p_{idx}"));
            }
            DirectParamKind::Str => {
                call_args.push(format!("nve_abi::slab_ptr({pn}.as_bytes())"));
                call_args.push(format!("{pn}.len()"));
            }
            DirectParamKind::Bytes => {
                call_args.push(format!("nve_abi::slab_ptr({pn})"));
                call_args.push(format!("{pn}.len()"));
            }
            DirectParamKind::OptStr => {
                writeln!(out, "        let (_nve_is_{idx}, _nve_ptr_{idx}, _nve_len_{idx}) = match &{pn} {{ ::core::option::Option::Some(_nve_s) => (1u8, nve_abi::slab_ptr(_nve_s.as_bytes()), _nve_s.len()), ::core::option::Option::None => (0u8, ::core::ptr::null(), 0usize) }};");
                call_args.push(format!("_nve_is_{idx}"));
                call_args.push(format!("_nve_ptr_{idx}"));
                call_args.push(format!("_nve_len_{idx}"));
            }
            DirectParamKind::OptBytes => {
                writeln!(out, "        let (_nve_is_{idx}, _nve_ptr_{idx}, _nve_len_{idx}) = match &{pn} {{ ::core::option::Option::Some(_nve_b) => (1u8, nve_abi::slab_ptr(_nve_b.as_slice()), _nve_b.len()), ::core::option::Option::None => (0u8, ::core::ptr::null(), 0usize) }};");
                call_args.push(format!("_nve_is_{idx}"));
                call_args.push(format!("_nve_ptr_{idx}"));
                call_args.push(format!("_nve_len_{idx}"));
            }
            DirectParamKind::WireEncoded => {
                wire_params.push((idx, pn, &p.ty));
                call_args.push(format!("nve_abi::slab_ptr(_nve_wp_{idx})"));
                call_args.push(format!("_nve_wp_{idx}.len()"));
            }
        }
    }

    // Encode any WireEncoded params stack-first (0 alloc <= 512 bytes, spills seamlessly to Vec).
    for (idx, pn, ty) in &wire_params {
        writeln!(out, "        let mut _nve_sb_{idx} = [0u8; 512];");
        writeln!(out, "        let mut _nve_wb_{idx} = nve_abi::codec::StackWriter::new(&mut _nve_sb_{idx});");
        writeln!(out, "        let _nve_enc_{idx} = (|| -> {RESULT}<(), nve_abi::codec::CodecError> {{");
        writeln!(out, "            let _nve_wr_{idx} = &mut _nve_wb_{idx};");
        emit_wire_encode_stmt(out, "            ", &format!("_nve_wr_{idx}"), pn, ty, ValAccess::Param);
        writeln!(out, "            {RESULT}::Ok(())");
        writeln!(out, "        }})();");
        writeln!(out, "        if _nve_enc_{idx}.is_err() {{ return {RESULT}::Err({}); }}", err_const_expr(&ret.err, "Codec"));
        writeln!(out, "        let _nve_wp_{idx} = _nve_wb_{idx}.as_slice();");
    }

    let map_st = err_map_expr(&ret.err, "_nve_code");
    let codec_e = err_const_expr(&ret.err, "Codec");
    if ret.uses_sync_ok_sink() {
        let decode_expr = direct_ok_decode_expr(&ret.ok, &codec_e, spec);
        if ret.err == DirectErrKind::String {
            let helper = if ret.is_option_ok() {
                "direct_call_opt_string_err_bytes_sink"
            } else {
                "direct_call_string_err_bytes_sink"
            };
            call_args.push("::core::option::Option::Some(_nve_ok_cb)".to_owned());
            call_args.push("_nve_ok_ctx".to_owned());
            call_args.push("::core::option::Option::Some(_nve_err_cb)".to_owned());
            call_args.push("_nve_err_ctx".to_owned());
            writeln!(out, "        nve_abi::{helper}(");
            writeln!(out, "            |_nve_ok_cb, _nve_ok_ctx, _nve_err_cb, _nve_err_ctx| unsafe {{ _nve_fn({}) }},", call_args.join(", "));
            writeln!(out, "            |_nve_b| {decode_expr},");
            writeln!(out, "        )");
        } else {
            let helper = if ret.is_option_ok() {
                "direct_call_opt_bytes_sink"
            } else {
                "direct_call_bytes_sink"
            };
            call_args.push("::core::option::Option::Some(_nve_ok_cb)".to_owned());
            call_args.push("_nve_ok_ctx".to_owned());
            writeln!(out, "        nve_abi::{helper}(");
            writeln!(out, "            |_nve_ok_cb, _nve_ok_ctx| unsafe {{ _nve_fn({}) }},", call_args.join(", "));
            writeln!(out, "            |_nve_b| {decode_expr},");
            writeln!(out, "            |_nve_code| {map_st},");
            writeln!(out, "            || {codec_e},");
            writeln!(out, "        )");
        }
    } else if let Some(pod) = ret.sync_out_pod() {
        let raw_ty = raw_c_type(pod, spec);
        writeln!(out, "        let mut _nve_out = <{raw_ty} as ::core::default::Default>::default();");
        call_args.push("&mut _nve_out".to_owned());
        if ret.err == DirectErrKind::String {
            call_args.push("::core::option::Option::Some(_nve_err_cb)".to_owned());
            call_args.push("_nve_err_ctx".to_owned());
            writeln!(out, "        let mut _nve_err_msg: ::core::option::Option<::std::string::String> = ::core::option::Option::None;");
            writeln!(out, "        let _nve_st = match nve_abi::with_bytes_sink_once(|_nve_eb| {{ _nve_err_msg = ::core::option::Option::Some(::std::string::String::from_utf8_lossy(_nve_eb).into_owned()); }}, |_nve_err_cb, _nve_err_ctx| unsafe {{ _nve_fn({}) }}) {{ {RESULT}::Ok(_nve_s) => _nve_s, {RESULT}::Err(_) => return {RESULT}::Err({codec_e}) }};", call_args.join(", "));
            writeln!(out, "        if _nve_st < 0 {{ return {RESULT}::Err(_nve_err_msg.unwrap_or_else(|| nve_abi::NveModStatus::from_i32(_nve_st).or_codec_err().to_string())); }}");
        } else {
            writeln!(out, "        let _nve_st = unsafe {{ _nve_fn({}) }};", call_args.join(", "));
        }
        let decode_out = raw_decode_expr("_nve_out", pod, spec)
            .map(|e| format!("{e}.map_err(|_| {codec_e})"))
            .unwrap_or_else(|| format!("{RESULT}::Ok(_nve_out)"));
        if ret.is_option_ok() {
            writeln!(out, "        match nve_abi::direct_check_opt_status(_nve_st, |_nve_code| {map_st}, || {codec_e})? {{");
            writeln!(out, "            true => {decode_out}.map(::core::option::Option::Some),");
            writeln!(out, "            false => {RESULT}::Ok(::core::option::Option::None),");
            writeln!(out, "        }}");
        } else {
            writeln!(out, "        nve_abi::direct_check_status(_nve_st, |_nve_code| {map_st}, || {codec_e})?;");
            writeln!(out, "        {decode_out}");
        }
    } else {
        // Void ok
        if ret.err == DirectErrKind::String {
            call_args.push("::core::option::Option::Some(_nve_err_cb)".to_owned());
            call_args.push("_nve_err_ctx".to_owned());
            writeln!(out, "        let mut _nve_err_msg: ::core::option::Option<::std::string::String> = ::core::option::Option::None;");
            writeln!(out, "        let _nve_st = match nve_abi::with_bytes_sink_once(|_nve_eb| {{ _nve_err_msg = ::core::option::Option::Some(::std::string::String::from_utf8_lossy(_nve_eb).into_owned()); }}, |_nve_err_cb, _nve_err_ctx| unsafe {{ _nve_fn({}) }}) {{ {RESULT}::Ok(_nve_s) => _nve_s, {RESULT}::Err(_) => return {RESULT}::Err({codec_e}) }};", call_args.join(", "));
            writeln!(out, "        if _nve_st < 0 {{ return {RESULT}::Err(_nve_err_msg.unwrap_or_else(|| nve_abi::NveModStatus::from_i32(_nve_st).or_codec_err().to_string())); }}");
            writeln!(out, "        nve_abi::direct_check_status(_nve_st, |_nve_code| {map_st}, || {codec_e})");
        } else {
            writeln!(out, "        let _nve_st = unsafe {{ _nve_fn({}) }};", call_args.join(", "));
            writeln!(out, "        nve_abi::direct_check_status(_nve_st, |_nve_code| {map_st}, || {codec_e})");
        }
    }
    writeln!(out, "    }}");
}

fn emit_direct_client_async_method(
    out: &mut CodeWriter,
    pascal: &str,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let mname = rust_ident(&method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    let ret_ty = rust_owned_type(&method.return_type);
    write!(out, "    fn {mname}(&self");
    for p in &method.params {
        write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
    }
    writeln!(
        out,
        ", on_done: ::std::boxed::Box<dyn ::core::ops::FnOnce({ret_ty}) + ::core::marker::Send>) -> ::core::option::Option<u64> {{"
    );
    writeln!(out, "        let _nve_ops = unsafe {{ &*self.ops }};");
    writeln!(
        out,
        "        let ::core::option::Option::Some(_nve_fn) = _nve_ops.{mname} else {{ on_done({RESULT}::Err({})); return ::core::option::Option::None; }};",
        err_const_expr(&ret.err, "Unsupported")
    );

    let codec_e = err_const_expr(&ret.err, "Codec");
    let map_st = err_map_expr(&ret.err, "_nve_st");
    let decode_body = direct_ok_decode_expr(&ret.ok, &codec_e, spec);
    let helper = if ret.is_option_ok() {
        "decode_async_opt_payload"
    } else {
        "decode_async_payload"
    };
    let map_status_fn = if ret.err == DirectErrKind::String {
        "|_nve_st| nve_abi::NveModStatus::from_i32(_nve_st).or_codec_err().to_string()".to_owned()
    } else {
        format!("|_nve_st| {map_st}")
    };

    // Prepare parameter encodings
    let mut call_args = vec![
        "_nve_ops.host_ctx".to_owned(),
        "self.surface".to_owned(),
        "_nve_req_id".to_owned(),
    ];
    for (idx, p) in method.params.iter().enumerate() {
        let pn = rust_ident(&p.name);
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => call_args.push(raw_encode_expr(&pn, &p.ty, spec)),
            DirectParamKind::OptPod { suffix, inner } => {
                writeln!(out, "        let _nve_p_{idx} = match {pn} {{ ::core::option::Option::Some(_nve_v) => NveHybridOpt{suffix} {{ is_some: 1, value: {} }}, ::core::option::Option::None => <NveHybridOpt{suffix} as ::core::default::Default>::default() }};", raw_encode_expr("_nve_v", &inner, spec));
                call_args.push(format!("_nve_p_{idx}"));
            }
            DirectParamKind::Str => {
                call_args.push(format!("nve_abi::slab_ptr({pn}.as_bytes())"));
                call_args.push(format!("{pn}.len()"));
            }
            DirectParamKind::Bytes => {
                call_args.push(format!("nve_abi::slab_ptr({pn})"));
                call_args.push(format!("{pn}.len()"));
            }
            DirectParamKind::OptStr => {
                writeln!(out, "        let (_nve_is_{idx}, _nve_ptr_{idx}, _nve_len_{idx}) = match &{pn} {{ ::core::option::Option::Some(_nve_s) => (1u8, nve_abi::slab_ptr(_nve_s.as_bytes()), _nve_s.len()), ::core::option::Option::None => (0u8, ::core::ptr::null(), 0usize) }};");
                call_args.push(format!("_nve_is_{idx}"));
                call_args.push(format!("_nve_ptr_{idx}"));
                call_args.push(format!("_nve_len_{idx}"));
            }
            DirectParamKind::OptBytes => {
                writeln!(out, "        let (_nve_is_{idx}, _nve_ptr_{idx}, _nve_len_{idx}) = match &{pn} {{ ::core::option::Option::Some(_nve_b) => (1u8, nve_abi::slab_ptr(_nve_b.as_slice()), _nve_b.len()), ::core::option::Option::None => (0u8, ::core::ptr::null(), 0usize) }};");
                call_args.push(format!("_nve_is_{idx}"));
                call_args.push(format!("_nve_ptr_{idx}"));
                call_args.push(format!("_nve_len_{idx}"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "        let mut _nve_sb_{idx} = [0u8; 512];");
                writeln!(out, "        let mut _nve_wb_{idx} = nve_abi::codec::StackWriter::new(&mut _nve_sb_{idx});");
                writeln!(out, "        let _nve_enc_{idx} = (|| -> {RESULT}<(), nve_abi::codec::CodecError> {{");
                writeln!(out, "            let _nve_wr_{idx} = &mut _nve_wb_{idx};");
                emit_wire_encode_stmt(out, "            ", &format!("_nve_wr_{idx}"), &pn, &p.ty, ValAccess::Param);
                writeln!(out, "            {RESULT}::Ok(())");
                writeln!(out, "        }})();");
                writeln!(out, "        if _nve_enc_{idx}.is_err() {{ on_done({RESULT}::Err({codec_e})); return ::core::option::Option::None; }}");
                writeln!(out, "        let _nve_wp_{idx} = _nve_wb_{idx}.as_slice();");
                call_args.push(format!("nve_abi::slab_ptr(_nve_wp_{idx})"));
                call_args.push(format!("_nve_wp_{idx}.len()"));
            }
        }
    }
    call_args.push("::core::option::Option::Some(_nve_done_cb)".to_owned());
    call_args.push("_nve_done_ctx".to_owned());

    writeln!(out, "        match &self.async_route {{");
    // Env mode (reload-safe DirectAsyncSlab + LocalAsyncTable; ZERO dylib pointers leave dylib!)
    writeln!(out, "            _Nve{pascal}AsyncRoute::Env {{ env, local_async }} => {{");
    writeln!(out, "                let (::core::option::Option::Some(_nve_alloc), ::core::option::Option::Some(_nve_done_cb)) = (env.alloc_async_slot, env.async_done) else {{ on_done({RESULT}::Err({})); return ::core::option::Option::None; }};", err_const_expr(&ret.err, "Unsupported"));
    writeln!(out, "                let _nve_local_id = local_async.insert(::std::boxed::Box::new(move |_nve_st, _nve_bytes| {{");
    if ret.err == DirectErrKind::String {
        writeln!(out, "                    if _nve_st < 0 {{ on_done({RESULT}::Err(if _nve_bytes.is_empty() {{ nve_abi::NveModStatus::from_i32(_nve_st).or_codec_err().to_string() }} else {{ ::std::string::String::from_utf8_lossy(_nve_bytes).into_owned() }})); return; }}");
    }
    writeln!(out, "                    let _nve_res = nve_abi::{helper}(_nve_st, {RESULT}::Ok(_nve_bytes), |_nve_b| {decode_body}, {map_status_fn}, || {codec_e});");
    writeln!(out, "                    on_done(_nve_res);");
    writeln!(out, "                }}));");
    writeln!(out, "                let _nve_req_id = unsafe {{ _nve_alloc(env.env_ctx, self.surface, _nve_local_id, _nve_ops.cancel, _nve_ops.host_ctx) }};");
    writeln!(out, "                if _nve_req_id == 0 {{ let _ = local_async.complete(_nve_local_id, nve_abi::NveModStatus::InternalError.as_i32(), &[]); return ::core::option::Option::None; }}");
    writeln!(out, "                local_async.bind_slab_id(_nve_local_id, _nve_req_id);");
    writeln!(out, "                let _nve_done_ctx = ::core::ptr::null_mut();");
    writeln!(out, "                let _nve_rc = unsafe {{ _nve_fn({}) }};", call_args.join(", "));
    writeln!(out, "                if _nve_rc != 0 {{");
    writeln!(out, "                    let _nve_err_st = if _nve_rc < 0 {{ _nve_rc }} else {{ nve_abi::NveModStatus::Codec.as_i32() }};");
    writeln!(out, "                    if let ::core::option::Option::Some(_nve_c) = env.cancel_async_slot {{ let _ = unsafe {{ _nve_c(env.env_ctx, _nve_req_id) }}; }}");
    writeln!(out, "                    let _ = local_async.complete(_nve_local_id, _nve_err_st, &[]);");
    writeln!(out, "                    return ::core::option::Option::None;");
    writeln!(out, "                }}");
    writeln!(out, "                ::core::option::Option::Some(_nve_req_id)");
    writeln!(out, "            }}");
    // Static mode (generation-tagged integer-ID DirectStaticAsyncHub; ZERO raw pointers across FFI!)
    writeln!(out, "            _Nve{pascal}AsyncRoute::Static => {{");
    writeln!(out, "                let _nve_cb: nve_abi::StaticAsyncCallback = ::std::boxed::Box::new(move |_nve_id: u64, _nve_st: i32, _nve_payload: {RESULT}<&[u8], nve_abi::BytesSinkError>| {{");
    if ret.err == DirectErrKind::String {
        writeln!(out, "                    if _nve_st < 0 {{ let _nve_msg = match _nve_payload {{ {RESULT}::Ok(_nve_b) if !_nve_b.is_empty() => ::std::string::String::from_utf8_lossy(_nve_b).into_owned(), _ => nve_abi::NveModStatus::from_i32(_nve_st).or_codec_err().to_string() }}; on_done({RESULT}::Err(_nve_msg)); return; }}");
    }
    writeln!(out, "                    let _nve_res = nve_abi::{helper}(_nve_st, _nve_payload, |_nve_b| {decode_body}, {map_status_fn}, || {codec_e});");
    writeln!(out, "                    on_done(_nve_res);");
    writeln!(out, "                }});");
    writeln!(out, "                let _nve_req_id = match nve_abi::DirectStaticAsyncHub::global().alloc(_nve_cb) {{");
    writeln!(out, "                    {RESULT}::Ok(_id) => _id,");
    writeln!(out, "                    {RESULT}::Err(_cb) => {{ _cb(0, nve_abi::NveModStatus::InternalError.as_i32(), {RESULT}::Ok(&[])); return ::core::option::Option::None; }}");
    writeln!(out, "                }};");
    writeln!(out, "                let _nve_done_cb: nve_abi::NveAsyncBytesDone = nve_abi::direct_static_async_done;");
    writeln!(out, "                let _nve_done_ctx = ::core::ptr::null_mut();");
    writeln!(out, "                let _nve_rc = unsafe {{ _nve_fn({}) }};", call_args.join(", "));
    writeln!(out, "                if _nve_rc != 0 {{");
    writeln!(out, "                    let _nve_err_st = if _nve_rc < 0 {{ _nve_rc }} else {{ nve_abi::NveModStatus::Codec.as_i32() }};");
    writeln!(out, "                    let _ = nve_abi::DirectStaticAsyncHub::global().complete(_nve_req_id, _nve_err_st, {RESULT}::Ok(&[]));");
    writeln!(out, "                    return ::core::option::Option::None;");
    writeln!(out, "                }}");
    writeln!(out, "                ::core::option::Option::Some(_nve_req_id)");
    writeln!(out, "            }}");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
}
