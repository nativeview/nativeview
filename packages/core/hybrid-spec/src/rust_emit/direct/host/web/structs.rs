//! Per-struct converters of `export_<snake>_web_host!`: one generated `inline_js` constructor
//! (`nv_mk_<s>`: every field as an argument, one call) and one reader (`nv_rd_<s>`: every numeric,
//! bool and enum field into one `f64` slice plus a type-error flag, one call), with per-field
//! getters only for strings, bytes, 64-bit integers and nested values. `js_sys::Reflect` per field
//! measured ~70x slower (ADR-018).

use crate::naming::{rust_ident, to_camel_case, to_snake_case};
use crate::schema::{HybridFileSpec, HybridType};
use crate::writer::CodeWriter;

use super::{MARSHAL, STATUS, StructDir, from_js, to_js};

const I: &str = "        ";

/// How a field reads from `nv_rd_<s>`'s numeric slots, `None` when it needs a getter.
fn slot_conv(ty: &HybridType, spec: &HybridFileSpec, x: &str) -> Option<String> {
    let num = |t: &str| format!("{MARSHAL}::number_from_f64::<{t}>({x})");
    Some(match ty {
        HybridType::Bool => format!("{MARSHAL}::bool_from_f64({x})"),
        HybridType::U8 => num("u8"),
        HybridType::U16 => num("u16"),
        HybridType::U32 => num("u32"),
        HybridType::I32 => num("i32"),
        HybridType::Usize => num("usize"),
        HybridType::F32 => num("f32"),
        HybridType::F64 => num("f64"),
        HybridType::Enum(name) => {
            let repr = spec.find_enum(name).map_or("u32", |e| e.repr_str());
            format!("{}.and_then(|n| $($spec)::+::{name}::try_from_{repr}(n).ok_or({STATUS}::Codec))", num(repr))
        }
        HybridType::ModStatus => {
            format!("{}.and_then(|n| {STATUS}::try_from_i32(n).ok_or({STATUS}::Codec))", num("i32"))
        }
        _ => return None,
    })
}

/// Extern parameter type and argument expression for a borrowed constructor field.
fn mk_param(ty: &HybridType, borrow: &str, spec: &HybridFileSpec) -> (String, String) {
    match ty {
        HybridType::Bool | HybridType::U8 | HybridType::U16 | HybridType::U32 | HybridType::I32
        | HybridType::Usize | HybridType::F32 | HybridType::F64 | HybridType::U64 | HybridType::I64 => {
            (crate::rust_emit::type_map::rust_owned_type(ty), format!("*{borrow}"))
        }
        HybridType::String => ("&str".to_owned(), borrow.to_owned()),
        HybridType::Bytes => ("&[u8]".to_owned(), borrow.to_owned()),
        HybridType::Enum(name) => {
            let repr = spec.find_enum(name).map_or("u32", |e| e.repr_str()).to_owned();
            (repr.clone(), format!("({borrow}).as_{repr}()"))
        }
        HybridType::ModStatus => ("i32".to_owned(), format!("({borrow}).as_i32()")),
        other => ("JsValue".to_owned(), to_js(other, borrow, spec)),
    }
}

// A host can retain byte fields beyond the call, so the extern must copy slices.
fn constructor_param(name: &str, ty: &str) -> String {
    let attr = if ty == "&[u8]" { "#[wasm_bindgen(slice = copy)] " } else { "" };
    format!("{attr}{name}: {ty}")
}

fn emit_externs(out: &mut CodeWriter, js: &str, externs: &[String]) {
    writeln!(out, "{I}    #[wasm_bindgen(wasm_bindgen = ::nativeview_hybrid_web::wasm_bindgen, inline_js = {js:?})]");
    writeln!(out, "{I}    extern \"C\" {{");
    for decl in externs {
        writeln!(out, "{I}        {decl}");
    }
    writeln!(out, "{I}    }}");
}

pub(super) fn emit_struct_converters(
    out: &mut CodeWriter,
    name: &str,
    dir: StructDir,
    spec: &HybridFileSpec,
) {
    let Some(st) = spec.find_struct(name) else { return };
    if !dir.to_js && !dir.from_js {
        return;
    }
    let s = to_snake_case(name);
    let mut js = String::new();
    let mut externs = Vec::new();

    let mk: Vec<(String, String)> = if dir.to_js {
        let args: Vec<String> = (0..st.fields.len()).map(|i| format!("a{i}")).collect();
        let props: Vec<String> = st
            .fields
            .iter()
            .enumerate()
            .map(|(i, f)| format!("{}: a{i}", to_camel_case(&f.name)))
            .collect();
        js.push_str(&format!("export function nv_mk_{s}({}) {{ return {{ {} }}; }}\n", args.join(", "), props.join(", ")));
        let mk: Vec<(String, String)> =
            st.fields.iter().map(|f| mk_param(&f.ty, &format!("&v.{}", rust_ident(&f.name)), spec)).collect();
        let mk_params: Vec<String> = mk.iter().enumerate()
            .map(|(i, (ty, _))| constructor_param(&args[i], ty)).collect();
        externs.push(format!("fn nv_mk_{s}({}) -> JsValue;", mk_params.join(", ")));
        mk
    } else {
        Vec::new()
    };

    let mut slots = 0usize;
    let mut fields = Vec::new();
    if dir.from_js {
        let mut reads = Vec::new();
        for f in &st.fields {
            let camel = to_camel_case(&f.name);
            let ident = rust_ident(&f.name);
            if let Some(conv) = slot_conv(&f.ty, spec, &format!("_n[{slots}]")) {
                let read = if f.ty == HybridType::Bool {
                    format!("v = o.{camel}; n[{slots}] = v === true ? 1 : v === false ? 0 : (bad = 1, 0);")
                } else {
                    format!("v = o.{camel}; n[{slots}] = typeof v === 'number' ? v : (bad = 1, 0);")
                };
                reads.push(read);
                fields.push(format!("{ident}: {conv}?"));
                slots += 1;
            } else {
                js.push_str(&format!("export function nv_get_{s}_{ident}(o) {{ return o.{camel}; }}\n"));
                externs.push(format!("#[wasm_bindgen(catch)] fn nv_get_{s}_{ident}(o: &JsValue) -> ::core::result::Result<JsValue, JsValue>;"));
                fields.push(format!("{ident}: {}?", from_js(&f.ty, &format!("&nv_get_{s}_{ident}(v).map_err(|_| {STATUS}::Codec)?"), spec)));
            }
        }
        js.push_str(&format!(
            "export function nv_rd_{s}(o, n) {{ if (o === null || typeof o !== 'object') {{ n[{slots}] = 1; return; }} let bad = 0, v; {} n[{slots}] = bad; }}\n",
            reads.join(" ")
        ));
        externs.push(format!("#[wasm_bindgen(catch)] fn nv_rd_{s}(o: &JsValue, n: &mut [f64]) -> ::core::result::Result<(), JsValue>;"));
    }

    writeln!(out);
    emit_externs(out, &js, &externs);
    if dir.from_js {
        writeln!(out, "{I}    pub fn from_js_{s}(v: &JsValue) -> ::core::result::Result<$($spec)::+::{name}, {STATUS}> {{");
        writeln!(out, "{I}        // Fails closed: the type-error slot starts set and the reader clears it last.");
        writeln!(out, "{I}        let mut _n = [0f64; {}];", slots + 1);
        writeln!(out, "{I}        _n[{slots}] = 1.0;");
        writeln!(out, "{I}        nv_rd_{s}(v, &mut _n).map_err(|_| {STATUS}::Codec)?;");
        writeln!(out, "{I}        if _n[{slots}] != 0.0 {{ return ::core::result::Result::Err({STATUS}::Codec); }}");
        writeln!(out, "{I}        ::core::result::Result::Ok($($spec)::+::{name} {{ {} }})", fields.join(", "));
        writeln!(out, "{I}    }}");
    }
    if dir.to_js {
        let param_name = if st.fields.is_empty() { "_" } else { "v" };
        writeln!(out, "{I}    pub fn to_js_{s}({param_name}: &$($spec)::+::{name}) -> JsValue {{");
        let call_args: Vec<String> = mk.into_iter().map(|(_, a)| a).collect();
        writeln!(out, "{I}        nv_mk_{s}({})", call_args.join(", "));
        writeln!(out, "{I}    }}");
    }
}

/// Construct the TypeScript discriminated union directly, with one import per variant.
/// Only the active payload crosses the boundary, in a single call like a struct.
pub(super) fn emit_tagged_constructor(
    out: &mut CodeWriter,
    te: &crate::schema::HybridTaggedEnumSpec,
    spec: &HybridFileSpec,
) {
    use crate::schema::HybridTaggedVariantFields as Fields;

    let name = &te.name;
    let snake = to_snake_case(name);
    let mut js = String::new();
    let mut externs = Vec::new();
    let mut arms = Vec::new();
    for variant in &te.variants {
        let tag = &variant.name;
        let ctor = format!("nv_mk_{snake}_{}", to_snake_case(tag));
        let types = variant.field_types();
        let vars: Vec<_> = (0..types.len()).map(|i| format!("a{i}")).collect();
        let pattern = match &variant.fields {
            Fields::Unit => String::new(),
            Fields::Tuple(_) => format!("({})", vars.join(", ")),
            Fields::Struct(fields) => {
                let pairs: Vec<_> = fields.iter().zip(&vars)
                    .map(|(f, var)| format!("{}: {var}", rust_ident(&f.name))).collect();
                format!(" {{ {} }}", pairs.join(", "))
            }
        };
        let mut props = vec![format!("tag: '{tag}'")];
        let mut params = Vec::new();
        let mut args = Vec::new();
        for (i, (ty, var)) in types.iter().zip(&vars).enumerate() {
            let key = match &variant.fields {
                Fields::Struct(fields) => to_camel_case(&fields[i].name),
                _ if types.len() == 1 => "value".to_owned(),
                _ => format!("v{i}"),
            };
            props.push(format!("{key}: {var}"));
            let (ty, arg) = mk_param(ty, var, spec);
            params.push(constructor_param(var, &ty));
            args.push(arg);
        }
        js.push_str(&format!("export function {ctor}({}) {{ return {{ {} }}; }}\n", vars.join(", "), props.join(", ")));
        externs.push(format!("fn {ctor}({}) -> JsValue;", params.join(", ")));
        arms.push(format!("$($spec)::+::{name}::{tag}{pattern} => {ctor}({}),", args.join(", ")));
    }
    emit_externs(out, &js, &externs);
    writeln!(out, "{I}    fn to_js_{snake}(v: &$($spec)::+::{name}) -> JsValue {{");
    writeln!(out, "{I}        match v {{");
    for arm in arms {
        writeln!(out, "{I}            {arm}");
    }
    writeln!(out, "{I}        }}");
    writeln!(out, "{I}    }}");
}
