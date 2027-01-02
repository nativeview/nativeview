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
///
/// Returns `Err` when `src` fails to parse with `syn::parse_file` so syntax errors never silently
/// bypass the guard.
pub fn non_fill_solid_lines(src: &str) -> Result<Vec<usize>, syn::Error> {
    let file = syn::parse_file(src)?;
    if crate::is_cfg_test_attr(&file.attrs) {
        return Ok(Vec::new());
    }
    let mut visitor = SolidVisitor::default();
    visitor.visit_file(&file);
    visitor.bad_lines.sort_unstable();
    visitor.bad_lines.dedup();
    Ok(visitor.bad_lines)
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

pub(super) fn item_has_cfg_test(item: &Item) -> bool {
    crate::source_files::item_attrs(item).is_some_and(crate::is_cfg_test_attr)
}

pub(super) fn impl_item_has_cfg_test(item: &syn::ImplItem) -> bool {
    let attrs: &[Attribute] = match item {
        syn::ImplItem::Const(i) => &i.attrs,
        syn::ImplItem::Fn(i) => &i.attrs,
        syn::ImplItem::Macro(i) => &i.attrs,
        syn::ImplItem::Type(i) => &i.attrs,
        _ => &[],
    };
    crate::is_cfg_test_attr(attrs)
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

/// The sink of a bound value: one for a name, one for each place of a tuple pattern.
#[derive(Clone)]
enum Bound {
    One(Sink),
    Each(Vec<Bound>),
}

impl Bound {
    fn of(pat: &Pat) -> Self {
        match pat {
            Pat::Tuple(tuple) => Self::Each(tuple.elems.iter().map(Self::of).collect()),
            Pat::Type(typed) => Self::of(&typed.pat),
            other => Self::One(pat_ident(other).map_or(Sink::Unknown, |name| classify_name(&name))),
        }
    }
}

/// Calls `visit` with each tail of `expr` and the sink it ends in: the arms of a `match` and the
/// branches of an `if` give their value to the same pattern, and a tuple gives each place its own.
/// Everything else in `expr` ends in no known sink.
fn each_tail<'e>(expr: &'e Expr, bound: &Bound, visit: &mut impl FnMut(Sink, Tail<'e>)) {
    match (expr, bound) {
        (_, Bound::One(sink)) => visit(*sink, Tail::Expr(expr)),
        (Expr::Tuple(tuple), Bound::Each(places)) if tuple.elems.len() == places.len() => {
            for (elem, place) in tuple.elems.iter().zip(places) {
                each_tail(elem, place, visit);
            }
        }
        (Expr::Match(m), _) => {
            visit(Sink::Unknown, Tail::Expr(&m.expr));
            for arm in &m.arms {
                if let Some((_, guard)) = &arm.guard {
                    visit(Sink::Unknown, Tail::Expr(guard));
                }
                each_tail(&arm.body, bound, visit);
            }
        }
        (Expr::If(i), _) => {
            visit(Sink::Unknown, Tail::Expr(&i.cond));
            each_block_tail(&i.then_branch, bound, visit);
            if let Some((_, other)) = &i.else_branch {
                each_tail(other, bound, visit);
            }
        }
        (Expr::Block(b), _) => each_block_tail(&b.block, bound, visit),
        (Expr::Paren(p), _) => each_tail(&p.expr, bound, visit),
        _ => visit(Sink::Unknown, Tail::Expr(expr)),
    }
}

fn each_block_tail<'e>(block: &'e syn::Block, bound: &Bound, visit: &mut impl FnMut(Sink, Tail<'e>)) {
    let Some((last, before)) = block.stmts.split_last() else {
        return;
    };
    for stmt in before {
        visit(Sink::Unknown, Tail::Stmt(stmt));
    }
    match last {
        syn::Stmt::Expr(tail, None) => each_tail(tail, bound, visit),
        stmt => visit(Sink::Unknown, Tail::Stmt(stmt)),
    }
}

enum Tail<'e> {
    Expr(&'e Expr),
    Stmt(&'e syn::Stmt),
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
        if let Ok(expr) = syn::parse2::<Expr>(ts.clone()) {
            self.visit_expr(&expr);
        } else if let Ok(stmts) = syn::parse::Parser::parse2(syn::Block::parse_within, ts) {
            for stmt in &stmts {
                self.visit_stmt(stmt);
            }
        } else {
            self.visit_fallback_tokens(seg, true);
        }
    }

    fn visit_token_groups(&mut self, tokens: TokenStream) {
        super::visit_macro_tokens_or_fallback(self, tokens, |this, tts| {
            this.visit_fallback_tokens(tts, false);
        });
    }

    fn visit_fallback_tokens(&mut self, tts: &[TokenTree], in_view: bool) {
        let mut i = 0usize;
        while i < tts.len() {
            // Ungrouped `.solid` field read (excluding `.solid(...)` method calls).
            if matches!(&tts[i], TokenTree::Punct(p) if p.as_char() == '.')
                && let Some(TokenTree::Ident(id)) = tts.get(i + 1)
                && id == "solid"
                && !matches!(tts.get(i + 2), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis)
            {
                if self.current_sink() != Sink::Fill {
                    self.bad_lines.push(id.span().start().line);
                }
                i += 2;
                continue;
            }
            // `Ident(...)` call in fallback stream: preserve call sink classification (e.g. `bg_box(...)`).
            if let TokenTree::Ident(id) = &tts[i]
                && let Some(TokenTree::Group(g)) = tts.get(i + 1)
                && g.delimiter() == Delimiter::Parenthesis
            {
                let name = id.to_string();
                let stream = g.stream();
                if is_transparent_wrapper(&name) {
                    if in_view {
                        self.visit_view_tokens(stream);
                    } else {
                        self.visit_token_groups(stream);
                    }
                } else {
                    let sink = classify_name(&name);
                    self.with_sink(sink, |v| {
                        if in_view {
                            v.visit_view_tokens(stream);
                        } else {
                            v.visit_token_groups(stream);
                        }
                    });
                }
                i += 2;
                continue;
            }
            if let TokenTree::Group(g) = &tts[i] {
                if g.delimiter() == Delimiter::Brace
                    && let Ok(expr) = syn::parse2::<Expr>(TokenStream::from(tts[i].clone()))
                {
                    self.visit_expr(&expr);
                } else if in_view {
                    self.visit_view_tokens(g.stream());
                } else {
                    self.visit_token_groups(g.stream());
                }
            }
            i += 1;
        }
    }
}

impl<'ast> Visit<'ast> for SolidVisitor {
    fn visit_item(&mut self, item: &'ast Item) {
        if item_has_cfg_test(item) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
        if impl_item_has_cfg_test(item) {
            return;
        }
        visit::visit_impl_item(self, item);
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
            each_tail(&init.expr, &Bound::of(&local.pat), &mut |sink, tail| {
                self.with_sink(sink, |v| match tail {
                    Tail::Expr(expr) => v.visit_expr(expr),
                    Tail::Stmt(stmt) => v.visit_stmt(stmt),
                });
            });
            if let Some((_, ref diverge)) = init.diverge {
                self.visit_expr(diverge);
            }
        }
    }

    fn visit_expr_assign(&mut self, assign: &'ast ExprAssign) {
        self.visit_expr(&assign.left);
        let sink = expr_target_name(&assign.left)
            .map(|n| classify_name(&n))
            .unwrap_or(Sink::Unknown);
        self.with_sink(sink, |v| v.visit_expr(&assign.right));
    }

    /// An equality test reads `solid` without painting it (`bg == theme.status.accent.solid`).
    fn visit_expr_binary(&mut self, bin: &'ast syn::ExprBinary) {
        if matches!(bin.op, syn::BinOp::Eq(_) | syn::BinOp::Ne(_)) {
            self.with_sink(Sink::Fill, |v| {
                v.visit_expr(&bin.left);
                v.visit_expr(&bin.right);
            });
        } else {
            visit::visit_expr_binary(self, bin);
        }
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
mod tests;
