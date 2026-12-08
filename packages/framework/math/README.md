<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-math`

[![crates.io](https://img.shields.io/crates/v/nativeview-math.svg)](https://crates.io/crates/nativeview-math)
[![docs.rs](https://docs.rs/nativeview-math/badge.svg)](https://docs.rs/nativeview-math)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-math) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/math)

Standalone pure-Rust LaTeX math parser, spoken-text screen-reader generator, TeX box/SVG
renderer, and declarative NativeView [`MathView`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=MathView) component.

`nativeview-math` is opt-in so applications that do not render equations pay zero binary size.
It requires zero WebViews, zero unsafe code, and compiles cleanly to `wasm32-unknown-unknown`.
Disabling the default `view` feature leaves a zero-dependency pure-Rust parser, speech, layout,
and SVG crate.

## Quick Start

Add `nativeview-math` to `Cargo.toml`:

```toml
[dependencies]
nativeview-math = "0.1"
```

Parse an equation, generate screen-reader speech, and emit an XML-escaped vector SVG:

```rust
use nativeview_math::{
    MathDisplayMode, MathSvgConfig, math_to_spoken_text, parse_math, render_math_svg,
};

let parsed = parse_math(r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}");
assert!(parsed.diagnostics.is_empty());

let spoken = math_to_spoken_text(&parsed.ast);
assert!(spoken.contains("square root of"));
assert!(spoken.contains("plus or minus"));

let rendered = render_math_svg(
    &parsed.ast,
    &MathSvgConfig {
        display: MathDisplayMode::Display,
        font_size: 20.0,
        ..MathSvgConfig::default()
    },
);
assert!(rendered.svg.starts_with("<svg "));
assert!(rendered.width > 0.0 && rendered.height > 0.0);
```

Render an equation inside a NativeView surface with `MathView` (enabled by default via the
`view` feature):

```rust
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_math::{MathDisplayMode, MathView};
use nativeview_tables::tables::register_core_tables;
use nativeview_view::ReactiveSurface;

register_core_tables();
let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), || {
    MathView::builder()
        .tex(r"e^{i\pi} + 1 = 0")
        .display(MathDisplayMode::Display)
        .build()
});
surface.reconcile(FrameId(1));
assert!(surface.store().live_nodes().count() > 1);
```

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `view` | **Yes** | Enables the declarative `MathView` / `math_view` NativeView component (`Node`, `Text`, `TypedStyle`, `AriaProps`). Disable with `default-features = false` for a zero-dependency pure-Rust library. |

## Architecture & Modules

- **AST & Parser** ([`ast`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=ast), [`parser`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=parser), [`symbols`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=symbols)): bounded recursive-descent TeX parser
  ([`parse_math`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=parse_math), [`MathNode`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=MathNode), [`MAX_MATH_DEPTH`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=MAX_MATH_DEPTH)) with graceful error recovery, Unicode
  Greek/calculus/logic/set/arrow symbols, blackboard-bold/calligraphic mappings, and validated
  safe color tokens.
- **Screen-Reader Speech** ([`speech`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=speech)): [`math_to_spoken_text`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=math_to_spoken_text), [`tex_to_spoken_text`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=tex_to_spoken_text), and
  reusable-buffer [`math_to_spoken_text_into`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=math_to_spoken_text_into) producing natural spoken English for VoiceOver,
  TalkBack, NVDA, Orca, and Web ARIA.
- **TeX Box Layout & Vector SVG** ([`layout`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=layout), [`svg`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=svg)): deterministic 2D box layout
  ([`layout_math`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=layout_math), [`MathBox`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=MathBox), [`MathDrawItem`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=MathDrawItem)) and strictly XML-escaped SVG emission
  ([`render_math_svg`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=render_math_svg), [`tex_to_svg`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=tex_to_svg), [`render_math_box_svg_into`](https://docs.rs/nativeview-math/latest/nativeview_math/?search=render_math_box_svg_into)).
- **Declarative NativeView UI** (`view` feature): `MathView`, `MathViewProps`, and `math_view`
  rendering native text and flexbox across Skia, Web, Apple/SwiftUI, Android/Compose, GTK4,
  Qt 6, Windows, and Flutter with reactive `AriaRole::Image` spoken labels.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
