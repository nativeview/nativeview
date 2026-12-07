//! `syn` AST visitor judging every `Tone::solid` read by its real sink: Rust struct field
//! initializers, `let` bindings, assignments, method / function calls, `format!` / `write!` CSS
//! declarations, and `view!` macro prop/element token trees.

use std::collections::HashMap;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, ExprAssign, ExprCall, ExprField, ExprLit, ExprMethodCall, FieldValue, Ident,
    Item, Lit, Local, Macro, Member, Pat, Token,
};

/// Classification of the destination receiving a `.solid` color expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sink {
    Unknown,
    Fill,
    NonFill,
}

/// Returns 1-based line numbers of every `.solid` field read in `src` whose enclosing sink is not
/// a fill (`Sink::Fill`), skipping `#[cfg(test)]` items.
pub fn non_fill_solid_lines(src: &str) -> Vec<usize> {
    let Ok(file) = syn::parse_file(src) else {
        return Vec::new();
    };
    let mut visitor = SolidVisitor::default();
    visitor.visit_file(&file);
    visitor.bad_lines.sort_unstable();
    visitor.bad_lines.dedup();
    visitor.bad_lines
}

/// Classifies an identifier (struct field, `let` binding, method, function, `view!` prop, or CSS
/// property name) as a fill sink, a non-fill sink, or unknown. Zero heap allocation.
pub fn classify_name(name: &str) -> Sink {
    let mut has_fill = false;
    let mut has_non_fill = false;
    for word in name.split(['_', '-']) {
        if word.is_empty() {
            continue;
        }
        if word.eq_ignore_ascii_case("bg")
            || word.eq_ignore_ascii_case("background")
            || word.eq_ignore_ascii_case("fill")
        {
            has_fill = true;
        } else if word.eq_ignore_ascii_case("border")
            || word.eq_ignore_ascii_case("outline")
            || word.eq_ignore_ascii_case("stroke")
            || word.eq_ignore_ascii_case("fg")
            || word.eq_ignore_ascii_case("text")
            || word.eq_ignore_ascii_case("ink")
            || word.eq_ignore_ascii_case("ring")
            || word.eq_ignore_ascii_case("rail")
            || word.eq_ignore_ascii_case("dot")
            || word.eq_ignore_ascii_case("shadow")
            || word.eq_ignore_ascii_case("caret")
            || word.eq_ignore_ascii_case("decoration")
        {
            has_non_fill = true;
        }
    }
    if has_non_fill {
        Sink::NonFill
    } else if has_fill {
        Sink::Fill
    } else if name.eq_ignore_ascii_case("color") {
        Sink::NonFill
    } else {
        Sink::Unknown
    }
}

fn is_transparent_wrapper(name: &str) -> bool {
    matches!(
        name,
        "with_alpha"
            | "hex"
            | "into"
            | "from"
            | "clone"
            | "copied"
            | "cloned"
            | "Some"
            | "Ok"
            | "Err"
            | "unwrap_or"
            | "unwrap_or_else"
            | "map"
            | "map_or"
            | "and_then"
            | "or"
            | "or_else"
            | "then"
            | "then_some"
            | "alpha"
    )
}

fn has_cfg_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        if !a.path().is_ident("cfg") {
            return false;
        }
        let mut found = false;
        let _ = a.parse_nested_meta(|meta| {
            if meta.path.is_ident("test") {
                found = true;
            }
            Ok(())
        });
        found
    })
}

fn pat_ident(pat: &Pat) -> Option<String> {
    match pat {
        Pat::Ident(pi) => Some(pi.ident.to_string()),
        Pat::Type(pt) => pat_ident(&pt.pat),
        Pat::Reference(pr) => pat_ident(&pr.pat),
        _ => None,
    }
}

fn expr_target_name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Path(ep) => ep.path.segments.last().map(|s| s.ident.to_string()),
        Expr::Field(ef) => match &ef.member {
            Member::Named(id) => Some(id.to_string()),
            Member::Unnamed(_) => None,
        },
        _ => None,
    }
}

/// Classifies the CSS declaration immediately preceding `prefix` (slice up to a `{...}` format
/// placeholder).
fn css_decl_sink(prefix: &str) -> Sink {
    let start = prefix.rfind([';', '{', '"']).map_or(0, |i| i + 1);
    let decl = &prefix[start..];
    let Some((prop, _)) = decl.split_once(':') else {
        return Sink::Unknown;
    };
    classify_name(prop.trim())
}

struct FormatArg {
    name: Option<String>,
    expr: Expr,
}

impl Parse for FormatArg {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.peek(Ident) && input.peek2(Token![=]) && !input.peek2(Token![==]) {
            let ident: Ident = input.parse()?;
            let _eq: Token![=] = input.parse()?;
            let expr: Expr = input.parse()?;
            Ok(Self {
                name: Some(ident.to_string()),
                expr,
            })
        } else {
            Ok(Self {
                name: None,
                expr: input.parse()?,
            })
        }
    }
}

fn parse_format_placeholders(fmt: &str) -> (Vec<(usize, Sink)>, HashMap<String, Sink>) {
    let mut positional = Vec::new();
    let mut named: HashMap<String, Sink> = HashMap::new();
    let bytes = fmt.as_bytes();
    let mut i = 0;
    let mut next_pos = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if bytes.get(i + 1) == Some(&b'{') {
                i += 2;
                continue;
            }
            let Some(rel_end) = fmt[i + 1..].find('}') else {
                break;
            };
            let end = i + 1 + rel_end;
            let spec = &fmt[i + 1..end];
            let key = spec.split(':').next().unwrap_or("").trim();
            let sink = css_decl_sink(&fmt[..i]);
            if key.is_empty() {
                positional.push((next_pos, sink));
                next_pos += 1;
            } else if let Ok(idx) = key.parse::<usize>() {
                positional.push((idx, sink));
            } else {
                named
                    .entry(key.to_owned())
                    .and_modify(|s| {
                        if *s != Sink::NonFill && sink != Sink::Fill {
                            *s = sink;
                        }
                    })
                    .or_insert(sink);
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }
    (positional, named)
}

#[derive(Default)]
struct SolidVisitor {
    sinks: Vec<Sink>,
    bad_lines: Vec<usize>,
}

impl SolidVisitor {
    fn current_sink(&self) -> Sink {
        self.sinks.last().copied().unwrap_or(Sink::Unknown)
    }

    fn with_sink(&mut self, sink: Sink, f: impl FnOnce(&mut Self)) {
        self.sinks.push(sink);
        f(self);
        self.sinks.pop();
    }

    fn visit_format_macro(&mut self, tokens: TokenStream, skip_writer: bool) {
        let parser = Punctuated::<FormatArg, Token![,]>::parse_terminated;
        let Ok(args) = syn::parse::Parser::parse2(parser, tokens.clone()) else {
            self.visit_token_groups(tokens);
            return;
        };
        let mut iter = args.into_iter();
        if skip_writer && let Some(writer) = iter.next() {
            self.visit_expr(&writer.expr);
        }
        let Some(fmt_arg) = iter.next() else {
            return;
        };
        let fmt_str = match &fmt_arg.expr {
            Expr::Lit(ExprLit {
                lit: Lit::Str(s), ..
            }) => s.value(),
            _ => {
                self.visit_expr(&fmt_arg.expr);
                for rest in iter {
                    self.visit_expr(&rest.expr);
                }
                return;
            }
        };
        let (pos_sinks, named_sinks) = parse_format_placeholders(&fmt_str);
        let mut pos_idx = 0usize;
        for arg in iter {
            let sink = if let Some(ref name) = arg.name {
                named_sinks.get(name).copied().unwrap_or(Sink::Unknown)
            } else {
                let idx = pos_idx;
                pos_idx += 1;
                let mut resolved = None;
                for &(p_idx, p_sink) in &pos_sinks {
                    if p_idx == idx {
                        resolved = Some(match resolved {
                            None => p_sink,
                            Some(Sink::Fill) => p_sink,
                            Some(other) => other,
                        });
                    }
                }
                resolved.unwrap_or(Sink::Unknown)
            };
            self.with_sink(sink, |v| v.visit_expr(&arg.expr));
        }
    }

    /// Scans `view! { ... }` token trees: handles `prop: <expr>` pairs, nested element trees
    /// `Node(prop: val, [children])`, and Rust `{ expr }` / closure blocks inside `view!`.
    fn visit_view_tokens(&mut self, tokens: TokenStream) {
        let tts: Vec<TokenTree> = tokens.into_iter().collect();
        let mut start = 0usize;
        for i in 0..=tts.len() {
            let is_comma = i < tts.len()
                && matches!(&tts[i], TokenTree::Punct(p) if p.as_char() == ',');
            if i == tts.len() || is_comma {
                self.visit_view_segment(&tts[start..i]);
                start = i + 1;
            }
        }
    }

    fn visit_view_segment(&mut self, seg: &[TokenTree]) {
        if seg.is_empty() {
            return;
        }
        // `view!` prop: `ident : <value tokens>` (excluding `::` paths).
        if seg.len() >= 3
            && let TokenTree::Ident(ref key) = seg[0]
            && matches!(&seg[1], TokenTree::Punct(p) if p.as_char() == ':')
            && !matches!(&seg[2], TokenTree::Punct(p) if p.as_char() == ':')
        {
            let sink = classify_name(&key.to_string());
            let rest: TokenStream = seg[2..].iter().cloned().collect();
            self.with_sink(sink, |v| {
                if let Ok(expr) = syn::parse2::<Expr>(rest.clone()) {
                    v.visit_expr(&expr);
                } else {
                    v.visit_view_tokens(rest);
                }
            });
            return;
        }
        // Standalone brace interpolation `{ <expr or block> }`.
        if seg.len() == 1
            && let TokenTree::Group(ref g) = seg[0]
        {
            if g.delimiter() == Delimiter::Brace
                && let Ok(expr) = syn::parse2::<Expr>(TokenStream::from(seg[0].clone()))
            {
                self.visit_expr(&expr);
                return;
            }
            self.visit_view_tokens(g.stream());
            return;
        }
        let ts: TokenStream = seg.iter().cloned().collect();
        if let Ok(expr) = syn::parse2::<Expr>(ts) {
            self.visit_expr(&expr);
        } else {
            for tt in seg {
                if let TokenTree::Group(g) = tt {
                    self.visit_view_tokens(g.stream());
                }
            }
        }
    }

    fn visit_token_groups(&mut self, tokens: TokenStream) {
        let parser = Punctuated::<Expr, Token![,]>::parse_terminated;
        if let Ok(exprs) = syn::parse::Parser::parse2(parser, tokens.clone()) {
            for e in &exprs {
                self.visit_expr(e);
            }
            return;
        }
        for tt in tokens {
            if let TokenTree::Group(g) = tt {
                self.visit_token_groups(g.stream());
            }
        }
    }
}

impl<'ast> Visit<'ast> for SolidVisitor {
    fn visit_item(&mut self, item: &'ast Item) {
        let attrs = match item {
            Item::Const(i) => i.attrs.as_slice(),
            Item::Enum(i) => i.attrs.as_slice(),
            Item::Fn(i) => i.attrs.as_slice(),
            Item::Impl(i) => i.attrs.as_slice(),
            Item::Macro(i) => i.attrs.as_slice(),
            Item::Mod(i) => i.attrs.as_slice(),
            Item::Static(i) => i.attrs.as_slice(),
            Item::Struct(i) => i.attrs.as_slice(),
            Item::Trait(i) => i.attrs.as_slice(),
            Item::Type(i) => i.attrs.as_slice(),
            Item::Use(i) => i.attrs.as_slice(),
            _ => &[],
        };
        if has_cfg_test(attrs) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_expr_field(&mut self, ef: &'ast ExprField) {
        if matches!(&ef.member, Member::Named(id) if id == "solid")
            && self.current_sink() != Sink::Fill
        {
            self.bad_lines.push(ef.member.span().start().line);
        }
        self.visit_expr(&ef.base);
    }

    fn visit_field_value(&mut self, fv: &'ast FieldValue) {
        let sink = match &fv.member {
            Member::Named(id) => classify_name(&id.to_string()),
            Member::Unnamed(_) => Sink::Unknown,
        };
        self.with_sink(sink, |v| v.visit_expr(&fv.expr));
    }

    fn visit_local(&mut self, local: &'ast Local) {
        if let Some(ref init) = local.init {
            let sink = pat_ident(&local.pat)
                .map(|n| classify_name(&n))
                .unwrap_or(Sink::Unknown);
            self.with_sink(sink, |v| {
                v.visit_expr(&init.expr);
                if let Some((_, ref diverge)) = init.diverge {
                    v.visit_expr(diverge);
                }
            });
        }
    }

    fn visit_expr_assign(&mut self, assign: &'ast ExprAssign) {
        self.visit_expr(&assign.left);
        let sink = expr_target_name(&assign.left)
            .map(|n| classify_name(&n))
            .unwrap_or(Sink::Unknown);
        self.with_sink(sink, |v| v.visit_expr(&assign.right));
    }

    fn visit_expr_method_call(&mut self, mc: &'ast ExprMethodCall) {
        self.visit_expr(&mc.receiver);
        let name = mc.method.to_string();
        if is_transparent_wrapper(&name) {
            for arg in &mc.args {
                self.visit_expr(arg);
            }
        } else {
            let sink = classify_name(&name);
            self.with_sink(sink, |v| {
                for arg in &mc.args {
                    v.visit_expr(arg);
                }
            });
        }
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        self.visit_expr(&call.func);
        let fn_name = expr_target_name(&call.func);
        if fn_name
            .as_deref()
            .is_some_and(is_transparent_wrapper)
        {
            for arg in &call.args {
                self.visit_expr(arg);
            }
        } else {
            let sink = fn_name
                .as_deref()
                .map(classify_name)
                .unwrap_or(Sink::Unknown);
            self.with_sink(sink, |v| {
                for arg in &call.args {
                    v.visit_expr(arg);
                }
            });
        }
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        let name = mac
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        match name.as_str() {
            "view" => self.visit_view_tokens(mac.tokens.clone()),
            "format" => self.visit_format_macro(mac.tokens.clone(), false),
            "write" | "writeln" => self.visit_format_macro(mac.tokens.clone(), true),
            _ => self.visit_token_groups(mac.tokens.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_fill_sinks_across_rust_and_view_macros() {
        let src = r#"
            fn ok(theme: &Theme, active: bool) {
                let bg = if active { theme.status.accent.solid } else { theme.surface.base };
                let hover_bg = theme.status.accent.solid;
                let area_fill = with_alpha(theme.status.accent.solid, 48);
                let mut background = theme.surface.base;
                background = theme.status.accent.solid;
                let s = Swatch { bg: theme.status.accent.solid, fill: theme.status.danger.solid };
                p.fill_rounded_rect(0.0, 0.0, 10.0, 10.0, 4.0, with_alpha(theme.status.accent.solid, 44));
                let css = format!("background-color: {}; color: {};", theme.status.accent.solid, theme.status.accent.on_solid);
                let css2 = format!("fill: {f};", f = theme.status.accent.solid);
                let _ = ControlColors::solid(theme, theme.status.accent);
                let _v = view! {
                    Node(
                        bg: theme.status.accent.solid,
                        style: move || TypedStyle::new()
                            .bg(if active { theme.status.accent.solid } else { theme.surface.subtle }),
                        [
                            Node(fill: theme.status.success.solid),
                        ],
                    )
                };
            }
        "#;
        assert_eq!(non_fill_solid_lines(src), Vec::<usize>::new());
    }

    #[test]
    fn flags_non_fill_sinks_in_rust_format_and_view_macros() {
        let src = r#"
            fn bad(theme: &Theme, active: bool) {
                let border = theme.status.accent.solid;
                let mut stroke = theme.surface.base;
                stroke = theme.status.accent.solid;
                let s = Box { border_color: theme.status.accent.solid };
                let _ = TypedStyle::new()
                    .bg(theme.surface.base)
                    .border(1.0, theme.status.accent.solid)
                    .outline(2.0, theme.status.danger.solid)
                    .color(theme.status.warning.solid);
                let _ = format!("background-color: #000; border-color: {};", theme.status.accent.solid);
                let _ = format!("outline-color: {c};", c = theme.status.accent.solid);
                let _v = view! {
                    Node(
                        border_color: theme.status.accent.solid,
                        style: move || TypedStyle::new()
                            .bg(theme.surface.base)
                            .border(1.0, if active { theme.status.accent.solid } else { theme.border.default }),
                    )
                };
            }
        "#;
        let hits = non_fill_solid_lines(src);
        assert_eq!(
            hits.len(),
            10,
            "expected all 10 non-fill `.solid` sinks to be caught, got lines {hits:?}"
        );
    }

    #[test]
    fn skips_cfg_test_items_and_on_solid() {
        let src = r#"
            fn prod(t: &Theme) {
                let fg = t.status.accent.on_solid;
            }
            #[cfg(test)]
            mod tests {
                fn t(theme: &Theme) {
                    let border = theme.status.accent.solid;
                }
            }
        "#;
        assert_eq!(non_fill_solid_lines(src), Vec::<usize>::new());
    }
}
