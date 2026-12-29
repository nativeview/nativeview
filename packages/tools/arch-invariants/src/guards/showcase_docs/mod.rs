//! `[INV:ui-showcase-and-docs-parity]`: every public UI primitive, core design-system entrypoint,
//! and capability module stays dogfooded in `examples/kitchen-sink`, documented in `docs/content/`
//! or `packages/modules/<cap>/docs/`, and backed by live docs-site playgrounds.

use std::collections::BTreeSet;

use crate::source::lexer::{strip, Lang, Strip};
use crate::{RepoIndex, SourceTree, Violation};

const WIDGETS_DIR: &str = "packages/framework/primitives/src/widgets";
const KITCHEN_SINK_SRC: &str = "examples/kitchen-sink/src";
const DOCS_CONTENT_DIR: &str = "docs/content";
const MODULES_SIDEBAR_META: &str = "docs/content/modules/_meta.toml";
const PLAYGROUNDS_DIR: &str = "examples/nativeview-docs-site/src/playgrounds";

const KITCHEN_SINK_CORE_ENTRYPOINTS: &[&str] = &[
    "UiProvider",
    "ThemeStudio",
    "ThemePresetCode",
    "SelectionArea",
];

const DOCS_CORE_ENTRYPOINTS: &[&str] = &[
    "UiProvider",
    "ThemeStudio",
    "ThemePresetCode",
    "nv add",
];

const PLAYGROUND_HEADLESS_CANDIDATES: &[&str] = &[
    "field",
    "number_field",
    "pin_input",
    "tag_input",
    "combobox",
    "dropzone",
    "selection_area",
];

/// Enforces `[INV:ui-showcase-and-docs-parity]` across kitchen-sink, capability module docs,
/// `docs/content/`, and `examples/nativeview-docs-site/src/playgrounds/`.
pub fn check_ui_showcase_and_docs_parity(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();

    let widgets = discover_public_widget_modules(idx);
    assert!(
        widgets.len() >= 20,
        "expected >= 20 public widget modules under {WIDGETS_DIR}, found {} ([INV:ui-showcase-and-docs-parity])",
        widgets.len()
    );

    let ks_sources = collect_non_test_rs(idx, KITCHEN_SINK_SRC);
    assert!(
        !ks_sources.is_empty(),
        "expected Rust sources under {KITCHEN_SINK_SRC} ([INV:ui-showcase-and-docs-parity])"
    );
    scan_kitchen_sink_coverage(&widgets, &ks_sources, &mut violations);

    scan_module_docs_coverage(idx, &mut violations);

    let docs_mdx = collect_mdx_files(idx, DOCS_CONTENT_DIR);
    assert!(
        !docs_mdx.is_empty(),
        "expected MDX documentation under {DOCS_CONTENT_DIR} ([INV:ui-showcase-and-docs-parity])"
    );
    scan_docs_content_coverage(&widgets, &docs_mdx, &mut violations);

    let playground_sources = collect_non_test_rs(idx, PLAYGROUNDS_DIR);
    assert!(
        !playground_sources.is_empty(),
        "expected live playground sources under {PLAYGROUNDS_DIR} ([INV:ui-showcase-and-docs-parity])"
    );
    scan_docs_playgrounds_coverage(&playground_sources, &mut violations);

    violations
}

fn collect_non_test_rs(idx: &RepoIndex, dir: &str) -> Vec<(String, String)> {
    idx.rs_files_under(dir)
        .into_iter()
        .filter(|rel| !idx.is_test_tooling(rel))
        .filter_map(|rel| idx.read_text(&rel).map(|src| (rel, src)))
        .collect()
}

fn collect_mdx_files(idx: &RepoIndex, dir: &str) -> Vec<(String, String)> {
    idx.files_under(dir)
        .into_iter()
        .filter(|rel| rel.ends_with(".mdx"))
        .filter_map(|rel| idx.read_text(&rel).map(|src| (rel, src)))
        .collect()
}

/// Discovers public leaf widget module names from `packages/framework/primitives/src/widgets/mod.rs`
/// and any pure grouping submodules (such as `forms/mod.rs` and `overlays/mod.rs`).
pub fn discover_public_widget_modules(idx: &RepoIndex) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let root_mod = format!("{WIDGETS_DIR}/mod.rs");
    collect_widget_mods_recursive(idx, WIDGETS_DIR, &root_mod, &mut out);
    out.sort();
    out.dedup();
    out
}

fn collect_widget_mods_recursive(
    idx: &RepoIndex,
    base_dir: &str,
    mod_rel: &str,
    out: &mut Vec<(String, String)>,
) {
    let Some(parsed) = idx.parse_rust(mod_rel) else {
        return;
    };
    for name in extract_pub_mod_names(&parsed.ast) {
        let nested_dir = format!("{base_dir}/{name}");
        let nested_mod = format!("{nested_dir}/mod.rs");
        if let Some(nested_parsed) = idx.parse_rust(&nested_mod)
            && is_grouping_mod_file(&nested_parsed.ast)
        {
            collect_widget_mods_recursive(idx, &nested_dir, &nested_mod, out);
        } else {
            out.push((mod_rel.to_owned(), name));
        }
    }
}

/// Returns `true` when `ast` is a pure grouping `mod.rs` (declares `pub mod` items and no
/// public functions, structs, enums, or re-exports of its own — e.g. `forms/mod.rs`, `overlays/mod.rs`).
pub fn is_grouping_mod_file(ast: &syn::File) -> bool {
    let mut has_pub_mod = false;
    for item in &ast.items {
        match item {
            syn::Item::Mod(m)
                if !crate::is_cfg_test_attr(&m.attrs)
                    && matches!(m.vis, syn::Visibility::Public(_)) =>
            {
                has_pub_mod = true;
            }
            syn::Item::Fn(f)
                if !crate::is_cfg_test_attr(&f.attrs)
                    && matches!(f.vis, syn::Visibility::Public(_)) =>
            {
                return false;
            }
            syn::Item::Struct(s)
                if !crate::is_cfg_test_attr(&s.attrs)
                    && matches!(s.vis, syn::Visibility::Public(_)) =>
            {
                return false;
            }
            syn::Item::Enum(e)
                if !crate::is_cfg_test_attr(&e.attrs)
                    && matches!(e.vis, syn::Visibility::Public(_)) =>
            {
                return false;
            }
            syn::Item::Use(u)
                if !crate::is_cfg_test_attr(&u.attrs)
                    && matches!(u.vis, syn::Visibility::Public(_)) =>
            {
                return false;
            }
            _ => {}
        }
    }
    has_pub_mod
}

/// Extracts non-`#[cfg(test)]` `pub mod <name>;` identifiers from `ast`.
pub fn extract_pub_mod_names(ast: &syn::File) -> Vec<String> {
    ast.items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Mod(m)
                if !crate::is_cfg_test_attr(&m.attrs)
                    && matches!(m.vis, syn::Visibility::Public(_)) =>
            {
                Some(m.ident.to_string())
            }
            _ => None,
        })
        .collect()
}

/// Converts `snake_case` (e.g. `hover_card`) to `PascalCase` (`HoverCard`).
pub fn snake_to_pascal(snake: &str) -> String {
    snake
        .split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => {
                    let mut s = String::with_capacity(part.len());
                    s.extend(first.to_uppercase());
                    s.push_str(chars.as_str());
                    s
                }
                None => String::new(),
            }
        })
        .collect()
}

fn collect_rust_code_idents(sources: &[(String, String)]) -> BTreeSet<String> {
    let mut idents = BTreeSet::new();
    for (_rel, src) in sources {
        let code = strip(Lang::Rust, src, Strip::CommentsAndStrings);
        for tok in code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            if !tok.is_empty() && !tok.as_bytes()[0].is_ascii_digit() {
                idents.insert(tok.to_owned());
            }
        }
    }
    idents
}

/// Returns `true` when `idents` references widget `<snake>` (either directly by module name,
/// exact `PascalCase` type/component name, its `use_<snake>` hook, or CamelCase `nativeview-ui`
/// wrapper such as `TabsRoot`, `DropdownMenu`, `ToastProvider`, `BottomSheet`).
pub fn has_widget_identifier(idents: &BTreeSet<String>, snake: &str, pascal: &str) -> bool {
    if idents.contains(snake) || idents.contains(pascal) || idents.contains(&format!("use_{snake}")) {
        return true;
    }
    idents.iter().any(|ident| {
        if let Some(rest) = ident.strip_prefix(pascal)
            && rest.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        {
            return true;
        }
        if let Some(prefix) = ident.strip_suffix(pascal)
            && prefix.chars().last().is_some_and(|c| c.is_ascii_lowercase())
        {
            return true;
        }
        false
    })
}

/// Scans `examples/kitchen-sink/src/` sources for all discovered widgets and core entrypoints.
pub fn scan_kitchen_sink_coverage(
    widgets: &[(String, String)],
    ks_sources: &[(String, String)],
    out: &mut Vec<Violation>,
) {
    let idents = collect_rust_code_idents(ks_sources);
    for (decl_rel, widget) in widgets {
        let pascal = snake_to_pascal(widget);
        if !has_widget_identifier(&idents, widget, &pascal) {
            out.push(Violation::new(
                KITCHEN_SINK_SRC,
                0,
                format!("{decl_rel}: pub mod {widget}"),
                format!(
                    "public widget `{widget}` (`{pascal}`) is not exercised in `{KITCHEN_SINK_SRC}` ([INV:ui-showcase-and-docs-parity])"
                ),
            ));
        }
    }
    for &entry in KITCHEN_SINK_CORE_ENTRYPOINTS {
        if !idents.contains(entry) {
            out.push(Violation::new(
                KITCHEN_SINK_SRC,
                0,
                entry,
                format!(
                    "core design-system entrypoint `{entry}` is not exercised in `{KITCHEN_SINK_SRC}` ([INV:ui-showcase-and-docs-parity])"
                ),
            ));
        }
    }
}

fn manifest_declares_spec(raw: &str) -> bool {
    let Ok(val) = toml::from_str::<toml::Value>(raw) else {
        return false;
    };
    val.get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("nativeview"))
        .and_then(|n| n.get("spec"))
        .and_then(toml::Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
}

/// Ensures every `packages/modules/<cap>/` crate (with `Cargo.toml`) and every crate under
/// [`nativeview_mdx::COLOCATED_DOCS_ROOTS`] that ships `docs/` or declares
/// `[package.metadata.nativeview] spec` has a non-empty `docs/index.mdx` with frontmatter `title`
/// and `description`, lists `index` in `docs/_meta.toml` when present, and appears in
/// `docs/content/modules/_meta.toml`.
pub fn scan_module_docs_coverage(idx: &RepoIndex, out: &mut Vec<Violation>) {
    scan_module_docs_coverage_in(idx, 20, out);
}

fn scan_module_docs_coverage_in(tree: &dyn SourceTree, min_modules: usize, out: &mut Vec<Violation>) {
    let sidebar_slugs: BTreeSet<String> = match tree.read_text(MODULES_SIDEBAR_META) {
        Some(src) => nativeview_mdx::parse_meta_toml(&src)
            .into_iter()
            .filter(|e| !e.separator && !e.hidden && e.href.is_none())
            .map(|e| e.key)
            .collect(),
        None => {
            out.push(Violation::new(
                MODULES_SIDEBAR_META,
                0,
                MODULES_SIDEBAR_META,
                format!("missing `{MODULES_SIDEBAR_META}` sidebar manifest ([INV:ui-showcase-and-docs-parity])"),
            ));
            BTreeSet::new()
        }
    };

    let mut module_count = 0usize;
    for &root in nativeview_mdx::COLOCATED_DOCS_ROOTS {
        let is_modules_root = root == "packages/modules";
        for slug in tree.dirs_in(root) {
            if slug.starts_with('.') {
                continue;
            }
            let crate_dir = format!("{root}/{slug}");
            let manifest = format!("{crate_dir}/Cargo.toml");
            let has_manifest = tree.is_file(&manifest);
            let docs_dir = format!("{crate_dir}/docs");
            let has_docs_dir = tree.dirs_in(&crate_dir).iter().any(|d| d == "docs")
                || !tree.files_under(&docs_dir).is_empty();
            let has_spec = has_manifest
                && tree.read_text(&manifest).is_some_and(|raw| manifest_declares_spec(&raw));
            if is_modules_root && has_manifest {
                module_count += 1;
            }
            if !((is_modules_root && has_manifest) || has_docs_dir || has_spec) {
                continue;
            }

            let index_rel = format!("{docs_dir}/index.mdx");
            match tree.read_text(&index_rel) {
                None => out.push(Violation::new(
                    &index_rel,
                    0,
                    &crate_dir,
                    format!("documented package `{slug}` is missing `{index_rel}` ([INV:ui-showcase-and-docs-parity])"),
                )),
                Some(raw) if raw.trim().is_empty() => out.push(Violation::new(
                    &index_rel,
                    0,
                    &crate_dir,
                    format!("documented package `{slug}` has an empty `{index_rel}` ([INV:ui-showcase-and-docs-parity])"),
                )),
                Some(raw) => {
                    let (fm, body, _) = nativeview_mdx::parse_frontmatter(&raw);
                    let missing_title = fm.title.as_deref().is_none_or(|t| t.trim().is_empty());
                    let missing_desc = fm.description.as_deref().is_none_or(|d| d.trim().is_empty());
                    if missing_title || missing_desc || body.trim().is_empty() {
                        out.push(Violation::new(
                            &index_rel,
                            1,
                            &crate_dir,
                            format!(
                                "`{index_rel}` for `{slug}` must have non-empty frontmatter `title` & `description` and body ([INV:ui-showcase-and-docs-parity])"
                            ),
                        ));
                    }
                }
            }

            let meta_rel = format!("{docs_dir}/_meta.toml");
            if let Some(meta_src) = tree.read_text(&meta_rel) {
                let lists_index = nativeview_mdx::parse_meta_toml(&meta_src)
                    .iter()
                    .any(|e| e.key == "index" && !e.separator && !e.hidden);
                if !lists_index {
                    out.push(Violation::new(
                        &meta_rel,
                        1,
                        &crate_dir,
                        format!("`{meta_rel}` must list `index = ...` for `{slug}` ([INV:ui-showcase-and-docs-parity])"),
                    ));
                }
            }

            if !sidebar_slugs.contains(&slug) {
                out.push(Violation::new(
                    MODULES_SIDEBAR_META,
                    0,
                    &crate_dir,
                    format!("documented package `{slug}` is missing a top-level `{slug} = ...` sidebar entry in `{MODULES_SIDEBAR_META}` ([INV:ui-showcase-and-docs-parity])"),
                ));
            }
        }
    }
    assert!(
        module_count >= min_modules,
        "expected >= {min_modules} capability modules under packages/modules/, found {module_count} ([INV:ui-showcase-and-docs-parity])"
    );
}

fn contains_word_phrase(haystack: &str, needle: &str, ascii_case_insensitive: bool) -> bool {
    let hay = haystack.as_bytes();
    let ndl = needle.as_bytes();
    if ndl.is_empty() || ndl.len() > hay.len() {
        return false;
    }
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let first = ndl[0];
    let last_start = hay.len() - ndl.len();
    for start in 0..=last_start {
        let head_ok = if ascii_case_insensitive {
            hay[start].eq_ignore_ascii_case(&first)
        } else {
            hay[start] == first
        };
        if !head_ok {
            continue;
        }
        let end = start + ndl.len();
        let left_ok = start == 0 || !is_word(hay[start - 1]);
        let right_ok = end == hay.len() || !is_word(hay[end]);
        if !left_ok || !right_ok {
            continue;
        }
        let slice = &hay[start..end];
        let matched = if ascii_case_insensitive {
            slice.eq_ignore_ascii_case(ndl)
        } else {
            slice == ndl
        };
        if matched {
            return true;
        }
    }
    false
}

/// Scans `docs/content/**/*.mdx` for every public widget and core design-system entrypoint.
pub fn scan_docs_content_coverage(
    widgets: &[(String, String)],
    docs_mdx: &[(String, String)],
    out: &mut Vec<Violation>,
) {
    for (decl_rel, widget) in widgets {
        let pascal = snake_to_pascal(widget);
        let kebab = widget.replace('_', "-");
        let spaced = widget.replace('_', " ");
        let documented = docs_mdx.iter().any(|(_rel, content)| {
            contains_word_phrase(content, widget, false)
                || contains_word_phrase(content, &pascal, false)
                || contains_word_phrase(content, &kebab, true)
                || contains_word_phrase(content, &spaced, true)
        });
        if !documented {
            out.push(Violation::new(
                DOCS_CONTENT_DIR,
                0,
                format!("{decl_rel}: pub mod {widget}"),
                format!(
                    "public widget `{widget}` (`{pascal}`) is not documented in `{DOCS_CONTENT_DIR}/**/*.mdx` ([INV:ui-showcase-and-docs-parity])"
                ),
            ));
        }
    }
    for &entry in DOCS_CORE_ENTRYPOINTS {
        let documented = docs_mdx
            .iter()
            .any(|(_rel, content)| contains_word_phrase(content, entry, false));
        if !documented {
            out.push(Violation::new(
                DOCS_CONTENT_DIR,
                0,
                entry,
                format!(
                    "core design-system entrypoint `{entry}` is not documented in `{DOCS_CONTENT_DIR}/**/*.mdx` ([INV:ui-showcase-and-docs-parity])"
                ),
            ));
        }
    }
}

/// Verifies `examples/nativeview-docs-site/src/playgrounds/` ships live playgrounds for
/// `ThemeStudio`, `ContextMenu`, and headless primitives.
pub fn scan_docs_playgrounds_coverage(
    playground_sources: &[(String, String)],
    out: &mut Vec<Violation>,
) {
    let idents = collect_rust_code_idents(playground_sources);

    if !idents.contains("ThemeStudio") {
        out.push(Violation::new(
            PLAYGROUNDS_DIR,
            0,
            "ThemeStudio",
            format!(
                "`ThemeStudio` lacks a live playground under `{PLAYGROUNDS_DIR}/` ([INV:ui-showcase-and-docs-parity])"
            ),
        ));
    }
    if !has_widget_identifier(&idents, "context_menu", "ContextMenu") {
        out.push(Violation::new(
            PLAYGROUNDS_DIR,
            0,
            "ContextMenu",
            format!(
                "`ContextMenu` lacks a live playground under `{PLAYGROUNDS_DIR}/` ([INV:ui-showcase-and-docs-parity])"
            ),
        ));
    }
    let imports_primitives =
        idents.contains("primitives") || idents.contains("nativeview_primitives");
    let headless_hits = PLAYGROUND_HEADLESS_CANDIDATES
        .iter()
        .filter(|&&w| has_widget_identifier(&idents, w, &snake_to_pascal(w)))
        .count();
    if !imports_primitives || headless_hits < 3 {
        out.push(Violation::new(
            PLAYGROUNDS_DIR,
            0,
            "nativeview-primitives",
            format!(
                "headless primitives lack a live playground under `{PLAYGROUNDS_DIR}/` (found primitives_import={imports_primitives}, compound_primitives={headless_hits}) ([INV:ui-showcase-and-docs-parity])"
            ),
        ));
    }
}

#[cfg(test)]
mod tests;
