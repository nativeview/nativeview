//! Delta 3 `pub fn box_<snake>_host_ops` emitter wrapping an in-process Rust `Arc<B>` backend
//! as an `nve_abi::OwnedHostOps<NveMod<Name>HostOps>` table for reload-safe `cdylib` bridging.

use crate::naming::{rust_ident, to_pascal_case, to_snake_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectReturnSpec, mod_host_ops_name, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::direct_batch_transport::emit_box_host_ops_batch_fn;
use super::direct_common::{
    emit_async_send_result, emit_rust_direct_param_decode, emit_sync_err_delivery,
    emit_sync_ok_delivery, push_rust_direct_c_params,
};
use super::type_map::{RESULT, raw_c_type, rust_owned_type};
use super::GENERATED_ALLOW_ATTR;

pub(super) fn emit_box_host_ops(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    sync_methods: &[&HybridMethodSpec],
    async_methods: &[&HybridMethodSpec],
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    let ops = mod_host_ops_name(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);
    let has_async = !async_methods.is_empty();
    let trait_bound = match (!sync_methods.is_empty(), has_async) {
        (true, true) => format!("{pascal}Backend + {pascal}AsyncBackend + 'static"),
        (true, false) => format!("{pascal}Backend + 'static"),
        (false, true) => format!("{pascal}AsyncBackend + 'static"),
        (false, false) => "::core::marker::Send + ::core::marker::Sync + 'static".to_owned(),
    };

    writeln!(
        out,
        "/// Wraps an in-process Rust `Arc<B>` backend as a C-ABI `{ops}` table (Delta 3: lets Rust"
    );
    writeln!(
        out,
        "/// hosts bridge services to hot-reloaded `cdylib` apps without crossing `ServiceSlots`)."
    );
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(
        out,
        "pub fn box_{snake}_host_ops<B: {trait_bound}>(backend: ::std::sync::Arc<B>) -> nve_abi::OwnedHostOps<{ops}> {{"
    );
    let boxed_ctx_ty = if has_async {
        "::std::sync::Arc<_NveBoxedHost<B>>"
    } else {
        "::std::sync::Arc<B>"
    };
    if has_async {
        writeln!(out, "    enum _NveAsyncSlotState {{");
        writeln!(out, "        Pending,");
        writeln!(out, "        Active(u64),");
        writeln!(out, "        Cancelled,");
        writeln!(out, "    }}");
        writeln!(out, "    struct _NveBoxedHost<B> {{");
        writeln!(out, "        backend: ::std::sync::Arc<B>,");
        writeln!(out, "        active_ids: ::std::sync::Mutex<::std::collections::HashMap<u64, _NveAsyncSlotState>>,");
        writeln!(out, "    }}");
        writeln!(out, "    struct _NveActiveIdGuard<H> {{");
        writeln!(out, "        holder: ::std::sync::Arc<_NveBoxedHost<H>>,");
        writeln!(out, "        finished: ::std::sync::Arc<::core::sync::atomic::AtomicBool>,");
        writeln!(out, "        req_id: u64,");
        writeln!(out, "    }}");
        writeln!(out, "    impl<H> ::core::ops::Drop for _NveActiveIdGuard<H> {{");
        writeln!(out, "        fn drop(&mut self) {{");
        writeln!(out, "            let mut _nve_m = self.holder.active_ids.lock().unwrap_or_else(|e| e.into_inner());");
        writeln!(out, "            self.finished.store(true, ::core::sync::atomic::Ordering::Release);");
        writeln!(out, "            _nve_m.remove(&self.req_id);");
        writeln!(out, "        }}");
        writeln!(out, "    }}");
    }
    writeln!(
        out,
        "    unsafe fn _nve_drop_ctx<B: {trait_bound}>(ctx: *mut ::core::ffi::c_void) {{"
    );
    writeln!(
        out,
        "        ::core::mem::drop(unsafe {{ ::std::boxed::Box::from_raw(ctx.cast::<{boxed_ctx_ty}>()) }});"
    );
    writeln!(out, "    }}");

    for method in &m.methods {
        let mn = rust_ident(&method.name);
        let ret = DirectReturnSpec::classify(method, spec);
        let mut params = vec![
            "_nve_host_ctx: *mut ::core::ffi::c_void".to_owned(),
            "_nve_surface: nve_abi::SurfaceToken".to_owned(),
        ];
        if method.is_async {
            params.push("_nve_request_id: u64".to_owned());
        }
        for p in &method.params {
            push_rust_direct_c_params(&mut params, &p.name, &p.ty, spec, "");
        }
        if method.is_async {
            params.push("_nve_on_done: ::core::option::Option<nve_abi::NveAsyncBytesDone>".to_owned());
            params.push("_nve_done_ctx: *mut ::core::ffi::c_void".to_owned());
        } else {
            if let Some(pod) = ret.sync_out_pod() {
                params.push(format!("_nve_out_ok: *mut {}", raw_c_type(pod, spec)));
            }
            if ret.uses_sync_ok_sink() {
                params.push("_nve_on_ok: ::core::option::Option<nve_abi::NveBytesSink>".to_owned());
                params.push("_nve_ok_ctx: *mut ::core::ffi::c_void".to_owned());
            }
            if ret.uses_sync_err_sink() {
                params.push("_nve_on_err: ::core::option::Option<nve_abi::NveBytesSink>".to_owned());
                params.push("_nve_err_ctx: *mut ::core::ffi::c_void".to_owned());
            }
        }
        writeln!(
            out,
            "    unsafe extern \"C\" fn _nve_op_{mn}<B: {trait_bound}>({}) -> i32 {{",
            params.join(", ")
        );
        writeln!(
            out,
            "        if _nve_host_ctx.is_null() {{ return nve_abi::NveModStatus::NullHandle.as_i32(); }}"
        );
        writeln!(
            out,
            "        let _nve_caught = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{"
        );
        if has_async {
            writeln!(
                out,
                "            let _nve_holder = ::std::sync::Arc::clone(unsafe {{ &*_nve_host_ctx.cast::<::std::sync::Arc<_NveBoxedHost<B>>>() }});"
            );
            writeln!(out, "            let _nve_backend = &_nve_holder.backend;");
        } else {
            writeln!(
                out,
                "            let _nve_backend = ::std::sync::Arc::clone(unsafe {{ &*_nve_host_ctx.cast::<::std::sync::Arc<B>>() }});"
            );
        }
        let mut args = Vec::new();
        if m.surface_scoped {
            args.push("_nve_surface.canonicalize()".to_owned());
        }
        for (idx, p) in method.params.iter().enumerate() {
            let a = emit_rust_direct_param_decode(
                out,
                "            ",
                idx,
                p,
                spec,
                "return nve_abi::NveModStatus::InvalidArg.as_i32();",
                "",
            );
            args.push(a);
        }
        if method.is_async {
            writeln!(out, "            let ::core::option::Option::Some(_nve_done_fn) = _nve_on_done else {{ return nve_abi::NveModStatus::InvalidArg.as_i32(); }};");
            writeln!(out, "            let (mut _nve_sender, _nve_scope) = nve_abi::DirectAsyncSender::new(_nve_done_fn, _nve_done_ctx, _nve_request_id);");
            writeln!(out, "            let _nve_finished = ::std::sync::Arc::new(::core::sync::atomic::AtomicBool::new(false));");
            writeln!(out, "            let _nve_id_guard = _NveActiveIdGuard {{ holder: ::std::sync::Arc::clone(&_nve_holder), finished: ::std::sync::Arc::clone(&_nve_finished), req_id: _nve_request_id }};");
            let ret_ty = rust_owned_type(&method.return_type);
            writeln!(out, "            let _nve_cb = ::std::boxed::Box::new(move |_nve_res: {ret_ty}| {{");
            writeln!(out, "                ::core::mem::drop(_nve_id_guard);");
            emit_async_send_result(out, "                ", "_nve_sender", "_nve_res", &ret);
            writeln!(out, "            }});");
            args.push("_nve_cb".to_owned());
            writeln!(out, "            _nve_holder.active_ids.lock().unwrap_or_else(|e| e.into_inner()).insert(_nve_request_id, _NveAsyncSlotState::Pending);");
            writeln!(out, "            let _nve_call = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{");
            writeln!(
                out,
                "                let _nve_bid_opt = <B as {pascal}AsyncBackend>::{mn}(_nve_backend.as_ref(), {});",
                args.join(", ")
            );
            writeln!(out, "                let _nve_cancel_now: ::core::option::Option<u64> = {{");
            writeln!(out, "                    let mut _nve_m = _nve_holder.active_ids.lock().unwrap_or_else(|e| e.into_inner());");
            writeln!(out, "                    match _nve_bid_opt {{");
            writeln!(out, "                        ::core::option::Option::Some(_nve_bid) if !_nve_finished.load(::core::sync::atomic::Ordering::Acquire) => {{");
            writeln!(out, "                            match _nve_m.get_mut(&_nve_request_id) {{");
            writeln!(out, "                                ::core::option::Option::Some(_nve_slot @ _NveAsyncSlotState::Pending) => {{ *_nve_slot = _NveAsyncSlotState::Active(_nve_bid); ::core::option::Option::None }}");
            writeln!(out, "                                ::core::option::Option::Some(_NveAsyncSlotState::Cancelled) => {{ _nve_m.remove(&_nve_request_id); ::core::option::Option::Some(_nve_bid) }}");
            writeln!(out, "                                _ => {{ _nve_m.remove(&_nve_request_id); ::core::option::Option::None }}");
            writeln!(out, "                            }}");
            writeln!(out, "                        }}");
            writeln!(out, "                        _ => {{ _nve_m.remove(&_nve_request_id); ::core::option::Option::None }}");
            writeln!(out, "                    }}");
            writeln!(out, "                }};");
            writeln!(out, "                if let ::core::option::Option::Some(_nve_bid) = _nve_cancel_now {{");
            writeln!(out, "                    <B as {pascal}AsyncBackend>::cancel(_nve_backend.as_ref(), _nve_bid);");
            writeln!(out, "                }}");
            writeln!(out, "                nve_abi::NveModStatus::Ok.as_i32()");
            writeln!(out, "            }}));");
            writeln!(out, "            if _nve_call.is_err() {{ _nve_holder.active_ids.lock().unwrap_or_else(|e| e.into_inner()).remove(&_nve_request_id); }}");
            writeln!(out, "            _nve_scope.finish(_nve_call)");
        } else {
            let call = if args.is_empty() {
                format!("<B as {pascal}Backend>::{mn}(_nve_backend.as_ref())")
            } else {
                format!(
                    "<B as {pascal}Backend>::{mn}(_nve_backend.as_ref(), {})",
                    args.join(", ")
                )
            };
            writeln!(out, "            match {call} {{");
            writeln!(out, "                {RESULT}::Ok(_nve_ok) => {{");
            emit_sync_ok_delivery(out, "                    ", "_nve_ok", &ret.ok, spec, "");
            writeln!(out, "                }}");
            writeln!(out, "                {RESULT}::Err(_nve_err) => {{");
            emit_sync_err_delivery(out, "                    ", "_nve_err", &ret.err);
            writeln!(out, "                }}");
            writeln!(out, "            }}");
        }
        writeln!(out, "        }}));");
        writeln!(
            out,
            "        _nve_caught.unwrap_or(nve_abi::NveModStatus::InternalError.as_i32())"
        );
        writeln!(out, "    }}");
    }

    if m.surface_scoped {
        let td_trait = if !sync_methods.is_empty() {
            format!("{pascal}Backend")
        } else {
            format!("{pascal}AsyncBackend")
        };
        writeln!(
            out,
            "    unsafe extern \"C\" fn _nve_op_on_surface_teardown<B: {trait_bound}>(_nve_host_ctx: *mut ::core::ffi::c_void, _nve_surface: nve_abi::SurfaceToken) {{"
        );
        writeln!(out, "        if _nve_host_ctx.is_null() {{ return; }}");
        writeln!(out, "        let _ = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{");
        if has_async {
            writeln!(
                out,
                "            let _nve_holder = ::std::sync::Arc::clone(unsafe {{ &*_nve_host_ctx.cast::<::std::sync::Arc<_NveBoxedHost<B>>>() }});"
            );
            writeln!(
                out,
                "            <B as {td_trait}>::on_surface_teardown(_nve_holder.backend.as_ref(), _nve_surface.canonicalize());"
            );
        } else {
            writeln!(
                out,
                "            let _nve_backend = ::std::sync::Arc::clone(unsafe {{ &*_nve_host_ctx.cast::<::std::sync::Arc<B>>() }});"
            );
            writeln!(
                out,
                "            <B as {td_trait}>::on_surface_teardown(_nve_backend.as_ref(), _nve_surface.canonicalize());"
            );
        }
        writeln!(out, "        }}));");
        writeln!(out, "    }}");
    }

    if has_async {
        writeln!(out, "    unsafe extern \"C\" fn _nve_op_cancel<B: {trait_bound}>(_nve_host_ctx: *mut ::core::ffi::c_void, _nve_surface: nve_abi::SurfaceToken, _nve_request_id: u64) {{");
        writeln!(out, "        if _nve_host_ctx.is_null() {{ return; }}");
        writeln!(out, "        let _ = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{");
        writeln!(out, "            let _nve_holder = ::std::sync::Arc::clone(unsafe {{ &*_nve_host_ctx.cast::<::std::sync::Arc<_NveBoxedHost<B>>>() }});");
        writeln!(out, "            let _nve_bid_opt: ::core::option::Option<u64> = {{");
        writeln!(out, "                let mut _nve_m = _nve_holder.active_ids.lock().unwrap_or_else(|e| e.into_inner());");
        writeln!(out, "                match _nve_m.get_mut(&_nve_request_id) {{");
        writeln!(out, "                    ::core::option::Option::Some(_nve_slot @ _NveAsyncSlotState::Pending) => {{ *_nve_slot = _NveAsyncSlotState::Cancelled; ::core::option::Option::None }}");
        writeln!(out, "                    ::core::option::Option::Some(_NveAsyncSlotState::Active(_nve_bid)) => {{ let _nve_id = *_nve_bid; _nve_m.remove(&_nve_request_id); ::core::option::Option::Some(_nve_id) }}");
        writeln!(out, "                    _ => ::core::option::Option::None,");
        writeln!(out, "                }}");
        writeln!(out, "            }};");
        writeln!(out, "            if let ::core::option::Option::Some(_nve_bid) = _nve_bid_opt {{");
        writeln!(out, "                <B as {pascal}AsyncBackend>::cancel(_nve_holder.backend.as_ref(), _nve_bid);");
        writeln!(out, "            }}");
        writeln!(out, "        }}));");
        writeln!(out, "    }}");
    }
    let batch = DirectBatchSpec::from_module(m, spec);
    if let Some(ref b) = batch {
        emit_box_host_ops_batch_fn(out, b, &trait_bound, has_async);
    }

    if has_async {
        writeln!(
            out,
            "    let _nve_boxed = ::std::sync::Arc::new(_NveBoxedHost {{ backend, active_ids: ::std::sync::Mutex::new(::std::collections::HashMap::new()) }});"
        );
        writeln!(
            out,
            "    let _nve_ctx = ::std::boxed::Box::into_raw(::std::boxed::Box::new(_nve_boxed)).cast::<::core::ffi::c_void>();"
        );
    } else {
        writeln!(
            out,
            "    let _nve_ctx = ::std::boxed::Box::into_raw(::std::boxed::Box::new(backend)).cast::<::core::ffi::c_void>();"
        );
    }
    writeln!(out, "    let _nve_ops = {ops} {{");
    writeln!(out, "        abi_version: nve_abi::NVE_DIRECT_ABI_VERSION,");
    writeln!(out, "        struct_size: ::core::mem::size_of::<{ops}>() as u32,");
    writeln!(out, "        interface_id: nve_abi::InterfaceId({svc_const}.0),");
    let reserved_val = if m.surface_scoped {
        "nve_abi::NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED"
    } else {
        "0"
    };
    writeln!(out, "        reserved: {reserved_val},");
    writeln!(out, "        schema_hash: {hash_const},");
    writeln!(out, "        host_ctx: _nve_ctx,");
    if m.surface_scoped {
        writeln!(
            out,
            "        on_surface_teardown: ::core::option::Option::Some(_nve_op_on_surface_teardown::<B>),"
        );
    }
    for method in &m.methods {
        let mn = rust_ident(&method.name);
        writeln!(out, "        {mn}: ::core::option::Option::Some(_nve_op_{mn}::<B>),");
    }
    if has_async {
        writeln!(out, "        cancel: ::core::option::Option::Some(_nve_op_cancel::<B>),");
    }
    if batch.is_some() {
        writeln!(
            out,
            "        submit_batch: ::core::option::Option::Some(_nve_op_submit_batch::<B>),"
        );
    }
    writeln!(out, "    }};");
    if m.emit_wire {
        writeln!(out, "    register_{snake}_wire_bridge();");
    }
    writeln!(
        out,
        "    unsafe {{ nve_abi::OwnedHostOps::new(_nve_ops, nve_abi::InterfaceId({svc_const}.0), {hash_const}, _nve_ctx, _nve_drop_ctx::<B>) }}"
    );
    writeln!(out, "}}");
    writeln!(out);
}
