//! `export_<snake>_web_host!("/web/js/<cap>_host.js")` emitter (ADR-018): binds an `impl = "host"`
//! module to a browser JS object implementing the generated TS `Hybrid<Pascal>Host` through
//! `wasm-bindgen` structural externs, and implements the generated `<Pascal>Backend` /
//! `<Pascal>AsyncBackend` on the zero-sized `Web<Pascal>Host`.
//!
//! Scalars, strings, bytes and optional scalars / strings / bytes cross as `wasm-bindgen`
//! natives; enums as their repr integer; structs, `Vec`s and nested options as plain JS values
//! built and validated by generated converters over `nativeview_hybrid_web::marshal`. Thrown JS
//! errors map through `nativeview_hybrid_web::status_of`; async results settle through the one
//! `nativeview_hybrid_web` token table. A shape the binding cannot carry expands to a
//! `compile_error!` naming it, so only modules that use the macro must be expressible.

use std::collections::BTreeSet;

use crate::model::batch_model::DirectBatchSpec;
use crate::naming::{rust_ident, to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::writer::CodeWriter;

use super::super::super::type_map::rust_owned_type_with_prefix;

const MARSHAL: &str = "::nativeview_hybrid_web::marshal";
const STATUS: &str = "nativeview_abi::NvModStatus";

/// How one value crosses the `wasm-bindgen` boundary.
enum Carrier {
    /// A `wasm-bindgen` native of this Rust type, passed / returned as is.
    Native(String),
    /// An enum or `NvModStatus` carried as its repr integer.
    Repr { repr: String, ty: String },
    /// A JS value built / read by generated conversion code.
    Js,
}

fn carrier(ty: &HybridType, spec: &HybridFileSpec) -> Carrier {
    let native = |s: &str| Carrier::Native(s.to_owned());
    match ty {
        HybridType::Void => native("()"),
        HybridType::Bool => native("bool"),
        HybridType::U8 => native("u8"),
        HybridType::U16 => native("u16"),
        HybridType::U32 => native("u32"),
        HybridType::I32 => native("i32"),
        HybridType::Usize => native("usize"),
        HybridType::U64 => native("u64"),
        HybridType::I64 => native("i64"),
        HybridType::F32 => native("f32"),
        HybridType::F64 => native("f64"),
        HybridType::String => native("::std::string::String"),
        HybridType::Bytes => native("::std::vec::Vec<u8>"),
        HybridType::Enum(name) => Carrier::Repr {
            repr: spec.find_enum(name).map_or("u32", |e| e.repr_str()).to_owned(),
            ty: format!("$($spec)::+::{name}"),
        },
        HybridType::ModStatus => Carrier::Repr { repr: "i32".to_owned(), ty: STATUS.to_owned() },
        HybridType::Optional(inner) => match inner.as_ref() {
            HybridType::String => native("::core::option::Option<::std::string::String>"),
            HybridType::Bytes => native("::core::option::Option<::std::vec::Vec<u8>>"),
            HybridType::Bool | HybridType::U8 | HybridType::U16 | HybridType::U32 | HybridType::I32
            | HybridType::F32 | HybridType::F64 => {
                Carrier::Native(format!("::core::option::Option<{}>", rust_owned_type_with_prefix(inner, "$($spec)::+::")))
            }
            _ => Carrier::Js,
        },
        _ => Carrier::Js,
    }
}

/// The first type the binding cannot carry, if any.
fn unsupported(ty: &HybridType, spec: &HybridFileSpec) -> Option<String> {
    match ty {
        HybridType::Value | HybridType::ConstPtr(_) | HybridType::MutPtr(_) | HybridType::Handle(_) => {
            Some(format!("{ty:?}"))
        }
        HybridType::Optional(inner) | HybridType::Vec(inner) => unsupported(inner, spec),
        HybridType::FixedArray { elem, .. } => unsupported(elem, spec),
        HybridType::Result { ok, err } => unsupported(ok, spec).or_else(|| match err.as_ref() {
            HybridType::ModStatus | HybridType::String => None,
            other => Some(format!("error type {other:?}")),
        }),
        HybridType::Struct(name) => spec
            .find_struct(name)
            .and_then(|s| s.fields.iter().find_map(|f| unsupported(&f.ty, spec))),
        _ => None,
    }
}

/// Every struct reachable from `ty`, inner structs first.
fn collect_structs(ty: &HybridType, spec: &HybridFileSpec, out: &mut Vec<String>, seen: &mut BTreeSet<String>) {
    match ty {
        HybridType::Optional(inner) | HybridType::Vec(inner) => collect_structs(inner, spec, out, seen),
        HybridType::FixedArray { elem, .. } => collect_structs(elem, spec, out, seen),
        HybridType::Result { ok, .. } => collect_structs(ok, spec, out, seen),
        HybridType::Struct(name) if seen.insert(name.clone()) => {
            if let Some(s) = spec.find_struct(name) {
                for f in &s.fields {
                    collect_structs(&f.ty, spec, out, seen);
                }
            }
            out.push(name.clone());
        }
        _ => {}
    }
}

/// Expression of type `Result<T, NvModStatus>` reading `ty` from the `&JsValue` expression `v`.
fn from_js(ty: &HybridType, v: &str, spec: &HybridFileSpec) -> String {
    match ty {
        HybridType::Void => format!("{{ let _ = {v}; ::core::result::Result::Ok(()) }}"),
        HybridType::Bool => format!("{MARSHAL}::bool_from_js({v})"),
        HybridType::String => format!("{MARSHAL}::string_from_js({v})"),
        HybridType::Bytes => format!("{MARSHAL}::bytes_from_js({v})"),
        HybridType::Enum(name) => {
            let repr = spec.find_enum(name).map_or("u32", |e| e.repr_str());
            format!(
                "{MARSHAL}::number_from_js::<{repr}>({v}).and_then(|n| $($spec)::+::{name}::try_from_{repr}(n).ok_or({STATUS}::Codec))"
            )
        }
        HybridType::ModStatus => format!(
            "{MARSHAL}::number_from_js::<i32>({v}).and_then(|n| {STATUS}::try_from_i32(n).ok_or({STATUS}::Codec))"
        ),
        HybridType::Optional(inner) => {
            format!("{MARSHAL}::option_from_js({v}, |_v| {})", from_js(inner, "_v", spec))
        }
        HybridType::Vec(inner) => format!("{MARSHAL}::vec_from_js({v}, |_v| {})", from_js(inner, "_v", spec)),
        HybridType::FixedArray { elem, .. } => format!(
            "{MARSHAL}::vec_from_js({v}, |_v| {}).and_then(|_a| _a.try_into().map_err(|_| {STATUS}::Codec))",
            from_js(elem, "_v", spec)
        ),
        HybridType::Struct(name) => format!("from_js_{}({v})", to_snake_case(name)),
        _ => format!("{MARSHAL}::number_from_js::<{}>({v})", rust_owned_type_with_prefix(ty, "")),
    }
}

/// `JsValue` expression for `ty` from the reference expression `v` (`&T`).
fn to_js(ty: &HybridType, v: &str, spec: &HybridFileSpec) -> String {
    match ty {
        HybridType::Void => "::wasm_bindgen::JsValue::UNDEFINED".to_owned(),
        HybridType::Bool => format!("::wasm_bindgen::JsValue::from_bool(*{v})"),
        HybridType::String => format!("::wasm_bindgen::JsValue::from_str({v})"),
        HybridType::Bytes => format!("{MARSHAL}::bytes_to_js({v})"),
        HybridType::Enum(name) => {
            let repr = spec.find_enum(name).map_or("u32", |e| e.repr_str());
            format!("{MARSHAL}::number_to_js(({v}).as_{repr}())")
        }
        HybridType::ModStatus => format!("{MARSHAL}::number_to_js(({v}).as_i32())"),
        HybridType::Optional(inner) => {
            format!("{MARSHAL}::option_to_js(({v}).as_ref(), |_v| {})", to_js(inner, "_v", spec))
        }
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            format!("{MARSHAL}::vec_to_js(&({v})[..], |_v| {})", to_js(inner, "_v", spec))
        }
        HybridType::Struct(name) => format!("to_js_{}({v})", to_snake_case(name)),
        _ => format!("{MARSHAL}::number_to_js(*{v})"),
    }
}

/// `(extern parameter type, argument expression)` for a backend parameter `name: ty`.
fn extern_param(name: &str, ty: &HybridType, spec: &HybridFileSpec) -> (String, String) {
    match carrier(ty, spec) {
        Carrier::Native(_) => {
            let t = match ty {
                HybridType::String => "&str".to_owned(),
                HybridType::Bytes => "&[u8]".to_owned(),
                other => rust_owned_type_with_prefix(other, "$($spec)::+::"),
            };
            (t, name.to_owned())
        }
        Carrier::Repr { repr, .. } => (repr.clone(), format!("{name}.as_{repr}()")),
        Carrier::Js => ("::wasm_bindgen::JsValue".to_owned(), to_js(ty, &format!("&{name}"), spec)),
    }
}

/// `(extern return type, conversion closure from it to Result<T, NvModStatus>)` for a sync Ok type.
fn extern_return(ty: &HybridType, spec: &HybridFileSpec) -> (String, String) {
    match carrier(ty, spec) {
        Carrier::Native(t) => (t, "::core::result::Result::Ok".to_owned()),
        Carrier::Repr { repr, ty } => {
            (repr.clone(), format!("|_n: {repr}| {ty}::try_from_{repr}(_n).ok_or({STATUS}::Codec)"))
        }
        Carrier::Js => (
            "::wasm_bindgen::JsValue".to_owned(),
            format!("|_v: ::wasm_bindgen::JsValue| {}", from_js(ty, "&_v", spec)),
        ),
    }
}

fn split_result(ret: &HybridType) -> (&HybridType, Option<&HybridType>) {
    match ret {
        HybridType::Result { ok, err } => (ok, Some(err)),
        other => (other, None),
    }
}

fn err_map(err: Option<&HybridType>) -> &'static str {
    match err {
        Some(HybridType::String) => "::nativeview_hybrid_web::message_of(&_e)",
        _ => "::nativeview_hybrid_web::status_of(&_e)",
    }
}

/// Why the module cannot bind, if it cannot.
fn module_unsupported(m: &HybridModuleSpec, spec: &HybridFileSpec) -> Option<String> {
    for method in &m.methods {
        if !method.is_async && !matches!(method.return_type, HybridType::Result { .. }) {
            return Some(format!("`{}` has no error channel (return a `Result`)", method.name));
        }
        let tys = method.params.iter().map(|p| &p.ty).chain(std::iter::once(&method.return_type));
        for ty in tys {
            if let Some(what) = unsupported(ty, spec) {
                return Some(format!("`{}` uses {what}", method.name));
            }
        }
    }
    m.events.iter().find_map(|ev| {
        ev.params.iter().find_map(|p| unsupported(&p.ty, spec)).map(|w| format!("event `{}` uses {w}", ev.name))
    })
}

pub(crate) fn emit_web_host_macro(out: &mut CodeWriter, m: &HybridModuleSpec, spec: &HybridFileSpec) {
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    writeln!(out, "/// Binds `{pascal}` to a browser JS host module exporting `create{pascal}Host(events, status)` that");
    writeln!(out, "/// returns a `Hybrid{pascal}Host` (generated TS); defines `Web{pascal}Host` implementing the backend");
    writeln!(out, "/// traits on `wasm32` (ADR-018). Usage: `export_{snake}_web_host!(<this spec module path>, \"/js/<cap>_host.js\")`.");
    writeln!(out, "#[macro_export]");
    writeln!(out, "macro_rules! export_{snake}_web_host {{");
    writeln!(out, "    ($($spec:ident)::+, $module:tt) => {{");
    if let Some(reason) = module_unsupported(m, spec) {
        writeln!(out, "        ::core::compile_error!(\"export_{snake}_web_host!: {reason}\");");
    } else if DirectBatchSpec::from_module(m, spec).is_some() {
        writeln!(out, "        ::core::compile_error!(\"export_{snake}_web_host!: `#[batchable]` host modules have no web binding yet\");");
    } else {
        super::web_body::emit_body(out, m, spec, &pascal, &snake);
    }
    writeln!(out, "    }};");
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) struct Sig {
    pub(super) js_name: String,
    pub(super) rust_name: String,
    pub(super) extern_params: Vec<String>,
    pub(super) call_args: Vec<String>,
    pub(super) trait_params: Vec<String>,
}

/// The extern / trait signature pieces of `method` (`surface` first on surface-scoped modules).
pub(super) fn method_sig(m: &HybridModuleSpec, method: &HybridMethodSpec, spec: &HybridFileSpec) -> Sig {
    let mut sig = Sig {
        js_name: to_camel_case(&method.name),
        rust_name: rust_ident(&method.name),
        extern_params: Vec::new(),
        call_args: Vec::new(),
        trait_params: Vec::new(),
    };
    if m.surface_scoped {
        sig.extern_params.push("surface: u64".to_owned());
        sig.call_args.push("surface.to_u64()".to_owned());
        sig.trait_params.push("surface: nativeview_abi::SurfaceToken".to_owned());
    }
    for p in &method.params {
        let name = rust_ident(&p.name);
        let (ty, arg) = extern_param(&name, &p.ty, spec);
        sig.extern_params.push(format!("{name}: {ty}"));
        sig.call_args.push(arg);
        let trait_ty = match &p.ty {
            HybridType::String => "&str".to_owned(),
            HybridType::Bytes => "&[u8]".to_owned(),
            other => rust_owned_type_with_prefix(other, "$($spec)::+::"),
        };
        sig.trait_params.push(format!("{name}: {trait_ty}"));
    }
    sig
}

pub(super) fn sync_return(method: &HybridMethodSpec, spec: &HybridFileSpec) -> (String, String, &'static str) {
    let (ok, err) = split_result(&method.return_type);
    let (ret, conv) = extern_return(ok, spec);
    (ret, conv, err_map(err))
}

pub(super) fn async_result(method: &HybridMethodSpec, spec: &HybridFileSpec) -> (String, &'static str) {
    let (ok, err) = split_result(&method.return_type);
    (from_js(ok, "&_v", spec), err_map(err))
}

pub(super) fn event_parts(
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) -> Vec<(String, String, Vec<String>, Vec<String>, String)> {
    let mod_snake = to_snake_case(&m.name);
    m.events
        .iter()
        .map(|ev| {
            let mut params = Vec::new();
            let mut convs = Vec::new();
            for p in &ev.params {
                let name = rust_ident(&p.name);
                match carrier(&p.ty, spec) {
                    Carrier::Native(_) => {
                        let ty = rust_owned_type_with_prefix(&p.ty, "$($spec)::+::");
                        params.push(format!("{name}: {ty}"));
                        let by_ref = matches!(p.ty, HybridType::String | HybridType::Bytes);
                        convs.push(if by_ref { format!("&{name}") } else { name.clone() });
                    }
                    Carrier::Repr { repr, ty } => {
                        params.push(format!("{name}: {repr}"));
                        convs.push(format!("match {ty}::try_from_{repr}({name}) {{ ::core::option::Option::Some(_x) => _x, ::core::option::Option::None => return {STATUS}::Codec.as_i32() }}"));
                    }
                    Carrier::Js => {
                        params.push(format!("{name}: ::wasm_bindgen::JsValue"));
                        convs.push(format!("match {} {{ ::core::result::Result::Ok(_x) => _x, ::core::result::Result::Err(_s) => return _s.as_i32() }}", from_js(&p.ty, &format!("&{name}"), spec)));
                    }
                }
            }
            let emit = format!("$($spec)::+::emit_{mod_snake}_{}", to_snake_case(&ev.name));
            (to_camel_case(&ev.name), rust_ident(&ev.name), params, convs, emit)
        })
        .collect()
}

/// Every struct the module's methods and events carry, inner structs first.
pub(super) fn module_structs(m: &HybridModuleSpec, spec: &HybridFileSpec) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for method in &m.methods {
        for p in &method.params {
            collect_structs(&p.ty, spec, &mut out, &mut seen);
        }
        collect_structs(&method.return_type, spec, &mut out, &mut seen);
    }
    for ev in &m.events {
        for p in &ev.params {
            collect_structs(&p.ty, spec, &mut out, &mut seen);
        }
    }
    out
}

/// `(from_js body fields, to_js statements)` of struct `name`.
pub(super) fn struct_converters(name: &str, spec: &HybridFileSpec) -> (Vec<String>, Vec<String>) {
    let Some(s) = spec.find_struct(name) else { return (Vec::new(), Vec::new()) };
    let from = s
        .fields
        .iter()
        .map(|f| {
            let get = format!("&{MARSHAL}::get(v, \"{}\")?", to_camel_case(&f.name));
            format!("{}: {}?", rust_ident(&f.name), from_js(&f.ty, &get, spec))
        })
        .collect();
    let to = s
        .fields
        .iter()
        .map(|f| {
            format!(
                "{MARSHAL}::set(&o, \"{}\", {});",
                to_camel_case(&f.name),
                to_js(&f.ty, &format!("&v.{}", rust_ident(&f.name)), spec)
            )
        })
        .collect();
    (from, to)
}
