//! Standalone pure-Rust LaTeX math parser, spoken-text screen-reader generator, TeX box/SVG
//! renderer, and declarative NativeView `MathView` component.
//!
//! `nativeview-math` is opt-in so applications that do not render equations pay zero binary size.
//! It requires zero WebViews, zero unsafe code, and compiles cleanly to `wasm32-unknown-unknown`.
//! Disabling the default `view` feature leaves a zero-dependency pure-Rust parser, speech, layout,
//! and SVG crate.
//!
//! ## Quick Start
//!
//! Add `nativeview-math` to `Cargo.toml`:
//!
//! ```toml
//! [dependencies]
//! nativeview-math = "0.1"
//! ```
//!
//! Parse an equation, generate screen-reader speech, and emit an XML-escaped vector SVG:
//!
//! ```rust
//! use nativeview_math::{
//!     MathDisplayMode, MathSvgConfig, math_to_spoken_text, parse_math, render_math_svg,
//! };
//!
//! let parsed = parse_math(r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}");
//! assert!(parsed.diagnostics.is_empty());
//!
//! let spoken = math_to_spoken_text(&parsed.ast);
//! assert!(spoken.contains("square root of"));
//! assert!(spoken.contains("plus or minus"));
//!
//! let rendered = render_math_svg(
//!     &parsed.ast,
//!     &MathSvgConfig {
//!         display: MathDisplayMode::Display,
//!         font_size: 20.0,
//!         ..MathSvgConfig::default()
//!     },
//! );
//! assert!(rendered.svg.starts_with("<svg "));
//! assert!(rendered.width > 0.0 && rendered.height > 0.0);
//! ```
//!
//! Render an equation inside a NativeView surface with `MathView` (enabled by default via the
//! `view` feature):
//!
//! ```rust
//! # #[cfg(feature = "view")]
//! # {
//! use nativeview_abi::{FrameId, SurfaceId};
//! use nativeview_math::{MathDisplayMode, MathView};
//! use nativeview_tables::tables::register_core_tables;
//! use nativeview_view::ReactiveSurface;
//!
//! register_core_tables();
//! let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), || {
//!     MathView::builder()
//!         .tex(r"e^{i\pi} + 1 = 0")
//!         .display(MathDisplayMode::Display)
//!         .build()
//! });
//! surface.reconcile(FrameId(1));
//! assert!(surface.store().live_nodes().count() > 1);
//! # }
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :---: | :--- |
//! | `view` | **Yes** | Enables the declarative `MathView` / `math_view` NativeView component (`Node`, `Text`, `TypedStyle`, `AriaProps`). Disable with `default-features = false` for a zero-dependency pure-Rust library. |
//!
//! ## Architecture & Modules
//!
//! - **AST & Parser** ([`ast`], [`parser`], [`symbols`]): bounded recursive-descent TeX parser
//!   ([`parse_math`], [`MathNode`], [`MAX_MATH_DEPTH`]) with graceful error recovery, Unicode
//!   Greek/calculus/logic/set/arrow symbols, blackboard-bold/calligraphic mappings, and validated
//!   safe color tokens.
//! - **Screen-Reader Speech** ([`speech`]): [`math_to_spoken_text`], [`tex_to_spoken_text`], and
//!   reusable-buffer [`math_to_spoken_text_into`] producing natural spoken English for VoiceOver,
//!   TalkBack, NVDA, Orca, and Web ARIA.
//! - **TeX Box Layout & Vector SVG** ([`layout`], [`svg`]): deterministic 2D box layout
//!   ([`layout_math`], [`MathBox`], [`MathDrawItem`]) and strictly XML-escaped SVG emission
//!   ([`render_math_svg`], [`tex_to_svg`], [`render_math_box_svg_into`]).
//! - **Declarative NativeView UI** (`view` feature): `MathView`, `MathViewProps`, and `math_view`
//!   rendering native text and flexbox across Skia, Web, Apple/SwiftUI, Android/Compose, GTK4,
//!   Qt 6, Windows, and Flutter with reactive `AriaRole::Image` spoken labels.

#![deny(unsafe_code)]
#![warn(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]

#[allow(unsafe_code)]
#[macro_use]
pub mod spec;

pub mod ast;
pub mod direct;
pub mod layout;
mod lexer;
pub mod parser;
#[allow(unsafe_code)]
pub mod runtime_service;
pub mod speech;
pub mod svg;
pub mod symbols;
#[cfg(feature = "view")]
pub mod view;

#[allow(unsafe_code)]
#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;

pub use ast::{
    AccentKind, LimitsMode, MathDiagnostic, MathDiagnosticSeverity, MathDisplayMode, MathFontStyle,
    MathNode, MathSpace, MatrixEnv, ParseResult, MAX_INPUT_BYTES, MAX_MATH_DEPTH, MAX_MATRIX_COLS,
    MAX_MATRIX_ROWS, MAX_TOKENS,
};
pub use direct::{to_wire_svg_config, DirectMathEngine};
pub use layout::{layout_math, GlyphStyle, MathBox, MathDrawItem, MathLayoutConfig};
pub use parser::parse_math;
pub use runtime_service::{
    math_runtime_service, register_math_direct_service, unregister_math_direct_service,
    wire_to_direct_math_service, MathRuntimeServiceHandle, MathRuntimeServiceOps,
};
pub use speech::{math_to_spoken_text, math_to_spoken_text_into, tex_to_spoken_text};
pub use svg::{
    math_svg_string, render_math_box_svg_into, render_math_svg, tex_to_svg, MathSvgConfig,
    RenderedMathSvg,
};
pub use symbols::{
    apply_unicode_math_alphabet, blackboard_bold_char, calligraphic_char, lookup_big_op,
    lookup_named_function, lookup_symbol, parse_color_rgba, resolve_delimiter, spoken_for_glyph,
    validate_color, BigOpInfo, SymbolInfo, SymbolKind,
};
#[cfg(feature = "view")]
pub use nativeview_abi::ColorRgba;
#[cfg(feature = "view")]
pub use view::{math_view, MathRenderMode, MathView, MathViewProps};

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/getting-started.mdx")]
    pub struct GettingStartedMdx;
    #[doc = include_str!("../docs/index.mdx")]
    pub struct IndexMdx;
}
