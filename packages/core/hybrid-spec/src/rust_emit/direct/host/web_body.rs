//! Body of `export_<snake>_web_host!`: the `wasm-bindgen` extern block over the JS host module,
//! the thread-local host instance, struct converters, the events object, and the backend impls
//! on `Web<Pascal>Host`.

use crate::naming::to_snake_case;
use crate::schema::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::writer::CodeWriter;

use super::super::super::type_map::rust_owned_type_with_prefix;
use super::web::{async_result, event_parts, method_sig, module_structs, struct_converters, sync_return};

const I: &str = "        ";

pub(super) fn emit_body(out: &mut CodeWriter, m: &HybridModuleSpec, spec: &HybridFileSpec, pascal: &str, snake: &str) {
    let module = format!("__nv_{snake}_web_host");
    let has_async = m.methods.iter().any(|mt| mt.is_async);
    writeln!(out, "{I}#[cfg(target_arch = \"wasm32\")]");
    writeln!(out, "{I}#[allow(dead_code, clippy::all, clippy::pedantic)]");
    writeln!(out, "{I}mod {module} {{");
    writeln!(out, "{I}    use ::wasm_bindgen::prelude::*;");
    writeln!(out);
    writeln!(out, "{I}    #[wasm_bindgen(module = $module)]");
    writeln!(out, "{I}    extern \"C\" {{");
    writeln!(out, "{I}        pub type JsHost;");
    writeln!(out, "{I}        #[wasm_bindgen(js_name = create{pascal}Host)]");
    writeln!(out, "{I}        fn create(events: JsValue, status: JsValue) -> JsHost;");
    for method in &m.methods {
        let sig = method_sig(m, method, spec);
        let mut params = vec!["this: &JsHost".to_owned()];
        params.extend(sig.extern_params);
        let ret = if method.is_async {
            params.push("request_id: f64".to_owned());
            "JsValue".to_owned()
        } else {
            sync_return(method, spec).0
        };
        writeln!(out, "{I}        #[wasm_bindgen(method, structural, catch, js_name = {})]", sig.js_name);
        writeln!(out, "{I}        pub fn js_{}({}) -> ::core::result::Result<{ret}, JsValue>;", sig.rust_name, params.join(", "));
    }
    if has_async {
        writeln!(out, "{I}        #[wasm_bindgen(method, structural, catch, js_name = cancel)]");
        writeln!(out, "{I}        pub fn js_cancel(this: &JsHost, request_id: f64) -> ::core::result::Result<(), JsValue>;");
    }
    if m.surface_scoped {
        writeln!(out, "{I}        #[wasm_bindgen(method, structural, catch, js_name = onSurfaceTeardown)]");
        writeln!(out, "{I}        pub fn js_on_surface_teardown(this: &JsHost, surface: u64) -> ::core::result::Result<(), JsValue>;");
    }
    writeln!(out, "{I}    }}");
    writeln!(out);
    writeln!(out, "{I}    thread_local! {{");
    writeln!(out, "{I}        static HOST: ::core::cell::RefCell<::core::option::Option<JsHost>> = const {{ ::core::cell::RefCell::new(::core::option::Option::None) }};");
    writeln!(out, "{I}    }}");
    writeln!(out);
    writeln!(out, "{I}    /// Creates the JS host (replacing a previous one) with `events` as its event sink.");
    writeln!(out, "{I}    pub fn install(events: JsValue) {{");
    writeln!(out, "{I}        let host = create(events, ::nativeview_hybrid_web::status_object());");
    writeln!(out, "{I}        HOST.with(|c| *c.borrow_mut() = ::core::option::Option::Some(host));");
    writeln!(out, "{I}    }}");
    writeln!(out);
    writeln!(out, "{I}    /// Runs `f` on the JS host, creating it without an event sink on first use. Nested calls");
    writeln!(out, "{I}    /// (the JS host calling back into Rust) share the borrow.");
    writeln!(out, "{I}    pub fn with<R>(f: impl FnOnce(&JsHost) -> R) -> R {{");
    writeln!(out, "{I}        HOST.with(|c| {{");
    writeln!(out, "{I}            if c.borrow().is_none() {{");
    writeln!(out, "{I}                install(JsValue::UNDEFINED);");
    writeln!(out, "{I}            }}");
    writeln!(out, "{I}            let host = c.borrow();");
    writeln!(out, "{I}            f(host.as_ref().expect(\"JS host installed above\"))");
    writeln!(out, "{I}        }})");
    writeln!(out, "{I}    }}");
    for name in module_structs(m, spec) {
        let (from, to) = struct_converters(&name, spec);
        let s = to_snake_case(&name);
        writeln!(out);
        writeln!(out, "{I}    pub fn from_js_{s}(v: &JsValue) -> ::core::result::Result<$($spec)::+::{name}, nativeview_abi::NvModStatus> {{");
        writeln!(out, "{I}        ::core::result::Result::Ok($($spec)::+::{name} {{ {} }})", from.join(", "));
        writeln!(out, "{I}    }}");
        writeln!(out, "{I}    pub fn to_js_{s}(v: &$($spec)::+::{name}) -> JsValue {{");
        writeln!(out, "{I}        let o = ::nativeview_hybrid_web::marshal::object();");
        for stmt in to {
            writeln!(out, "{I}        {stmt}");
        }
        writeln!(out, "{I}        o");
        writeln!(out, "{I}    }}");
    }
    emit_events(out, m, spec, pascal);
    writeln!(out);
    emit_backend_impls(out, m, spec, pascal);
    writeln!(out, "{I}}}");
    writeln!(out, "{I}#[cfg(target_arch = \"wasm32\")]");
    writeln!(out, "{I}pub use {module}::Web{pascal}Host;");
}

fn emit_events(out: &mut CodeWriter, m: &HybridModuleSpec, spec: &HybridFileSpec, pascal: &str) {
    if m.events.is_empty() {
        return;
    }
    writeln!(out);
    writeln!(out, "{I}    /// The generated `Hybrid{pascal}Events` object a JS host emits events through.");
    writeln!(out, "{I}    #[wasm_bindgen]");
    writeln!(out, "{I}    pub struct Nv{pascal}Events {{");
    writeln!(out, "{I}        sink: nativeview_abi::NvDirectEventSink,");
    writeln!(out, "{I}    }}");
    writeln!(out, "{I}    #[wasm_bindgen]");
    writeln!(out, "{I}    impl Nv{pascal}Events {{");
    for (js_name, rust_name, params, convs, emit) in event_parts(m, spec) {
        writeln!(out, "{I}        /// Returns the `NvModStatus` of the emit (`0` when delivered).");
        writeln!(out, "{I}        #[wasm_bindgen(js_name = {js_name})]");
        writeln!(out, "{I}        pub fn {rust_name}(&self{}) -> i32 {{", params.iter().map(|p| format!(", {p}")).collect::<String>());
        let args: String = convs.iter().map(|c| format!(", {c}")).collect();
        writeln!(out, "{I}            {emit}(self.sink, nativeview_abi::SurfaceToken::NULL{args}).as_i32()");
        writeln!(out, "{I}        }}");
    }
    writeln!(out, "{I}    }}");
    writeln!(out);
    writeln!(out, "{I}    pub fn install_events(sink: nativeview_abi::NvDirectEventSink) {{");
    writeln!(out, "{I}        install(JsValue::from(Nv{pascal}Events {{ sink }}));");
    writeln!(out, "{I}    }}");
}

/// `.map_err(..).and_then(..)` chain turning the extern result into the trait's return type.
fn sync_chain(method: &HybridMethodSpec, spec: &HybridFileSpec) -> String {
    let (_, conv, err_map) = sync_return(method, spec);
    if matches!(&method.return_type, HybridType::Result { err, .. } if **err == HybridType::String) {
        format!(".map_err(|_e| {err_map}).and_then(|_r| ({conv})(_r).map_err(|_s| ::std::format!(\"{{_s:?}}\")))")
    } else {
        format!(".map_err(|_e| {err_map}).and_then({conv})")
    }
}

fn emit_backend_impls(out: &mut CodeWriter, m: &HybridModuleSpec, spec: &HybridFileSpec, pascal: &str) {
    let module = "self";
    let host = format!("Web{pascal}Host");
    let sync: Vec<&HybridMethodSpec> = m.methods.iter().filter(|mt| !mt.is_async).collect();
    let asyncs: Vec<&HybridMethodSpec> = m.methods.iter().filter(|mt| mt.is_async).collect();
    writeln!(out, "{I}    /// `{pascal}` backend over the browser JS host module (see `export_*_web_host!`).");
    writeln!(out, "{I}    #[derive(Debug, Clone, Copy, Default)]");
    writeln!(out, "{I}    pub struct {host};");
    writeln!(out);
    writeln!(out, "{I}    impl {host} {{");
    if m.events.is_empty() {
        writeln!(out, "{I}        /// Creates (or replaces) the JS host now; otherwise the first call creates it.");
        writeln!(out, "{I}        pub fn install() -> Self {{ install(JsValue::UNDEFINED); Self }}");
    } else {
        writeln!(out, "{I}        /// Creates (or replaces) the JS host with `sink` receiving its events.");
        writeln!(out, "{I}        pub fn install(sink: nativeview_abi::NvDirectEventSink) -> Self {{ install_events(sink); Self }}");
    }
    writeln!(out, "{I}    }}");
    writeln!(out);
    let surf_teardown = |out: &mut CodeWriter| {
        writeln!(out, "{I}        fn on_surface_teardown(&self, surface: nativeview_abi::SurfaceToken) {{ let _ = {module}::with(|h| h.js_on_surface_teardown(surface.to_u64())); }}");
    };
    if !sync.is_empty() {
        writeln!(out, "{I}    impl $($spec)::+::{pascal}Backend for {host} {{");
        for method in &sync {
            let sig = method_sig(m, method, spec);
            let ret = rust_owned_type_with_prefix(&method.return_type, "$($spec)::+::");
            writeln!(out, "{I}        fn {}(&self{}) -> {ret} {{", sig.rust_name, sig.trait_params.iter().map(|p| format!(", {p}")).collect::<String>());
            writeln!(out, "{I}            {module}::with(|h| h.js_{}({})){}", sig.rust_name, sig.call_args.join(", "), sync_chain(method, spec));
            writeln!(out, "{I}        }}");
        }
        if m.surface_scoped {
            surf_teardown(out);
        }
        writeln!(out, "{I}    }}");
        writeln!(out);
    }
    if asyncs.is_empty() {
        return;
    }
    writeln!(out, "{I}    impl $($spec)::+::{pascal}AsyncBackend for {host} {{");
    for method in &asyncs {
        let sig = method_sig(m, method, spec);
        let ret = rust_owned_type_with_prefix(&method.return_type, "$($spec)::+::");
        let (from, err_map) = async_result(method, spec);
        let mut args = sig.call_args.clone();
        args.push("_id as f64".to_owned());
        writeln!(
            out,
            "{I}        fn {}(&self{}, on_done: ::std::boxed::Box<dyn ::core::ops::FnOnce({ret}) + ::core::marker::Send>) -> ::core::option::Option<u64> {{",
            sig.rust_name,
            sig.trait_params.iter().map(|p| format!(", {p}")).collect::<String>()
        );
        writeln!(out, "{I}            let _id = ::nativeview_hybrid_web::next_request_id();");
        writeln!(out, "{I}            let _started = {module}::with(|h| h.js_{}({}));", sig.rust_name, args.join(", "));
        let ok_map = if matches!(&method.return_type, HybridType::Result { err, .. } if **err == HybridType::String) {
            format!("{from}.map_err(|_s| ::std::format!(\"{{_s:?}}\"))")
        } else {
            from
        };
        writeln!(
            out,
            "{I}            ::nativeview_hybrid_web::settle(_id, _started, move |_r| on_done(_r.map_err(|_e| {err_map}).and_then(|_v| {ok_map})))"
        );
        writeln!(out, "{I}        }}");
    }
    writeln!(out, "{I}        fn cancel(&self, request_id: u64) {{");
    writeln!(out, "{I}            if ::nativeview_hybrid_web::cancel(request_id) {{ let _ = {module}::with(|h| h.js_cancel(request_id as f64)); }}");
    writeln!(out, "{I}        }}");
    if m.surface_scoped && sync.is_empty() {
        surf_teardown(out);
    }
    writeln!(out, "{I}    }}");
}
