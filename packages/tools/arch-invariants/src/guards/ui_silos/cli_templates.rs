//! `[INV:zero-embedded-component-templates]`: no Rust component source (`#[component]` or `view!`)
//! may be embedded inside string literals (including inside `format!`, `concat!`, `vec!`, or
//! `include_str!`) under `packages/tools/cli/src/add/`.
//!
//! `nv add` reads component source directly from `nativeview-ui` (`nativeview_ui::source`) and
//! blocks/hooks/themes/effects from the compiled `nativeview-blocks` crate
//! (`nativeview_blocks::source`), eliminating the drift-prone string-template silo completely.

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::visit::{self, Visit};

use crate::{is_cfg_test_attr, RepoIndex, Violation};

const INVARIANT: &str = "[INV:zero-embedded-component-templates]";
pub const CLI_ADD_DIR: &str = "packages/tools/cli/src/add";

struct EmbeddedTemplateVisitor<'a> {
    path: &'a str,
    raw: &'a str,
    violations: Vec<Violation>,
}

/// Token-based check for embedded Rust component source (`#[component]` / `view!`) inside a string
/// literal, immune to arbitrary whitespace like `view!  {` or `# [ component ]`.
fn contains_embedded_component_source(val: &str) -> Option<&'static str> {
    if let Ok(stream) = val.parse::<TokenStream>()
        && let Some(marker) = scan_tokens_for_component_source(stream)
    {
        return Some(marker);
    }
    // Fallback for partial/interpolated fragments (e.g. inside `format!("... view!  {{ ...")`)
    // that may not lex as a complete Rust token stream on their own.
    let compact: String = val.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.contains("#[component]") || compact.contains("#[nativeview_view::component]") {
        return Some("#[component]");
    }
    if compact.contains("view!{") || compact.contains("view!(") || compact.contains("view![") {
        return Some("view!");
    }
    None
}

fn scan_tokens_for_component_source(stream: TokenStream) -> Option<&'static str> {
    let trees: Vec<TokenTree> = stream.into_iter().collect();
    for i in 0..trees.len() {
        match &trees[i] {
            TokenTree::Punct(p) if p.as_char() == '#' => {
                if let Some(TokenTree::Group(g)) = trees.get(i + 1)
                    && g.delimiter() == Delimiter::Bracket
                    && is_component_attr_tokens(g.stream())
                {
                    return Some("#[component]");
                }
            }
            TokenTree::Ident(id) if id == "view" => {
                if matches!(trees.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!')
                    && matches!(trees.get(i + 2), Some(TokenTree::Group(_)))
                {
                    return Some("view!");
                }
            }
            TokenTree::Group(g) => {
                if let Some(m) = scan_tokens_for_component_source(g.stream()) {
                    return Some(m);
                }
            }
            _ => {}
        }
    }
    None
}

fn is_component_attr_tokens(stream: TokenStream) -> bool {
    let trees: Vec<TokenTree> = stream.into_iter().collect();
    match trees.as_slice() {
        [TokenTree::Ident(id)] => id == "component",
        [TokenTree::Ident(k), TokenTree::Punct(p1), TokenTree::Punct(p2), TokenTree::Ident(id)] => {
            k == "nativeview_view" && p1.as_char() == ':' && p2.as_char() == ':' && id == "component"
        }
        _ => false,
    }
}

impl EmbeddedTemplateVisitor<'_> {
    fn check_string(&mut self, val: &str, line: usize) {
        if let Some(marker) = contains_embedded_component_source(val) {
            self.violations.push(Violation::at(
                self.path,
                self.raw,
                line,
                format!(
                    "embedded Rust component template string containing `{marker}` under `{CLI_ADD_DIR}/`: read compiled source from `nativeview-ui` or `nativeview-blocks` instead ({INVARIANT})"
                ),
            ));
        }
    }

    fn scan_macro_tokens(&mut self, mac: &syn::Macro) {
        if mac.path.is_ident("include_str")
            || mac
                .path
                .segments
                .last()
                .is_some_and(|s| s.ident == "include_str")
        {
            let line = mac.path.segments.first().map_or(1, |s| s.ident.span().start().line);
            self.violations.push(Violation::at(
                self.path,
                self.raw,
                line,
                format!(
                    "`include_str!` under `{CLI_ADD_DIR}/` is forbidden: expose compiled source through `nativeview_ui::source` or `nativeview_blocks::source` instead ({INVARIANT})"
                ),
            ));
            return;
        }
        self.visit_token_stream_literals(mac.tokens.clone());
    }

    fn visit_token_stream_literals(&mut self, stream: TokenStream) {
        let mut concat_buf = String::new();
        let mut concat_line: Option<usize> = None;
        for tt in stream {
            match tt {
                TokenTree::Literal(lit) => {
                    if let Ok(lit_str) = syn::parse_str::<syn::LitStr>(&lit.to_string()) {
                        let val = lit_str.value();
                        let line = lit.span().start().line;
                        self.check_string(&val, line);
                        if concat_line.is_none() {
                            concat_line = Some(line);
                        }
                        concat_buf.push_str(&val);
                    }
                }
                TokenTree::Group(g) => {
                    self.visit_token_stream_literals(g.stream());
                }
                _ => {}
            }
        }
        // Also catch split literals across `concat!("#[comp", "onent]")` or `format!`.
        if let Some(line) = concat_line
            && !concat_buf.is_empty()
            && self.violations.iter().all(|v| v.line != line)
        {
            self.check_string(&concat_buf, line);
        }
    }
}

impl<'ast> Visit<'ast> for EmbeddedTemplateVisitor<'_> {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        let attrs = match item {
            syn::Item::Const(i) => &i.attrs[..],
            syn::Item::Fn(i) => &i.attrs[..],
            syn::Item::Mod(i) => &i.attrs[..],
            syn::Item::Static(i) => &i.attrs[..],
            syn::Item::Struct(i) => &i.attrs[..],
            syn::Item::Impl(i) => &i.attrs[..],
            syn::Item::Macro(i) => &i.attrs[..],
            _ => &[],
        };
        if is_cfg_test_attr(attrs) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
        self.check_string(&lit.value(), lit.span().start().line);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.scan_macro_tokens(mac);
        visit::visit_macro(self, mac);
    }
}

/// Pure testable core of `[INV:zero-embedded-component-templates]` over `(rel_path, source)` pairs.
pub fn check_zero_embedded_component_templates_in(files: &[(String, String)]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for (rel, raw) in files {
        if !rel.starts_with(CLI_ADD_DIR) || !rel.ends_with(".rs") {
            continue;
        }
        let Ok(ast) = syn::parse_file(raw) else {
            continue;
        };
        let mut visitor = EmbeddedTemplateVisitor {
            path: rel,
            raw,
            violations: Vec::new(),
        };
        visitor.visit_file(&ast);
        violations.extend(visitor.violations);
    }
    violations
}

/// Enforces `[INV:zero-embedded-component-templates]` over `packages/tools/cli/src/add/`.
pub fn check_zero_embedded_component_templates(idx: &RepoIndex) -> Vec<Violation> {
    let files: Vec<(String, String)> = idx
        .rs_files_under(CLI_ADD_DIR)
        .into_iter()
        .filter_map(|rel| idx.read_text(&rel).map(|text| (rel, text)))
        .collect();
    check_zero_embedded_component_templates_in(&files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_cli_add_sources_pass() {
        let files = vec![(
            format!("{CLI_ADD_DIR}/recipes.rs"),
            "pub const BANNER: &str = \"// Copied by nv add\";\n#[cfg(test)]\nmod tests { const T: &str = \"#[component] pub fn X() {}\"; }\n".into(),
        )];
        assert!(check_zero_embedded_component_templates_in(&files).is_empty());
    }

    #[test]
    fn embedded_component_or_view_macro_strings_fail() {
        let files = vec![(
            format!("{CLI_ADD_DIR}/bad.rs"),
            "pub const A: &str = r#\"#[component]\npub fn Button() {}\"#;\npub const B: &str = \"fn x() { view!  { <Node /> } }\";\n".into(),
        )];
        let v = check_zero_embedded_component_templates_in(&files);
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v[0].reason.contains("#[component]"));
        assert!(v[1].reason.contains("view!"));
    }

    #[test]
    fn format_concat_vec_and_include_str_templates_are_caught() {
        let files = vec![(
            format!("{CLI_ADD_DIR}/macros.rs"),
            r##"
pub fn a() -> String { format!("#[component] pub fn {}() {{}}", "Foo") }
pub const B: &str = concat!("#[comp", "onent]\npub fn Bar() {}");
pub fn c() -> Vec<&'static str> { vec!["view!  { Node }"] }
pub const D: &str = include_str!("evil_template.rs");
"##
            .into(),
        )];
        let v = check_zero_embedded_component_templates_in(&files);
        assert_eq!(v.len(), 4, "expected all 4 macro bypasses to fail: {v:?}");
        assert!(v[0].reason.contains("#[component]"));
        assert!(v[1].reason.contains("#[component]"));
        assert!(v[2].reason.contains("view!"));
        assert!(v[3].reason.contains("include_str!"));
    }
}
