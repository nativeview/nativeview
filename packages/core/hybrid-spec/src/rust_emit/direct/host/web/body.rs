//! Body of `export_<snake>_web_host!`: the `wasm-bindgen` extern block over the JS host module,
//! the thread-local host instance, struct converters, the events object, and the backend impls
//! on `Web<Pascal>Host`. `wasm-bindgen` and `nativeview-abi` are reached through
//! `nativeview_hybrid_web`, so a web crate needs no direct dependency on either.

use crate::schema::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::writer::CodeWriter;

use crate::naming::{rust_ident, to_snake_case};
use crate::rust_emit::type_map::rust_owned_type_with_prefix;

use super::{EventParts, contract_parts, event_parts, method_sig, module_structs, result_conv};

const I: &str = "        ";
/// The `wasm-bindgen` attribute prefix pointing the macro at the re-exported crate.
const WB: &str = "#[wasm_bindgen(wasm_bindgen = ::nativeview_hybrid_web::wasm_bindgen";

pub(super) fn emit_body(out: &mut CodeWriter, m: &HybridModuleSpec, spec: &HybridFileSpec, pascal: &str, snake: &str) {
    let module = format!("__nv_{snake}_web_host");
    let has_async = m.methods.iter().any(|mt| mt.is_async);
    writeln!(out, "{I}#[cfg(target_arch = \"wasm32\")]");
    writeln!(out, "{I}#[allow(dead_code, clippy::all, clippy::pedantic)]");
    writeln!(out, "{I}mod {module} {{");
    writeln!(out, "{I}    use ::nativeview_hybrid_web::{{nativeview_abi, wasm_bindgen}};");
    writeln!(out, "{I}    use ::nativeview_hybrid_web::wasm_bindgen::prelude::*;");
    writeln!(out);
    writeln!(out, "{I}    {WB}, module = $module, slice = copy)]");
    writeln!(out, "{I}    extern \"C\" {{");
    writeln!(out, "{I}        pub type JsHost;");
    writeln!(out, "{I}        #[wasm_bindgen(catch, js_name = create{pascal}Host)]");
    let config_param = if m.web_config.is_some() { ", config: JsValue" } else { "" };
    writeln!(out, "{I}        fn create(events: JsValue, rt: JsValue{config_param}) -> ::core::result::Result<JsHost, JsValue>;");
    for method in &m.methods {
        let sig = method_sig(m, method, spec);
        let mut params = vec!["this: &JsHost".to_owned()];
        params.extend(sig.extern_params);
        if method.is_async {
            params.push("request_id: f64".to_owned());
        }
        writeln!(out, "{I}        #[wasm_bindgen(method, structural, catch, js_name = {})]", sig.js_name);
        writeln!(out, "{I}        pub fn js_{}({}) -> ::core::result::Result<JsValue, JsValue>;", sig.rust_name, params.join(", "));
    }
    writeln!(out, "{I}        #[wasm_bindgen(method, structural, catch, js_name = dispose)]");
    writeln!(out, "{I}        pub fn js_dispose(this: &JsHost) -> ::core::result::Result<(), JsValue>;");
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
    emit_host_slot(out, m, pascal);
    for name in module_structs(m, spec) {
        super::structs::emit_struct_converters(out, &name, spec);
    }
    emit_events(out, m, spec, pascal);
    writeln!(out);
    emit_backend_impls(out, m, spec, pascal);
    writeln!(out, "{I}}}");
    writeln!(out, "{I}#[cfg(target_arch = \"wasm32\")]");
    writeln!(out, "{I}pub use {module}::Web{pascal}Host;");
}

/// The thread-local host, `install` (status on a throwing factory, re-entrant install, or an
/// install during a call; the replaced host is disposed) and `with` (lazy install, no panics).
fn emit_host_slot(out: &mut CodeWriter, m: &HybridModuleSpec, pascal: &str) {
    let events = if m.events.is_empty() { "JsValue::UNDEFINED".to_owned() } else { format!("JsValue::from(Nv{pascal}Events {{}})") };
    let config_arg = match &m.web_config {
        Some(cfg) => format!(", to_js_{}(&($($config)?))", to_snake_case(cfg)),
        None => String::new(),
    };
    writeln!(out, "{I}    /// The events object handed to the factory (`undefined` without events).");
    writeln!(out, "{I}    fn events() -> JsValue {{ {events} }}");
    writeln!(out);
    writeln!(out, "{I}    thread_local! {{");
    writeln!(out, "{I}        static HOST: ::core::cell::RefCell<::core::option::Option<JsHost>> = const {{ ::core::cell::RefCell::new(::core::option::Option::None) }};");
    writeln!(out, "{I}        static INSTALLING: ::core::cell::Cell<bool> = const {{ ::core::cell::Cell::new(false) }};");
    writeln!(out, "{I}    }}");
    writeln!(out);
    writeln!(out, "{I}    /// Creates the JS host with `events` as its event sink. A factory that throws, an install");
    writeln!(out, "{I}    /// from inside the factory, or an install while a host call runs fail with a status; a");
    writeln!(out, "{I}    /// replaced host gets its optional `dispose()`.");
    writeln!(out, "{I}    pub fn install() -> ::core::result::Result<(), nativeview_abi::NvModStatus> {{");
    writeln!(out, "{I}        // Extra host modules `host.js` imports (`files = [..]`): calling each one's exported");
    writeln!(out, "{I}        // `nvHostModule()` marker keeps it in `pkg/snippets`, beside `host.js`.");
    writeln!(out, "{I}        $( {{");
    writeln!(out, "{I}            {WB}, module = $file)]");
    writeln!(out, "{I}            extern \"C\" {{ #[wasm_bindgen(js_name = nvHostModule)] fn marker(); }}");
    writeln!(out, "{I}            marker();");
    writeln!(out, "{I}        }} )*");
    writeln!(out, "{I}        if INSTALLING.with(|f| f.replace(true)) {{ return ::core::result::Result::Err(nativeview_abi::NvModStatus::InternalError); }}");
    writeln!(out, "{I}        let created = create(events(), ::nativeview_hybrid_web::host_runtime(){config_arg});");
    writeln!(out, "{I}        INSTALLING.with(|f| f.set(false));");
    writeln!(out, "{I}        let host = created.map_err(|_e| ::nativeview_hybrid_web::status_of(&_e))?;");
    writeln!(out, "{I}        let kept: JsHost = wasm_bindgen::JsCast::unchecked_into(::core::clone::Clone::clone(&*host));");
    writeln!(out, "{I}        let swapped = HOST.with(|c| c.try_borrow_mut().map(|mut slot| slot.replace(kept)));");
    writeln!(out, "{I}        match swapped {{");
    writeln!(out, "{I}            ::core::result::Result::Ok(old) => {{ if let ::core::option::Option::Some(old) = old {{ let _ = old.js_dispose(); }} ::core::result::Result::Ok(()) }}");
    writeln!(out, "{I}            ::core::result::Result::Err(_) => {{ let _ = host.js_dispose(); ::core::result::Result::Err(nativeview_abi::NvModStatus::InternalError) }}");
    writeln!(out, "{I}        }}");
    writeln!(out, "{I}    }}");
    writeln!(out);
    writeln!(out, "{I}    /// Runs `f` on the JS host, creating it on first use.");
    writeln!(out, "{I}    /// Nested calls (the JS host calling back into Rust) share the borrow.");
    writeln!(out, "{I}    pub fn with<R>(f: impl FnOnce(&JsHost) -> R) -> ::core::result::Result<R, nativeview_abi::NvModStatus> {{");
    writeln!(out, "{I}        if HOST.with(|c| c.try_borrow().map_or(false, |h| h.is_none())) {{ install()?; }}");
    writeln!(out, "{I}        HOST.with(|c| {{");
    writeln!(out, "{I}            let host = c.try_borrow().map_err(|_| nativeview_abi::NvModStatus::InternalError)?;");
    writeln!(out, "{I}            host.as_ref().map(f).ok_or(nativeview_abi::NvModStatus::InternalError)");
    writeln!(out, "{I}        }})");
    writeln!(out, "{I}    }}");
}

fn emit_events(out: &mut CodeWriter, m: &HybridModuleSpec, spec: &HybridFileSpec, pascal: &str) {
    if m.events.is_empty() {
        return;
    }
    let (surface_param, target) = if m.surface_scoped {
        (", surface: JsValue", "nativeview_abi::SurfaceToken::from_u64(surface)")
    } else {
        ("", "nativeview_abi::SurfaceToken::NULL")
    };
    writeln!(out);
    writeln!(out, "{I}    /// Every live `Web{pascal}Host::subscribe` sink (fan-out; surface events reach their surface).");
    writeln!(out, "{I}    static SINKS: ::nativeview_hybrid_web::EventSinks = ::nativeview_hybrid_web::EventSinks::new();");
    writeln!(out);
    writeln!(out, "{I}    /// The generated `Hybrid{pascal}Events` object a JS host emits events through (holds no sink).");
    // `private`: an internal class, so two crates expanding this macro never export it twice.
    writeln!(out, "{I}    {WB}, private)]");
    writeln!(out, "{I}    pub struct Nv{pascal}Events {{}}");
    writeln!(out, "{I}    {WB}, private)]");
    writeln!(out, "{I}    impl Nv{pascal}Events {{");
    for EventParts { js_name, rust_name, params, convs, emit } in event_parts(m, spec) {
        writeln!(out, "{I}        /// Returns the `NvModStatus` of the emit (`0` when delivered).");
        writeln!(out, "{I}        #[wasm_bindgen(js_name = {js_name})]");
        writeln!(out, "{I}        pub fn {rust_name}(&self{surface_param}{}) -> i32 {{", params.iter().map(|p| format!(", {p}")).collect::<String>());
        if m.surface_scoped {
            writeln!(out, "{I}            let surface = match ::nativeview_hybrid_web::marshal::number_from_js::<u64>(&surface) {{ ::core::result::Result::Ok(_s) => _s, ::core::result::Result::Err(_s) => return _s.as_i32() }};");
        }
        let args: String = convs.iter().map(|c| format!(", {c}")).collect();
        writeln!(out, "{I}            {emit}(SINKS.sink(), {target}{args}).as_i32()");
        writeln!(out, "{I}        }}");
    }
    writeln!(out, "{I}    }}");
}

/// Maps the generated `NvModStatus` `_s` / thrown JS value `_e` / conversion status into the
/// method's error type (`String` errors carry the status name or the thrown message).
fn is_string_err(method: &HybridMethodSpec) -> bool {
    matches!(&method.return_type, HybridType::Result { err, .. } if **err == HybridType::String)
}

fn emit_backend_impls(out: &mut CodeWriter, m: &HybridModuleSpec, spec: &HybridFileSpec, pascal: &str) {
    let host = format!("Web{pascal}Host");
    let sync: Vec<&HybridMethodSpec> = m.methods.iter().filter(|mt| !mt.is_async).collect();
    let asyncs: Vec<&HybridMethodSpec> = m.methods.iter().filter(|mt| mt.is_async).collect();
    writeln!(out, "{I}    /// `{pascal}` backend over the browser JS host module (see `export_*_web_host!`).");
    writeln!(out, "{I}    #[derive(Debug, Clone, Copy, Default)]");
    writeln!(out, "{I}    pub struct {host};");
    writeln!(out);
    writeln!(out, "{I}    impl {host} {{");
    writeln!(out, "{I}        /// Creates (or replaces) the JS host now: modules whose host listens to the page from the");
    writeln!(out, "{I}        /// start (DOM listeners, watchers) must be installed eagerly; otherwise the first use creates it.");
    writeln!(out, "{I}        pub fn install() -> ::core::result::Result<Self, nativeview_abi::NvModStatus> {{ install().map(|()| Self) }}");
    writeln!(out, "{I}        /// The page's JS host, created now if it does not exist yet (never replaces one): what");
    writeln!(out, "{I}        /// per-surface host services call, so surfaces share one host and one set of listeners.");
    writeln!(out, "{I}        pub fn ensure() -> ::core::result::Result<Self, nativeview_abi::NvModStatus> {{ with(|_| ()).map(|()| Self) }}");
    if !m.events.is_empty() {
        writeln!(out, "{I}        /// Delivers the host's events to `sink` until the subscription drops: events targeting");
        writeln!(out, "{I}        /// `surface` (and untargeted ones), or every event for `SurfaceToken::NULL`.");
        writeln!(out, "{I}        pub fn subscribe(sink: nativeview_abi::NvDirectEventSink, surface: nativeview_abi::SurfaceToken) -> ::core::result::Result<::nativeview_hybrid_web::EventSubscription, nativeview_abi::NvModStatus> {{");
        writeln!(out, "{I}            with(|_| ())?;");
        writeln!(out, "{I}            ::core::result::Result::Ok(SINKS.subscribe(sink, surface))");
        writeln!(out, "{I}        }}");
    }
    writeln!(out, "{I}    }}");
    writeln!(out);
    let svc = crate::model::direct_model::mod_service_id_const(&m.name);
    let surf_teardown = |out: &mut CodeWriter| {
        writeln!(out, "{I}        fn on_surface_teardown(&self, surface: nativeview_abi::SurfaceToken) {{");
        writeln!(out, "{I}            ::nativeview_hybrid_web::cancel_owner(($($spec)::+::{svc}.0, surface.to_u64()));");
        writeln!(out, "{I}            let _ = with(|h| h.js_on_surface_teardown(surface.to_u64()));");
        writeln!(out, "{I}        }}");
    };
    if !sync.is_empty() {
        writeln!(out, "{I}    impl $($spec)::+::{pascal}Backend for {host} {{");
        for method in &sync {
            let sig = method_sig(m, method, spec);
            let ret = rust_owned_type_with_prefix(&method.return_type, "$($spec)::+::");
            let (conv, err_map) = result_conv(method, spec);
            let status_err = if is_string_err(method) { "::std::format!(\"{_s:?}\")" } else { "_s" };
            writeln!(out, "{I}        fn {}(&self{}) -> {ret} {{", sig.rust_name, sig.trait_params.iter().map(|p| format!(", {p}")).collect::<String>());
            emit_contract_call(out, m, method, &format!("return ::core::result::Result::Err({status_err})"));
            writeln!(out, "{I}            match with(|h| h.js_{}({})) {{", sig.rust_name, sig.call_args.join(", "));
            writeln!(out, "{I}                ::core::result::Result::Err(_s) => ::core::result::Result::Err({status_err}),");
            writeln!(out, "{I}                ::core::result::Result::Ok(::core::result::Result::Err(_e)) => ::core::result::Result::Err({err_map}),");
            writeln!(out, "{I}                ::core::result::Result::Ok(::core::result::Result::Ok(_v)) => ({conv}).map_err(|_s| {status_err}),");
            writeln!(out, "{I}            }}");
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
    let owner = if m.surface_scoped {
        format!("($($spec)::+::{svc}.0, surface.to_u64())")
    } else {
        format!("($($spec)::+::{svc}.0, 0)")
    };
    writeln!(out, "{I}    impl $($spec)::+::{pascal}AsyncBackend for {host} {{");
    for method in &asyncs {
        let sig = method_sig(m, method, spec);
        let ret = rust_owned_type_with_prefix(&method.return_type, "$($spec)::+::");
        let (conv, err_map) = result_conv(method, spec);
        let status_err = if is_string_err(method) { "::std::format!(\"{_s:?}\")" } else { "_s" };
        let mut args = sig.call_args.clone();
        args.push("_id as f64".to_owned());
        writeln!(
            out,
            "{I}        fn {}(&self{}, on_done: ::std::boxed::Box<dyn ::core::ops::FnOnce({ret}) + ::core::marker::Send>) -> ::core::option::Option<u64> {{",
            sig.rust_name,
            sig.trait_params.iter().map(|p| format!(", {p}")).collect::<String>()
        );
        emit_contract_call(out, m, method, &format!("{{ on_done(::core::result::Result::Err({status_err})); return ::core::option::Option::None; }}"));
        writeln!(out, "{I}            let _id = ::nativeview_hybrid_web::next_request_id();");
        writeln!(out, "{I}            let _started = match with(|h| h.js_{}({})) {{", sig.rust_name, args.join(", "));
        writeln!(out, "{I}                ::core::result::Result::Ok(_r) => _r,");
        writeln!(out, "{I}                ::core::result::Result::Err(_s) => {{ on_done(::core::result::Result::Err({status_err})); return ::core::option::Option::None; }}");
        writeln!(out, "{I}            }};");
        writeln!(
            out,
            "{I}            ::nativeview_hybrid_web::settle(_id, {owner}, _started, move |_r| on_done(match _r {{ ::core::result::Result::Err(_e) => ::core::result::Result::Err({err_map}), ::core::result::Result::Ok(_v) => ({conv}).map_err(|_s| {status_err}) }}))"
        );
        writeln!(out, "{I}        }}");
    }
    writeln!(out, "{I}        fn cancel(&self, request_id: u64) {{");
    writeln!(out, "{I}            if ::nativeview_hybrid_web::cancel($($spec)::+::{svc}.0, request_id) {{ let _ = with(|h| h.js_cancel(request_id as f64)); }}");
    writeln!(out, "{I}        }}");
    if m.surface_scoped && sync.is_empty() {
        surf_teardown(out);
    }
    writeln!(out, "{I}    }}");
}

/// `let (args..,) = <$contract as XWebContract>::pre_<m>([surface,] args..)?` (`on_err` with `_s`).
fn emit_contract_call(out: &mut CodeWriter, m: &HybridModuleSpec, method: &HybridMethodSpec, on_err: &str) {
    if method.params.is_empty() {
        return;
    }
    let (_, _, names) = contract_parts(m, method);
    let pascal = crate::naming::to_pascal_case(&m.name);
    let mut args = names.clone();
    if m.surface_scoped {
        args.insert(0, "surface".to_owned());
    }
    writeln!(
        out,
        "{I}            let ({},) = match <$contract as $($spec)::+::{pascal}WebContract>::pre_{}({}) {{ ::core::result::Result::Ok(_a) => _a, ::core::result::Result::Err(_s) => {on_err} }};",
        names.join(", "),
        rust_ident(&method.name),
        args.join(", ")
    );
}
