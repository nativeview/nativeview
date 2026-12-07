//! Rust signature, type, generic, and span formatting helpers for rustdoc JSON values.

use serde_json::{Map, Value};

pub(crate) fn fmt_variant_sig(
    index: &Map<String, Value>,
    name: &str,
    variant: Option<&Value>,
) -> String {
    let Some(kind) = variant.and_then(|v| v.get("kind")) else {
        return name.to_owned();
    };
    if kind.as_str() == Some("plain") {
        return name.to_owned();
    }
    if let Some(tuple) = kind.get("tuple").and_then(Value::as_array) {
        let parts: Vec<String> = tuple
            .iter()
            .map(|id| {
                id_to_key(id)
                    .and_then(|k| index.get(&k))
                    .and_then(|f| f.get("inner"))
                    .and_then(|i| i.get("struct_field"))
                    .map(fmt_type)
                    .unwrap_or_else(|| "_".to_owned())
            })
            .collect();
        return format!("{name}({})", parts.join(", "));
    }
    if let Some(fields) = kind
        .get("struct")
        .and_then(|s| s.get("fields"))
        .and_then(Value::as_array)
    {
        let parts: Vec<String> = fields
            .iter()
            .filter_map(|id| {
                let f = index.get(&id_to_key(id)?)?;
                let fname = f.get("name")?.as_str()?;
                let ty = f
                    .get("inner")
                    .and_then(|i| i.get("struct_field"))
                    .map(fmt_type)
                    .unwrap_or_else(|| "_".to_owned());
                Some(format!("{fname}: {ty}"))
            })
            .collect();
        return format!("{name} {{ {} }}", parts.join(", "));
    }
    name.to_owned()
}

pub(crate) fn fmt_function_sig(name: &str, f: &Value, is_pub: bool) -> String {
    let header = f.get("header");
    let vis = if is_pub { "pub " } else { "" };
    let is_const = header.and_then(|h| h.get("is_const")).and_then(Value::as_bool) == Some(true);
    let is_async = header.and_then(|h| h.get("is_async")).and_then(Value::as_bool) == Some(true);
    let is_unsafe = header.and_then(|h| h.get("is_unsafe")).and_then(Value::as_bool) == Some(true);
    let mut prefix = String::from(vis);
    if is_const {
        prefix.push_str("const ");
    }
    if is_async {
        prefix.push_str("async ");
    }
    if is_unsafe {
        prefix.push_str("unsafe ");
    }
    let gens = fmt_generics(f.get("generics"));
    let inputs = f
        .get("sig")
        .and_then(|s| s.get("inputs"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|pair| {
                    let pair = pair.as_array()?;
                    let pname = pair.first()?.as_str()?;
                    let pty = pair.get(1)?;
                    if pname == "self" {
                        Some(fmt_self_param(pty))
                    } else {
                        Some(format!("{pname}: {}", fmt_type(pty)))
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let output = f
        .get("sig")
        .and_then(|s| s.get("output"))
        .filter(|v| !v.is_null())
        .map(|o| format!(" -> {}", fmt_type(o)))
        .unwrap_or_default();
    format!("{prefix}fn {name}{gens}({inputs}){output}")
}

fn fmt_self_param(ty: &Value) -> String {
    if let Some(b) = ty.get("borrowed_ref") {
        let mut_kw = if b.get("is_mutable").and_then(Value::as_bool) == Some(true) {
            "mut "
        } else {
            ""
        };
        let lt = b
            .get("lifetime")
            .and_then(Value::as_str)
            .map(|l| format!("{l} "))
            .unwrap_or_default();
        return format!("&{lt}{mut_kw}self");
    }
    if ty.get("generic").and_then(Value::as_str) == Some("Self") {
        return "self".to_owned();
    }
    format!("self: {}", fmt_type(ty))
}

pub(crate) fn fmt_generics(generics: Option<&Value>) -> String {
    let Some(params) = generics
        .and_then(|g| g.get("params"))
        .and_then(Value::as_array)
    else {
        return String::new();
    };
    let names: Vec<&str> = params
        .iter()
        .filter_map(|p| {
            let name = p.get("name")?.as_str()?;
            if name.starts_with("impl ") || name == "'_" {
                return None;
            }
            Some(name)
        })
        .collect();
    if names.is_empty() {
        String::new()
    } else {
        format!("<{}>", names.join(", "))
    }
}

pub(crate) fn fmt_type(ty: &Value) -> String {
    if let Some(p) = ty.get("primitive").and_then(Value::as_str) {
        return p.to_owned();
    }
    if let Some(g) = ty.get("generic").and_then(Value::as_str) {
        return g.to_owned();
    }
    if let Some(rp) = ty.get("resolved_path") {
        let path = rp.get("path").and_then(Value::as_str).unwrap_or("_");
        let short = path.rsplit("::").next().unwrap_or(path);
        let args = fmt_generic_args(rp.get("args"));
        return format!("{short}{args}");
    }
    if let Some(b) = ty.get("borrowed_ref") {
        let mut_kw = if b.get("is_mutable").and_then(Value::as_bool) == Some(true) {
            "mut "
        } else {
            ""
        };
        let lt = b
            .get("lifetime")
            .and_then(Value::as_str)
            .map(|l| format!("{l} "))
            .unwrap_or_default();
        let inner = b.get("type").map(fmt_type).unwrap_or_else(|| "_".to_owned());
        return format!("&{lt}{mut_kw}{inner}");
    }
    if let Some(ptr) = ty.get("raw_pointer") {
        let kw = if ptr.get("is_mutable").and_then(Value::as_bool) == Some(true) {
            "*mut "
        } else {
            "*const "
        };
        let inner = ptr.get("type").map(fmt_type).unwrap_or_else(|| "_".to_owned());
        return format!("{kw}{inner}");
    }
    if let Some(slice) = ty.get("slice") {
        return format!("[{}]", fmt_type(slice));
    }
    if let Some(arr) = ty.get("array") {
        let inner = arr.get("type").map(fmt_type).unwrap_or_else(|| "_".to_owned());
        let len = arr.get("len").and_then(Value::as_str).unwrap_or("_");
        return format!("[{inner}; {len}]");
    }
    if let Some(tuple) = ty.get("tuple").and_then(Value::as_array) {
        let parts: Vec<String> = tuple.iter().map(fmt_type).collect();
        return format!("({})", parts.join(", "));
    }
    if let Some(it) = ty.get("impl_trait").and_then(Value::as_array) {
        return format!("impl {}", fmt_bounds(it));
    }
    if let Some(dt) = ty.get("dyn_trait") {
        let bounds = dt
            .get("traits")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|pt| {
                        pt.get("trait")
                            .and_then(|t| t.get("path"))
                            .and_then(Value::as_str)
                    })
                    .map(|p| p.rsplit("::").next().unwrap_or(p))
                    .collect::<Vec<_>>()
                    .join(" + ")
            })
            .unwrap_or_else(|| "_".to_owned());
        return format!("dyn {bounds}");
    }
    if ty.get("function_pointer").is_some() {
        return "fn(...)".to_owned();
    }
    "_".to_owned()
}

fn fmt_generic_args(args: Option<&Value>) -> String {
    let Some(args) = args.filter(|v| !v.is_null()) else {
        return String::new();
    };
    if let Some(ab) = args.get("angle_bracketed") {
        let parts: Vec<String> = ab
            .get("args")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|a| {
                        if let Some(t) = a.get("type") {
                            Some(fmt_type(t))
                        } else if let Some(lt) = a.get("lifetime").and_then(Value::as_str) {
                            Some(lt.to_owned())
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !parts.is_empty() {
            return format!("<{}>", parts.join(", "));
        }
    }
    if let Some(pa) = args.get("parenthesized") {
        let ins: Vec<String> = pa
            .get("inputs")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(fmt_type).collect())
            .unwrap_or_default();
        let out = pa
            .get("output")
            .filter(|v| !v.is_null())
            .map(|o| format!(" -> {}", fmt_type(o)))
            .unwrap_or_default();
        return format!("({}){out}", ins.join(", "));
    }
    String::new()
}

fn fmt_bounds(bounds: &[Value]) -> String {
    let parts: Vec<String> = bounds
        .iter()
        .filter_map(|b| {
            let tb = b.get("trait_bound")?.get("trait")?;
            let path = tb.get("path")?.as_str()?;
            let short = path.rsplit("::").next().unwrap_or(path);
            Some(format!("{short}{}", fmt_generic_args(tb.get("args"))))
        })
        .collect();
    if parts.is_empty() {
        "_".to_owned()
    } else {
        parts.join(" + ")
    }
}

pub(crate) fn extract_span(item: &Value) -> (String, u32) {
    let Some(span) = item.get("span").filter(|v| !v.is_null()) else {
        return (String::new(), 0);
    };
    let file = span
        .get("filename")
        .and_then(Value::as_str)
        .unwrap_or("")
        .replace('\\', "/");
    let line = span
        .get("begin")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0);
    (file, line)
}

pub(crate) fn id_to_key(v: &Value) -> Option<String> {
    if let Some(n) = v.as_u64() {
        Some(n.to_string())
    } else {
        v.as_str().map(str::to_owned)
    }
}
