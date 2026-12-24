use super::*;
use crate::compile_document;

fn nav_of(files: &[(&str, &str)]) -> (NavTree, BTreeMap<String, PrevNext>) {
    let mut source = SiteSource::new();
    for (path, content) in files {
        source.insert(*path, *content);
    }
    let pages: Vec<CompiledPage> = source
        .doc_files()
        .map(|(p, c)| compile_document(&route_from_source_path(p), p, c))
        .collect();
    build_navigation(&source, &pages)
}

#[test]
fn colocated_crates_sort_across_roots_and_reject_duplicate_docs_slugs() {
    let tmp = std::env::temp_dir().join(format!("nv-mdx-colocated-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    assert_eq!(colocated_crates(&tmp), Ok(Vec::new()), "missing roots are skipped");

    for dir in [
        "packages/modules/camera/docs",
        "packages/modules/storage/src",
        "packages/framework/i18n/docs",
        "packages/framework/storage/src",
        "packages/framework/.hidden/docs",
    ] {
        std::fs::create_dir_all(tmp.join(dir)).unwrap();
    }
    std::fs::write(tmp.join("packages/framework/README.md"), "not a crate").unwrap();
    let crates = colocated_crates(&tmp).expect("undocumented duplicate slugs are allowed");
    let summary: Vec<(&str, &str, bool)> = crates
        .iter()
        .map(|c| (c.slug.as_str(), c.rel_dir.as_str(), c.has_docs))
        .collect();
    assert_eq!(
        summary,
        [
            ("camera", "packages/modules/camera", true),
            ("i18n", "packages/framework/i18n", true),
            ("storage", "packages/framework/storage", false),
            ("storage", "packages/modules/storage", false),
        ]
    );
    assert_eq!(crates[1].docs_rel(), "packages/framework/i18n/docs");

    std::fs::create_dir_all(tmp.join("packages/framework/camera/docs")).unwrap();
    let err = colocated_crates(&tmp).expect_err("two docs folders for one slug");
    assert!(
        err.contains("`camera`")
            && err.contains("packages/framework/camera")
            && err.contains("packages/modules/camera"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn folder_omits_duplicate_index_route_when_listed_as_child() {
    let (nav, _) = nav_of(&[
        ("camera/_meta.toml", "index = \"Overview\"\nsetup = \"Setup\"\n"),
        ("camera/index.mdx", "---\ntitle: \"Camera\"\n---\n# Camera\n"),
        ("camera/setup.mdx", "---\ntitle: \"Setup\"\n---\n# Setup\n"),
    ]);
    assert_eq!(nav.items.len(), 1);
    match &nav.items[0] {
        NavNode::Folder { index_route, children, .. } => {
            assert_eq!(*index_route, None);
            assert!(matches!(&children[0], NavNode::Page { title, route, .. } if title == "Overview" && route == "/camera"));
        }
        other => panic!("expected Folder, got {other:?}"),
    }
}

#[test]
fn index_only_folders_flatten_into_pages() {
    let (nav, prev_next) = nav_of(&[
        ("_meta.toml", "checkbox = { title = \"Checkbox\", badge = \"new\" }\nstepper = {}\nbare = {}\n"),
        ("checkbox/_meta.toml", "index = \"Overview\"\n"),
        ("checkbox/index.mdx", "---\ntitle: \"Checkbox Module\"\n---\n# Checkbox\n"),
        ("stepper/_meta.toml", "index = \"Stepper\"\n"),
        ("stepper/index.mdx", "---\ntitle: \"Stepper\"\nicon: \"plus\"\n---\n# Stepper\n"),
        ("bare/index.mdx", "---\ntitle: \"Bare\"\n---\n# Bare\n"),
    ]);
    let pages: Vec<_> = nav
        .items
        .iter()
        .map(|n| match n {
            NavNode::Page { title, route, badge, icon } => {
                (title.as_str(), route.as_str(), badge.as_deref(), icon.as_deref())
            }
            other => panic!("expected flattened Page, got {other:?}"),
        })
        .collect();
    assert_eq!(
        pages,
        vec![
            ("Checkbox", "/checkbox", Some("new"), None),
            ("Stepper", "/stepper", None, Some("plus")),
            ("Bare", "/bare", None, None),
        ]
    );
    assert_eq!(prev_next["/checkbox"].next.as_ref().map(|l| l.route.as_str()), Some("/stepper"));
    assert_eq!(prev_next["/stepper"].prev.as_ref().map(|l| l.title.as_str()), Some("Checkbox"));
}

#[test]
fn folders_with_more_than_their_index_stay_folders() {
    let (nav, _) = nav_of(&[
        ("guides/index.mdx", "---\ntitle: \"Guides\"\n---\n# Guides\n"),
        ("guides/intro.mdx", "---\ntitle: \"Intro\"\n---\n# Intro\n"),
        ("solo/_meta.toml", "page = \"Only\"\n"),
        ("solo/page.mdx", "---\ntitle: \"Only\"\n---\n# Only\n"),
    ]);
    assert!(matches!(&nav.items[0], NavNode::Folder { slug, index_route, children, .. }
        if slug == "guides" && index_route.as_deref() == Some("/guides") && children.len() == 1));
    // No index page: the single child is not the folder's own page, so the folder stays.
    assert!(matches!(&nav.items[1], NavNode::Folder { slug, index_route: None, children, .. }
        if slug == "solo" && children.len() == 1));
}
