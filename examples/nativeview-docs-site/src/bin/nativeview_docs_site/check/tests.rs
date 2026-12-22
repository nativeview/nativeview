use super::*;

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
        "---\ntitle: Home\n---\n\n<LangTabs>\n\n```swift file=../examples/Main.swift region=copy\n```\n\n</LangTabs>\n",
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
