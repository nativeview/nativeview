use std::collections::BTreeMap;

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

struct MemTree(BTreeMap<String, String>);

impl SourceTree for MemTree {
    fn read_text(&self, rel: &str) -> Option<String> {
        self.0.get(rel).cloned()
    }

    fn is_file(&self, rel: &str) -> bool {
        self.0.contains_key(rel)
    }

    fn files_under(&self, dir: &str) -> Vec<String> {
        let prefix = format!("{}/", dir.trim_end_matches('/'));
        self.0.keys().filter(|k| k.starts_with(&prefix)).cloned().collect()
    }

    fn dirs_in(&self, dir: &str) -> Vec<String> {
        let prefix = format!("{}/", dir.trim_end_matches('/'));
        let mut dirs: BTreeSet<String> = BTreeSet::new();
        for k in self.0.keys() {
            if let Some(rest) = k.strip_prefix(&prefix)
                && let Some((head, _)) = rest.split_once('/')
            {
                dirs.insert(head.to_owned());
            }
        }
        dirs.into_iter().collect()
    }
}

#[test]
fn module_docs_coverage_flags_missing_index_meta_and_sidebar() {
    let mut files = BTreeMap::new();
    let valid_index = "---\ntitle: \"Alpha\"\ndescription: \"Alpha docs.\"\n---\n\nBody.\n";
    let missing_desc_index = "---\ntitle: \"Epsilon\"\n---\n\nBody.\n";
    files.insert(
        MODULES_SIDEBAR_META.into(),
        "alpha = { title = \"Alpha\" }\nbeta = { title = \"Beta\" }\nepsilon = { title = \"Epsilon\" }\n".into(),
    );
    // alpha: valid module with docs/index.mdx, docs/_meta.toml listing index, and sidebar entry.
    files.insert("packages/modules/alpha/Cargo.toml".into(), "[package]\nname = \"a\"\n".into());
    files.insert("packages/modules/alpha/docs/index.mdx".into(), valid_index.into());
    files.insert("packages/modules/alpha/docs/_meta.toml".into(), "index = \"Overview\"\n".into());
    // beta: missing docs/index.mdx and missing `index` in docs/_meta.toml.
    files.insert("packages/modules/beta/Cargo.toml".into(), "[package]\nname = \"b\"\n".into());
    files.insert("packages/modules/beta/docs/_meta.toml".into(), "getting-started = \"Start\"\n".into());
    // gamma: valid index, missing sidebar entry.
    files.insert("packages/modules/gamma/Cargo.toml".into(), "[package]\nname = \"g\"\n".into());
    files.insert("packages/modules/gamma/docs/index.mdx".into(), valid_index.into());
    // epsilon: docs/index.mdx missing frontmatter description.
    files.insert("packages/modules/epsilon/Cargo.toml".into(), "[package]\nname = \"e\"\n".into());
    files.insert("packages/modules/epsilon/docs/index.mdx".into(), missing_desc_index.into());
    // framework spec crate without docs/index.mdx or sidebar entry.
    files.insert(
        "packages/framework/delta/Cargo.toml".into(),
        "[package]\nname = \"d\"\n[package.metadata.nativeview]\nspec = \"src/spec.rs\"\n".into(),
    );

    let mut out = Vec::new();
    scan_module_docs_coverage_in(&MemTree(files), 1, &mut out);
    assert!(out.iter().any(|v| v.path == "packages/modules/beta/docs/index.mdx"), "{out:?}");
    assert!(out.iter().any(|v| v.path == "packages/modules/beta/docs/_meta.toml"), "{out:?}");
    assert!(out.iter().any(|v| v.path == MODULES_SIDEBAR_META && v.snippet.contains("gamma")), "{out:?}");
    assert!(out.iter().any(|v| v.path == "packages/modules/epsilon/docs/index.mdx"), "{out:?}");
    assert!(out.iter().any(|v| v.path == "packages/framework/delta/docs/index.mdx"), "{out:?}");
    assert!(out.iter().any(|v| v.path == MODULES_SIDEBAR_META && v.snippet.contains("delta")), "{out:?}");
    assert_eq!(out.len(), 6, "{out:?}");
}
