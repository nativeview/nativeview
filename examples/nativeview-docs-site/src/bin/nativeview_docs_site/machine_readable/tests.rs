use std::fs;
use std::path::PathBuf;

use nativeview_docs::default_component_registry;
use nativeview_mdx::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, CompileOptions, CompiledSite, SiteSource,
    compile_site_with_validation,
};
use nativeview_mdx::to_markdown::{escape_text, table_cell};
use serde_json::Value;

use super::*;

const ROOT: &str = "https://example.org/base";

const GUIDE: &str = r#"---
title: "Routing & Links"
description: "Route   matching   and links."
---

# Routing heading replaced by the title

See [capture](/modules/camera/capture#formats), [public](/docs/modules/camera), [missing](/examples), [rust](https://www.rust-lang.org) and [top](#top).

| Call | Notes |
| :--- | ---: |
| `a | b` | pipe in **code** |

- outer
  - inner with `code`
- second

1. first
2. second

:::callout{kind="warning" title="Careful"}
Body *text*.
:::

<Callout kind="tip">Tip body.</Callout>

<Tabs>
<Tab label="Cargo">

```toml,ignore
[dependencies]
```

</Tab>
</Tabs>

<Steps>
<Step title="Install">Run it.</Step>
<Step title="Use">Call it.</Step>
</Steps>

<Cards>
<Card title="Camera" href="/modules/camera" description="Capture photos." />
</Cards>

Press <Kbd keys="Cmd+K" /> to search.

```rust
let fence = "```";
```
"#;

fn site() -> CompiledSite {
    let mut source = SiteSource::new();
    source
        .insert(
            "index.mdx",
            "---\ntitle: \"Home\"\ndescription: \"Rust UI engine for native views.\"\n---\n\n# Home\n\nWelcome.\n",
        )
        .insert("guides/routing.mdx", GUIDE)
        .insert(
            "modules/_meta.toml",
            "sep_media = { type = \"separator\", title = \"Media & Graphics\" }\ncamera = { title = \"Camera\" }\n",
        )
        .insert(
            "modules/index.mdx",
            "---\ntitle: \"Modules\"\ndescription: \"Opt-in crates.\"\n---\n\n# Modules\n\n<ModuleBento id=\"overview\" />\n\n## All modules\n\n<ModuleBento id=\"modules-directory\" />\n",
        )
        .insert(
            "modules/camera/index.mdx",
            "---\ntitle: \"Camera\"\ndescription: \"Camera capture.\"\n---\n\n# Camera\n\n<ModuleBento id=\"camera\" />\n\nUse it.\n",
        )
        .insert(
            "modules/camera/capture.mdx",
            "---\ntitle: \"Capture\"\ndescription: \"Take photos.\"\n---\n\n# Capture\n\n## Formats\n\n<LiveDemo id=\"router-sandbox\" />\n",
        );
    compile_site_with_validation(&source, &CompileOptions::default(), &default_component_registry()).0
}

fn api() -> ApiIndex {
    let item = |name: &str, module_path: &str, signature: &str| ApiItem {
        crate_idx: 0,
        language: nativeview_mdx::ApiLanguage::Rust,
        kind: ApiItemKind::Struct,
        name: name.into(),
        module_path: module_path.into(),
        signature: signature.into(),
        summary: format!("{name} summary."),
        docs: String::new(),
        source_file: String::new(),
        source_line: 0,
        members: Vec::new(),
    };
    ApiIndex::new(
        vec![ApiCrate {
            name: "nativeview-camera".into(),
            lib_name: "nativeview_camera".into(),
            version: "0.1.0".into(),
            summary: "Camera capture for every host.".into(),
            docs: String::new(),
            published: false,
        }],
        vec![
            item("Inner", "detail", "pub struct Inner"),
            item("DirectCameraClient", "", "pub struct\n    DirectCameraClient"),
        ],
    )
}

fn with_corpus<R>(api: Option<&ApiIndex>, f: impl FnOnce(&DocsCorpus<'_>) -> R) -> R {
    let site = site();
    let cfg = nativeview_docs_site::nv_docs_site_config("/base");
    let corpus = DocsCorpus::new(&site, &cfg, ROOT, api);
    f(&corpus)
}

fn page_md(corpus: &DocsCorpus<'_>, route: &str) -> String {
    let page = corpus.pages.iter().find(|p| p.route == route).expect("page");
    corpus.page_markdown(page)
}

#[test]
fn page_markdown_flattens_mdx_into_plain_markdown() {
    let api = api();
    with_corpus(Some(&api), |c| {
        let md = page_md(c, "/guides/routing");
        assert!(
            md.starts_with("# Routing & Links\n\nURL: https://example.org/base/docs/guides/routing/\n\n> Route matching and links.\n\n## ")
                || md.starts_with("# Routing & Links\n\nURL: https://example.org/base/docs/guides/routing/\n\n> Route matching and links.\n\nSee "),
            "{md}"
        );
        assert!(!md.contains("Routing heading replaced"), "body H1 is dropped");
        for expected in [
            "[capture](https://example.org/base/docs/modules/camera/capture.md#formats)",
            "[public](https://example.org/base/docs/modules/camera.md)",
            "[missing](https://example.org/base/examples/)",
            "[rust](https://www.rust-lang.org)",
            "[top](#top)",
            "| Call | Notes |\n| :--- | ---: |\n| `a \\| b` | pipe in **code** |",
            "- outer\n  - inner with `code`\n- second",
            "1. first\n2. second",
            "> **Warning: Careful**\n>\n> Body *text*.",
            "> **Tip:**\n>\n> Tip body.",
            "**Cargo**\n\n```toml\n[dependencies]\n```",
            "1. **Install**\n\n   Run it.",
            "2. **Use**\n\n   Call it.",
            "- [**Camera**](https://example.org/base/docs/modules/camera.md): Capture photos.",
            "Press `Cmd+K` to search.",
            "````rust\nlet fence = \"```\";\n````",
        ] {
            assert!(md.contains(expected), "missing {expected:?} in:\n{md}");
        }
        assert!(!md.contains('<') || !has_component_tag(&md), "{md}");
    });
}

/// First line with `<PascalCase` outside fenced code and inline code spans.
fn component_tag_line(md: &str) -> Option<&str> {
    let mut in_fence = false;
    md.lines().find(|line| {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            return false;
        }
        if in_fence {
            return false;
        }
        let outside_code: String = line.split('`').step_by(2).collect();
        outside_code.match_indices('<').any(|(i, _)| {
            !outside_code[..i].ends_with('\\')
                && outside_code[i + 1..].chars().next().is_some_and(|c| c.is_ascii_uppercase())
        })
    })
}

fn has_component_tag(md: &str) -> bool {
    component_tag_line(md).is_some()
}

#[test]
fn embeds_become_summaries_links_and_api_sections() {
    let api = api();
    with_corpus(Some(&api), |c| {
        let capture = page_md(c, "/modules/camera/capture");
        assert!(!has_component_tag(&capture), "{capture}");
        assert!(capture.contains("**Live demo: "), "{capture}");
        assert!(
            capture.contains("[the HTML page](https://example.org/base/docs/modules/camera/capture/)"),
            "{capture}"
        );
        assert!(capture.contains("```rust\n"), "demo source is inlined: {capture}");

        let modules = page_md(c, "/modules");
        assert!(
            modules.contains("## All modules\n\n### Media & Graphics\n\n- [Camera](https://example.org/base/docs/modules/camera.md) (`nativeview-camera`): Camera capture."),
            "{modules}"
        );

        let camera = page_md(c, "/modules/camera");
        assert!(!camera.contains("Apple keynote"), "visual bento prose is dropped");
        assert!(
            camera.contains("## Guides\n\n- [Capture](https://example.org/base/docs/modules/camera/capture.md): Take photos."),
            "{camera}"
        );
        assert!(camera.contains("## API reference: `nativeview-camera`\n\nCamera capture for every host.\n\nFull reference (2 public items): https://example.org/base/docs/api/nativeview-camera/"), "{camera}");
        let root_item = camera
            .find("[`pub struct DirectCameraClient`](https://example.org/base/docs/api/nativeview-camera/struct.DirectCameraClient/): DirectCameraClient summary.")
            .expect("crate-root item with one-line signature");
        let nested = camera.find("`pub struct Inner`").expect("nested item");
        assert!(root_item < nested, "crate-root items come first");
    });
    with_corpus(None, |c| {
        let camera = page_md(c, "/modules/camera");
        assert!(!camera.contains("API reference"), "no API section without api.nv-api");
    });
}

#[test]
fn llms_txt_lists_every_page_grouped_by_section() {
    let api = api();
    with_corpus(Some(&api), |c| {
        let txt = llms::llms_txt(c);
        assert!(txt.starts_with("# Native View Engine\n\n> Rust UI engine for native views.\n\n"), "{txt}");
        for expected in [
            "- [Full documentation](https://example.org/base/llms-full.txt)",
            "- [Module catalog](https://example.org/base/docs/modules.json)",
            "- [Demo catalog](https://example.org/base/demos.json)",
            "- [API index](https://example.org/base/docs/api/index.json)",
            "## Demos\n\n- [Interactive demos](https://example.org/base/demos/)",
            "- [Aligned Flight Search](https://example.org/base/demos/flight-search/) ([source](https://example.org/base/demos/flight-search.rs)):",
            "## Docs\n\n- [",
            "- [Home](https://example.org/base/docs.md): Rust UI engine for native views.\n",
            "- [Routing & Links](https://example.org/base/docs/guides/routing.md): Route matching and links.",
            "- [Modules](https://example.org/base/docs/modules.md): Opt-in crates.",
            "## Modules: Media & Graphics\n\n- [Camera (`nativeview-camera`)](https://example.org/base/docs/modules/camera.md): Camera capture.\n- [Camera: Capture](https://example.org/base/docs/modules/camera/capture.md): Take photos.",
            "## API Reference\n\n- [API reference](https://example.org/base/docs/api/)",
            "- [nativeview-camera](https://example.org/base/docs/api/nativeview-camera/): Camera capture for every host.",
        ] {
            assert!(txt.contains(expected), "missing {expected:?} in:\n{txt}");
        }
        for page in &c.pages {
            assert!(txt.contains(&c.links.md_url(&page.route)), "{} not listed", page.route);
        }
    });
    with_corpus(None, |c| {
        let txt = llms::llms_txt(c);
        assert!(!txt.contains("index.json") && !txt.contains("## API Reference"), "{txt}");
    });
}

#[test]
fn llms_full_txt_concatenates_pages_with_canonical_headers() {
    let api = api();
    with_corpus(Some(&api), |c| {
        let full = llms::llms_full_txt(c);
        assert!(full.starts_with("# Native View Engine\n\n> Rust UI engine for native views.\n"), "{full}");
        for page in &c.pages {
            let header = format!("\n---\n\n# {}\n\nURL: {}\n", page.title, c.links.html_url(&page.route));
            assert!(full.contains(&header), "missing {header:?}");
        }
        assert!(full.contains("# API Reference\n\nURL: https://example.org/base/docs/api/\n"));
        assert!(full.contains("## API reference: `nativeview-camera`"));
        assert!(!has_component_tag(&full));
    });
}

#[test]
fn modules_json_has_stable_schema() {
    let api = api();
    with_corpus(Some(&api), |c| {
        let raw = catalog_json::modules_json(c).expect("json");
        assert_eq!(raw, catalog_json::modules_json(c).expect("json"), "deterministic");
        let doc: Value = serde_json::from_str(&raw).expect("valid JSON");
        assert_eq!(doc["schema_version"], 1);
        assert_eq!(doc["markdown_url"], "https://example.org/base/docs/modules.md");
        assert_eq!(doc["categories"], serde_json::json!(["Media & Graphics"]));
        let camera = &doc["modules"][0];
        assert_eq!(camera["slug"], "camera");
        assert_eq!(camera["title"], "Camera");
        assert_eq!(camera["crate_name"], "nativeview-camera");
        assert_eq!(camera["category"], "Media & Graphics");
        assert_eq!(camera["description"], "Camera capture.");
        assert_eq!(camera["url"], "https://example.org/base/docs/modules/camera/");
        assert_eq!(camera["markdown_url"], "https://example.org/base/docs/modules/camera.md");
        assert_eq!(camera["og_image"], "https://example.org/base/assets/docs/bento/camera-og.png");
        assert_eq!(camera["guides"][0]["title"], "Capture");
        assert_eq!(camera["guides"][0]["markdown_url"], "https://example.org/base/docs/modules/camera/capture.md");
        assert_eq!(camera["api_item_count"], 2);
        assert_eq!(camera["api_url"], "https://example.org/base/docs/api/nativeview-camera/");
        assert_eq!(camera["top_symbols"][0]["path"], "nativeview_camera::DirectCameraClient");
        assert_eq!(camera["top_symbols"][0]["kind"], "struct");
        assert_eq!(camera["top_symbols"][0]["signature"], "pub struct DirectCameraClient");

        let api_doc: Value = serde_json::from_str(&catalog_json::api_index_json(c, &api).expect("json")).expect("valid");
        assert_eq!(api_doc["crates"][0]["item_count"], 2);
        assert_eq!(api_doc["items"].as_array().map(Vec::len), Some(2));
        assert_eq!(api_doc["items"][1]["crate"], "nativeview-camera");
    });
    with_corpus(None, |c| {
        let doc: Value = serde_json::from_str(&catalog_json::modules_json(c).expect("json")).expect("valid");
        let camera = &doc["modules"][0];
        assert!(camera["api_item_count"].is_null() && camera["top_symbols"].is_null());
    });
}

#[test]
fn alternate_link_and_markdown_urls() {
    assert_eq!(
        markdown_alternate_link(ROOT, "/docs/modules/camera", "Camera & \"Lens\""),
        "<link rel=\"alternate\" type=\"text/markdown\" href=\"https://example.org/base/docs/modules/camera.md\" title=\"Camera &amp; &quot;Lens&quot; (Markdown)\">"
    );
    assert_eq!(markdown_url("https://x.org", "/docs/"), "https://x.org/docs.md");
    assert_eq!(markdown_url("https://x.org", "/"), "https://x.org/index.md");
}

#[test]
fn emit_writes_every_file_next_to_its_html_route() {
    let api = api();
    let out: PathBuf = std::env::temp_dir().join(format!(
        "nv-machine-readable-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = fs::remove_dir_all(&out);
    let summary = with_corpus(Some(&api), |c| emit_machine_readable(&out, c)).expect("emit");
    assert_eq!(summary.markdown_pages, 5);
    assert_eq!(summary.modules, 1);
    assert_eq!(summary.demos, nativeview_demos::DEMOS.len());
    for rel in [
        "docs.md",
        "docs/guides/routing.md",
        "docs/modules.md",
        "docs/modules/camera.md",
        "docs/modules/camera/capture.md",
        "llms.txt",
        "llms-full.txt",
        "demos.json",
        "demos/flight-search.rs",
        "demos/fluid-sheet.rs",
        "demos/shared-deck.rs",
        "demos/tactile-dial.rs",
        "demos/shader-field.rs",
        "demos/rolling-otp.rs",
        "demos/tactile-controls.rs",
        "demos/motion-catalog.rs",
        "demos/like-burst.rs",
        "demos/mobile-craft.rs",
        "demos/crm.rs",
        "docs/modules.json",
        "docs/api/index.json",
    ] {
        assert!(out.join(rel).is_file(), "{rel} missing");
    }
    let demos_raw = fs::read_to_string(out.join("demos.json")).expect("read demos.json");
    let demos_val: Value = serde_json::from_str(&demos_raw).expect("valid demos.json");
    let demos_arr = demos_val.as_array().expect("demos.json must be a JSON array");
    assert_eq!(demos_arr.len(), nativeview_demos::DEMOS.len());
    assert_eq!(demos_arr[0]["slug"], "flight-search");
    assert_eq!(demos_arr[0]["route"], "/demos/flight-search");
    assert_eq!(demos_arr[0]["source_url"], "https://example.org/base/demos/flight-search.rs");
    assert!(demos_arr[0]["primitives"].as_array().is_some_and(|p| !p.is_empty()));
    let flight_rs = fs::read_to_string(out.join("demos/flight-search.rs")).expect("read flight-search.rs");
    assert!(flight_rs.contains("pub fn view()"));
    let full = fs::read_to_string(out.join("llms-full.txt")).expect("read");
    assert_eq!(full.len(), summary.llms_full_bytes);
    let _ = fs::remove_dir_all(&out);
}

/// The real `docs/content` + `packages/modules/*/docs` corpus: every page renders without MDX
/// component tags and appears in `llms.txt`; every module appears in `modules.json`.
#[test]
fn embedded_docs_corpus_is_clean() {
    let site = nativeview_docs_site::embedded_compiled_site();
    let cfg = nativeview_docs_site::nv_docs_site_config("");
    let corpus = DocsCorpus::new(&site, &cfg, "https://nativeview.org", None);
    assert_eq!(corpus.pages.len(), site.pages.len());
    let txt = llms::llms_txt(&corpus);
    for page in &corpus.pages {
        let md = corpus.page_markdown(page);
        assert_eq!(component_tag_line(&md), None, "{} leaks an MDX tag", page.route);
        assert!(txt.contains(&format!("({})", corpus.links.md_url(&page.route))), "{}", page.route);
    }
    for module in &corpus.catalog.modules {
        let page = corpus.module_page(module).expect("module page");
        let md = corpus.page_markdown(page);
        assert!(md.matches("\n## Guides\n").count() <= 1, "{} lists guides twice", module.slug);
        for guide in corpus.guides(module) {
            let link = format!("({})", corpus.links.md_url(&guide.route));
            assert!(md.contains(&link), "{} does not link {}", module.slug, guide.route);
        }
    }
    let modules = corpus.page_markdown(site.page("/modules").expect("modules page"));
    for module in &corpus.catalog.modules {
        assert!(modules.contains(&format!("(`{}`)", module.crate_name)), "{} missing", module.slug);
    }
    let doc: Value = serde_json::from_str(&catalog_json::modules_json(&corpus).expect("json")).expect("valid");
    assert_eq!(doc["modules"].as_array().map(Vec::len), Some(corpus.catalog.modules.len()));
    for word in ["flagship", "high-performance", "seamless", "blazing", "world-class"] {
        assert!(!txt.to_lowercase().contains(word), "llms.txt says {word}");
    }
}

#[test]
fn review_regressions_escape_captions_root_out_path_and_code_spans() {
    let out = PathBuf::from("/tmp/nv-mr-test");
    assert_eq!(out_path(&out, "/", ".md"), Ok(out.join("index.md")));
    assert_eq!(out_path(&out, "/", "/index.json"), Ok(out.join("index.json")));
    assert_eq!(out_path(&out, "/docs/modules", ".md"), Ok(out.join("docs/modules.md")));

    assert_eq!(code_span(""), "");
    assert_eq!(code_span(" x "), "`  x  `");
    assert_eq!(escape_text(r"Option<T> and \<Tag>"), r"Option\<T> and \<Tag>");

    let mut source = SiteSource::new();
    source.insert(
        "cap.mdx",
        "---\ntitle: \"Cap\"\n---\n\n<ApiTable title=\"Methods\" caption=\"Returns Option<accesskit::TreeUpdate>.\">\n\n| A |\n| --- |\n| `a\\\\|b` |\n\n</ApiTable>\n\nEmpty <Kbd keys=\"\" /> and <Badge label=\"\" />.\n",
    );
    let site = compile_site_with_validation(&source, &CompileOptions::default(), &default_component_registry()).0;
    let cfg = nativeview_docs_site::nv_docs_site_config("/base");
    let corpus = DocsCorpus::new(&site, &cfg, ROOT, None);
    let md = corpus.page_markdown(site.page("/cap").expect("cap"));
    assert!(md.contains(r"Returns Option\<accesskit::TreeUpdate>."), "{md}");
    assert!(!md.contains("``") && !md.contains("****"), "{md}");
    let ctx = PageContext { corpus: &corpus, page_url: ROOT };
    assert_eq!(table_cell(&[nativeview_mdx::Inline::Code(r"a\\|b".into())], &ctx), r"`a\\\|b`");
}
