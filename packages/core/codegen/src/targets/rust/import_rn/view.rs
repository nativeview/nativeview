//! Typed `view!` component emitter for `import_rn` Fabric components.
//!
//! Each imported component becomes one `#[nativeview_view::component]` whose props mirror the
//! RN spec (`Prop`/`OptProp`/`TextProp`/`OptTextProp`, `WithDefault` literals as `#[prop(default
//! = …)]`, required props through the typestate builder), whose events are typed
//! `Callback<Payload>` handlers, and whose body mounts one `nv.native_component` node through
//! `nativeview_native_component::NativeComponentView`. Components spreading RN `ViewProps` accept
//! `children`; the others are compile-time leaves.

use std::collections::HashSet;

use crate::writer::CodeWriter;

use crate::naming::{
    escape_c_like_string, rust_ident, sanitize_single_line_comment, strip_on_prefix,
    to_pascal_case,
};
use crate::schema::export::{DefaultValue, PropSpec, PropType, RnComponentSpec};

use super::types::rust_prop_type;

/// `#[component]` parameter names the generated body itself owns.
const RESERVED_PARAMS: [&str; 4] = ["children", "with", "style", "test_id"];

/// Allocates a unique `view!` parameter identifier for an RN prop or event, avoiding
/// `RESERVED_PARAMS`, `__nv*` prefixes, and previously allocated prop/event names
/// (`style` → `style_prop`, colliding `styleProp` → `style_prop_2`, ...).
fn alloc_param_ident(raw: &str, used: &mut HashSet<String>) -> String {
    let base = rust_ident(raw);
    if !base.starts_with("__nv") && used.insert(base.clone()) {
        return base;
    }
    let stem = base.strip_prefix("r#").unwrap_or(&base);
    let base_prop = if stem.ends_with("_prop") {
        stem.to_owned()
    } else {
        format!("{stem}_prop")
    };
    if used.insert(base_prop.clone()) {
        return base_prop;
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base_prop}_{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

/// RN string-shaped props travel as `TextProp` (accepts `&'static str`, `String`, signals).
fn is_text(ty: &PropType) -> bool {
    matches!(
        ty,
        PropType::String
            | PropType::ImageSource
            | PropType::Dimension
            | PropType::Mixed
            | PropType::Callback { .. }
    )
}

/// A `WithDefault<T, literal>` default as a Rust literal of exactly the prop's type.
fn default_literal(ty: &PropType, value: &DefaultValue) -> Option<String> {
    let float = |f: f64, suffix: &str| f.is_finite().then(|| format!("{f:?}_{suffix}"));
    match (ty, value) {
        (PropType::Bool, DefaultValue::Bool(b)) => Some(b.to_string()),
        (PropType::Int32, DefaultValue::Int(i)) => i32::try_from(*i).ok().map(|i| format!("{i}_i32")),
        (PropType::Float, DefaultValue::Int(i)) => float(*i as f64, "f32"),
        (PropType::Float, DefaultValue::Float(f)) => float(*f, "f32"),
        (PropType::Double, DefaultValue::Int(i)) => float(*i as f64, "f64"),
        (PropType::Double, DefaultValue::Float(f)) => float(*f, "f64"),
        (ty, DefaultValue::String(s)) if is_text(ty) => {
            Some(format!("\"{}\"", escape_c_like_string(s)))
        }
        _ => None,
    }
}

/// `WithDefault<T, v>` props (RN codegen marks them optional) become non-optional `view!` props
/// defaulting to `v`, like RN's generated C++ props; only default-less optional props stay `Opt*`.
fn has_default(prop: &PropSpec) -> bool {
    prop.default_value.as_ref().is_some_and(|d| *d != DefaultValue::Null)
}

fn optional_param(prop: &PropSpec) -> bool {
    (prop.optional || prop.nullable) && !has_default(prop)
}

fn emit_prop_param(out: &mut CodeWriter, pascal: &str, prop: &PropSpec, ident: &str) {
    if let Some(doc) = &prop.doc {
        for line in doc.lines() {
            writeln!(out, "        /// {}", sanitize_single_line_comment(line));
        }
    }
    let optional = optional_param(prop);
    let text = is_text(&prop.prop_type);
    let ty = match (optional, text) {
        (true, true) => "::nativeview_view::OptTextProp".to_owned(),
        (false, true) => "::nativeview_view::TextProp".to_owned(),
        (true, false) => format!(
            "::nativeview_view::OptProp<{}>",
            rust_prop_type(pascal, &prop.name, &prop.prop_type)
        ),
        (false, false) => format!(
            "::nativeview_view::Prop<{}>",
            rust_prop_type(pascal, &prop.name, &prop.prop_type)
        ),
    };
    let attr = if optional {
        "#[prop(default)] ".to_owned()
    } else {
        match &prop.default_value {
            None => String::new(),
            Some(value) => match default_literal(&prop.prop_type, value) {
                Some(lit) => format!("#[prop(default = {lit})] "),
                // Enum defaults live in the generated `Default` impl.
                None => "#[prop(default)] ".to_owned(),
            },
        }
    };
    writeln!(out, "        {attr}{ident}: {ty},");
}

fn prop_value_expr(prop: &PropSpec, ident: &str) -> String {
    let value = match (optional_param(prop), is_text(&prop.prop_type)) {
        (true, true) => return format!("{ident}.get().map(::std::borrow::Cow::into_owned)"),
        (true, false) => return format!("{ident}.get()"),
        (false, true) => format!("{ident}.get().into_owned()"),
        (false, false) => format!("{ident}.get()"),
    };
    // A defaulted param always sends its value into the `Option` field.
    if prop.optional || prop.nullable { format!("Some({value})") } else { value }
}

/// Appends the typed `view!` component of `spec` inside its generated `pub mod`.
pub(super) fn emit_view_component(out: &mut CodeWriter, spec: &RnComponentSpec, pascal: &str) {
    let accepts_children = spec.extends_view_props;
    let mut used: HashSet<String> = RESERVED_PARAMS.iter().map(|&s| s.to_owned()).collect();
    let prop_idents: Vec<String> = spec
        .props
        .iter()
        .map(|prop| alloc_param_ident(&prop.name, &mut used))
        .collect();
    let event_idents: Vec<String> = spec
        .events
        .iter()
        .map(|ev| alloc_param_ident(&ev.name, &mut used))
        .collect();

    writeln!(out);
    writeln!(
        out,
        "    /// Typed `view!` component mounting React Native Fabric component `{}` as one",
        sanitize_single_line_comment(&spec.component_name)
    );
    writeln!(
        out,
        "    /// `nv.native_component` node{}.",
        if accepts_children { " (accepts children)" } else { " (leaf)" }
    );
    writeln!(out, "    #[::nativeview_view::component]");
    writeln!(out, "    #[allow(clippy::too_many_arguments)]");
    writeln!(out, "    pub fn {pascal}(");
    for (prop, ident) in spec.props.iter().zip(&prop_idents) {
        emit_prop_param(out, pascal, prop, ident);
    }
    for (ev, ident) in spec.events.iter().zip(&event_idents) {
        if let Some(doc) = &ev.doc {
            for line in doc.lines() {
                writeln!(out, "        /// {}", sanitize_single_line_comment(line));
            }
        }
        let payload = if ev.payload.is_empty() {
            "()".to_owned()
        } else {
            format!("{pascal}{}Event", to_pascal_case(&strip_on_prefix(&ev.name)))
        };
        writeln!(
            out,
            "        #[prop(optional, strip_option, into)] {ident}: Option<::nativeview_native_component::Callback<{payload}>>,"
        );
    }
    writeln!(out, "        #[prop(default)] style: ::nativeview_view::OptProp<::nativeview_native_component::TypedStyle>,");
    writeln!(out, "        #[prop(default)] test_id: ::nativeview_view::OptTextProp,");
    writeln!(out, "        #[prop(default)] with: ::nativeview_view::ModifierList,");
    if accepts_children {
        writeln!(out, "        children: ::nativeview_view::ChildrenFn,");
    }
    writeln!(out, "    ) -> impl ::nativeview_view::View {{");
    writeln!(
        out,
        "        ::nativeview_native_component::NativeComponentView::new(COMPONENT_NAME, move || {{"
    );
    if spec.props.is_empty() {
        writeln!(out, "            {pascal}Props {{}}.encode_props()");
    } else {
        writeln!(out, "            {pascal}Props {{");
        for (prop, ident) in spec.props.iter().zip(&prop_idents) {
            writeln!(
                out,
                "                {}: {},",
                rust_ident(&prop.name),
                prop_value_expr(prop, ident)
            );
        }
        writeln!(out, "            }}");
        writeln!(out, "            .encode_props()");
    }
    writeln!(out, "        }})");
    for (ev, param) in spec.events.iter().zip(&event_idents) {
        let name = escape_c_like_string(&ev.name);
        if ev.payload.is_empty() {
            writeln!(out, "        .on_unit(\"{name}\", {param})");
        } else {
            let payload = format!("{pascal}{}Event", to_pascal_case(&strip_on_prefix(&ev.name)));
            writeln!(
                out,
                "        .on_payload(\"{name}\", {param}, {payload}::decode_bin)"
            );
        }
    }
    writeln!(out, "        .style(style)");
    writeln!(out, "        .test_id(test_id)");
    writeln!(out, "        .with(with)");
    if accepts_children {
        writeln!(out, "        .children(children)");
    }
    writeln!(out, "    }}");
}
