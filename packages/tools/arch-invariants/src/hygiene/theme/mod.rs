//! Unified-theme source hygiene for every themed UI crate: colors come from `nativeview_ui::Theme`
//! tokens only, a tone's `solid` is only ever a fill, and themed hosts read the mounted theme mode
//! directly instead of scraping the rendered tree.

pub mod solid_sinks;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, ExprCall, ExprLit, ExprMethodCall, ExprStruct, Ident, ImplItem, Item, Lit,
    LitStr, Macro, Token,
};

use nativeview_abi::contains_ignore_ascii_case;
use crate::{RepoIndex, Violation};

/// Source roots whose colors must all come from `nativeview_ui::Theme`.
pub const THEMED_SOURCE_DIRS: &[&str] = &[
    "packages/framework/ui/src",
    "packages/framework/docs/src",
    "examples/nativeview-docs-site/src",
    "examples/studio-workspace/src",
    "examples/kitchen-sink/src",
    "examples/fullstack-issues/client/src",
    "packages/tools/cli/src/docs",
];

/// Files that legitimately hold color literals: the theme token generator itself, the standalone
/// GitHub README dark/light SVG exporter (which matches GitHub's fixed Markdown canvas), and the
/// Apple Keynote marketing bento palette (used for static 2x Retina dark/light/OG PNG exports).
const LITERAL_EXEMPT: &[&str] = &[
    "packages/framework/ui/src/theme/",
    "examples/nativeview-docs-site/src/bin/nativeview_docs_site/readme_svgs.rs",
    "examples/nativeview-docs-site/src/bento/mod.rs",
];

/// Files allowed to pair `solid` freely: the theme generator and the role table that defines
/// the pairings every component paints through.
const SOLID_EXEMPT: &[&str] = &[
    "packages/framework/ui/src/theme/",
    "packages/framework/ui/src/components/roles.rs",
];

const STALE_THEME_NAMES: &[&str] = &["DocsTheme", "UiTheme", "UiPalette"];

const MSG_CSS_LITERAL: &str = "CSS color literal; use a `Theme` token";
const MSG_RGBA_LITERAL: &str = "hardcoded `ColorRgba`; use a `Theme` token";
const MSG_HEX_ALLOC: &str = "per-render hex allocation; pass the `ColorRgba` or `Hex` itself";
const MSG_STALE_TYPE: &str = "stale pre-unification theme type";

/// Production `.rs` sources under [`THEMED_SOURCE_DIRS`] as `(path, text)`.
fn themed_sources(idx: &RepoIndex) -> Vec<(String, String)> {
    THEMED_SOURCE_DIRS
        .iter()
        .flat_map(|dir| idx.rs_files_under(dir))
        .filter(|rel| !idx.is_test_tooling(rel))
        .filter_map(|rel| idx.read_text(&rel).map(|text| (rel, text)))
        .collect()
}

/// `#rgb` / `#rgba` / `#rrggbb` / `#rrggbbaa` followed by a non-identifier character. `Invoice #1042` is the number
/// of something: four decimal digits without a leading zero, after text that is no CSS value.
pub fn has_css_hex(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().any(|(i, &b)| {
        if b != b'#' {
            return false;
        }
        let digits = bytes[i + 1..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
        let end_ok = bytes
            .get(i + 1 + digits)
            .is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_');
        let hex = &bytes[i + 1..i + 1 + digits];
        let before = bytes[..i].trim_ascii_end();
        let is_number = digits == 4
            && hex.iter().all(u8::is_ascii_digit)
            && hex[0] != b'0'
            && !before.is_empty()
            && !text[..i].contains(':')
            && !before.ends_with(b",")
            && !before.ends_with(b"(")
            && !before.ends_with(b"px");
        matches!(digits, 3 | 4 | 6 | 8) && end_ok && !is_number
    })
}

/// A standalone CSS color function call (`rgb(`, `rgba(`, `hsl(`, `hsla(`, `oklch(`): the name
/// is not the tail of a longer identifier or path (`accent_rgba(`, `ColorRgba::rgb(`).
pub fn has_css_color_fn(text: &str) -> bool {
    ["rgb(", "rgba(", "hsl(", "hsla(", "oklch("].iter().any(|f| {
        text.match_indices(f).any(|(i, _)| {
            text.as_bytes()[..i]
                .last()
                .is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_' && *c != b':')
        })
    })
}

fn is_rgba_type_name(name: &str) -> bool {
    matches!(name, "ColorRgba" | "Rgba")
}

fn is_hex_int_expr(expr: &Expr) -> bool {
    if let Expr::Lit(ExprLit {
        lit: Lit::Int(li), ..
    }) = expr
    {
        let raw = li.to_string();
        return raw.starts_with("0x") || raw.starts_with("0X");
    }
    false
}

/// Parses `tokens` as comma-separated expressions or block statements and visits them; falls back
/// to raw `TokenTree` scanning when a custom macro DSL (e.g. `view!`) does not parse as standard
/// Rust expressions or statements.
pub(crate) fn visit_macro_tokens_or_fallback<V>(
    visitor: &mut V,
    tokens: TokenStream,
    fallback: impl FnOnce(&mut V, &[TokenTree]),
) where
    for<'ast> V: Visit<'ast>,
{
    let parser = Punctuated::<Expr, Token![,]>::parse_terminated;
    if let Ok(exprs) = syn::parse::Parser::parse2(parser, tokens.clone()) {
        for expr in &exprs {
            visitor.visit_expr(expr);
        }
        return;
    }
    if let Ok(stmts) = syn::parse::Parser::parse2(syn::Block::parse_within, tokens.clone()) {
        for stmt in &stmts {
            visitor.visit_stmt(stmt);
        }
        return;
    }
    let tts: Vec<TokenTree> = tokens.into_iter().collect();
    fallback(visitor, &tts);
}

#[derive(Default)]
struct TokenHygieneVisitor {
    hits: Vec<(usize, &'static str)>,
}

impl TokenHygieneVisitor {
    fn visit_macro_tokens(&mut self, tokens: TokenStream) {
        visit_macro_tokens_or_fallback(self, tokens, Self::visit_fallback_tokens);
    }

    fn visit_fallback_tokens(&mut self, tts: &[TokenTree]) {
        let mut i = 0usize;
        while i < tts.len() {
            match &tts[i] {
                TokenTree::Literal(lit) => {
                    if let Ok(s) = syn::parse2::<LitStr>(TokenStream::from(tts[i].clone())) {
                        self.visit_lit_str(&s);
                    } else {
                        let _ = lit;
                    }
                }
                TokenTree::Ident(id) => {
                    self.visit_ident(id);
                    let name = id.to_string();
                    // Catch `ColorRgba::rgb(...)` / `Rgba::rgba(...)` / `ColorRgba::from_u32(0x...)`
                    // inside custom DSL macros like `view! { ... }`.
                    if is_rgba_type_name(&name) {
                        if matches!(tts.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == ':')
                            && matches!(tts.get(i + 2), Some(TokenTree::Punct(p)) if p.as_char() == ':')
                            && let Some(TokenTree::Ident(fn_id)) = tts.get(i + 3)
                            && let Some(TokenTree::Group(g)) = tts.get(i + 4)
                            && g.delimiter() == Delimiter::Parenthesis
                        {
                            let fn_name = fn_id.to_string();
                            let is_bad = matches!(fn_name.as_str(), "rgb" | "rgba")
                                || (fn_name == "from_u32" && {
                                    let first = g.stream().into_iter().next();
                                    first.is_some_and(|t| {
                                        let s = t.to_string();
                                        s.starts_with("0x") || s.starts_with("0X")
                                    })
                                });
                            if is_bad {
                                self.hits.push((id.span().start().line, MSG_RGBA_LITERAL));
                            }
                        } else if let Some(TokenTree::Group(g)) = tts.get(i + 1)
                            && g.delimiter() == Delimiter::Brace
                            && !matches!(
                                i.checked_sub(1).and_then(|k| tts.get(k)),
                                Some(TokenTree::Punct(p)) if p.as_char() == '>'
                            )
                        {
                            self.hits.push((id.span().start().line, MSG_RGBA_LITERAL));
                        }
                    }
                }
                TokenTree::Group(g) => {
                    if g.delimiter() == Delimiter::Brace
                        && let Ok(expr) = syn::parse2::<Expr>(TokenStream::from(tts[i].clone()))
                    {
                        self.visit_expr(&expr);
                    } else {
                        self.visit_macro_tokens(g.stream());
                    }
                }
                TokenTree::Punct(_) => {}
            }
            i += 1;
        }
    }
}

impl<'ast> Visit<'ast> for TokenHygieneVisitor {
    fn visit_attribute(&mut self, _attr: &'ast Attribute) {}

    fn visit_item(&mut self, item: &'ast Item) {
        if solid_sinks::item_has_cfg_test(item) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        if solid_sinks::impl_item_has_cfg_test(item) {
            return;
        }
        visit::visit_impl_item(self, item);
    }

    fn visit_ident(&mut self, ident: &'ast Ident) {
        if STALE_THEME_NAMES.contains(&ident.to_string().as_str()) {
            self.hits.push((ident.span().start().line, MSG_STALE_TYPE));
        }
    }

    fn visit_lit_str(&mut self, lit: &'ast LitStr) {
        let value = lit.value();
        if has_css_hex(&value) || has_css_color_fn(&value) {
            self.hits.push((lit.span().start().line, MSG_CSS_LITERAL));
        }
    }

    fn visit_expr_struct(&mut self, es: &'ast ExprStruct) {
        if es
            .path
            .segments
            .last()
            .is_some_and(|seg| is_rgba_type_name(&seg.ident.to_string()))
        {
            self.hits.push((es.path.span().start().line, MSG_RGBA_LITERAL));
        }
        visit::visit_expr_struct(self, es);
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Expr::Path(ep) = &*call.func {
            let mut rev = ep.path.segments.iter().rev();
            let last = rev.next().map(|s| s.ident.to_string());
            let prev = rev.next().map(|s| s.ident.to_string());
            let is_rgba_ctor = matches!(
                (prev.as_deref(), last.as_deref()),
                (Some("ColorRgba" | "Rgba"), Some("rgb" | "rgba"))
            );
            let is_hex_from_u32 = last.as_deref() == Some("from_u32")
                && call.args.first().is_some_and(is_hex_int_expr);
            if is_rgba_ctor || is_hex_from_u32 {
                self.hits.push((call.func.span().start().line, MSG_RGBA_LITERAL));
            }
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, mc: &'ast ExprMethodCall) {
        let method = mc.method.to_string();
        if matches!(method.as_str(), "to_string" | "to_owned")
            && let Expr::MethodCall(inner) = &*mc.receiver
            && inner.method == "hex"
        {
            self.hits.push((mc.method.span().start().line, MSG_HEX_ALLOC));
        }
        visit::visit_expr_method_call(self, mc);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        self.visit_macro_tokens(mac.tokens.clone());
    }
}

/// Scans `src` via `syn::File` for theme token hygiene violations, skipping comments, char
/// literals, `Pat::Struct` destructuring, and test-only `#[cfg(...)]` items/methods.
pub fn token_hygiene_violations(src: &str) -> Result<Vec<(usize, &'static str)>, syn::Error> {
    let file = syn::parse_file(src)?;
    if crate::is_cfg_test_attr(&file.attrs) {
        return Ok(Vec::new());
    }
    let mut visitor = TokenHygieneVisitor::default();
    visitor.visit_file(&file);
    visitor.hits.sort_unstable();
    visitor.hits.dedup();
    Ok(visitor.hits)
}

/// Themed sources use `Theme` tokens only: no CSS or `ColorRgba` literals, no per-render hex
/// strings, no stale theme types.
pub fn check_theme_token_hygiene(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    for (rel, text) in themed_sources(idx) {
        if LITERAL_EXEMPT.iter().any(|p| rel.starts_with(p)) {
            continue;
        }
        let lines: Vec<&str> = text.lines().collect();
        match token_hygiene_violations(&text) {
            Ok(hits) => {
                for (line_no, why) in hits {
                    let snippet = lines.get(line_no.saturating_sub(1)).copied().unwrap_or("").trim();
                    out.push(Violation::new(&rel, line_no, snippet, why));
                }
            }
            Err(err) => {
                let line_no = err.span().start().line;
                let snippet = lines.get(line_no.saturating_sub(1)).copied().unwrap_or("").trim();
                out.push(Violation::new(
                    &rel,
                    line_no,
                    snippet,
                    format!("failed to parse themed source for theme token hygiene check: {err}"),
                ));
            }
        }
    }
    out
}

/// WCAG 1.4.11: a tone's `solid` may fall below 3:1 on surfaces, so it is only ever a fill (with
/// `on_solid` ink). Borders, rails, strokes, dots-as-state, and text use the tone's `text`
/// (`accent_indicator`) or `border`. Judged by the `syn` AST [`solid_sinks`] visitor across Rust
/// expressions, `format!` / `write!` CSS declarations, and `view!` macro token trees.
pub fn check_solid_only_as_fill(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    for (rel, text) in themed_sources(idx) {
        if SOLID_EXEMPT.iter().any(|p| rel.starts_with(p)) {
            continue;
        }
        let lines: Vec<&str> = text.lines().collect();
        match solid_sinks::non_fill_solid_lines(&text) {
            Ok(bad_lines) => {
                for line_no in bad_lines {
                    let snippet = lines.get(line_no.saturating_sub(1)).copied().unwrap_or("").trim();
                    out.push(Violation::new(
                        &rel,
                        line_no,
                        snippet,
                        "`Tone::solid` outside a fill; use `accent_indicator` / tone `.text` / `.border` for non-text indicators",
                    ));
                }
            }
            Err(err) => {
                let line_no = err.span().start().line;
                let snippet = lines.get(line_no.saturating_sub(1)).copied().unwrap_or("").trim();
                out.push(Violation::new(
                    &rel,
                    line_no,
                    snippet,
                    format!("failed to parse themed source for `Tone::solid` sink check: {err}"),
                ));
            }
        }
    }
    out
}

fn tokens_mention_theme(tokens: TokenStream) -> bool {
    for tt in tokens {
        match tt {
            TokenTree::Ident(id) if contains_ignore_ascii_case(&id.to_string(), "theme") => return true,
            TokenTree::Literal(_) => {
                if let Ok(s) = syn::parse2::<LitStr>(TokenStream::from(tt))
                    && contains_ignore_ascii_case(&s.value(), "theme")
                {
                    return true;
                }
            }
            TokenTree::Group(g) if tokens_mention_theme(g.stream()) => return true,
            _ => {}
        }
    }
    false
}

fn expr_mentions_theme(expr: &Expr) -> bool {
    struct ThemeMention(bool);
    impl<'ast> Visit<'ast> for ThemeMention {
        fn visit_lit_str(&mut self, lit: &'ast LitStr) {
            if contains_ignore_ascii_case(&lit.value(), "theme") {
                self.0 = true;
            }
        }
        fn visit_ident(&mut self, ident: &'ast Ident) {
            if contains_ignore_ascii_case(&ident.to_string(), "theme") {
                self.0 = true;
            }
        }
        fn visit_macro(&mut self, mac: &'ast Macro) {
            if tokens_mention_theme(mac.tokens.clone()) {
                self.0 = true;
            }
        }
    }
    let mut m = ThemeMention(false);
    m.visit_expr(expr);
    m.0
}

#[derive(Default)]
struct TreeScrapeVisitor {
    lines: Vec<usize>,
}

impl TreeScrapeVisitor {
    fn visit_macro_tokens(&mut self, tokens: TokenStream) {
        visit_macro_tokens_or_fallback(self, tokens, |this, tts| {
            for i in 0..tts.len() {
                if let TokenTree::Ident(id) = &tts[i]
                    && id.to_string().eq_ignore_ascii_case("data_attr_of")
                    && let Some(TokenTree::Group(g)) = tts.get(i + 1)
                    && g.delimiter() == Delimiter::Parenthesis
                    && tokens_mention_theme(g.stream())
                {
                    this.lines.push(id.span().start().line);
                }
                if let TokenTree::Group(g) = &tts[i] {
                    this.visit_macro_tokens(g.stream());
                }
            }
        });
    }
}

impl<'ast> Visit<'ast> for TreeScrapeVisitor {
    fn visit_attribute(&mut self, _attr: &'ast Attribute) {}

    fn visit_item(&mut self, item: &'ast Item) {
        if solid_sinks::item_has_cfg_test(item) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        if solid_sinks::impl_item_has_cfg_test(item) {
            return;
        }
        visit::visit_impl_item(self, item);
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Expr::Path(ep) = &*call.func
            && ep
                .path
                .segments
                .last()
                .is_some_and(|s| s.ident.to_string().eq_ignore_ascii_case("data_attr_of"))
            && call.args.iter().any(expr_mentions_theme)
        {
            self.lines.push(call.func.span().start().line);
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, mc: &'ast ExprMethodCall) {
        if mc.method.to_string().eq_ignore_ascii_case("data_attr_of")
            && mc.args.iter().any(expr_mentions_theme)
        {
            self.lines.push(mc.method.span().start().line);
        }
        visit::visit_expr_method_call(self, mc);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        self.visit_macro_tokens(mac.tokens.clone());
    }
}

/// 1-based line numbers of `data_attr_of(...)` calls whose arguments reference a theme attribute
/// (case-insensitive, multi-line, raw-string and char-literal safe), skipping test-only items.
pub fn theme_tree_scrape_lines(src: &str) -> Result<Vec<usize>, syn::Error> {
    let file = syn::parse_file(src)?;
    if crate::is_cfg_test_attr(&file.attrs) {
        return Ok(Vec::new());
    }
    let mut visitor = TreeScrapeVisitor::default();
    visitor.visit_file(&file);
    visitor.lines.sort_unstable();
    visitor.lines.dedup();
    Ok(visitor.lines)
}

/// Hosts and examples read the mounted docs theme mode from its shared state, never by walking
/// the rendered tree for a `data-theme*` attribute.
pub fn check_no_theme_tree_scraping(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut files = idx.rs_files_under("examples");
    files.extend(idx.rs_files_under("hosts"));
    files.extend(idx.rs_files_under("packages/framework"));
    for rel in files {
        let Some(text) = idx.read_text(&rel) else { continue };
        let lines: Vec<&str> = text.lines().collect();
        match theme_tree_scrape_lines(&text) {
            Ok(bad_lines) => {
                for line_no in bad_lines {
                    let snippet = lines.get(line_no.saturating_sub(1)).copied().unwrap_or("").trim();
                    out.push(Violation::new(
                        &rel,
                        line_no,
                        snippet,
                        "theme mode scraped from the tree; read the mounted theme state",
                    ));
                }
            }
            Err(err) => {
                let line_no = err.span().start().line;
                let snippet = lines.get(line_no.saturating_sub(1)).copied().unwrap_or("").trim();
                out.push(Violation::new(
                    &rel,
                    line_no,
                    snippet,
                    format!("failed to parse source for theme tree-scrape check: {err}"),
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
