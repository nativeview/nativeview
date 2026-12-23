use super::*;
use crate::compile_document;

#[test]
fn detects_complete_missing_and_absent_langtabs() {
    let complete = compile_document(
        "/m",
        "m.mdx",
        "<LangTabs>\n\n```rust\nfn a() {}\n```\n\n```swift\nfunc a() {}\n```\n\n```kotlin\nfun a() {}\n```\n\n```dart\nvoid a() {}\n```\n\n```cpp\nvoid a() {}\n```\n\n```typescript\nfunction a() {}\n```\n\n</LangTabs>\n",
    );
    assert_eq!(
        check_blocks_langtabs_complete(&complete.blocks),
        LangTabsCompleteness::Complete
    );

    let partial = compile_document(
        "/m",
        "m.mdx",
        "<LangTabs>\n\n```rust\nfn a() {}\n```\n\n```yaml sdk=dart\nname: x\n```\n\n</LangTabs>\n",
    );
    assert_eq!(
        check_blocks_langtabs_complete(&partial.blocks),
        LangTabsCompleteness::MissingLanguages(vec![
            ApiLanguage::Swift,
            ApiLanguage::Kotlin,
            ApiLanguage::Cpp,
            ApiLanguage::TypeScript,
        ])
    );

    let none = compile_document("/m", "m.mdx", "# Title\n\n```rust\nfn a() {}\n```\n");
    assert_eq!(
        check_blocks_langtabs_complete(&none.blocks),
        LangTabsCompleteness::NoLangTabs
    );
}

#[test]
fn finds_unwrapped_rust_rs_and_toml_with_accurate_line_numbers() {
    let mdx = "\
---
title: Test
---

```rust
fn plain() {}
```

```rust,ignore
fn ignored() {}
```

```rs
fn short_tag() {}
```

```toml
[dependencies]
foo = \"0.1\"
```
";
    let page = compile_document("/m", "m.mdx", mdx);
    assert_eq!(
        find_unwrapped_rust_code_blocks(&page.blocks),
        vec![
            UnwrappedRustCodeBlock {
                line: 5,
                lang: "rust".into()
            },
            UnwrappedRustCodeBlock {
                line: 9,
                lang: "rust".into()
            },
            UnwrappedRustCodeBlock {
                line: 13,
                lang: "rust".into()
            },
            UnwrappedRustCodeBlock {
                line: 17,
                lang: "toml".into()
            },
        ]
    );

    // Defensive check for raw AST blocks whose `lang` was not normalized by the parser.
    let raw_blocks = vec![
        Block::CodeBlock(CodeBlock {
            lang: Some("rs,no_run".into()),
            title: None,
            highlight_lines: Vec::new(),
            show_line_numbers: false,
            live: false,
            meta: String::new(),
            code: "let _ = 1;".into(),
            highlighted: Vec::new(),
            line: 42,
        }),
        Block::CodeBlock(CodeBlock {
            lang: Some("TOML".into()),
            title: None,
            highlight_lines: Vec::new(),
            show_line_numbers: false,
            live: false,
            meta: String::new(),
            code: "x = 1".into(),
            highlighted: Vec::new(),
            line: 48,
        }),
    ];
    assert_eq!(
        find_unwrapped_rust_code_blocks(&raw_blocks),
        vec![
            UnwrappedRustCodeBlock {
                line: 42,
                lang: "rs".into()
            },
            UnwrappedRustCodeBlock {
                line: 48,
                lang: "toml".into()
            },
        ]
    );
}

#[test]
fn exempts_nativeview_toml_manifest_but_flags_untitled_and_cargo_toml() {
    let mdx = "\
---
title: CLI
---

```toml title=\"nativeview.toml\"
[app]
name = \"Demo\"
```

```toml title=\" NativeView.toml \"
[permissions]
camera = true
```

```toml
[dependencies]
nativeview = \"0.1\"
```

```toml title=\"Cargo.toml\"
[package]
name = \"demo\"
```

```toml title=\"examples/my-app/Cargo.toml\"
[package]
name = \"my-app\"
```
";
    let page = compile_document("/reference/cli", "reference/cli.mdx", mdx);
    assert_eq!(
        find_unwrapped_rust_code_blocks(&page.blocks),
        vec![
            UnwrappedRustCodeBlock {
                line: 15,
                lang: "toml".into()
            },
            UnwrappedRustCodeBlock {
                line: 20,
                lang: "toml".into()
            },
            UnwrappedRustCodeBlock {
                line: 25,
                lang: "toml".into()
            },
        ]
    );
}

#[test]
fn content_page_allows_partial_langtabs_only_under_hosts() {
    assert!(content_page_allows_partial_langtabs(
        "docs/content/hosts/swiftui-flutter.mdx"
    ));
    assert!(content_page_allows_partial_langtabs(
        "hosts/swiftui-flutter.mdx"
    ));
    assert!(!content_page_allows_partial_langtabs(
        "docs/content/guides/routing.mdx"
    ));
    assert!(!content_page_allows_partial_langtabs("guides/routing.mdx"));
    assert!(!content_page_allows_partial_langtabs(
        "docs/content/index.mdx"
    ));
    assert!(!content_page_allows_partial_langtabs("modules/index.mdx"));
}

#[test]
fn ignores_fences_inside_langtabs_and_langonly_including_nested_containers() {
    let mdx = "\
---
title: Scoped
---

<LangTabs>

```rust
fn in_tabs() {}
```

```toml sdk=rust
[dependencies]
foo = \"0.1\"
```

</LangTabs>

<LangOnly lang=\"rust\">

```rust
fn in_lang_only() {}
```

:::callout{type=\"tip\"}

```toml
[dependencies]
bar = \"0.1\"
```

:::

:::tabs
@tab Cargo
```rust,ignore
fn inside_directive_tabs() {}
```
:::

- List item:

  ```rs
  fn inside_list() {}
  ```

</LangOnly>
";
    let page = compile_document("/m", "m.mdx", mdx);
    assert!(
        find_unwrapped_rust_code_blocks(&page.blocks).is_empty(),
        "fences inside <LangTabs>/<LangOnly> must not be flagged: {:?}",
        find_unwrapped_rust_code_blocks(&page.blocks)
    );
}

#[test]
fn ignores_non_rust_fences_and_flags_nested_unwrapped_fences() {
    let ok_mdx = "\
---
title: Non-Rust
---

```xml
<manifest/>
```

```json
{\"ok\": true}
```

```css
body { color: red; }
```

```bash
echo hi
```

```wgsl
@fragment fn main() -> @location(0) vec4<f32> { return vec4(1.0); }
```

```javascript
console.log(1);
```
";
    let ok_page = compile_document("/m", "m.mdx", ok_mdx);
    assert!(find_unwrapped_rust_code_blocks(&ok_page.blocks).is_empty());

    let nested_bad = "\
:::callout{type=\"note\"}

```rust
fn leaked_in_callout() {}
```

:::

- item

  ```toml
  a = 1
  ```
";
    let bad_page = compile_document("/m", "m.mdx", nested_bad);
    assert_eq!(
        find_unwrapped_rust_code_blocks(&bad_page.blocks),
        vec![
            UnwrappedRustCodeBlock {
                line: 3,
                lang: "rust".into()
            },
            UnwrappedRustCodeBlock {
                line: 11,
                lang: "toml".into()
            },
        ]
    );
}

#[test]
fn detects_rust_only_frontmatter_badge() {
    let ro = compile_document(
        "/m",
        "m.mdx",
        "---\ntitle: Internal\nbadge: \"Rust-only\"\n---\n",
    );
    assert!(frontmatter_is_rust_only(&ro.frontmatter));

    let ro_lower = compile_document(
        "/m",
        "m.mdx",
        "---\ntitle: Internal\nbadge: \" rust-only \"\n---\n",
    );
    assert!(frontmatter_is_rust_only(&ro_lower.frontmatter));

    let normal = compile_document(
        "/m",
        "m.mdx",
        "---\ntitle: Normal\nbadge: \"New\"\n---\n",
    );
    assert!(!frontmatter_is_rust_only(&normal.frontmatter));
}

#[test]
fn closes_non_rust_langonly_nested_langtabs_and_incomplete_subpage_loopholes() {
    // 1. Non-Rust and mixed <LangOnly> must NOT suppress unwrapped rust/rs/toml fences.
    let non_rust_only = compile_document(
        "/m",
        "m.mdx",
        "<LangOnly lang=\"swift\">\n\n```rust\nfn leak_swift() {}\n```\n\n</LangOnly>\n\n\
         <LangOnly lang=\"rust,swift\">\n\n```toml\n[dependencies]\n```\n\n</LangOnly>\n\n\
         <LangOnly lang=\"swift,kotlin\">\n\n```rs\nfn leak_sk() {}\n```\n\n</LangOnly>\n",
    );
    let leaks = find_unwrapped_rust_code_blocks(&non_rust_only.blocks);
    assert_eq!(
        leaks.len(),
        3,
        "expected all 3 non-strictly-Rust <LangOnly> fences flagged: {leaks:?}"
    );

    // 2. <LangTabs> hidden inside <LangOnly> must NOT satisfy completeness and MUST be flagged.
    let hidden_tabs = compile_document(
        "/m",
        "m.mdx",
        "<LangOnly lang=\"rust\">\n\n<LangTabs>\n\n```rust\nfn a() {}\n```\n\n```swift\nfunc a() {}\n```\n\n```kotlin\nfun a() {}\n```\n\n```dart\nvoid a() {}\n```\n\n```cpp\nvoid a() {}\n```\n\n```typescript\nfunction a() {}\n```\n\n</LangTabs>\n\n</LangOnly>\n",
    );
    assert_eq!(
        check_blocks_langtabs_complete(&hidden_tabs.blocks),
        LangTabsCompleteness::NoLangTabs
    );
    let hidden_hits = find_incomplete_langtabs(&hidden_tabs.blocks);
    assert_eq!(hidden_hits.len(), 1);
    assert!(hidden_hits[0].inside_lang_only && hidden_hits[0].missing.is_empty());

    // 3. Partial <LangTabs> on any page (even alongside a complete one) is flagged by find_incomplete_langtabs.
    let subpage = compile_document(
        "/m",
        "m.mdx",
        "<LangTabs>\n\n```rust\nfn a() {}\n```\n\n</LangTabs>\n",
    );
    let inc = find_incomplete_langtabs(&subpage.blocks);
    assert_eq!(inc.len(), 1);
    assert!(!inc[0].inside_lang_only);
    assert_eq!(inc[0].missing.len(), 5);

    // 4. Shared allowlist format validator catches duplicates and unsorted entries.
    let errs = validate_langtabs_allowlist_format("# comment\nbeta\nalpha\nbeta\n");
    assert_eq!(
        errs.len(),
        2,
        "expected unsorted + duplicate errors: {errs:?}"
    );
    assert!(validate_langtabs_allowlist_format("# comment\nalpha\nbeta\n").is_empty());
}
