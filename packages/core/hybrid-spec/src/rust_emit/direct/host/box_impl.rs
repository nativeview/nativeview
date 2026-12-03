//! Delta 3 `pub fn box_<snake>_host_ops` emitter wrapping an in-process Rust `Arc<B>` backend
//! as an `nve_abi::OwnedHostOps<NveMod<Name>HostOps>` table via `nve_abi`'s boxed-host helpers.

use crate::naming::{rust_ident, to_pascal_case, to_snake_case};
use crate::schema::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec};
use crate::model::batch_model::DirectBatchSpec;
use crate::model::direct_model::{
    DirectReturnSpec, mod_host_ops_name, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::super::batch::transport::emit_box_host_ops_batch_fn;
use super::super::common::{
    async_send_result_expr, emit_rust_direct_param_decode, push_rust_direct_c_params,
    sync_err_delivery_expr, sync_ok_delivery_expr,
};
use super::super::super::type_map::{RESULT, raw_c_type, rust_owned_type};
use super::super::super::GENERATED_ALLOW_ATTR;

pub(crate) fn emit_box_host_ops(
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
        (true, true) => format!("{pascal}Backend + {pascal}AsyncBackend + ?Sized + 'static"),
        (true, false) => format!("{pascal}Backend + ?Sized + 'static"),
        (false, true) => format!("{pascal}AsyncBackend + ?Sized + 'static"),
        (false, false) => "::core::marker::Send + ::core::marker::Sync + ?Sized + 'static".to_owned(),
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

    for method in &m.methods {
        emit_boxed_method_trampoline(
            out,
            method,
            &pascal,
            &trait_bound,
            has_async,
            m.surface_scoped,
            spec,
        );
    }

    if m.surface_scoped {
        let td_trait = if !sync_methods.is_empty() {
            format!("{pascal}Backend")
        } else {
            format!("{pascal}AsyncBackend")
        };
        let td_run = if has_async {
            "nve_abi::run_boxed_async_teardown"
        } else {
            "nve_abi::run_boxed_sync_teardown"
        };
        writeln!(
            out,
            "    unsafe extern \"C\" fn _nve_op_on_surface_teardown<B: {trait_bound}>(_nve_host_ctx: *mut ::core::ffi::c_void, _nve_surface: nve_abi::SurfaceToken) {{ unsafe {{ {td_run}::<B>(_nve_host_ctx, _nve_surface, <B as {td_trait}>::on_surface_teardown) }}; }}"
        );
    }

    if has_async {
        writeln!(
            out,
            "    unsafe extern \"C\" fn _nve_op_cancel<B: {trait_bound}>(_nve_host_ctx: *mut ::core::ffi::c_void, _nve_surface: nve_abi::SurfaceToken, _nve_request_id: u64) {{ unsafe {{ nve_abi::run_boxed_cancel::<B>(_nve_host_ctx, _nve_request_id, <B as {pascal}AsyncBackend>::cancel) }}; }}"
        );
    }
    let batch = DirectBatchSpec::from_module(m, spec);
    if let Some(ref b) = batch {
        emit_box_host_ops_batch_fn(out, b, &trait_bound, has_async);
    }

    let (into_ctx, drop_ctx) = if has_async {
        ("nve_abi::into_boxed_async_ctx", "nve_abi::drop_boxed_async_ctx::<B>")
    } else {
        ("nve_abi::into_boxed_sync_ctx", "nve_abi::drop_boxed_arc::<B>")
    };
    let reserved_val = if m.surface_scoped {
        "nve_abi::NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED"
    } else {
        "0"
    };
    writeln!(out, "    let _nve_ctx = {into_ctx}(backend);");
    writeln!(out, "    let _nve_ops = {ops} {{");
    writeln!(out, "        abi_version: nve_abi::NVE_DIRECT_ABI_VERSION,");
    writeln!(out, "        struct_size: ::core::mem::size_of::<{ops}>() as u32,");
    writeln!(out, "        interface_id: nve_abi::InterfaceId({svc_const}.0),");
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
        writeln!(out, "        submit_batch: ::core::option::Option::Some(_nve_op_submit_batch::<B>),");
    }
    writeln!(out, "    }};");
    if m.emit_wire {
        writeln!(out, "    register_{snake}_wire_bridge();");
    }
    writeln!(
        out,
        "    unsafe {{ nve_abi::OwnedHostOps::new(_nve_ops, nve_abi::InterfaceId({svc_const}.0), {hash_const}, _nve_ctx, {drop_ctx}) }}"
    );
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_boxed_method_trampoline(
    out: &mut CodeWriter,
    method: &HybridMethodSpec,
    pascal: &str,
    trait_bound: &str,
    has_async: bool,
    surface_scoped: bool,
    spec: &HybridFileSpec,
) {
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
    if method.is_async {
        let ret_ty = rust_owned_type(&method.return_type);
        let mut dec_buf = CodeWriter::new();
        let mut args = Vec::new();
        for (idx, p) in method.params.iter().enumerate() {
            args.push(emit_rust_direct_param_decode(
                &mut dec_buf,
                "            ",
                idx,
                p,
                spec,
                &format!("return {RESULT}::Err(nve_abi::NveModStatus::InvalidArg);"),
                "",
            ));
        }
        let tuple_expr = if args.len() == 1 {
            args[0].clone()
        } else {
            format!("({})", args.join(", "))
        };
        if dec_buf.is_empty() {
            writeln!(out, "        let _nve_dec = || {RESULT}::Ok({tuple_expr});");
        } else {
            writeln!(out, "        let _nve_dec = || {{");
            out.push_str(&dec_buf.into_string());
            writeln!(out, "            {RESULT}::Ok({tuple_expr})");
            writeln!(out, "        }};");
        }
        let surf_arg = if surface_scoped { ", _nve_surface.canonicalize()" } else { "" };
        let start_closure = if args.is_empty() {
            format!("|_nve_b: &B, (), _nve_cb| <B as {pascal}AsyncBackend>::{mn}(_nve_b{surf_arg}, _nve_cb)")
        } else {
            format!(
                "|_nve_b: &B, {tuple_expr}, _nve_cb| <B as {pascal}AsyncBackend>::{mn}(_nve_b{surf_arg}, {}, _nve_cb)",
                args.join(", ")
            )
        };
        let send_expr = async_send_result_expr("_nve_sender", "_nve_res", &ret);
        writeln!(
            out,
            "        unsafe {{ nve_abi::run_boxed_async_op::<B, _, {ret_ty}>(_nve_host_ctx, _nve_request_id, _nve_on_done, _nve_done_ctx, _nve_dec, {start_closure}, |_nve_sender, _nve_res| {send_expr}, <B as {pascal}AsyncBackend>::cancel) }}"
        );
    } else {
        let run_fn = if has_async {
            "nve_abi::run_boxed_async_sync_op"
        } else {
            "nve_abi::run_boxed_sync_op"
        };
        let mut dec_buf = CodeWriter::new();
        let mut args = Vec::new();
        for (idx, p) in method.params.iter().enumerate() {
            args.push(emit_rust_direct_param_decode(
                &mut dec_buf,
                "            ",
                idx,
                p,
                spec,
                "return nve_abi::NveModStatus::InvalidArg.as_i32();",
                "",
            ));
        }
        let surf_arg = if surface_scoped { ", _nve_surface.canonicalize()" } else { "" };
        let call = if args.is_empty() {
            format!("<B as {pascal}Backend>::{mn}(_nve_backend{surf_arg})")
        } else {
            format!("<B as {pascal}Backend>::{mn}(_nve_backend{surf_arg}, {})", args.join(", "))
        };
        let ok_e = sync_ok_delivery_expr("_nve_ok", &ret.ok, spec, "");
        let err_e = sync_err_delivery_expr("_nve_err", &ret.err);
        let deliver = format!("nve_abi::deliver_sync_result({call}, |_nve_ok| {ok_e}, |_nve_err| {err_e})");
        if dec_buf.is_empty() {
            writeln!(out, "        let _nve_body = |_nve_backend: &B| {deliver};");
        } else {
            writeln!(out, "        let _nve_body = |_nve_backend: &B| -> i32 {{");
            out.push_str(&dec_buf.into_string());
            writeln!(out, "            {deliver}");
            writeln!(out, "        }};");
        }
        writeln!(out, "        unsafe {{ {run_fn}::<B>(_nve_host_ctx, _nve_body) }}");
    }
    writeln!(out, "    }}");
}
