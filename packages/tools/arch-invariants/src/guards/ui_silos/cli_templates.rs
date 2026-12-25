//! `[INV:zero-embedded-component-templates]`: no Rust component source (`#[component]` or `view!`)
//! may be embedded inside string literals under `packages/tools/cli/src/add/`.
//!
//! `nv add` reads component source directly from `nativeview-ui` (`nativeview_ui::source`) and
//! blocks/hooks/themes/effects from the compiled `nativeview-blocks` crate
//! (`nativeview_blocks::source`), eliminating the drift-prone string-template silo completely.

use syn::visit::{self, Visit};

use crate::{is_cfg_test_attr, RepoIndex, Violation};

const INVARIANT: &str = "[INV:zero-embedded-component-templates]";
pub const CLI_ADD_DIR: &str = "packages/tools/cli/src/add";

struct EmbeddedTemplateVisitor<'a> {
    path: &'a str,
    raw: &'a str,
    violations: Vec<Violation>,
}

fn contains_embedded_component_source(val: &str) -> Option<&'static str> {
    if val.contains("#[component]") || val.contains("#[nativeview_view::component]") {
        return Some("#[component]");
    }
    if val.contains("view! {") || val.contains("view!{") || val.contains("view!(") {
        return Some("view!");
    }
    None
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
            _ => &[],
        };
        if is_cfg_test_attr(attrs) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
        let val = lit.value();
        if let Some(marker) = contains_embedded_component_source(&val) {
            let line = lit.span().start().line;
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
            "pub const A: &str = r#\"#[component]\npub fn Button() {}\"#;\npub const B: &str = \"fn x() { view! { <Node /> } }\";\n".into(),
        )];
        let v = check_zero_embedded_component_templates_in(&files);
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v[0].reason.contains("#[component]"));
        assert!(v[1].reason.contains("view!"));
    }
}
