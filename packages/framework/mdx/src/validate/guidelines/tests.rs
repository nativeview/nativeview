use super::*;
use crate::compile_document;

fn lint(raw: &str) -> Vec<Diagnostic> {
    let page = compile_document("/guides/sample", "guides/sample.mdx", raw);
    validate_page_guidelines(&page, Some(raw))
}

#[test]
fn enforces_error_when_type_present_and_warning_when_absent() {
    let untyped = "---\ntitle: \"Sample\"\n---\n\n# Sample\n\nA powerful API.\n";
    let diags = lint(untyped);
    assert!(diags.iter().all(|d| d.severity == DiagnosticSeverity::Warning));
    assert!(diags.iter().any(|d| d.kind == DiagnosticKind::GuidelinePageType));
    assert!(diags.iter().any(|d| d.kind == DiagnosticKind::GuidelinePromotionalWord));

    let typed = "---\ntitle: \"Sample\"\ntype: how-to\n---\n\n# Sample\n\nA powerful API.\n";
    let diags = lint(typed);
    assert!(diags.iter().all(|d| d.severity == DiagnosticSeverity::Error));
    assert!(!diags.iter().any(|d| d.kind == DiagnosticKind::GuidelinePageType));
    assert!(diags.iter().any(|d| d.kind == DiagnosticKind::GuidelinePromotionalWord));
}

#[test]
fn rejects_invalid_page_type() {
    let raw = "---\ntitle: \"Sample\"\ntype: guide\n---\n\n# Sample\n\nHello.\n";
    let diags = lint(raw);
    assert!(diags.iter().any(|d| {
        d.kind == DiagnosticKind::GuidelinePageType && d.severity == DiagnosticSeverity::Error
    }));
}

#[test]
fn checks_heading_rules() {
    let raw = "\
---
title: \"Clean page\"
type: how-to
---

# Clean page

## Add a button

## Show a Toast Message

## This heading has far too many words in it

## Use `Button` here

## Buttons (primary and secondary)

## FocusTrap and RovingFocus
";
    let diags = lint(raw);
    let heading_msgs: Vec<&str> = diags
        .iter()
        .filter(|d| d.kind == DiagnosticKind::GuidelineHeading)
        .map(|d| d.message.as_str())
        .collect();
    assert!(heading_msgs.iter().any(|m| m.contains("sentence case")), "{heading_msgs:?}");
    assert!(heading_msgs.iter().any(|m| m.contains("max 6")), "{heading_msgs:?}");
    assert!(heading_msgs.iter().any(|m| m.contains("inline code")), "{heading_msgs:?}");
    assert!(heading_msgs.iter().any(|m| m.contains("parentheses")), "{heading_msgs:?}");
    assert!(heading_msgs.iter().any(|m| m.contains("type names")), "{heading_msgs:?}");
    assert!(
        !heading_msgs.iter().any(|m| m.contains("Add a button")),
        "valid heading must not be flagged: {heading_msgs:?}"
    );
}

#[test]
fn checks_inline_code_density_per_sentence() {
    let ok = "---\ntitle: \"Forms\"\ntype: how-to\n---\n\n# Forms\n\nAdd `ToastProvider` once and call `use_toast()`. Then call `save()`.\n";
    assert!(lint(ok).is_empty(), "unexpected diagnostics: {:?}", lint(ok));

    let too_many = "---\ntitle: \"Forms\"\ntype: how-to\n---\n\n# Forms\n\nUse `Button`, `Input`, and `Switch` together.\n";
    let diags = lint(too_many);
    assert!(diags.iter().any(|d| d.kind == DiagnosticKind::GuidelineInlineCodeDensity));
}

#[test]
fn checks_internal_terms_and_promotional_words() {
    let raw = "\
---
title: \"Forms\"
type: how-to
---

# Forms

This seamless zero-copy pipeline uses FFI, ABI, NvSceneView, NodeStore, CommandBuffer, EventRing, runtime tier, layer 1, and a word table.
It is flagship, blazing, powerful, robust, world-class, native-speed, and zero-overhead.
";
    let diags = lint(raw);
    let internal_count = diags
        .iter()
        .filter(|d| d.kind == DiagnosticKind::GuidelineInternalTerm)
        .count();
    let promo_count = diags
        .iter()
        .filter(|d| d.kind == DiagnosticKind::GuidelinePromotionalWord)
        .count();
    assert!(
        internal_count >= 10,
        "expected >=10 internal term hits, got {internal_count}: {diags:?}"
    );
    assert!(promo_count >= 8, "expected >=8 promo word hits, got {promo_count}: {diags:?}");

    // Word-boundary check: normal words containing `abi` or `ffi` must not trigger.
    let clean = "---\ntitle: \"Forms\"\ntype: how-to\n---\n\n# Forms\n\nYour app has the ability to handle office traffic.\n";
    assert!(lint(clean).is_empty(), "false positive: {:?}", lint(clean));
}

#[test]
fn checks_selling_point_counts_in_titles_headings_and_badges() {
    let raw = "\
---
title: \"30+ components\"
badge: \"15\"
type: reference
---

# 100,000 rows in a list

## All 11 Native OS Controls
";
    let diags = lint(raw);
    let counts: Vec<&Diagnostic> = diags
        .iter()
        .filter(|d| d.kind == DiagnosticKind::GuidelineSellingPointCount)
        .collect();
    assert_eq!(counts.len(), 4, "expected title, badge, h1, h2 count hits: {counts:?}");

    assert!(is_allowed_badge("beta"));
    assert!(is_allowed_badge("Beta"));
    assert!(is_allowed_badge("v0.1"));
    assert!(is_allowed_badge("0.1.0"));
    assert!(!is_allowed_badge("15"));
    assert!(!is_allowed_badge("30+"));
}

#[test]
fn checks_inline_rust_snippets_require_file_include() {
    let raw = "\
---
title: \"Buttons\"
type: how-to
---

# Buttons

```sh
cargo add nativeview-ui
```

```rust file=../../../examples/nativeview-docs-site/snippets/ui_components.rs region=buttons
```

```rust
fn inline_drift() {}
```
";
    let diags = lint(raw);
    let rust_diags: Vec<&Diagnostic> = diags
        .iter()
        .filter(|d| d.kind == DiagnosticKind::GuidelineInlineRustSnippet)
        .collect();
    assert_eq!(rust_diags.len(), 1, "expected exactly 1 inline rust error: {rust_diags:?}");
    assert_eq!(rust_diags[0].line, 15);
}
