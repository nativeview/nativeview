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

/// `(extern parameter type, argument expression)` of field `f: ty` for `nv_mk_<s>`.
fn mk_param(ty: &HybridType, field: &str, spec: &HybridFileSpec) -> (String, String) {
    let v = format!("v.{field}");
    match ty {
        HybridType::Bool | HybridType::U8 | HybridType::U16 | HybridType::U32 | HybridType::I32
        | HybridType::Usize | HybridType::F32 | HybridType::F64 | HybridType::U64 | HybridType::I64 => {
            (crate::rust_emit::type_map::rust_owned_type(ty), v)
        }
        HybridType::String => ("&str".to_owned(), format!("&{v}")),
        HybridType::Bytes => ("&[u8]".to_owned(), format!("&{v}")),
        HybridType::Enum(name) => {
            let repr = spec.find_enum(name).map_or("u32", |e| e.repr_str()).to_owned();
            (repr.clone(), format!("{v}.as_{repr}()"))
        }
        HybridType::ModStatus => ("i32".to_owned(), format!("{v}.as_i32()")),
        other => ("JsValue".to_owned(), to_js(other, &format!("&{v}"), spec)),
    }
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
            st.fields.iter().map(|f| mk_param(&f.ty, &rust_ident(&f.name), spec)).collect();
        // Bytes are copied into a fresh `Uint8Array` (the default `&[u8]` import is a live view of wasm
        // memory, which a host keeping the struct would read after Rust freed it).
        let mk_params: Vec<String> = mk
            .iter()
            .enumerate()
            .map(|(i, (t, _))| if t == "&[u8]" { format!("#[wasm_bindgen(slice = copy)] a{i}: {t}") } else { format!("a{i}: {t}") })
            .collect();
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
    writeln!(out, "{I}    #[wasm_bindgen(wasm_bindgen = ::nativeview_hybrid_web::wasm_bindgen, inline_js = \"{}\")]", js.replace('\\', "\\\\").replace('"', "\\\""));
    writeln!(out, "{I}    extern \"C\" {{");
    for e in &externs {
        writeln!(out, "{I}        {e}");
    }
    writeln!(out, "{I}    }}");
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
