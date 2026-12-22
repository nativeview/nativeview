//! `[INV:langtabs-complete]`: every workspace spec crate (`[package.metadata.nativeview] spec`,
//! under `packages/modules/` or `packages/framework/`) must ship a `<crate>/docs/getting-started.mdx`
//! page containing a `<LangTabs>` block covering
//! all 6 SDK languages (`rust`, `swift`, `kotlin`, `dart`, `cpp`, `typescript`), ratcheted via the
//! shrinking allowlist in `docs/langtabs-allowlist.txt`.

use std::collections::BTreeSet;

use nativeview_mdx::{
    LANGTABS_ALLOWLIST_PATH, LangTabsCompleteness, check_blocks_langtabs_complete,
    compile_document, parse_langtabs_allowlist,
};

use crate::{RepoIndex, Violation};

/// Minimum number of workspace spec crates so this guard can never silently go vacuous.
const MIN_EXPECTED_SPEC_MODULES: usize = 15;

/// Shrinking allowlist for `[INV:spec-docs-language-neutral]` listing pre-existing spec modules
/// whose `///` comments still mention Rust-only idioms (`Ok(`, `Err(`, `None`, `Some(`, `&str`,
/// `Vec<`, `Result<`). Remove a slug as soon as its spec docs are made language-neutral (stale
/// entries fail the guard). New modules must be language-neutral on day one.
const SPEC_DOCS_LANGUAGE_NEUTRAL_ALLOWLIST: &[&str] = &[];

const RUST_ONLY_DOC_TOKENS: &[&str] = &["Ok(", "Err(", "Some(", "&str", "Vec<", "Result<"];

/// One workspace spec crate resolved from Cargo metadata (`idx.graph`).
#[derive(Clone, Debug, PartialEq, Eq)]
struct SpecDocTarget {
    slug: String,
    crate_rel: String,
    spec_rel: String,
}

/// Enforces `[INV:spec-docs-language-neutral]`: `///` doc comments in workspace spec files
/// (which flow into Swift, Kotlin, Dart, C++, and TypeScript API docs) must stay language-neutral
/// and never leak Rust-only idioms (`Ok(`, `Err(`, `None`, `Some(`, `&str`, `Vec<`, `Result<`).
pub fn check_spec_docs_language_neutral(idx: &RepoIndex) -> Vec<Violation> {
    let spec_modules = enumerate_spec_crates_from_graph(idx);
    check_spec_docs_language_neutral_for(idx, &spec_modules)
}

fn check_spec_docs_language_neutral_for(
    idx: &RepoIndex,
    spec_modules: &[SpecDocTarget],
) -> Vec<Violation> {
    let mut violations = Vec::new();
    assert!(
        spec_modules.len() >= MIN_EXPECTED_SPEC_MODULES,
        "expected >= {MIN_EXPECTED_SPEC_MODULES} spec crates from Cargo metadata, found {} ([INV:spec-docs-language-neutral])",
        spec_modules.len()
    );

    let spec_set: BTreeSet<&str> = spec_modules.iter().map(|s| s.slug.as_str()).collect();
    for &slug in SPEC_DOCS_LANGUAGE_NEUTRAL_ALLOWLIST {
        if !spec_set.contains(slug) {
            violations.push(Violation::new(
                "packages/tools/arch-invariants/src/guards/langtabs.rs",
                1,
                slug,
                format!(
                    "Stale SPEC_DOCS_LANGUAGE_NEUTRAL_ALLOWLIST entry `{slug}`: no spec crate `{slug}` exists in Cargo metadata ([INV:spec-docs-language-neutral])"
                ),
            ));
        }
    }

    for target in spec_modules {
        let slug = &target.slug;
        let rel = &target.spec_rel;
        let Some(src) = idx.read_text(rel) else {
            continue;
        };
        let allowlisted = SPEC_DOCS_LANGUAGE_NEUTRAL_ALLOWLIST.contains(&slug.as_str());
        let mut hits: Vec<(usize, String, String)> = Vec::new();
        for (line_idx, line) in src.lines().enumerate() {
            let trimmed = line.trim_start();
            let Some(doc) = trimmed
                .strip_prefix("///")
                .filter(|rest| !rest.starts_with('/'))
            else {
                continue;
            };
            if let Some(tok) = find_rust_only_doc_token(doc) {
                hits.push((line_idx + 1, tok.to_owned(), trimmed.to_owned()));
            }
        }
        if hits.is_empty() {
            if allowlisted {
                violations.push(Violation::new(
                    "packages/tools/arch-invariants/src/guards/langtabs.rs",
                    1,
                    slug.as_str(),
                    format!(
                        "Stale SPEC_DOCS_LANGUAGE_NEUTRAL_ALLOWLIST entry `{slug}`: `{rel}` is now language-neutral; remove `{slug}` to shrink the ratchet ([INV:spec-docs-language-neutral])"
                    ),
                ));
            }
        } else if !allowlisted {
            for (line_no, tok, snippet) in hits {
                violations.push(Violation::new(
                    rel,
                    line_no,
                    snippet,
                    format!(
                        "Spec doc comment in `{rel}` uses Rust-only idiom `{tok}`; rewrite in language-neutral prose because spec docs appear in Swift/Kotlin/Dart/C++/TS API docs ([INV:spec-docs-language-neutral])"
                    ),
                ));
            }
        }
    }

    violations
}

fn find_rust_only_doc_token(doc: &str) -> Option<&'static str> {
    for &tok in RUST_ONLY_DOC_TOKENS {
        if let Some(pos) = doc.find(tok) {
            let prev = doc[..pos].chars().next_back();
            let boundary_ok = tok.starts_with('&')
                || prev.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
            if boundary_ok {
                return Some(tok);
            }
        }
    }
    // Flag standalone `None` (not an explicit enum variant like `PredefinedMenuRole::None`).
    let mut search = doc;
    let mut offset = 0usize;
    while let Some(rel_pos) = search.find("None") {
        let abs = offset + rel_pos;
        let before = &doc[..abs];
        let after = &doc[abs + 4..];
        let prev_char = before.chars().next_back();
        let next_char = after.chars().next();
        let is_enum_variant = before.ends_with("::");
        let boundary_ok = !is_enum_variant
            && prev_char.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
            && next_char.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        if boundary_ok {
            return Some("None");
        }
        offset = abs + 4;
        search = &doc[offset..];
    }
    None
}

/// Enforces `[INV:langtabs-complete]` across all workspace spec crates enumerated from Cargo
/// metadata (`[package.metadata.nativeview] spec` or `[build-dependencies] nativeview-codegen`).
pub fn check_langtabs_complete(idx: &RepoIndex) -> Vec<Violation> {
    let spec_modules = enumerate_spec_crates_from_graph(idx);
    check_langtabs_complete_for(idx, &spec_modules)
}

fn check_langtabs_complete_for(idx: &RepoIndex, spec_modules: &[SpecDocTarget]) -> Vec<Violation> {
    let mut violations = Vec::new();
    assert!(
        spec_modules.len() >= MIN_EXPECTED_SPEC_MODULES,
        "expected >= {MIN_EXPECTED_SPEC_MODULES} spec crates from Cargo metadata, found {} ([INV:langtabs-complete])",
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

    let spec_set: BTreeSet<&str> = spec_modules.iter().map(|s| s.slug.as_str()).collect();
    for slug in &allowlist {
        if !spec_set.contains(slug.as_str()) {
            violations.push(Violation::new(
                LANGTABS_ALLOWLIST_PATH,
                1,
                slug.as_str(),
                format!(
                    "Stale allowlist entry `{slug}` in `{LANGTABS_ALLOWLIST_PATH}`: no spec crate `{slug}` exists in Cargo metadata; remove it ([INV:langtabs-complete])"
                ),
            ));
        }
    }

    for target in spec_modules {
        let slug = &target.slug;
        let doc_path = format!("{}/docs/getting-started.mdx", target.crate_rel);
        let allowlisted = allowlist.contains(slug);
        match idx.read_text(&doc_path) {
            None => {
                if !allowlisted {
                    violations.push(Violation::new(
                        &doc_path,
                        1,
                        &target.spec_rel,
                        format!(
                            "Spec crate `{slug}` is missing `{doc_path}` with a 6-language `<LangTabs>` block ([INV:langtabs-complete])"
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
                                    "Spec crate `{slug}` `{doc_path}` has no `<LangTabs>` block covering all 6 SDK languages (rust, swift, kotlin, dart, cpp, typescript) ([INV:langtabs-complete])"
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
                                    "Spec crate `{slug}` `{doc_path}` `<LangTabs>` is missing SDK language(s): {} ([INV:langtabs-complete])",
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

fn enumerate_spec_crates_from_graph(idx: &RepoIndex) -> Vec<SpecDocTarget> {
    let mut out = Vec::new();
    for pkg in idx.graph.workspace().iter() {
        let Some(crate_rel) = crate::dag::workspace_rel_dir(&pkg) else {
            continue;
        };
        let Some(spec_file) = pkg
            .metadata_table()
            .get("nativeview")
            .and_then(|nv| nv.get("spec"))
            .and_then(|v| v.as_str())
        else {
            continue;
        };
        let slug = crate_rel
            .rsplit('/')
            .next()
            .unwrap_or(pkg.name())
            .to_owned();
        out.push(SpecDocTarget {
            slug,
            spec_rel: format!("{crate_rel}/{spec_file}"),
            crate_rel,
        });
    }
    out.sort_by(|a, b| a.slug.cmp(&b.slug));
    out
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

        // 1. New spec crate with complete 6-lang LangTabs passes with zero added violations.
        let mut with_ok = enumerate_spec_crates_from_graph(base);
        with_ok.push(SpecDocTarget {
            slug: "probe-ok".into(),
            crate_rel: "packages/modules/probe-ok".into(),
            spec_rel: "packages/modules/probe-ok/src/spec.rs".into(),
        });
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
                (
                    "packages/modules/probe-bad/docs/getting-started.mdx".into(),
                    "<LangTabs>\n\n```rust\nlet _ = 1;\n```\n\n</LangTabs>\n".into(),
                ),
            ],
            &dir.join("bad"),
        );
        let bad_v = check_langtabs_complete_for(&bad_idx, &with_bad);
        assert!(
            bad_v
                .iter()
                .any(|v| v.path.contains("probe-bad") && v.reason.contains("swift") && v.reason.contains("kotlin")),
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
}
