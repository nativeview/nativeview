//! Architectural guards for `packages/modules/widgets/**`.
//! Enforces `widgets-no-static-init-registry` (banning `inventory`/`linkme`/`ctor` and `#[used]` /
//! `#[link_section]` / Rust 2024 `#[unsafe(link_section)]` / nested `#[cfg_attr]`) and
//! `widgets-appex-lean-dag` (zero heavy normal deps in `.appex` targets, zero Dioxus/UI deps in
//! `nativeview-widgets` / `nativeview-widgets-view`, zero widget deps in primitive modules).

mod lean_dag;

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use syn::ext::IdentExt as _;
use syn::parse::{ParseStream, Parser as _};
use syn::spanned::Spanned as _;
use syn::visit::{self, Visit};
use syn::{Attribute, Ident, ItemExternCrate, ItemUse, Token, UseTree};

use crate::{RepoIndex, Violation};

pub use lean_dag::{
    check_banned_appex_normal_dep, check_widgets_appex_lean_dag, APPEX_BANNED_DIOXUS_AND_UI_DEPS,
    APPEX_BANNED_NATIVE_ONLY_DEPS, APPEX_BANNED_NORMAL_DEPS, APPEX_DIOXUS_FREE_ROOTS,
};

const BANNED_CRATES: &[&str] = &["inventory", "linkme", "ctor"];
const DEP_TABLES: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];

/// Scans every `Cargo.toml` and `.rs` file under `packages/modules/widgets` for static-init
/// registration crates (`inventory`, `linkme`, `ctor`) or `#[used]` / `#[link_section]` attributes.
pub fn check_widgets_no_static_init_registry(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let files = idx.files_under("packages/modules/widgets");

    for rel in files {
        let Some(src) = idx.read_text(&rel) else {
            continue;
        };
        if rel.ends_with("/Cargo.toml") || rel == "packages/modules/widgets/Cargo.toml" {
            check_manifest(&rel, &src, &mut violations);
        } else if rel.ends_with(".rs") {
            check_rust_source(&rel, &src, &mut violations);
        }
    }

    violations
}

fn check_manifest(rel: &str, src: &str, violations: &mut Vec<Violation>) {
    let doc: toml::Value = match toml::from_str(src) {
        Ok(v) => v,
        Err(err) => {
            violations.push(Violation::new(
                rel,
                1,
                "<toml parse error>",
                format!("failed to parse Cargo.toml under packages/modules/widgets/: {err}"),
            ));
            return;
        }
    };
    let Some(root) = doc.as_table() else {
        return;
    };

    for &section in DEP_TABLES {
        if let Some(table) = root.get(section).and_then(toml::Value::as_table) {
            check_dep_table(rel, src, section, table, violations);
        }
    }
    if let Some(targets) = root.get("target").and_then(toml::Value::as_table) {
        for (target_cfg, target_val) in targets {
            let Some(target_tbl) = target_val.as_table() else {
                continue;
            };
            for &section in DEP_TABLES {
                if let Some(table) = target_tbl.get(section).and_then(toml::Value::as_table) {
                    let label = format!("target.{target_cfg}.{section}");
                    check_dep_table(rel, src, &label, table, violations);
                }
            }
        }
    }
}

fn check_dep_table(
    rel: &str,
    src: &str,
    section: &str,
    table: &toml::map::Map<String, toml::Value>,
    violations: &mut Vec<Violation>,
) {
    for (dep_key, dep_val) in table {
        let renamed_pkg = dep_val
            .as_table()
            .and_then(|t| t.get("package"))
            .and_then(toml::Value::as_str);
        let matched = if BANNED_CRATES.contains(&dep_key.as_str()) {
            Some(dep_key.as_str())
        } else {
            renamed_pkg.filter(|pkg| BANNED_CRATES.contains(pkg))
        };
        if let Some(banned) = matched {
            let line = find_manifest_line(src, dep_key, banned);
            violations.push(Violation::new(
                rel,
                line,
                format!("[{section}] {dep_key}"),
                format!(
                    "forbidden static-init registry dependency `{banned}` in widgets crate \
                     (use explicit WidgetActionRouter / WidgetRuntime::install)"
                ),
            ));
        }
    }
}

fn find_manifest_line(src: &str, dep_key: &str, banned: &str) -> usize {
    for (idx, line) in src.lines().enumerate() {
        let code = line.split('#').next().unwrap_or("");
        if code.contains(banned) || code.contains(dep_key) {
            return idx + 1;
        }
    }
    1
}

fn check_rust_source(rel: &str, src: &str, violations: &mut Vec<Violation>) {
    let Ok(file) = syn::parse_file(src) else {
        violations.push(Violation::new(
            rel,
            1,
            "<parse error>",
            "failed to parse Rust file under packages/modules/widgets/ during static-init guard",
        ));
        return;
    };
    let mut visitor = StaticInitVisitor { rel, violations };
    visitor.visit_file(&file);
}

struct StaticInitVisitor<'a> {
    rel: &'a str,
    violations: &'a mut Vec<Violation>,
}

impl StaticInitVisitor<'_> {
    fn check_banned_crate_path(&mut self, path: &syn::Path) {
        let segs: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        let qualifies = segs.len() >= 2 || path.leading_colon.is_some();
        if qualifies
            && let Some(first) = segs.first()
            && BANNED_CRATES.contains(&first.as_str())
        {
            let joined = segs.join("::");
            self.violations.push(Violation::new(
                self.rel,
                path.span().start().line,
                &joined,
                format!(
                    "forbidden static-init registry path `{joined}` in packages/modules/widgets/"
                ),
            ));
        }
    }

    fn inspect_attr_path_and_group(
        &mut self,
        segs: &[String],
        line: usize,
        nested_group: Option<TokenStream>,
    ) {
        if segs.len() == 1 && (segs[0] == "used" || segs[0] == "link_section") {
            let tag = format!("#[{}]", segs[0]);
            self.violations.push(Violation::new(
                self.rel,
                line,
                &tag,
                format!("forbidden `{tag}` link-section registration in packages/modules/widgets/"),
            ));
            return;
        }
        if segs.len() == 1 && segs[0] == "unsafe" {
            if let Some(tokens) = nested_group {
                self.inspect_nested_meta_list(tokens, false);
            }
            return;
        }
        if segs.len() == 1 && segs[0] == "cfg_attr" {
            if let Some(tokens) = nested_group {
                self.inspect_nested_meta_list(tokens, true);
            }
            return;
        }
        if segs.first().is_some_and(|s| BANNED_CRATES.contains(&s.as_str()))
            || segs.last().is_some_and(|s| s == "distributed_slice")
        {
            let joined = segs.join("::");
            let tag = format!("#[{joined}]");
            self.violations.push(Violation::new(
                self.rel,
                line,
                &tag,
                format!("forbidden static-init attribute `{tag}` in packages/modules/widgets/"),
            ));
        }
    }

    /// Recursively parses comma-separated attribute metas inside `#[unsafe(...)]` or
    /// `#[cfg_attr(pred, ...)]`, supporting Rust 2024 `unsafe(...)` keyword wrappers.
    fn inspect_nested_meta_list(&mut self, tokens: TokenStream, skip_first: bool) {
        let parser = |input: ParseStream<'_>| -> syn::Result<()> {
            let mut item_index = 0usize;
            while !input.is_empty() {
                let (segs, line, group) = parse_one_attr_meta(input)?;
                if !skip_first || item_index > 0 {
                    self.inspect_attr_path_and_group(&segs, line, group);
                }
                item_index += 1;
                if input.peek(Token![,]) {
                    let _: Token![,] = input.parse()?;
                } else if !input.is_empty() {
                    while !input.is_empty() && !input.peek(Token![,]) {
                        let _: TokenTree = input.parse()?;
                    }
                    if input.peek(Token![,]) {
                        let _: Token![,] = input.parse()?;
                    }
                }
            }
            Ok(())
        };
        let _ = parser.parse2(tokens);
    }

    fn check_root_use_tree(&mut self, tree: &UseTree) {
        match tree {
            UseTree::Path(p) => {
                let ident = p.ident.to_string();
                if BANNED_CRATES.contains(&ident.as_str()) {
                    self.violations.push(Violation::new(
                        self.rel,
                        p.ident.span().start().line,
                        &ident,
                        format!(
                            "forbidden static-init registry import `{ident}` in packages/modules/widgets/"
                        ),
                    ));
                }
            }
            UseTree::Name(n) => {
                let ident = n.ident.to_string();
                if BANNED_CRATES.contains(&ident.as_str()) {
                    self.violations.push(Violation::new(
                        self.rel,
                        n.ident.span().start().line,
                        &ident,
                        format!(
                            "forbidden static-init registry import `{ident}` in packages/modules/widgets/"
                        ),
                    ));
                }
            }
            UseTree::Rename(r) => {
                let ident = r.ident.to_string();
                if BANNED_CRATES.contains(&ident.as_str()) {
                    self.violations.push(Violation::new(
                        self.rel,
                        r.ident.span().start().line,
                        &ident,
                        format!(
                            "forbidden static-init registry import `{ident}` in packages/modules/widgets/"
                        ),
                    ));
                }
            }
            UseTree::Group(g) => {
                for item in &g.items {
                    self.check_root_use_tree(item);
                }
            }
            UseTree::Glob(_) => {}
        }
    }
}

/// Parses one attribute meta item (`path`, `path = expr`, or `path(...)`) using `Ident::parse_any`
/// so Rust 2024 `unsafe(...)` wrappers parse cleanly inside `#[cfg_attr(...)]`.
fn parse_one_attr_meta(input: ParseStream<'_>) -> syn::Result<(Vec<String>, usize, Option<TokenStream>)> {
    let _ = input.parse::<Option<Token![::]>>()?;
    let first = Ident::parse_any(input)?;
    let line = first.span().start().line;
    let mut segs = vec![first.to_string()];
    while input.peek(Token![::]) {
        let _: Token![::] = input.parse()?;
        let seg = Ident::parse_any(input)?;
        segs.push(seg.to_string());
    }
    let mut nested_group = None;
    if input.peek(Token![=]) {
        let _: Token![=] = input.parse()?;
        while !input.is_empty() && !input.peek(Token![,]) {
            let _: TokenTree = input.parse()?;
        }
    } else if input.peek(syn::token::Paren) {
        let group: Group = input.parse()?;
        if group.delimiter() == Delimiter::Parenthesis {
            nested_group = Some(group.stream());
        }
    }
    Ok((segs, line, nested_group))
}

impl<'ast> Visit<'ast> for StaticInitVisitor<'_> {
    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        let segs: Vec<String> = attr
            .path()
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        let line = attr.span().start().line;
        let nested_group = match &attr.meta {
            syn::Meta::List(list) => Some(list.tokens.clone()),
            _ => None,
        };
        self.inspect_attr_path_and_group(&segs, line, nested_group);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        self.check_banned_crate_path(path);
        visit::visit_path(self, path);
    }

    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        self.check_root_use_tree(&item.tree);
        visit::visit_item_use(self, item);
    }

    fn visit_item_extern_crate(&mut self, item: &'ast ItemExternCrate) {
        let ident = item.ident.to_string();
        if BANNED_CRATES.contains(&ident.as_str()) {
            self.violations.push(Violation::new(
                self.rel,
                item.ident.span().start().line,
                &ident,
                format!(
                    "forbidden static-init registry `extern crate {ident}` in packages/modules/widgets/"
                ),
            ));
        }
        visit::visit_item_extern_crate(self, item);
    }
}

/// Exposed for integration unit tests verifying manifest/source static-init detection.
pub fn check_manifest_for_test(rel: &str, text: &str) -> Vec<Violation> {
    let mut out = Vec::new();
    check_manifest(rel, text, &mut out);
    out
}

/// Exposed for integration unit tests verifying Rust source static-init detection.
pub fn check_rust_source_for_test(rel: &str, text: &str) -> Vec<Violation> {
    let mut out = Vec::new();
    check_rust_source(rel, text, &mut out);
    out
}
