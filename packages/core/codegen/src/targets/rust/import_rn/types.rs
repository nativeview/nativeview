//! Typed binary `NvBinValue` helpers for `import_rn` Rust emitter.

use crate::writer::CodeWriter;

use crate::schema::export::{DefaultValue, EventSpec, ObjectField, ParamSpec, PropType};
use crate::naming::{
    escape_c_like_string, int_enum_variant_pascal, rust_ident, strip_on_prefix, to_pascal_case,
};

/// A `PascalCase` string-enum variant that is never the `Self` keyword (`'self'` → `Self_`).
fn variant_ident(raw: &str) -> String {
    let pascal = to_pascal_case(raw);
    if pascal == "Self" { "Self_".to_owned() } else { pascal }
}

pub(super) fn emit_rust_bin_map_payload(
    out: &mut CodeWriter,
    params: &[ParamSpec],
    indent: &str,
    respect_optional: bool,
) {
    let any_optional = respect_optional && params.iter().any(|p| p.optional);
    if !any_optional {
        if params.is_empty() {
            writeln!(out, "{indent}let entries: [NvMapEntry; 0] = [];");
        } else {
            writeln!(out, "{indent}let entries = [");
            for p in params {
                let pname = rust_ident(&p.name);
                let key = escape_c_like_string(&p.name);
                let val_expr = rust_nv_value_expr(&pname, &p.param_type, false);
                writeln!(out, "{indent}    NvMapEntry::new(\"{key}\", {val_expr}),");
            }
            writeln!(out, "{indent}];");
        }
    } else {
        writeln!(out, "{indent}let mut entries: Vec<NvMapEntry> = Vec::with_capacity({});", params.len());
        let leading_req = params.iter().take_while(|p| !p.optional).count();
        if leading_req > 0 {
            writeln!(out, "{indent}entries.extend([");
            for p in &params[..leading_req] {
                let pname = rust_ident(&p.name);
                let key = escape_c_like_string(&p.name);
                let val_expr = rust_nv_value_expr(&pname, &p.param_type, false);
                writeln!(out, "{indent}    NvMapEntry::new(\"{key}\", {val_expr}),");
            }
            writeln!(out, "{indent}]);");
        }
        for p in &params[leading_req..] {
            let pname = rust_ident(&p.name);
            let key = escape_c_like_string(&p.name);
            if p.optional {
                let val_expr = rust_nv_value_expr("v", &p.param_type, true);
                writeln!(out, "{indent}if let Some(ref v) = {pname} {{");
                writeln!(out, "{indent}    entries.push(NvMapEntry::new(\"{key}\", {val_expr}));");
                writeln!(out, "{indent}}}");
            } else {
                let val_expr = rust_nv_value_expr(&pname, &p.param_type, false);
                writeln!(out, "{indent}entries.push(NvMapEntry::new(\"{key}\", {val_expr}));");
            }
        }
    }
    writeln!(out, "{indent}let map_val = NvValue::map(&entries);");
    writeln!(out, "{indent}// SAFETY: `map_val` borrows `entries`, which outlives this call.");
    writeln!(
        out,
        "{indent}let payload = encode_bin_value_to_vec(unsafe {{ NvValueRef::from_raw(&map_val) }})?;"
    );
}

pub(super) fn rust_nv_value_expr(var: &str, ty: &PropType, is_ref: bool) -> String {
    let deref = if is_ref { format!("*{var}") } else { var.to_owned() };
    let as_str = format!("{var}.as_str()");
    match ty {
        PropType::Bool => format!("NvValue::bool({deref})"),
        PropType::Int32 | PropType::IntEnum { .. } => format!("NvValue::i64({deref} as i64)"),
        PropType::Float => format!("NvValue::f64({deref} as f64)"),
        PropType::Double => format!("NvValue::f64({deref})"),
        PropType::Color => format!("NvValue::i64(({deref}).to_u32() as i64)"),
        PropType::String
        | PropType::ImageSource
        | PropType::Dimension
        | PropType::StringEnum { .. }
        | PropType::Mixed
        | PropType::Callback { .. } => format!("NvValue::from_str({as_str})"),
        PropType::Object { .. } => format!("NvValue::from_bytes({var}.as_slice())"),
        _ => "NvValue::null()".to_owned(),
    }
}

pub(super) fn emit_rust_aux_types(
    out: &mut CodeWriter,
    comp_pascal: &str,
    prop_name: &str,
    prop_type: &PropType,
    default_val: Option<&DefaultValue>,
) {
    match prop_type {
        PropType::StringEnum { variants } => {
            let enum_name = format!("{comp_pascal}{}", to_pascal_case(prop_name));
            let has_default = !variants.is_empty();
            let def_idx = match default_val {
                Some(DefaultValue::String(s)) => variants.iter().position(|v| v == s).unwrap_or(0),
                _ => 0,
            };
            if has_default {
                writeln!(out, "    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]");
            } else {
                writeln!(out, "    #[derive(Debug, Clone, Copy, PartialEq, Eq)]");
            }
            writeln!(out, "    pub enum {enum_name} {{");
            for (idx, v) in variants.iter().enumerate() {
                if has_default && idx == def_idx {
                    writeln!(out, "        #[default]");
                }
                writeln!(out, "        {},", variant_ident(v));
            }
            writeln!(out, "    }}");
            writeln!(out);
            writeln!(out, "    impl {enum_name} {{");
            writeln!(out, "        pub const fn as_str(self) -> &'static str {{");
            writeln!(out, "            match self {{");
            for v in variants {
                writeln!(
                    out,
                    "                Self::{} => \"{}\",",
                    variant_ident(v),
                    escape_c_like_string(v)
                );
            }
            writeln!(out, "            }}");
            writeln!(out, "        }}");
            writeln!(out, "    }}");
            writeln!(out);
            writeln!(out, "    impl From<{enum_name}> for NvValue {{");
            writeln!(
                out,
                "        fn from(v: {enum_name}) -> Self {{ NvValue::from_str(v.as_str()) }}"
            );
            writeln!(out, "    }}");
            writeln!(out);
        }
        PropType::IntEnum { variants } => {
            let enum_name = format!("{comp_pascal}{}", to_pascal_case(prop_name));
            let has_default = !variants.is_empty();
            let def_idx = match default_val {
                Some(DefaultValue::Int(i)) => variants
                    .iter()
                    .position(|&v| v == *i as i32)
                    .unwrap_or(0),
                _ => 0,
            };
            if has_default {
                writeln!(out, "    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]");
            } else {
                writeln!(out, "    #[derive(Debug, Clone, Copy, PartialEq, Eq)]");
            }
            writeln!(out, "    pub enum {enum_name} {{");
            for (idx, v) in variants.iter().enumerate() {
                if has_default && idx == def_idx {
                    writeln!(out, "        #[default]");
                }
                writeln!(out, "        {} = {v},", int_enum_variant_pascal(*v));
            }
            writeln!(out, "    }}");
            writeln!(out);
            writeln!(out, "    impl From<{enum_name}> for NvValue {{");
            writeln!(
                out,
                "        fn from(v: {enum_name}) -> Self {{ NvValue::i64(v as i64) }}"
            );
            writeln!(out, "    }}");
            writeln!(out);
        }
        PropType::Array { item } => {
            emit_rust_aux_types(
                out,
                comp_pascal,
                &format!("{prop_name}Item"),
                item,
                default_val,
            );
        }
        PropType::Object { fields } => {
            let struct_name = format!("{comp_pascal}{}", to_pascal_case(prop_name));
            emit_rust_object_struct(out, &struct_name, fields);
        }
        _ => {}
    }
}

pub(super) fn emit_rust_event_payload(out: &mut CodeWriter, comp_pascal: &str, ev: &EventSpec) {
    if ev.payload.is_empty() {
        return;
    }
    let variant = to_pascal_case(&strip_on_prefix(&ev.name));
    let struct_name = format!("{comp_pascal}{variant}Event");
    emit_rust_object_struct(out, &struct_name, &ev.payload);
}

pub(super) fn emit_rust_object_struct(out: &mut CodeWriter, struct_name: &str, fields: &[ObjectField]) {
    writeln!(out, "    #[derive(Debug, Clone, PartialEq, Default)]");
    writeln!(out, "    pub struct {struct_name} {{");
    for f in fields {
        let fname = rust_ident(&f.name);
        let fty = rust_simple_type(&f.field_type);
        if f.optional || f.nullable {
            writeln!(out, "        pub {fname}: Option<{fty}>,");
        } else {
            writeln!(out, "        pub {fname}: {fty},");
        }
    }
    writeln!(out, "    }}");
    writeln!(out);

    writeln!(out, "    impl {struct_name} {{");
    writeln!(out, "        pub fn to_bin_bytes(&self) -> Result<Vec<u8>, DecodeError> {{");
    let any_optional = fields.iter().any(|f| f.optional || f.nullable);
    if !any_optional {
        if fields.is_empty() {
            writeln!(out, "            let entries: [NvMapEntry; 0] = [];");
        } else {
            writeln!(out, "            let entries = [");
            for f in fields {
                let fname = rust_ident(&f.name);
                let key = escape_c_like_string(&f.name);
                let val_expr = rust_nv_value_expr(&format!("self.{fname}"), &f.field_type, false);
                writeln!(out, "                NvMapEntry::new(\"{key}\", {val_expr}),");
            }
            writeln!(out, "            ];");
        }
    } else {
        writeln!(
            out,
            "            let mut entries: Vec<NvMapEntry> = Vec::with_capacity({});",
            fields.len()
        );
        let leading_req = fields.iter().take_while(|f| !(f.optional || f.nullable)).count();
        if leading_req > 0 {
            writeln!(out, "            entries.extend([");
            for f in &fields[..leading_req] {
                let fname = rust_ident(&f.name);
                let key = escape_c_like_string(&f.name);
                let val_expr = rust_nv_value_expr(&format!("self.{fname}"), &f.field_type, false);
                writeln!(out, "                NvMapEntry::new(\"{key}\", {val_expr}),");
            }
            writeln!(out, "            ]);");
        }
        for f in &fields[leading_req..] {
            let fname = rust_ident(&f.name);
            let key = escape_c_like_string(&f.name);
            if f.optional || f.nullable {
                let val_expr = rust_nv_value_expr("v", &f.field_type, true);
                writeln!(out, "            if let Some(ref v) = self.{fname} {{");
                writeln!(
                    out,
                    "                entries.push(NvMapEntry::new(\"{key}\", {val_expr}));"
                );
                writeln!(out, "            }}");
            } else {
                let val_expr = rust_nv_value_expr(&format!("self.{fname}"), &f.field_type, false);
                writeln!(
                    out,
                    "            entries.push(NvMapEntry::new(\"{key}\", {val_expr}));"
                );
            }
        }
    }
    writeln!(out, "            let map_val = NvValue::map(&entries);");
    writeln!(out, "            // SAFETY: `map_val` borrows `entries`, which outlives this call.");
    writeln!(
        out,
        "            encode_bin_value_to_vec(unsafe {{ NvValueRef::from_raw(&map_val) }})"
    );
    writeln!(out, "        }}");
    writeln!(out);
    writeln!(out, "        pub fn decode_bin(data: &[u8]) -> Option<Self> {{");
    writeln!(out, "            let view = BinValueView::parse(data).ok()?;");
    writeln!(out, "            Some(Self {{");
    for f in fields {
        let fname = rust_ident(&f.name);
        let key = escape_c_like_string(&f.name);
        let expr = rust_decode_bin_field_expr(&key, f);
        writeln!(out, "                {fname}: {expr},");
    }
    writeln!(out, "            }})");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out);
}

pub(super) fn rust_decode_bin_field_expr(key: &str, f: &ObjectField) -> String {
    let opt = f.optional || f.nullable;
    let base = match &f.field_type {
        PropType::Bool => format!("view.map_get(\"{key}\").and_then(|v| v.as_bool())"),
        PropType::Int32 | PropType::IntEnum { .. } => {
            format!("view.map_get(\"{key}\").and_then(|v| v.as_i64()).map(|n| n as i32)")
        }
        PropType::Float => {
            format!("view.map_get(\"{key}\").and_then(|v| v.as_f64()).map(|n| n as f32)")
        }
        PropType::Double => format!("view.map_get(\"{key}\").and_then(|v| v.as_f64())"),
        PropType::Color => format!(
            "view.map_get(\"{key}\").and_then(|v| v.as_i64()).map(|n| ColorRgba::from_u32(n as u32))"
        ),
        PropType::Object { .. } => {
            format!("view.map_get(\"{key}\").and_then(|v| v.as_bytes()).map(|b| b.to_vec())")
        }
        _ => format!("view.map_get(\"{key}\").and_then(|v| v.as_str()).map(str::to_owned)"),
    };
    if opt {
        base
    } else {
        format!("{base}.unwrap_or_default()")
    }
}

pub(super) fn rust_prop_type(comp_pascal: &str, prop_name: &str, ty: &PropType) -> String {
    match ty {
        PropType::StringEnum { .. } | PropType::IntEnum { .. } | PropType::Object { .. } => {
            format!("{comp_pascal}{}", to_pascal_case(prop_name))
        }
        PropType::Array { item } => {
            let inner = rust_prop_type(comp_pascal, &format!("{prop_name}Item"), item);
            format!("Vec<{inner}>")
        }
        other => rust_simple_type(other),
    }
}

pub(super) fn rust_simple_type(ty: &PropType) -> String {
    match ty {
        PropType::Bool => "bool".to_owned(),
        PropType::Int32 => "i32".to_owned(),
        PropType::Float => "f32".to_owned(),
        PropType::Double => "f64".to_owned(),
        PropType::String => "String".to_owned(),
        PropType::Color => "ColorRgba".to_owned(),
        PropType::ImageSource | PropType::Dimension | PropType::Mixed => "String".to_owned(),
        PropType::Point => "(f32, f32)".to_owned(),
        PropType::EdgeInsets => "(f32, f32, f32, f32)".to_owned(),
        PropType::StringEnum { .. } => "String".to_owned(),
        PropType::IntEnum { .. } => "i32".to_owned(),
        PropType::Array { item } => format!("Vec<{}>", rust_simple_type(item)),
        PropType::Object { .. } => "Vec<u8>".to_owned(),
        PropType::Void => "()".to_owned(),
        PropType::Promise { inner } => rust_simple_type(inner),
        PropType::Callback { .. } => "String".to_owned(),
    }
}

pub(super) fn rust_prop_needs_preencode(ty: &PropType) -> bool {
    matches!(
        ty,
        PropType::Point | PropType::EdgeInsets | PropType::Object { .. } | PropType::Array { .. }
    )
}

pub(super) fn rust_prop_preencode_stmt(
    field: &str,
    ty: &PropType,
    is_option: bool,
) -> Option<String> {
    if !rust_prop_needs_preencode(ty) {
        return None;
    }
    let encode_var = |var: &str| match ty {
        PropType::Point => format!(
            "{{\n                let arr = [NvValue::f64({var}.0 as f64), NvValue::f64({var}.1 as f64)];\n                let v = NvValue::array(&arr);\n                // SAFETY: `v` borrows `arr`, which outlives this call.\n                encode_bin_value_to_vec(unsafe {{ NvValueRef::from_raw(&v) }})?\n            }}"
        ),
        PropType::EdgeInsets => format!(
            "{{\n                let arr = [NvValue::f64({var}.0 as f64), NvValue::f64({var}.1 as f64), NvValue::f64({var}.2 as f64), NvValue::f64({var}.3 as f64)];\n                let v = NvValue::array(&arr);\n                // SAFETY: `v` borrows `arr`, which outlives this call.\n                encode_bin_value_to_vec(unsafe {{ NvValueRef::from_raw(&v) }})?\n            }}"
        ),
        PropType::Object { .. } => format!("{var}.to_bin_bytes()?"),
        PropType::Array { item } => match item.as_ref() {
            PropType::Object { .. } => format!(
                "{{\n                let encoded_items: Vec<Vec<u8>> = {var}.iter().map(|item| item.to_bin_bytes()).collect::<Result<Vec<_>, _>>()?;\n                let items: Vec<NvValue> = encoded_items.iter().map(|b| NvValue::from_bytes(b.as_slice())).collect();\n                let v = NvValue::array(&items);\n                // SAFETY: `v` borrows `items` and `encoded_items`, which outlive this call.\n                encode_bin_value_to_vec(unsafe {{ NvValueRef::from_raw(&v) }})?\n            }}"
            ),
            PropType::Point => format!(
                "{{\n                let encoded_items: Vec<Vec<u8>> = {var}.iter().map(|item| {{\n                    let arr = [NvValue::f64(item.0 as f64), NvValue::f64(item.1 as f64)];\n                    let v = NvValue::array(&arr);\n                    // SAFETY: `v` borrows `arr`, which outlives this call.\n                    encode_bin_value_to_vec(unsafe {{ NvValueRef::from_raw(&v) }})\n                }}).collect::<Result<Vec<_>, _>>()?;\n                let items: Vec<NvValue> = encoded_items.iter().map(|b| NvValue::from_bytes(b.as_slice())).collect();\n                let v = NvValue::array(&items);\n                // SAFETY: `v` borrows `items` and `encoded_items`, which outlive this call.\n                encode_bin_value_to_vec(unsafe {{ NvValueRef::from_raw(&v) }})?\n            }}"
            ),
            PropType::EdgeInsets => format!(
                "{{\n                let encoded_items: Vec<Vec<u8>> = {var}.iter().map(|item| {{\n                    let arr = [NvValue::f64(item.0 as f64), NvValue::f64(item.1 as f64), NvValue::f64(item.2 as f64), NvValue::f64(item.3 as f64)];\n                    let v = NvValue::array(&arr);\n                    // SAFETY: `v` borrows `arr`, which outlives this call.\n                    encode_bin_value_to_vec(unsafe {{ NvValueRef::from_raw(&v) }})\n                }}).collect::<Result<Vec<_>, _>>()?;\n                let items: Vec<NvValue> = encoded_items.iter().map(|b| NvValue::from_bytes(b.as_slice())).collect();\n                let v = NvValue::array(&items);\n                // SAFETY: `v` borrows `items` and `encoded_items`, which outlive this call.\n                encode_bin_value_to_vec(unsafe {{ NvValueRef::from_raw(&v) }})?\n            }}"
            ),
            _ => {
                let elem_expr = rust_nv_value_expr("item", item, true);
                format!(
                    "{{\n                let items: Vec<NvValue> = {var}.iter().map(|item| {elem_expr}).collect();\n                let v = NvValue::array(&items);\n                // SAFETY: `v` borrows `items`, which outlives this call.\n                encode_bin_value_to_vec(unsafe {{ NvValueRef::from_raw(&v) }})?\n            }}"
                )
            }
        },
        _ => unreachable!(),
    };
    if is_option {
        let body = encode_var("val");
        Some(format!(
            "let _bin_{field}: Option<Vec<u8>> = match self.{field}.as_ref() {{ Some(val) => Some({body}), None => None }};"
        ))
    } else {
        let body = encode_var(&format!("self.{field}"));
        Some(format!("let _bin_{field}: Vec<u8> = {body};"))
    }
}

pub(super) fn rust_prop_to_nv_value_expr(
    var: &str,
    _field: &str,
    ty: &PropType,
    is_ref: bool,
) -> String {
    let deref = if is_ref { format!("*{var}") } else { var.to_owned() };
    match ty {
        PropType::Bool => format!("NvValue::bool({deref})"),
        PropType::Int32 => format!("NvValue::i64({deref} as i64)"),
        PropType::Float => format!("NvValue::f64({deref} as f64)"),
        PropType::Double => format!("NvValue::f64({deref})"),
        PropType::String | PropType::ImageSource | PropType::Dimension | PropType::Mixed => {
            format!("NvValue::from_str({var}.as_str())")
        }
        PropType::Color => format!("NvValue::i64(({deref}).to_u32() as i64)"),
        PropType::StringEnum { .. } | PropType::IntEnum { .. } => {
            format!("NvValue::from({deref})")
        }
        PropType::Void | PropType::Promise { .. } | PropType::Callback { .. } => {
            "NvValue::null()".to_owned()
        }
        PropType::Point | PropType::EdgeInsets | PropType::Object { .. } | PropType::Array { .. } => {
            unreachable!("handled via rust_prop_preencode_stmt")
        }
    }
}
