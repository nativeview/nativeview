//! `[INV:langtabs-complete]`: every module with `packages/modules/<cap>/src/spec.rs` must ship a
//! `packages/modules/<cap>/docs/getting-started.mdx` page containing a `<LangTabs>` block covering
//! all 6 SDK languages (`rust`, `swift`, `kotlin`, `dart`, `cpp`, `typescript`), ratcheted via the
//! shrinking allowlist in `docs/langtabs-allowlist.txt`.

use std::collections::BTreeSet;

use nativeview_mdx::{
    LANGTABS_ALLOWLIST_PATH, LangTabsCompleteness, check_blocks_langtabs_complete,
    compile_document, parse_langtabs_allowlist,
};

use crate::{RepoIndex, Violation};

/// Minimum number of spec modules under `packages/modules/*/src/spec.rs` so this guard can never
/// silently go vacuous.
const MIN_EXPECTED_SPEC_MODULES: usize = 15;

/// Enforces `[INV:langtabs-complete]` across all `packages/modules/<cap>/src/spec.rs` modules.
pub fn check_langtabs_complete(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let spec_modules = discover_spec_modules(idx);
    assert!(
        spec_modules.len() >= MIN_EXPECTED_SPEC_MODULES,
        "expected >= {MIN_EXPECTED_SPEC_MODULES} spec modules under packages/modules/*/src/spec.rs, found {} ([INV:langtabs-complete])",
        spec_modules.len()
    );

    let allowlist = match idx.read_text(LANGTABS_ALLOWLIST_PATH) {
        Some(raw) => {
            validate_allowlist_format(&raw, &mut violations);
            parse_langtabs_allowlist(&raw)
        }
        None => {
            violations.push(Violation::new(
                LANGTABS_ALLOWLIST_PATH,
                1,
                LANGTABS_ALLOWLIST_PATH,
                "Missing shrinking allowlist file `docs/langtabs-allowlist.txt` ([INV:langtabs-complete])",
            ));
            BTreeSet::new()
        }
    };

    let spec_set: BTreeSet<&str> = spec_modules.iter().map(String::as_str).collect();
    for slug in &allowlist {
        if !spec_set.contains(slug.as_str()) {
            violations.push(Violation::new(
                LANGTABS_ALLOWLIST_PATH,
                1,
                slug.as_str(),
                format!(
                    "Stale allowlist entry `{slug}` in `{LANGTABS_ALLOWLIST_PATH}`: no `packages/modules/{slug}/src/spec.rs` exists; remove it ([INV:langtabs-complete])"
                ),
            ));
        }
    }

    for slug in &spec_modules {
        let doc_path = format!("packages/modules/{slug}/docs/getting-started.mdx");
        let allowlisted = allowlist.contains(slug);
        match idx.read_text(&doc_path) {
            None => {
                if !allowlisted {
                    violations.push(Violation::new(
                        &doc_path,
                        1,
                        format!("packages/modules/{slug}/src/spec.rs"),
                        format!(
                            "Spec module `{slug}` is missing `{doc_path}` with a 6-language `<LangTabs>` block ([INV:langtabs-complete])"
                        ),
                    ));
                }
            }
            Some(content) => {
                let page = compile_document(
                    &format!("/modules/{slug}/getting-started"),
                    &doc_path,
                    &content,
                );
                match check_blocks_langtabs_complete(&page.blocks) {
                    LangTabsCompleteness::Complete => {
                        if allowlisted {
                            violations.push(Violation::new(
                                LANGTABS_ALLOWLIST_PATH,
                                1,
                                slug.as_str(),
                                format!(
                                    "Stale allowlist entry `{slug}` in `{LANGTABS_ALLOWLIST_PATH}`: `{doc_path}` now has complete 6-language `<LangTabs>`; remove `{slug}` to shrink the ratchet ([INV:langtabs-complete])"
                                ),
                            ));
                        }
                    }
                    LangTabsCompleteness::NoLangTabs => {
                        if !allowlisted {
                            violations.push(Violation::new(
                                &doc_path,
                                1,
                                "<LangTabs>",
                                format!(
                                    "Spec module `{slug}` `{doc_path}` has no `<LangTabs>` block covering all 6 SDK languages (rust, swift, kotlin, dart, cpp, typescript) ([INV:langtabs-complete])"
                                ),
                            ));
                        }
                    }
                    LangTabsCompleteness::MissingLanguages(missing) => {
                        if !allowlisted {
                            let names: Vec<&str> = missing.iter().map(|l| l.as_str()).collect();
                            violations.push(Violation::new(
                                &doc_path,
                                1,
                                names.join(", "),
                                format!(
                                    "Spec module `{slug}` `{doc_path}` `<LangTabs>` is missing SDK language(s): {} ([INV:langtabs-complete])",
                                    names.join(", ")
                                ),
                            ));
                        }
                    }
                }
            }
        }
    }

    violations
}

fn discover_spec_modules(idx: &RepoIndex) -> Vec<String> {
    let mut slugs = BTreeSet::new();
    for rel in idx.rs_files_under("packages/modules") {
        let Some(rest) = rel.strip_prefix("packages/modules/") else {
            continue;
        };
        if let Some(slug) = rest.strip_suffix("/src/spec.rs")
            && !slug.contains('/')
        {
            slugs.insert(slug.to_owned());
        }
    }
    slugs.into_iter().collect()
}

fn validate_allowlist_format(raw: &str, violations: &mut Vec<Violation>) {
    let mut prev: Option<&str> = None;
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for (idx, raw_line) in raw.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !seen.insert(line) {
            violations.push(Violation::new(
                LANGTABS_ALLOWLIST_PATH,
                idx + 1,
                line,
                format!("Duplicate allowlist entry `{line}` in `{LANGTABS_ALLOWLIST_PATH}` ([INV:langtabs-complete])"),
            ));
        }
        if let Some(p) = prev
            && line < p
        {
            violations.push(Violation::new(
                LANGTABS_ALLOWLIST_PATH,
                idx + 1,
                line,
                format!("Allowlist entry `{line}` is out of alphabetical order (after `{p}`) in `{LANGTABS_ALLOWLIST_PATH}` ([INV:langtabs-complete])"),
            ));
        }
        prev = Some(line);
    }
}

#[cfg(test)]
mod tests {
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
    fn flags_incomplete_unallowlisted_spec_module_and_stale_allowlist_entry() {
        let base = repo_index();
        let dir = scratch_dir("rules");

        // 1. New spec module with complete 6-lang LangTabs passes with zero added violations.
        let ok_idx = base.overlaid(
            [
                ("packages/modules/probe-ok/src/spec.rs".into(), "// spec\n".into()),
                (
                    "packages/modules/probe-ok/docs/getting-started.mdx".into(),
                    COMPLETE_MDX.into(),
                ),
            ],
            &dir.join("ok"),
        );
        assert!(
            check_langtabs_complete(&ok_idx).is_empty(),
            "complete spec module must pass: {:?}",
            check_langtabs_complete(&ok_idx)
        );

        // 2. New spec module missing Swift/Kotlin fails with missing language names.
        let bad_idx = base.overlaid(
            [
                ("packages/modules/probe-bad/src/spec.rs".into(), "// spec\n".into()),
                (
                    "packages/modules/probe-bad/docs/getting-started.mdx".into(),
                    "<LangTabs>\n\n```rust\nlet _ = 1;\n```\n\n</LangTabs>\n".into(),
                ),
            ],
            &dir.join("bad"),
        );
        let bad_v = check_langtabs_complete(&bad_idx);
        assert!(
            bad_v
                .iter()
                .any(|v| v.path.contains("probe-bad") && v.reason.contains("swift") && v.reason.contains("kotlin")),
            "expected missing language violation for probe-bad: {bad_v:?}"
        );

        // 3. Making an allowlisted module complete fails until removed from allowlist.
        let sample_slug = parse_langtabs_allowlist(
            &base
                .read_text(LANGTABS_ALLOWLIST_PATH)
                .expect("allowlist present"),
        )
        .into_iter()
        .next()
        .expect("at least one allowlisted module");
        let stale_idx = base.overlaid(
            [(
                format!("packages/modules/{sample_slug}/docs/getting-started.mdx"),
                COMPLETE_MDX.into(),
            )],
            &dir.join("stale"),
        );
        let stale_v = check_langtabs_complete(&stale_idx);
        let expected_reason = format!("Stale allowlist entry `{sample_slug}`");
        assert!(
            stale_v
                .iter()
                .any(|v| v.path == LANGTABS_ALLOWLIST_PATH && v.reason.contains(&expected_reason)),
            "expected stale allowlist violation when {sample_slug} becomes complete: {stale_v:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
