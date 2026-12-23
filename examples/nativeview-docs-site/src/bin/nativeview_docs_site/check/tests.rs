use super::*;
use nativeview_mdx::LANGTABS_ALLOWLIST_PATH;

const COMPLETE_LANG_TABS: &str = "\
<LangTabs>

```rust
let _ = 1;
```

```swift
let _ = 1
```

```kotlin
val x = 1
```

```dart
final x = 1;
```

```cpp
int x = 1;
```

```typescript
const x = 1;
```

</LangTabs>
";

#[test]
fn validate_content_dir_expands_lang_tabs_includes_and_fails_on_missing_file_or_region() {
    let tmp = std::env::temp_dir().join(format!("nv-docs-check-inc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let content = tmp.join("docs/content");
    let examples = tmp.join("docs/examples");
    std::fs::create_dir_all(&content).unwrap();
    std::fs::create_dir_all(&examples).unwrap();
    std::fs::write(
        examples.join("Main.swift"),
        "// #region copy\nlet x = 42\n// #endregion\n",
    )
    .unwrap();
    std::fs::write(
        content.join("index.mdx"),
        "---\ntitle: Home\n---\n\n<LangTabs>\n\n```rust\nlet _ = 1;\n```\n\n```swift file=../examples/Main.swift region=copy\n```\n\n```kotlin\nval x = 1\n```\n\n```dart\nfinal x = 1;\n```\n\n```cpp\nint x = 1;\n```\n\n```typescript\nconst x = 1;\n```\n\n</LangTabs>\n",
    )
    .unwrap();

    let ok = validate_content_dir(&content).expect("validate valid include");
    assert!(ok.diagnostics.is_empty(), "unexpected diagnostics: {:?}", ok.diagnostics);
    assert!(ok.site.pages[0].plain_text.contains("let x = 42"));

    std::fs::write(
        content.join("broken.mdx"),
        "---\ntitle: Broken\n---\n\n```swift file=../examples/Missing.swift\n```\n\n```swift file=../examples/Main.swift region=missing\n```\n",
    )
    .unwrap();
    let err = validate_content_dir(&content).expect("validate broken include");
    assert_eq!(err.diagnostics.len(), 2, "diagnostics: {:?}", err.diagnostics);
    assert!(err.diagnostics[0].message.contains("does not exist"));
    assert!(err.diagnostics[1].message.contains("region `missing` not found"));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn validate_content_dir_catches_incomplete_langtabs_and_unwrapped_rust_fences_in_modules() {
    let tmp = std::env::temp_dir().join(format!("nv-docs-check-lang-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let content = tmp.join("docs/content");
    let mod_docs = tmp.join("packages/modules/demo-mod/docs");
    let ro_docs = tmp.join("packages/modules/ro-mod/docs");
    std::fs::create_dir_all(&content).unwrap();
    std::fs::create_dir_all(&mod_docs).unwrap();
    std::fs::create_dir_all(&ro_docs).unwrap();
    std::fs::write(content.join("index.mdx"), "---\ntitle: Home\n---\n\n# Home\n").unwrap();

    // Multi-language module with incomplete <LangTabs> on index.mdx and unwrapped rust fence on guide.mdx.
    std::fs::write(
        mod_docs.join("index.mdx"),
        "---\ntitle: Demo Mod\ndescription: Demo\n---\n\n<LangTabs>\n\n```rust\nlet _ = 1;\n```\n\n</LangTabs>\n",
    )
    .unwrap();
    std::fs::write(
        mod_docs.join("guide.mdx"),
        "---\ntitle: Guide\ndescription: Guide\n---\n\n```rust\nfn unwrapped() {}\n```\n",
    )
    .unwrap();
    // Rust-only module with properly wrapped <LangOnly lang="rust"> passes cleanly.
    std::fs::write(
        ro_docs.join("index.mdx"),
        "---\ntitle: RO Mod\ndescription: Rust only\nbadge: \"Rust-only\"\n---\n\n<LangOnly lang=\"rust\">\n\n```rust\nlet _ = 1;\n```\n\n</LangOnly>\n",
    )
    .unwrap();

    let report = validate_content_dir(&content).expect("validate module lang coverage");
    assert!(
        report.diagnostics.iter().any(|d| {
            d.file == "modules/demo-mod/index.mdx" && d.message.contains("missing SDK language(s)")
        }),
        "expected incomplete <LangTabs> diagnostic: {:?}",
        report.diagnostics
    );
    assert!(
        report.diagnostics.iter().any(|d| {
            d.file == "modules/demo-mod/guide.mdx" && d.message.contains("Unwrapped `rust`")
        }),
        "expected unwrapped rust fence diagnostic: {:?}",
        report.diagnostics
    );
    assert!(
        !report.diagnostics.iter().any(|d| d.file.contains("ro-mod")),
        "Rust-only module with <LangOnly> must not emit diagnostics: {:?}",
        report.diagnostics
    );

    // Fixing demo-mod makes validation pass with zero errors.
    std::fs::write(
        mod_docs.join("index.mdx"),
        format!("---\ntitle: Demo Mod\ndescription: Demo\n---\n\n{COMPLETE_LANG_TABS}"),
    )
    .unwrap();
    std::fs::write(
        mod_docs.join("guide.mdx"),
        "---\ntitle: Guide\ndescription: Guide\n---\n\n<LangOnly lang=\"rust\">\n\n```rust\nfn wrapped() {}\n```\n\n</LangOnly>\n",
    )
    .unwrap();
    let ok = validate_content_dir(&content).expect("validate fixed module lang coverage");
    assert!(ok.diagnostics.is_empty(), "expected zero diagnostics after fix: {:?}", ok.diagnostics);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn validate_content_dir_catches_subpage_partial_non_rust_langonly_nested_and_empty_spec_docs() {
    let tmp = std::env::temp_dir().join(format!("nv-docs-check-loopholes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let content = tmp.join("docs/content");
    let sub_docs = tmp.join("packages/modules/sub-mod/docs");
    let nested_docs = tmp.join("packages/modules/nested-mod/docs");
    let nodocs_mod = tmp.join("packages/modules/nodocs-spec");
    std::fs::create_dir_all(&content).unwrap();
    std::fs::create_dir_all(&sub_docs).unwrap();
    std::fs::create_dir_all(&nested_docs).unwrap();
    std::fs::create_dir_all(&nodocs_mod).unwrap();
    std::fs::write(content.join("index.mdx"), "---\ntitle: Home\n---\n\n# Home\n").unwrap();
    std::fs::write(tmp.join(LANGTABS_ALLOWLIST_PATH), "# empty\n").unwrap();

    // Spec crate detected via `[package.metadata.nativeview] spec` with NO `docs/` dir.
    std::fs::write(
        nodocs_mod.join("Cargo.toml"),
        "[package]\nname = \"nodocs-spec\"\n[package.metadata.nativeview]\nspec = \"src/custom_spec.rs\"\n",
    )
    .unwrap();

    std::fs::write(
        sub_docs.join("index.mdx"),
        format!("---\ntitle: Sub Mod\ndescription: Sub\n---\n\n{COMPLETE_LANG_TABS}"),
    )
    .unwrap();
    std::fs::write(
        sub_docs.join("partial.mdx"),
        "---\ntitle: Partial\ndescription: Partial\n---\n\n<LangTabs>\n\n```rust\nlet _ = 1;\n```\n\n</LangTabs>\n",
    )
    .unwrap();
    std::fs::write(
        sub_docs.join("wrong-langonly.mdx"),
        "---\ntitle: Wrong\ndescription: Wrong\n---\n\n<LangOnly lang=\"swift\">\n\n```rust\nfn leak() {}\n```\n\n</LangOnly>\n",
    )
    .unwrap();
    std::fs::write(
        nested_docs.join("index.mdx"),
        format!("---\ntitle: Nested\ndescription: Nested\n---\n\n<LangOnly lang=\"rust\">\n\n{COMPLETE_LANG_TABS}\n</LangOnly>\n"),
    )
    .unwrap();

    let report = validate_content_dir(&content).expect("validate loopholes");
    assert!(
        report.diagnostics.iter().any(|d| d.file == "modules/sub-mod/partial.mdx" && d.message.contains("missing SDK language(s)")),
        "sub-page partial <LangTabs> must fail: {:?}",
        report.diagnostics
    );
    assert!(
        report.diagnostics.iter().any(|d| d.file == "modules/sub-mod/wrong-langonly.mdx" && d.message.contains("Unwrapped `rust`")),
        "rust fence inside <LangOnly lang=\"swift\"> must fail: {:?}",
        report.diagnostics
    );
    assert!(
        report.diagnostics.iter().any(|d| d.file == "modules/nested-mod/index.mdx" && d.message.contains("nests `<LangTabs>` inside `<LangOnly>`")),
        "<LangTabs> inside <LangOnly lang=\"rust\"> must fail: {:?}",
        report.diagnostics
    );
    assert!(
        report.diagnostics.iter().any(|d| d.file == "packages/modules/nodocs-spec/docs/index.mdx"),
        "spec crate without docs/ must fail on docs/index.mdx too: {:?}",
        report.diagnostics
    );
    assert!(
        report.diagnostics.iter().any(|d| d.file == "packages/modules/nodocs-spec/docs/getting-started.mdx"),
        "spec crate without docs/ must fail on docs/getting-started.mdx: {:?}",
        report.diagnostics
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn validate_content_dir_guards_docs_content_pages_and_exempts_manifest_and_hosts() {
    let tmp = std::env::temp_dir().join(format!("nv-docs-check-content-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let content = tmp.join("docs/content");
    let guides = content.join("guides");
    let hosts = content.join("hosts");
    std::fs::create_dir_all(&guides).unwrap();
    std::fs::create_dir_all(&hosts).unwrap();
    std::fs::write(content.join("index.mdx"), "---\ntitle: Home\n---\n\n# Home\n").unwrap();

    // Unwrapped rust fence, untitled toml + Cargo.toml, partial <LangTabs> under guides/,
    // and nested <LangTabs> inside <LangOnly> under hosts/ must all fail.
    std::fs::write(
        guides.join("unwrapped.mdx"),
        "---\ntitle: Unwrapped\n---\n\n```rust\nfn leak() {}\n```\n",
    )
    .unwrap();
    std::fs::write(
        guides.join("toml-leak.mdx"),
        "---\ntitle: Toml\n---\n\n```toml\n[dependencies]\n```\n\n```toml title=\"Cargo.toml\"\n[package]\nname = \"x\"\n```\n",
    )
    .unwrap();
    std::fs::write(
        guides.join("partial.mdx"),
        "---\ntitle: Partial\n---\n\n<LangTabs>\n\n```rust\nlet _ = 1;\n```\n\n```swift\nlet _ = 1\n```\n\n</LangTabs>\n",
    )
    .unwrap();
    std::fs::write(
        hosts.join("nested.mdx"),
        "---\ntitle: Nested\n---\n\n<LangOnly lang=\"swift\">\n\n<LangTabs>\n\n```swift\nlet _ = 1\n```\n\n```dart\nfinal x = 1;\n```\n\n</LangTabs>\n\n</LangOnly>\n",
    )
    .unwrap();
    std::fs::write(
        hosts.join("single.mdx"),
        "---\ntitle: Single Host\n---\n\n<LangTabs>\n\n```rust\nfn sneaky() {}\n```\n\n</LangTabs>\n",
    )
    .unwrap();
    std::fs::write(
        guides.join("plain.md"),
        "---\ntitle: Plain Markdown\n---\n\n```rust\nfn md_leak() {}\n```\n",
    )
    .unwrap();
    // Exempt: nativeview.toml manifest + 2-language Swift/Dart <LangTabs> under hosts/.
    std::fs::write(
        guides.join("manifest.mdx"),
        "---\ntitle: Manifest\n---\n\n```toml title=\"nativeview.toml\"\n[app]\nname = \"Demo\"\n```\n",
    )
    .unwrap();
    std::fs::write(
        hosts.join("swiftui-flutter.mdx"),
        "---\ntitle: SwiftUI & Flutter\n---\n\n<LangTabs>\n\n```swift\nlet _ = 1\n```\n\n```dart\nfinal x = 1;\n```\n\n</LangTabs>\n",
    )
    .unwrap();

    let report = validate_content_dir(&content).expect("validate docs/content rules");
    assert!(
        report.diagnostics.iter().any(|d| {
            d.file == "guides/unwrapped.mdx" && d.message.contains("Unwrapped `rust`")
        }),
        "unwrapped rust fence on guides/*.mdx must fail: {:?}",
        report.diagnostics
    );
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|d| d.file == "guides/toml-leak.mdx" && d.message.contains("Unwrapped `toml`"))
            .count(),
        2,
        "untitled toml and Cargo.toml on guides/*.mdx must both fail: {:?}",
        report.diagnostics
    );
    assert!(
        report.diagnostics.iter().any(|d| {
            d.file == "guides/partial.mdx" && d.message.contains("missing SDK language(s)")
        }),
        "incomplete <LangTabs> on guides/*.mdx must fail: {:?}",
        report.diagnostics
    );
    assert!(
        report.diagnostics.iter().any(|d| {
            d.file == "hosts/nested.mdx" && d.message.contains("nests `<LangTabs>` inside `<LangOnly>`")
        }),
        "<LangTabs> nested inside <LangOnly> under hosts/ must fail: {:?}",
        report.diagnostics
    );
    assert!(
        report.diagnostics.iter().any(|d| {
            d.file == "hosts/single.mdx" && d.message.contains("at least 2 distinct SDK languages")
        }),
        "1-language <LangTabs> under hosts/ must fail: {:?}",
        report.diagnostics
    );
    assert!(
        report.diagnostics.iter().any(|d| {
            d.file == "guides/plain.md" && d.message.contains("Unwrapped `rust`")
        }),
        "unwrapped rust fence on guides/*.md must fail: {:?}",
        report.diagnostics
    );
    assert!(
        !report.diagnostics.iter().any(|d| d.file == "guides/manifest.mdx"),
        "toml title=\"nativeview.toml\" must pass: {:?}",
        report.diagnostics
    );
    assert!(
        !report.diagnostics.iter().any(|d| d.file == "hosts/swiftui-flutter.mdx"),
        "2-language <LangTabs> on hosts/swiftui-flutter.mdx must pass: {:?}",
        report.diagnostics
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn validate_content_dir_with_api_validates_api_links_and_rejects_broken_items() {
    use nativeview_mdx::{ApiCrate, ApiItem, ApiItemKind, ApiLanguage};

    let tmp = std::env::temp_dir().join(format!("nv-docs-check-api-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let content = tmp.join("docs/content");
    std::fs::create_dir_all(&content).unwrap();
    std::fs::write(
        content.join("index.mdx"),
        "---\ntitle: Home\n---\n\n\
         [Sheet](/api/nativeview-ui/struct.Sheet)\n\
         [WrongKind](/api/nativeview-ui/fn.Sheet)\n\
         [Missing](/api/nativeview-ui/struct.MissingWidget)\n\
         [Malformed](/api/nativeview-ui/bogus.Sheet)\n",
    )
    .unwrap();

    // Without an ApiIndex, only syntactically malformed API links fail.
    let no_api = validate_content_dir_with_api(&content, None).expect("validate without api");
    assert_eq!(no_api.api_verified, None);
    assert_eq!(no_api.diagnostics.len(), 1, "diagnostics: {:?}", no_api.diagnostics);
    assert!(no_api.diagnostics[0].message.contains("bogus.Sheet"));

    // With an ApiIndex, wrong item kind and missing items fail alongside malformed routes.
    let api = ApiIndex::new(
        vec![ApiCrate {
            name: "nativeview-ui".to_owned(),
            lib_name: "nativeview_ui".to_owned(),
            version: "0.1.0".to_owned(),
            summary: String::new(),
            docs: String::new(),
            published: true,
        }],
        vec![ApiItem {
            crate_idx: 0,
            language: ApiLanguage::Rust,
            kind: ApiItemKind::Struct,
            name: "Sheet".to_owned(),
            module_path: String::new(),
            signature: "pub struct Sheet".to_owned(),
            summary: String::new(),
            docs: String::new(),
            source_file: String::new(),
            source_line: 0,
            members: Vec::new(),
        }],
    );
    let with_api = validate_content_dir_with_api(&content, Some(&api)).expect("validate with api");
    assert_eq!(with_api.api_verified, Some((1, 1)));
    assert_eq!(with_api.diagnostics.len(), 3, "diagnostics: {:?}", with_api.diagnostics);
    assert!(with_api.diagnostics.iter().any(|d| d.message.contains("fn.Sheet")));
    assert!(with_api.diagnostics.iter().any(|d| d.message.contains("MissingWidget")));
    assert!(with_api.diagnostics.iter().any(|d| d.message.contains("bogus.Sheet")));

    let _ = std::fs::remove_dir_all(&tmp);
}
