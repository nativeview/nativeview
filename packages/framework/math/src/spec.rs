//! Declarative Hybrid FFI specification for `nativeview-math`.
//!
//! Stateless LaTeX math parsing, vector SVG rendering, spoken screen-reader text generation,
//! and syntax validation shared across Rust, C++20, Swift 6, Kotlin, Dart, and TypeScript via
//! a single pure-Rust implementation.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "math")]
pub mod ffi {
    /// Layout mode controlling operator sizing, fraction scale, and limit placement.
    #[nv_hybrid_enum]
    pub enum MathDisplayMode {
        /// Compact inline equation embedded inside running text.
        Inline = 0,
        /// Standalone centered display equation with stacked limits and full-size fractions.
        Display = 1,
    }

    /// Severity level reported for a LaTeX math parse diagnostic.
    #[nv_hybrid_enum]
    pub enum MathDiagnosticSeverity {
        /// Recoverable issue where parsing continued with a fallback node.
        Warning = 0,
        /// Structural syntax or safety-limit error recovered gracefully.
        Error = 1,
    }

    /// Configuration options for rendering a LaTeX expression into a vector SVG.
    #[nv_hybrid_struct]
    pub struct MathSvgConfig {
        /// Display or inline layout mode.
        pub display: MathDisplayMode,
        /// Base font size in logical pixels (non-positive values default to `18.0`).
        pub font_size: f32,
        /// Foreground CSS color token (empty or invalid values fall back to `"currentColor"`).
        pub color: String,
        /// Outer padding around the equation in logical pixels.
        pub padding: f32,
    }

    /// Diagnostic message emitted while parsing a LaTeX math expression.
    #[nv_hybrid_struct]
    pub struct MathDiagnostic {
        /// Severity level of the diagnostic.
        pub severity: MathDiagnosticSeverity,
        /// Byte offset within the input LaTeX string.
        pub offset: u32,
        /// Human-readable description of the syntax or limit issue.
        pub message: String,
    }

    /// Vector SVG output alongside layout metrics, spoken text, and parse diagnostics.
    #[nv_hybrid_struct]
    pub struct RenderedMathSvg {
        /// Self-contained XML-escaped `<svg>` markup with embedded accessible title.
        pub svg: String,
        /// Total rendered SVG width including padding in logical pixels.
        pub width: f32,
        /// Total rendered SVG height including padding in logical pixels.
        pub height: f32,
        /// Baseline offset measured downward from the top edge of the SVG.
        pub baseline: f32,
        /// Natural spoken English label suitable for screen readers.
        pub spoken: String,
        /// Recoverable warnings and errors encountered while parsing the expression.
        pub diagnostics: Vec<MathDiagnostic>,
    }

    /// Stateless LaTeX math to vector SVG, spoken screen-reader text, and validation service.
    #[nv_hybrid_module(
        name = "Math",
        binding = "direct",
        impl = "rust",
        stateless = true
    )]
    pub trait MathSpec {
        /// Parses a LaTeX math expression and renders it into an XML-escaped vector SVG with
        /// layout metrics, accessible spoken text, and any parse diagnostics.
        fn tex_to_svg(tex: String, config: MathSvgConfig) -> RenderedMathSvg;

        /// Parses a LaTeX math expression and generates natural spoken English for screen readers.
        fn tex_to_spoken_text(tex: String) -> String;

        /// Parses a LaTeX math expression and returns all syntax warnings and recovery errors.
        /// Returns an empty list for valid LaTeX input.
        fn validate_tex(tex: String) -> Vec<MathDiagnostic>;
    }
}

pub use ffi::*;
