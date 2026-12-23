use super::*;
use crate::repo_index;

const COMPLETE_MDX: &str = "\
---
title: Getting Started
---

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

const RUST_ONLY_INDEX_MDX: &str = "\
---
title: Rust-only Probe
description: Internal Rust-only module.
badge: \"Rust-only\"
---

<LangOnly lang=\"rust\">

```rust
let _ = 1;
```

```toml
[dependencies]
probe-rust-only = \"0.1\"
```

</LangOnly>
";

fn scratch_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv-inv-langtabs-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn real_workspace_passes_langtabs_complete_with_zero_violations() {
    let base = repo_index();
    let violations = check_langtabs_complete(base);
    assert!(
        violations.is_empty(),
        "real workspace must pass [INV:langtabs-complete] with zero violations: {violations:#?}"
    );
}

#[test]
fn flags_incomplete_unallowlisted_spec_module_and_stale_allowlist_entry() {
    let base = repo_index();
    let dir = scratch_dir("rules");

    // 1. New spec crate with complete 6-lang LangTabs on both index and getting-started passes.
    let mut with_ok = enumerate_spec_crates_from_graph(base);
    with_ok.push(SpecDocTarget {
        slug: "probe-ok".into(),
        crate_rel: "packages/modules/probe-ok".into(),
        spec_rel: "packages/modules/probe-ok/src/spec.rs".into(),
    });
    let ok_idx = base.overlaid(
        [
            ("packages/modules/probe-ok/src/spec.rs".into(), "// spec\n".into()),
            ("packages/modules/probe-ok/docs/index.mdx".into(), COMPLETE_MDX.into()),
            (
                "packages/modules/probe-ok/docs/getting-started.mdx".into(),
                COMPLETE_MDX.into(),
            ),
        ],
        &dir.join("ok"),
    );
    assert!(
        check_langtabs_complete_for(&ok_idx, &with_ok).is_empty(),
        "complete spec module must pass: {:?}",
        check_langtabs_complete_for(&ok_idx, &with_ok)
    );

    // 2. New spec crate missing Swift/Kotlin fails with missing language names.
    let mut with_bad = enumerate_spec_crates_from_graph(base);
    with_bad.push(SpecDocTarget {
        slug: "probe-bad".into(),
        crate_rel: "packages/modules/probe-bad".into(),
        spec_rel: "packages/modules/probe-bad/src/spec.rs".into(),
    });
    let bad_idx = base.overlaid(
        [
            ("packages/modules/probe-bad/src/spec.rs".into(), "// spec\n".into()),
            ("packages/modules/probe-bad/docs/index.mdx".into(), COMPLETE_MDX.into()),
            (
                "packages/modules/probe-bad/docs/getting-started.mdx".into(),
                "<LangTabs>\n\n```rust\nlet _ = 1;\n```\n\n</LangTabs>\n".into(),
            ),
        ],
        &dir.join("bad"),
    );
    let bad_v = check_langtabs_complete_for(&bad_idx, &with_bad);
    assert!(
        bad_v.iter().any(|v| {
            v.path.contains("probe-bad")
                && v.reason.contains("swift")
                && v.reason.contains("kotlin")
        }),
        "expected missing language violation for probe-bad: {bad_v:?}"
    );

    // 3. Making an allowlisted module complete fails until removed from allowlist.
    let mut with_stale = enumerate_spec_crates_from_graph(base);
    with_stale.push(SpecDocTarget {
        slug: "probe-stale".into(),
        crate_rel: "packages/modules/probe-stale".into(),
        spec_rel: "packages/modules/probe-stale/src/spec.rs".into(),
    });
    let mut stale_entries = parse_langtabs_allowlist(
        &base
            .read_text(LANGTABS_ALLOWLIST_PATH)
            .expect("allowlist present"),
    );
    stale_entries.insert("probe-stale".into());
    let stale_allowlist = stale_entries.into_iter().collect::<Vec<_>>().join("\n") + "\n";
    let stale_idx = base.overlaid(
        [
            (LANGTABS_ALLOWLIST_PATH.into(), stale_allowlist),
            ("packages/modules/probe-stale/src/spec.rs".into(), "// spec\n".into()),
            ("packages/modules/probe-stale/docs/index.mdx".into(), COMPLETE_MDX.into()),
            (
                "packages/modules/probe-stale/docs/getting-started.mdx".into(),
                COMPLETE_MDX.into(),
            ),
        ],
        &dir.join("stale"),
    );
    let stale_v = check_langtabs_complete_for(&stale_idx, &with_stale);
    let expected_reason = "Stale allowlist entry `probe-stale`";
    assert!(
        stale_v
            .iter()
            .any(|v| v.path == LANGTABS_ALLOWLIST_PATH && v.reason.contains(expected_reason)),
        "expected stale allowlist violation when probe-stale becomes complete: {stale_v:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn flags_missing_index_langtabs_and_unwrapped_rust_or_toml_fences() {
    let base = repo_index();
    let dir = scratch_dir("coverage");

    // 1. Non-Rust-only crate with missing/incomplete <LangTabs> on docs/index.mdx fails.
    let missing_idx = base.overlaid(
        [(
            "packages/modules/probe-ui/docs/index.mdx".into(),
            "---\ntitle: Probe UI\ndescription: A UI module.\n---\n\n# Probe UI\n\nPlain prose only.\n".into(),
        )],
        &dir.join("missing-index"),
    );
    let missing_v = check_langtabs_complete(&missing_idx);
    assert!(
        missing_v
            .iter()
            .any(|v| v.path == "packages/modules/probe-ui/docs/index.mdx" && v.reason.contains("no `<LangTabs>`")),
        "expected missing index <LangTabs> violation: {missing_v:?}"
    );

    // 2. Unwrapped rust, rust,ignore, and toml fences in overview, getting-started, and sub-pages
    //    (including on a Rust-only crate) all fail.
    let unwrapped_idx = base.overlaid(
        [
            (
                "packages/modules/probe-unwrapped/docs/index.mdx".into(),
                format!("{COMPLETE_MDX}\n```rust,ignore\nfn leak() {{}}\n```\n"),
            ),
            (
                "packages/modules/probe-unwrapped/docs/getting-started.mdx".into(),
                format!("{COMPLETE_MDX}\n```toml\n[dependencies]\nfoo = \"0.1\"\n```\n"),
            ),
            (
                "packages/modules/probe-unwrapped/docs/advanced.mdx".into(),
                "---\ntitle: Advanced\n---\n\n```rust\nfn subpage_leak() {}\n```\n".into(),
            ),
            (
                "packages/modules/probe-ro-bad/docs/index.mdx".into(),
                format!("{RUST_ONLY_INDEX_MDX}\n```rust\nfn leaked_in_ro() {{}}\n```\n"),
            ),
        ],
        &dir.join("unwrapped"),
    );
    let unwrapped_v = check_langtabs_complete(&unwrapped_idx);
    for expected_path in [
        "packages/modules/probe-unwrapped/docs/index.mdx",
        "packages/modules/probe-unwrapped/docs/getting-started.mdx",
        "packages/modules/probe-unwrapped/docs/advanced.mdx",
        "packages/modules/probe-ro-bad/docs/index.mdx",
    ] {
        assert!(
            unwrapped_v
                .iter()
                .any(|v| v.path == expected_path && v.reason.contains("Unwrapped")),
            "expected unwrapped code block violation for {expected_path}: {unwrapped_v:?}"
        );
    }

    // 3. Rust-only crate (`badge: "Rust-only"`) with `<LangOnly lang="rust">` passes without
    //    requiring `<LangTabs>`.
    let ro_ok_idx = base.overlaid(
        [
            (
                "packages/modules/probe-ro-ok/docs/index.mdx".into(),
                RUST_ONLY_INDEX_MDX.into(),
            ),
            (
                "packages/modules/probe-ro-ok/docs/guide.mdx".into(),
                "---\ntitle: Guide\n---\n\n<LangOnly lang=\"rust\">\n\n```rust\nlet x = 1;\n```\n\n</LangOnly>\n".into(),
            ),
        ],
        &dir.join("ro-ok"),
    );
    let ro_ok_v = check_langtabs_complete(&ro_ok_idx);
    assert!(
        ro_ok_v.is_empty(),
        "Rust-only crate with <LangOnly lang=\"rust\"> must pass: {ro_ok_v:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn flags_rust_only_idioms_in_spec_docs_and_exempts_enum_variants() {
    assert_eq!(find_rust_only_doc_token(" returns `Ok(None)` when empty"), Some("Ok("));
    assert_eq!(find_rust_only_doc_token(" returns `Err(InvalidArg)`"), Some("Err("));
    assert_eq!(find_rust_only_doc_token(" `None` means absent"), Some("None"));
    assert_eq!(find_rust_only_doc_token(" `Some(x)` overrides default"), Some("Some("));
    assert_eq!(find_rust_only_doc_token(" takes `&str`"), Some("&str"));
    assert_eq!(find_rust_only_doc_token(" returns `Vec<u8>`"), Some("Vec<"));
    assert_eq!(find_rust_only_doc_token(" returns `Result<bool, E>`"), Some("Result<"));
    assert_eq!(find_rust_only_doc_token(" `PredefinedMenuRole::None` otherwise"), None);
    assert_eq!(find_rust_only_doc_token(" returns empty when absent"), None);

    let base = repo_index();
    assert!(
        check_spec_docs_language_neutral(base).is_empty(),
        "repo baseline must pass [INV:spec-docs-language-neutral]: {:?}",
        check_spec_docs_language_neutral(base)
    );
    let dir = scratch_dir("spec-docs");
    let bad_idx = base.overlaid(
        [(
            "packages/modules/clipboard/src/spec.rs".into(),
            "/// Returns `Ok(None)` when empty.\npub mod ffi {}\n".into(),
        )],
        &dir.join("bad"),
    );
    let bad_v = check_spec_docs_language_neutral(&bad_idx);
    assert!(
        bad_v
            .iter()
            .any(|v| v.path == "packages/modules/clipboard/src/spec.rs" && v.reason.contains("Ok(")),
        "expected violation for Rust idiom in clipboard spec docs: {bad_v:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn flags_subpage_partial_langtabs_non_rust_langonly_nested_langtabs_and_empty_spec_docs() {
    let base = repo_index();
    let dir = scratch_dir("loopholes");

    let mut specs = enumerate_spec_crates_from_graph(base);
    specs.push(SpecDocTarget {
        slug: "probe-nodocs".into(),
        crate_rel: "packages/modules/probe-nodocs".into(),
        spec_rel: "packages/modules/probe-nodocs/src/spec.rs".into(),
    });
    let idx = base.overlaid(
        [
            ("packages/modules/probe-nodocs/src/spec.rs".into(), "// spec\n".into()),
            ("packages/modules/probe-sub/docs/index.mdx".into(), COMPLETE_MDX.into()),
            (
                "packages/modules/probe-sub/docs/partial.mdx".into(),
                "---\ntitle: Partial\n---\n\n<LangTabs>\n\n```rust\nlet _ = 1;\n```\n\n</LangTabs>\n".into(),
            ),
            (
                "packages/modules/probe-sub/docs/wrong-langonly.mdx".into(),
                "---\ntitle: Wrong\n---\n\n<LangOnly lang=\"swift\">\n\n```rust\nfn leak() {}\n```\n\n</LangOnly>\n".into(),
            ),
            (
                "packages/modules/probe-nested/docs/index.mdx".into(),
                format!("---\ntitle: Nested\n---\n\n<LangOnly lang=\"rust\">\n\n{COMPLETE_MDX}\n</LangOnly>\n"),
            ),
        ],
        &dir,
    );
    let v = check_langtabs_complete_for(&idx, &specs);
    assert!(
        v.iter().any(|x| x.path == "packages/modules/probe-sub/docs/partial.mdx" && x.reason.contains("missing SDK language(s)")),
        "sub-page partial <LangTabs> must fail: {v:?}"
    );
    assert!(
        v.iter().any(|x| x.path == "packages/modules/probe-sub/docs/wrong-langonly.mdx" && x.reason.contains("Unwrapped")),
        "rust fence inside <LangOnly lang=\"swift\"> must fail: {v:?}"
    );
    assert!(
        v.iter().any(|x| x.path == "packages/modules/probe-nested/docs/index.mdx" && x.reason.contains("nests `<LangTabs>` inside `<LangOnly>`")),
        "<LangTabs> inside <LangOnly lang=\"rust\"> must fail: {v:?}"
    );
    assert!(
        v.iter().any(|x| x.path == "packages/modules/probe-nodocs/docs/index.mdx"),
        "spec crate missing docs/ must fail on docs/index.mdx too: {v:?}"
    );
    assert!(
        v.iter().any(|x| x.path == "packages/modules/probe-nodocs/docs/getting-started.mdx"),
        "spec crate missing docs/ must fail on docs/getting-started.mdx: {v:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn enforces_docs_content_unwrapped_fences_partial_langtabs_and_exemptions() {
    let base = repo_index();
    let dir = scratch_dir("docs-content");

    let bad_idx = base.overlaid(
        [
            (
                "docs/content/guides/probe-unwrapped.mdx".into(),
                "---\ntitle: Unwrapped\n---\n\n```rust\nfn leak() {}\n```\n".into(),
            ),
            (
                "docs/content/guides/probe-toml.mdx".into(),
                "---\ntitle: Cargo\n---\n\n```toml\n[dependencies]\n```\n\n```toml title=\"Cargo.toml\"\n[package]\nname = \"x\"\n```\n".into(),
            ),
            (
                "docs/content/guides/probe-partial.mdx".into(),
                "---\ntitle: Partial\n---\n\n<LangTabs>\n\n```rust\nlet _ = 1;\n```\n\n```swift\nlet _ = 1\n```\n\n</LangTabs>\n".into(),
            ),
            (
                "docs/content/hosts/probe-nested.mdx".into(),
                "---\ntitle: Nested Host\n---\n\n<LangOnly lang=\"swift\">\n\n<LangTabs>\n\n```swift\nlet _ = 1\n```\n\n```dart\nfinal x = 1;\n```\n\n</LangTabs>\n\n</LangOnly>\n".into(),
            ),
            (
                "docs/content/hosts/probe-single.mdx".into(),
                "---\ntitle: Single Host\n---\n\n<LangTabs>\n\n```rust\nfn sneaky() {}\n```\n\n</LangTabs>\n".into(),
            ),
            (
                "docs/content/guides/probe-plain.md".into(),
                "---\ntitle: Plain Markdown\n---\n\n```rust\nfn md_leak() {}\n```\n".into(),
            ),
            (
                "packages/modules/probe-md/docs/index.mdx".into(),
                COMPLETE_MDX.into(),
            ),
            (
                "packages/modules/probe-md/docs/extra.md".into(),
                "---\ntitle: Extra MD\n---\n\n```rust\nfn module_md_leak() {}\n```\n".into(),
            ),
        ],
        &dir.join("bad"),
    );
    let bad_v = check_langtabs_complete(&bad_idx);
    assert!(
        bad_v.iter().any(|v| {
            v.path == "docs/content/guides/probe-unwrapped.mdx" && v.reason.contains("Unwrapped `rust`")
        }),
        "unwrapped rust fence on docs/content/guides/*.mdx must fail: {bad_v:?}"
    );
    assert_eq!(
        bad_v
            .iter()
            .filter(|v| v.path == "docs/content/guides/probe-toml.mdx" && v.reason.contains("Unwrapped `toml`"))
            .count(),
        2,
        "untitled toml and Cargo.toml on docs/content/guides/*.mdx must both fail: {bad_v:?}"
    );
    assert!(
        bad_v.iter().any(|v| {
            v.path == "docs/content/guides/probe-partial.mdx" && v.reason.contains("missing SDK language(s)")
        }),
        "incomplete <LangTabs> on docs/content/guides/*.mdx must fail: {bad_v:?}"
    );
    assert!(
        bad_v.iter().any(|v| {
            v.path == "docs/content/hosts/probe-nested.mdx" && v.reason.contains("nests `<LangTabs>` inside `<LangOnly>`")
        }),
        "<LangTabs> nested inside <LangOnly> under docs/content/hosts/ must fail: {bad_v:?}"
    );
    assert!(
        bad_v.iter().any(|v| {
            v.path == "docs/content/hosts/probe-single.mdx"
                && v.reason.contains("at least 2 distinct SDK languages")
        }),
        "1-language <LangTabs> under docs/content/hosts/ must fail: {bad_v:?}"
    );
    assert!(
        bad_v.iter().any(|v| {
            v.path == "docs/content/guides/probe-plain.md" && v.reason.contains("Unwrapped `rust`")
        }),
        "unwrapped rust fence on docs/content/guides/*.md must fail: {bad_v:?}"
    );
    assert!(
        bad_v.iter().any(|v| {
            v.path == "packages/modules/probe-md/docs/extra.md" && v.reason.contains("Unwrapped `rust`")
        }),
        "unwrapped rust fence on colocated module docs/*.md must fail: {bad_v:?}"
    );

    let ok_idx = base.overlaid(
        [
            (
                "docs/content/guides/probe-manifest.mdx".into(),
                "---\ntitle: Manifest\n---\n\n```toml title=\"nativeview.toml\"\n[app]\nname = \"Demo\"\n```\n".into(),
            ),
            (
                "docs/content/hosts/probe-host-pair.mdx".into(),
                "---\ntitle: Host Pair\n---\n\n<LangTabs>\n\n```swift\nlet _ = 1\n```\n\n```dart\nfinal x = 1;\n```\n\n</LangTabs>\n".into(),
            ),
        ],
        &dir.join("ok"),
    );
    let ok_v = check_langtabs_complete(&ok_idx);
    assert!(
        ok_v.is_empty(),
        "nativeview.toml manifest and 2-language host <LangTabs> must pass: {ok_v:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
