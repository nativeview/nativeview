<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-view-syntax`

[![crates.io](https://img.shields.io/crates/v/nativeview-view-syntax.svg)](https://crates.io/crates/nativeview-view-syntax)
[![docs.rs](https://docs.rs/nativeview-view-syntax/badge.svg)](https://docs.rs/nativeview-view-syntax)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-view-syntax) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/view-syntax)

Canonical zero-bloat `view!` syntax AST, parser, deterministic `XXH64` [`AnchorKey`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=AnchorKey) hasher,
Tier-1 direct-root allowlist, and string interpolation analyzer.

`nativeview-view-syntax` is single-sourced between `nativeview-view-macros` (compile-time macro
expansion) and `nativeview-cli`'s `view_diff` (hot-reload patch generation) with only
`nativeview-hash` as a dependency — no `syn` or `proc-macro2` required. Most applications use
the `view!` macro through the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate rather than depending on this parser directly.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/reactivity-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/reactivity-flow-light.svg">
  <img alt="Native View Engine View Syntax &amp; Reactivity Flow" src="https://nativeview.org/assets/docs/reactivity-flow-light.svg">
</picture>

## Quick Start

Parse a `view!` body and assign deterministic [`AnchorKey`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=AnchorKey)s for hot-patching or tooling:

```rust
use nativeview_view_syntax::{parse_view_with_anchors, ViewNode};

let src = r#"
    Node(test_id: "card") {
        Text("Count: {count}")
    }
"#;
let block = parse_view_with_anchors(src, "src/app.rs", 0).expect("valid view! syntax");
assert_eq!(block.children.len(), 1);

let ViewNode::Element(card) = &block.children[0] else {
    panic!("expected Node element");
};
assert_eq!(card.tag_name(), "Node");
assert!(card.is_direct_root_patchable());
assert!(card.anchor.is_some());
```

Analyze string literals for static vs reactive interpolation:

```rust
use nativeview_view_syntax::{analyze_string_literal, InterpClassification};

let analysis = analyze_string_literal(r#""Hello, {name}!""#, false).expect("valid string");
assert!(!analysis.is_static());
assert_eq!(
    analysis.classify_with_reactive(|id| id == "name"),
    InterpClassification::Reactive,
);
```

## Key Types & Functions

- [`parse_view_body`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=parse_view_body) & [`parse_view_with_anchors`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=parse_view_with_anchors) — parse a `view!` macro body into a [`ViewBlock`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=ViewBlock).
- [`scan_file_views`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=scan_file_views) & [`scan_lex_views`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=scan_lex_views) — discover and parse every `view!` invocation in a `.rs` file.
- [`compute_anchor_key`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=compute_anchor_key) & [`assign_anchors`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=assign_anchors) — deterministic `XXH64` [`AnchorKey`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=AnchorKey) assignment.
- [`analyze_string_literal`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=analyze_string_literal) & [`StringAnalysis`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=StringAnalysis) — static vs reactive `{...}` string interpolation analysis.
- [`LexTables`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=LexTables) & [`Lex`](https://docs.rs/nativeview-view-syntax/latest/nativeview_view_syntax/?search=Lex) — reusable zero-dependency Rust source lexer with O(1) delimiter matching.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
