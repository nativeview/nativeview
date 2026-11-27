//! Sink classification of `Tone::solid` reads for
//! [`crate::theme_hygiene::check_solid_only_as_fill`]: every `.solid` read is judged by where its
//! value lands (the struct field, `let` binding, assignment target, method argument or function
//! it initializes, or the CSS declaration its format placeholder sits in), never by nearby text.

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, LitStr, Member, Pat, Token};

/// Rust sink names (exact, or a `_bg` / `_fill` / `_background` suffix), CSS properties, and CSS
/// custom properties (`--*-fill` / `--*-bg`) a tone's `solid` may flow into: fills only.
const FILL_NAMES: &[&str] = &["bg", "background", "background_color", "fill"];
const FILL_SUFFIXES: &[&str] = &["_bg", "_fill", "_background", "-fill", "-bg"];
const FILL_PROPERTIES: &[&str] = &["background", "background-color", "fill"];

/// Macros whose first string literal is a `format!` template with positional / named arguments.
const FORMAT_MACROS: &[&str] =
    &["format", "format_args", "write", "writeln", "print", "println", "eprint", "eprintln"];

/// A `.solid` read whose sink is not a fill: 1-based line and the sink it lands in (`?` if none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolidMisuse {
    pub line: usize,
    pub sink: String,
}

/// Every `.solid` read in `src` that does not land in a fill. Unparseable sources report line 1.
pub fn solid_misuses(src: &str) -> Vec<SolidMisuse> {
    let Ok(file) = syn::parse_file(src) else {
        return vec![SolidMisuse { line: 1, sink: "unparseable source".to_owned() }];
    };
    let mut scan = SinkScan::default();
    scan.visit_file(&file);
    scan.out
}

/// `true` when a value landing in `sink` is painted as a fill.
pub fn is_fill_sink(sink: &str) -> bool {
    FILL_NAMES.contains(&sink) || FILL_PROPERTIES.contains(&sink) || FILL_SUFFIXES.iter().any(|s| sink.ends_with(s))
}

/// CSS property of the declaration containing byte `pos` of a style/format template, if any.
pub fn declaration_property(template: &str, pos: usize) -> Option<String> {
    let before = template.get(..pos)?;
    let start = before.rfind([';', '{', '}']).map_or(0, |i| i + 1);
    let decl = &before[start..];
    let (prop, _) = decl.split_once(':')?;
    let prop: String = prop.trim().chars().map(|c| c.to_ascii_lowercase()).collect();
    (!prop.is_empty() && prop.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')).then_some(prop)
}

/// A `{…}` placeholder of a template: byte offset of `{` and its argument spec (before `:`).
fn placeholders(template: &str) -> Vec<(usize, &str)> {
    let bytes = template.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' if bytes.get(i + 1) == Some(&b'{') => i += 2,
            b'}' if bytes.get(i + 1) == Some(&b'}') => i += 2,
            b'{' => {
                let Some(len) = template[i + 1..].find('}') else { break };
                let inner = &template[i + 1..i + 1 + len];
                let spec = if inner.contains('.') { inner } else { inner.split(':').next().unwrap_or("") };
                out.push((i, spec.trim()));
                i += len + 2;
            }
            _ => i += 1,
        }
    }
    out
}

/// `true` for an expression text reading a tone's `solid` field (not `on_solid`, not `solid(`).
fn reads_solid(text: &str) -> bool {
    text.match_indices(".solid").any(|(i, _)| {
        let after = text.as_bytes().get(i + ".solid".len());
        after.is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_' && *c != b'(')
    })
}

#[derive(Default)]
struct SinkScan {
    sinks: Vec<Option<String>>,
    out: Vec<SolidMisuse>,
}

impl SinkScan {
    fn with(&mut self, sink: Option<String>, f: impl FnOnce(&mut Self)) {
        self.sinks.push(sink);
        f(self);
        self.sinks.pop();
    }

    fn current(&self) -> Option<String> {
        self.sinks.last().cloned().flatten()
    }

    fn judge(&mut self, line: usize, sink: Option<String>) {
        let sink = sink.unwrap_or_else(|| "?".to_owned());
        if !is_fill_sink(&sink) {
            self.out.push(SolidMisuse { line, sink });
        }
    }

    /// Inline `{expr.solid…}` interpolations of a style string (rsx), judged by their declaration.
    fn judge_literal(&mut self, lit: &LitStr, fallback: Option<String>) {
        let value = lit.value();
        for (pos, spec) in placeholders(&value) {
            if reads_solid(spec) {
                let line = lit.span().start().line + value[..pos].matches('\n').count();
                self.judge(line, declaration_property(&value, pos).or_else(|| fallback.clone()));
            }
        }
    }

    /// `format!`-like arguments, each visited under the CSS property its placeholder sits in.
    fn format_args(&mut self, tokens: TokenStream) -> bool {
        let Ok(args) = syn::parse::Parser::parse2(Punctuated::<Expr, Token![,]>::parse_terminated, tokens) else {
            return false;
        };
        let args: Vec<Expr> = args.into_iter().collect();
        let Some(tpl_at) = args.iter().position(|a| matches!(a, Expr::Lit(l) if matches!(l.lit, syn::Lit::Str(_)))) else {
            args.iter().for_each(|a| self.visit_expr(a));
            return true;
        };
        let Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(tpl), .. }) = &args[tpl_at] else { return true };
        let template = tpl.value();
        let (mut next, mut positional, mut named) = (0usize, Vec::new(), Vec::new());
        for (pos, spec) in placeholders(&template) {
            let property = declaration_property(&template, pos);
            if spec.is_empty() {
                positional.push((next, property));
                next += 1;
            } else if let Ok(index) = spec.parse::<usize>() {
                positional.push((index, property));
            } else {
                named.push((spec.to_owned(), property));
            }
        }
        args[..tpl_at].iter().for_each(|a| self.visit_expr(a));
        let mut index = 0;
        for arg in &args[tpl_at + 1..] {
            if let Expr::Assign(assign) = arg {
                let name = place_name(&assign.left);
                let property = named.iter().find(|(n, _)| name.as_deref() == Some(n.as_str())).and_then(|(_, p)| p.clone());
                self.with(property.or_else(|| self.current()), |s| s.visit_expr(&assign.right));
            } else {
                let property = positional.iter().find(|(i, _)| *i == index).and_then(|(_, p)| p.clone());
                self.with(property.or_else(|| self.current()), |s| s.visit_expr(arg));
                index += 1;
            }
        }
        true
    }

    /// Token-level scan of macros that are not `format!`-like (`rsx!`, `vec!`): `key: value`
    /// attribute runs give the sink, style literals are judged per declaration.
    fn scan_tokens(&mut self, tokens: TokenStream) {
        let trees: Vec<TokenTree> = tokens.into_iter().collect();
        let mut key: Option<String> = None;
        let mut i = 0;
        while i < trees.len() {
            let punct = |j: usize, c: char| matches!(trees.get(j), Some(TokenTree::Punct(p)) if p.as_char() == c);
            match &trees[i] {
                TokenTree::Ident(id) if punct(i + 1, ':') && !punct(i + 2, ':') => key = Some(id.to_string()),
                TokenTree::Ident(id) if punct(i + 1, '!') && FORMAT_MACROS.contains(&id.to_string().as_str()) => {
                    if let Some(TokenTree::Group(g)) = trees.get(i + 2) {
                        let sink = key.clone().or_else(|| self.current());
                        let stream = g.stream();
                        let parsed = std::cell::Cell::new(false);
                        self.with(sink, |s| parsed.set(s.format_args(stream.clone())));
                        if !parsed.get() {
                            self.scan_group(stream, &key);
                        }
                        i += 3;
                        continue;
                    }
                }
                TokenTree::Punct(p) if p.as_char() == ',' || p.as_char() == ';' => key = None,
                TokenTree::Punct(p) if p.as_char() == '.' => {
                    let solid = matches!(trees.get(i + 1), Some(TokenTree::Ident(id)) if id == "solid");
                    let call = matches!(trees.get(i + 2), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis);
                    if solid && !call {
                        let line = trees[i + 1].span().start().line;
                        self.judge(line, key.clone().or_else(|| self.current()));
                    }
                }
                TokenTree::Literal(lit) => {
                    if let Ok(lit) = syn::parse2::<LitStr>(TokenTree::Literal(lit.clone()).into()) {
                        self.judge_literal(&lit, key.clone().or_else(|| self.current()));
                    }
                }
                TokenTree::Group(g) => self.scan_group(g.stream(), &key),
                _ => {}
            }
            i += 1;
        }
    }

    fn scan_group(&mut self, stream: TokenStream, key: &Option<String>) {
        let sink = key.clone().or_else(|| self.current());
        self.with(sink, |s| s.scan_tokens(stream));
    }
}

fn pat_name(pat: &Pat) -> Option<String> {
    match pat {
        Pat::Ident(p) => Some(p.ident.to_string()),
        Pat::Type(t) => pat_name(&t.pat),
        _ => None,
    }
}

fn place_name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Field(f) => match &f.member {
            Member::Named(id) => Some(id.to_string()),
            Member::Unnamed(_) => None,
        },
        Expr::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        _ => None,
    }
}

impl<'ast> Visit<'ast> for SinkScan {
    fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
        self.with(Some(f.sig.ident.to_string()), |s| visit::visit_item_fn(s, f));
    }

    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        self.with(Some(f.sig.ident.to_string()), |s| visit::visit_impl_item_fn(s, f));
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        self.with(pat_name(&local.pat), |s| visit::visit_local(s, local));
    }

    fn visit_field_value(&mut self, fv: &'ast syn::FieldValue) {
        let name = match &fv.member {
            Member::Named(id) => Some(id.to_string()),
            Member::Unnamed(_) => None,
        };
        self.with(name, |s| visit::visit_field_value(s, fv));
    }

    fn visit_expr_assign(&mut self, a: &'ast syn::ExprAssign) {
        self.visit_expr(&a.left);
        self.with(place_name(&a.left), |s| s.visit_expr(&a.right));
    }

    fn visit_expr_method_call(&mut self, m: &'ast syn::ExprMethodCall) {
        self.visit_expr(&m.receiver);
        let method = Some(m.method.to_string());
        for arg in &m.args {
            self.with(method.clone(), |s| s.visit_expr(arg));
        }
    }

    fn visit_expr_field(&mut self, f: &'ast syn::ExprField) {
        if matches!(&f.member, Member::Named(id) if id == "solid") {
            let line = f.member.span().start().line;
            self.judge(line, self.current());
        }
        visit::visit_expr_field(self, f);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        let name = m.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default();
        if !(FORMAT_MACROS.contains(&name.as_str()) && self.format_args(m.tokens.clone())) {
            self.scan_tokens(m.tokens.clone());
        }
    }
}
