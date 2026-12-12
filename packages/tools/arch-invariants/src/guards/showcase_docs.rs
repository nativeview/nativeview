//! `[INV:ui-showcase-and-docs-parity]`: every public UI primitive, core design-system entrypoint,
//! and capability module stays dogfooded in `examples/kitchen-sink`, documented in `docs/content/`
//! or `packages/modules/<cap>/docs/`, and backed by live docs-site playgrounds.

use std::collections::BTreeSet;

use crate::source::lexer::{strip, Lang, Strip};
use crate::{RepoIndex, Violation};

const WIDGETS_DIR: &str = "packages/framework/primitives/src/widgets";
const KITCHEN_SINK_SRC: &str = "examples/kitchen-sink/src";
const DOCS_CONTENT_DIR: &str = "docs/content";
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
/// exact `PascalCase` type/component name, or CamelCase `nativeview-ui` wrapper such as
/// `TabsRoot`, `DropdownMenu`, `ToastProvider`, `BottomSheet`).
pub fn has_widget_identifier(idents: &BTreeSet<String>, snake: &str, pascal: &str) -> bool {
    if idents.contains(snake) || idents.contains(pascal) {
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

/// Ensures every `packages/modules/<cap>/` directory with a `Cargo.toml` ships non-empty `docs/*.mdx`.
pub fn scan_module_docs_coverage(idx: &RepoIndex, out: &mut Vec<Violation>) {
    let mut module_count = 0usize;
    for cap in idx.dirs_in("packages/modules") {
        let manifest = format!("packages/modules/{cap}/Cargo.toml");
        if !idx.is_file(&manifest) {
            continue;
        }
        module_count += 1;
        let docs_dir = format!("packages/modules/{cap}/docs");
        let has_non_empty_mdx = idx
            .files_under(&docs_dir)
            .into_iter()
            .filter(|rel| rel.ends_with(".mdx"))
            .any(|rel| idx.read_text(&rel).is_some_and(|t| !t.trim().is_empty()));
        if !has_non_empty_mdx {
            out.push(Violation::new(
                format!("{docs_dir}/"),
                0,
                manifest,
                format!(
                    "capability module `{cap}` has no non-empty MDX documentation under `{docs_dir}/` (add `{docs_dir}/index.mdx`) ([INV:ui-showcase-and-docs-parity])"
                ),
            ));
        }
    }
    assert!(
        module_count >= 20,
        "expected >= 20 capability modules under packages/modules/, found {module_count} ([INV:ui-showcase-and-docs-parity])"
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
mod tests {
    use super::*;

    #[test]
    fn snake_to_pascal_converts_multi_word_names() {
        assert_eq!(snake_to_pascal("accordion"), "Accordion");
        assert_eq!(snake_to_pascal("hover_card"), "HoverCard");
        assert_eq!(snake_to_pascal("number_field"), "NumberField");
        assert_eq!(snake_to_pascal("selection_area"), "SelectionArea");
    }

    #[test]
    fn grouping_mod_detection_distinguishes_container_vs_leaf_modules() {
        let grouping = syn::parse_file("pub mod combobox;\npub mod field;\n").expect("parse");
        assert!(is_grouping_mod_file(&grouping));
        assert_eq!(extract_pub_mod_names(&grouping), vec!["combobox", "field"]);

        let leaf = syn::parse_file(
            "pub mod state;\npub fn Root() {}\n#[cfg(test)]\npub mod tests;\n",
        )
        .expect("parse");
        assert!(!is_grouping_mod_file(&leaf));
        assert_eq!(extract_pub_mod_names(&leaf), vec!["state"]);
    }

    #[test]
    fn kitchen_sink_scan_ignores_comments_and_strings_and_accepts_wrappers() {
        let widgets = vec![
            ("widgets/mod.rs".to_owned(), "accordion".to_owned()),
            ("widgets/mod.rs".to_owned(), "collapsible".to_owned()),
            ("widgets/mod.rs".to_owned(), "tabs".to_owned()),
            ("widgets/mod.rs".to_owned(), "hover_card".to_owned()),
        ];

        // Comments and string literals must NOT satisfy kitchen-sink coverage.
        let fake = vec![(
            "examples/kitchen-sink/src/lib.rs".to_owned(),
            r#"
                // Accordion HoverCard TabsRoot UiProvider ThemeStudio ThemePresetCode SelectionArea
                pub fn demo() {
                    let _ = "Collapsible inspector pane";
                    let _ = "HoverCard";
                }
            "#
            .to_owned(),
        )];
        let mut out = Vec::new();
        scan_kitchen_sink_coverage(&widgets, &fake, &mut out);
        assert_eq!(out.len(), 8, "expected 4 widgets + 4 entrypoints missing: {out:?}");

        // Real code usages (direct + CamelCase wrapper TabsRoot) must pass cleanly.
        let real = vec![(
            "examples/kitchen-sink/src/lib.rs".to_owned(),
            r#"
                use nativeview_ui::{
                    Accordion, Collapsible, HoverCard, SelectionArea, TabsRoot,
                    ThemePresetCode, ThemeStudio, UiProvider,
                };
            "#
            .to_owned(),
        )];
        let mut out = Vec::new();
        scan_kitchen_sink_coverage(&widgets, &real, &mut out);
        assert!(out.is_empty(), "expected clean coverage: {out:?}");
    }

    #[test]
    fn docs_and_playground_scans_flag_missing_entries() {
        let widgets = vec![
            ("widgets/mod.rs".to_owned(), "hover_card".to_owned()),
            ("widgets/forms/mod.rs".to_owned(), "pin_input".to_owned()),
        ];
        let good_docs = vec![(
            "docs/content/guides/primitives.mdx".to_owned(),
            "Use `HoverCard`, `PinInput`, `UiProvider`, `ThemeStudio`, `ThemePresetCode`, and `nv add`.".to_owned(),
        )];
        let mut out = Vec::new();
        scan_docs_content_coverage(&widgets, &good_docs, &mut out);
        assert!(out.is_empty(), "{out:?}");

        let bad_docs = vec![(
            "docs/content/guides/primitives.mdx".to_owned(),
            "Only `HoverCard` and `UiProvider` are mentioned.".to_owned(),
        )];
        let mut out = Vec::new();
        scan_docs_content_coverage(&widgets, &bad_docs, &mut out);
        assert_eq!(out.len(), 4, "pin_input + ThemeStudio + ThemePresetCode + nv add: {out:?}");

        let good_pg = vec![(
            "examples/nativeview-docs-site/src/playgrounds/mod.rs".to_owned(),
            "use nativeview_ui::ThemeStudio;\nuse nativeview_ui::primitives::{context_menu, field, number_field, pin_input};\n"
                .to_owned(),
        )];
        let mut out = Vec::new();
        scan_docs_playgrounds_coverage(&good_pg, &mut out);
        assert!(out.is_empty(), "{out:?}");

        let bad_pg = vec![(
            "examples/nativeview-docs-site/src/playgrounds/mod.rs".to_owned(),
            "// ThemeStudio ContextMenu primitives\npub fn empty() {}\n".to_owned(),
        )];
        let mut out = Vec::new();
        scan_docs_playgrounds_coverage(&bad_pg, &mut out);
        assert_eq!(out.len(), 3, "ThemeStudio + ContextMenu + headless primitives: {out:?}");
    }
}
