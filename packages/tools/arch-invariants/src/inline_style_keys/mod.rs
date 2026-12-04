//! Repo-wide zero-tolerance ban on author-facing inline CSS `style:` attributes in `rsx!` /
//! `view!` macros and string-typed `style` component props (zero runtime CSS string parser).
//!
//! All styling in NV flows through typed [`TypedStyle`] (`style: TypedStyle::new()...` in `view!`,
//! `nv_style: TypedStyle::new()...` in `rsx!`), numeric standalone attributes (`width`, `padding`,
//! `opacity`, `z_index`, ...), or typed `TableAttr` / `Modifier` writers.

mod rsx_walk;
mod view_walk;

use proc_macro2::TokenTree;
use syn::visit::{self, Visit};
use syn::{FnArg, ItemFn, ItemStruct, LitStr, Macro, Pat, Type, TypeParamBound};

use crate::{is_self_invariant_file, line_at, RepoIndex, Violation};
use rsx_walk::{scan_macro_for_nested_rsx, scan_rsx_children};
use view_walk::scan_view_children;

/// Roots holding RSX / `view!` UI code (production, tests, examples, and hosts).
const UI_SOURCE_ROOTS: &[&str] = &["packages", "examples", "hosts"];

/// Scans one parsed Rust file for banned inline CSS `style:` attributes in `rsx!` and `view!`
/// (including `"style":`, `r#style:`, and macros nested inside outer macros like `vec!` /
/// `macro_rules!`), embedded `rsx!`/`view!` doc snippets using inline CSS `style:`, and
/// string-typed `style` props on `#[component]` / `#[derive(Props)]`.
pub fn scan_banned_inline_style(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    let mut visitor = InlineStyleBanVisitor { rel, raw, out };
    visitor.visit_file(ast);
}

/// Repo-wide zero-tolerance check across `packages/`, `examples/`, and `hosts/`.
pub fn check_no_inline_css_style_attrs(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    for rel in UI_SOURCE_ROOTS.iter().flat_map(|root| idx.rs_files_under(root)) {
        if is_self_invariant_file(&rel) {
            continue;
        }
        let Some(parsed) = idx.parse_rust_if_contains(&rel, "style") else {
            continue;
        };
        scan_banned_inline_style(&rel, &parsed.raw, &parsed.ast, &mut out);
    }
    out
}

struct InlineStyleBanVisitor<'a> {
    rel: &'a str,
    raw: &'a str,
    out: &'a mut Vec<Violation>,
}

impl<'ast> Visit<'ast> for InlineStyleBanVisitor<'_> {
    fn visit_macro(&mut self, mac: &'ast Macro) {
        let tokens: Vec<TokenTree> = mac.tokens.clone().into_iter().collect();
        match mac
            .path
            .segments
            .last()
            .map(|seg| seg.ident.to_string())
            .as_deref()
        {
            Some("rsx") => scan_rsx_children(self.rel, self.raw, &tokens, self.out),
            Some("view") => scan_view_children(self.rel, self.raw, &tokens, self.out),
            _ => scan_macro_for_nested_rsx(self.rel, self.raw, &tokens, self.out),
        }
        visit::visit_macro(self, mac);
    }

    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        let is_component = item.attrs.iter().any(|attr| {
            attr.path()
                .segments
                .last()
                .is_some_and(|seg| seg.ident == "component")
        });
        if is_component {
            for input in &item.sig.inputs {
                if let FnArg::Typed(pat_ty) = input
                    && pat_is_ident(&pat_ty.pat, "style")
                    && type_is_string_like(&pat_ty.ty)
                {
                    let line = pat_ty.pat.span_line();
                    self.out.push(Violation::new(
                        self.rel,
                        line,
                        line_at(self.raw, line),
                        "#[component] string-typed `style` prop is banned; use `TypedStyle` (e.g. `style: Prop<TypedStyle>` / `Option<TypedStyle>` or `nv_style: Option<TypedStyle>`)",
                    ));
                }
            }
        }
        visit::visit_item_fn(self, item);
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        if has_props_derive(&item.attrs) {
            for field in &item.fields {
                if field
                    .ident
                    .as_ref()
                    .is_some_and(|id| ident_eq_unraw(id, "style"))
                    && type_is_string_like(&field.ty)
                {
                    let line = field.ident.as_ref().map_or(1, |id| id.span().start().line);
                    self.out.push(Violation::new(
                        self.rel,
                        line,
                        line_at(self.raw, line),
                        "#[derive(Props)] string-typed `style` field is banned; use `TypedStyle` (e.g. `style: Option<TypedStyle>` or `nv_style: Option<TypedStyle>`)",
                    ));
                }
            }
        }
        visit::visit_item_struct(self, item);
    }

    fn visit_lit_str(&mut self, lit: &'ast LitStr) {
        let val = lit.value();
        if (val.contains("rsx!") || val.contains("view!"))
            && contains_banned_style_attr_snippet(&val)
        {
            let line = lit.span().start().line;
            self.out.push(Violation::new(
                self.rel,
                line,
                line_at(self.raw, line),
                "embedded RSX/view! snippet uses banned inline CSS `style:` attribute; migrate example to `TypedStyle::new()...`",
            ));
        }
    }
}

trait SpanLine {
    fn span_line(&self) -> usize;
}

impl SpanLine for Pat {
    fn span_line(&self) -> usize {
        use syn::spanned::Spanned;
        self.span().start().line
    }
}

fn ident_eq_unraw(id: &syn::Ident, name: &str) -> bool {
    let raw = id.to_string();
    raw.strip_prefix("r#").unwrap_or(&raw) == name
}

fn pat_is_ident(pat: &Pat, name: &str) -> bool {
    match pat {
        Pat::Ident(pi) => ident_eq_unraw(&pi.ident, name),
        _ => false,
    }
}

fn has_props_derive(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("derive") {
            return false;
        }
        let mut found = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.segments.last().is_some_and(|s| s.ident == "Props") {
                found = true;
            }
            Ok(())
        });
        found
    })
}

/// Returns `true` for `String`, `str`, `&str`, `TextProp`, `OptTextProp`, `FlatStr`,
/// `Cow<..., str>`, `Box<str>`, `Arc<str>`, `Rc<str>`, `impl IntoTextProp` / `impl Into<String>`,
/// and wrapper types (`Option`, `Prop`, `OptProp`, `Signal`, `ReadSignal`, `LocalSignal`, `Memo`)
/// wrapping any of them.
fn type_is_string_like(ty: &Type) -> bool {
    match ty {
        Type::Reference(tr) => type_is_string_like(&tr.elem),
        Type::Group(tg) => type_is_string_like(&tg.elem),
        Type::Paren(tp) => type_is_string_like(&tp.elem),
        Type::ImplTrait(it) => it.bounds.iter().any(|bound| {
            let TypeParamBound::Trait(tb) = bound else {
                return false;
            };
            let Some(last) = tb.path.segments.last() else {
                return false;
            };
            let ident = last.ident.to_string();
            if matches!(ident.as_str(), "IntoTextProp" | "IntoOptTextProp") {
                return true;
            }
            if matches!(ident.as_str(), "Into" | "AsRef")
                && let syn::PathArguments::AngleBracketed(args) = &last.arguments
            {
                return args.args.iter().any(|arg| {
                    matches!(arg, syn::GenericArgument::Type(inner) if type_is_string_like(inner))
                });
            }
            false
        }),
        Type::Path(tp) => {
            let Some(last) = tp.path.segments.last() else {
                return false;
            };
            let ident = last.ident.to_string();
            if matches!(
                ident.as_str(),
                "String" | "str" | "TextProp" | "OptTextProp" | "FlatStr"
            ) {
                return true;
            }
            if matches!(
                ident.as_str(),
                "Option"
                    | "Box"
                    | "Arc"
                    | "Rc"
                    | "Cow"
                    | "Prop"
                    | "OptProp"
                    | "Signal"
                    | "ReadSignal"
                    | "LocalSignal"
                    | "Memo"
            ) && let syn::PathArguments::AngleBracketed(args) = &last.arguments
            {
                return args.args.iter().any(|arg| {
                    matches!(arg, syn::GenericArgument::Type(inner) if type_is_string_like(inner))
                });
            }
            false
        }
        _ => false,
    }
}

/// Detects `style:` / `"style":` / `r#style:` followed by a string literal, `format!`, `concat!`,
/// or `String::from` (optionally behind `&` or a `move ||` closure) inside embedded `rsx!` /
/// `view!` code snippets, ignoring `nv_style:` and typed props like `style: TypedStyle::new()` or
/// `style: ImpactStyle::Medium`.
fn contains_banned_style_attr_snippet(val: &str) -> bool {
    let bytes = val.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let Some(rel_idx) = val[i..].find("style") else {
            break;
        };
        let start = i + rel_idx;
        let after = start + "style".len();
        let prev_ok = start == 0
            || !is_ident_byte(bytes[start - 1])
            || (start >= 2 && &bytes[start - 2..start] == b"r#");
        let mut cur = after;
        let is_quoted_key =
            cur < bytes.len() && bytes[cur] == b'"' && start > 0 && bytes[start - 1] == b'"';
        if is_quoted_key {
            cur += 1;
        }
        if prev_ok {
            while cur < bytes.len() && bytes[cur].is_ascii_whitespace() {
                cur += 1;
            }
            if cur < bytes.len() && bytes[cur] == b':' && bytes.get(cur + 1) != Some(&b':') {
                if is_quoted_key {
                    return true;
                }
                let mut rest = val[cur + 1..].trim_start();
                if let Some(stripped) = rest.strip_prefix('&') {
                    rest = stripped.trim_start();
                }
                if let Some(stripped) = rest.strip_prefix("move")
                    && stripped.starts_with(|c: char| c.is_ascii_whitespace() || c == '|')
                {
                    rest = stripped.trim_start();
                }
                if let Some(after_open) = rest.strip_prefix('|')
                    && let Some(close) = after_open.find('|')
                {
                    rest = after_open[close + 1..].trim_start();
                }
                if let Some(stripped) = rest.strip_prefix('{') {
                    rest = stripped.trim_start();
                }
                if rest.starts_with('"')
                    || rest.starts_with("r\"")
                    || rest.starts_with("r#")
                    || rest.starts_with("format!")
                    || rest.starts_with("std::format!")
                    || rest.starts_with("::std::format!")
                    || rest.starts_with("concat!")
                    || rest.starts_with("String::from")
                {
                    return true;
                }
            }
        }
        i = after;
    }
    false
}

use nativeview_progress_schema::is_ident_byte;

#[cfg(test)]
mod tests {
    use super::scan_banned_inline_style;

    fn violations_for(src: &str) -> Vec<crate::Violation> {
        let ast = syn::parse_file(src).expect("valid rust");
        let mut out = Vec::new();
        scan_banned_inline_style("test.rs", src, &ast, &mut out);
        out
    }

    #[test]
    fn flags_rsx_style_attrs_bypasses_string_props_and_embedded_rsx_snippets() {
        let bad = r###"
#[component]
pub fn Card(
    #[props(default)] style: Option<String>,
) -> Element {
    let list = vec![rsx! {
        view {
            "style": "width: 100%;",
            div { r#style: "color: red;" }
            text { style: format!("padding: 4px;") }
        }
    }];
    let _ = list;
    rsx! {
        view {
            style: "width: 100%; background-color: #000;",
        }
    }
}

macro_rules! sneaky {
    () => {
        rsx! { view { style: "margin: 0;" } }
    };
}

#[derive(Props, Clone, PartialEq)]
struct LegacyProps<'a> {
    style: Cow<'a, str>,
}

#[derive(Props, Clone, PartialEq)]
struct RefProps {
    style: Option<&'static str>,
}

#[derive(Props, Clone, PartialEq)]
struct BoxProps {
    style: Box<str>,
}

const DOC_A: &str = r#"rsx! { view { style:"padding: 8px;" } }"#;
const DOC_B: &str = r##"rsx! { view { style: r#"padding: 8px;"# } }"##;
const DOC_C: &str = r#"rsx! { view { style: format!("padding: {}px;", 8) } }"#;
"###;
        let v = violations_for(bad);
        assert_eq!(v.len(), 12, "expected 12 violations, got: {v:#?}");
    }

    #[test]
    fn flags_punct_spacing_alternate_delimiters_shorthand_and_raw_prop_bypasses() {
        let bad = r###"
#[component]
pub fn RawProp(r#style: String) -> Element {
    let style = "width: 100%;";
    let list = vec![
        rsx!(view { style:&"width: 100%;" }),
        rsx![div { style: ::std::format!("padding: {}px;", 4) }],
        rsx! {
            rsx!(span { style, })
            view { r#style, }
        },
    ];
    let _ = (list, style, r#style);
    rsx! { view {} }
}

#[derive(Props, Clone, PartialEq)]
struct RawStructProps {
    r#style: Option<String>,
}
"###;
        let v = violations_for(bad);
        assert_eq!(v.len(), 6, "expected 6 bypass violations, got: {v:#?}");
    }

    #[test]
    fn permits_typed_nv_style_component_enum_props_and_struct_literals_in_closures() {
        let ok = r##"
#[component]
pub fn Card(#[props(default)] nv_style: Option<TypedStyle>, style: ImpactStyle) -> Element {
    let js = r#"new Intl.NumberFormat(locale, { style: "currency", currency })"#;
    let doc_ok = r#"rsx! { Card { style: ImpactStyle::Medium, nv_style: TypedStyle::new().padding(8.0) } }"#;
    let _ = (js, doc_ok);
    rsx! {
        Card {
            style,
            view {
                nv_style: TypedStyle::new().width_pct(100.0).merge_opt(nv_style.as_ref()),
                onclick: move |_| {
                    let opts = Opts { style: ImpactStyle::Heavy };
                    let _ = opts;
                },
                text { "clean" }
            }
        }
        Card { style: ImpactStyle::Medium }
    }
}
"##;
        let v = violations_for(ok);
        assert!(v.is_empty(), "expected 0 violations, got: {v:#?}");
    }

    #[test]
    fn flags_view_macro_inline_css_nested_macros_snippets_and_view_component_string_props() {
        let bad = r###"
#[nativeview_view_macros::component]
pub fn BadViewCard(
    style: TextProp,
) -> impl View {
    let list = vec![view! {
        Node(style: "display: flex; gap: 8px;") {
            LeafNode(r#style: "color: red;")
            Text("hi", style: format!("padding: {}px;", 4))
            Node("style": my_typed_style)
            Node(style: move || "background: black;")
            Node(style: Some(String::from("margin: 0;")))
            Dialog(content: move || view! {
                Node(style: ::std::format!("width: 100%;"))
            })
        }
    }];
    let _ = list;
    view! {
        if ready {
            Node(style: &"opacity: 0.5;")
        } else {
            match mode {
                Mode::A => Node(style: "gap: 4px;".to_owned()),
                Mode::B => {
                    for item in items key item.id {
                        Text("x", style: concat!("color: ", "blue"))
                    }
                }
            }
        }
    }
}

#[nativeview_view::component]
pub fn BadOptTextProp(style: OptTextProp) -> impl View {
    view! { Node() }
}

#[component]
pub fn BadPropString(style: Prop<String>) -> impl View {
    view! { Node() }
}

macro_rules! sneaky_view {
    () => {
        view! { Node(style: "margin: 0;") }
    };
}

const VIEW_DOC_A: &str = r#"view! { Node(style: "display: flex;") }"#;
const VIEW_DOC_B: &str = r#"view! { Node(style: format!("padding: {}px;", 8)) }"#;
const VIEW_DOC_C: &str = r#"view! { Node(style: move || "color: red;") }"#;
"###;
        let v = violations_for(bad);
        assert_eq!(v.len(), 17, "expected 17 view! violations, got: {v:#?}");
        assert!(
            v.iter().all(|item| item.reason.contains("TypedStyle")),
            "all violations must guide toward TypedStyle: {v:#?}"
        );
    }

    #[test]
    fn permits_valid_view_typed_style_closures_variables_and_typed_component_props() {
        let ok = r##"
#[nativeview_view_macros::component]
pub fn CleanCard(
    #[prop(optional)] style: OptProp<TypedStyle>,
    tone: ImpactStyle,
) -> impl View {
    let row_style = TypedStyle::new().flex_row().gap(8.0);
    let doc_ok = r#"view! { Node(style: TypedStyle::new().padding(8.0)) { Text("ok") } }"#;
    let _ = (doc_ok, tone);
    view! {
        Node(
            test_id: "card-root",
            style: move || {
                let pad = 12.0;
                TypedStyle::new()
                    .flex_col()
                    .padding(pad)
                    .merge_opt(style.get().as_ref())
            },
        ) {
            LeafNode(style: TypedStyle::new().width_px(20.0).height_px(20.0))
            Text("Count: {count}", style: row_style.clone())
            Card(style: ImpactStyle::Medium, on_press: move |_| {
                let opts = Opts { style: "not a view attr" };
                let _ = opts;
            })
            if show {
                Node(style: style_sig) {
                    for entry in items key (entry.0, entry.1.clone()) {
                        Node(style: TypedStyle::new().padding(4.0))
                    }
                }
            }
        }
    }
}

#[component]
pub fn PlainTyped(style: TypedStyle) -> impl View {
    view! { Node(style: style) }
}
"##;
        let v = violations_for(ok);
        assert!(v.is_empty(), "expected 0 violations for clean view!, got: {v:#?}");
    }
}
