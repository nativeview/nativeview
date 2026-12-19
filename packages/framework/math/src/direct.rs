//! Stateless Direct-FFI [`MathHybrid`](crate::spec::MathHybrid) implementation delegating
//! directly to `nativeview-math`'s pure-Rust parser, speech generator, and vector SVG renderer.

use crate::spec::{
    MathDiagnostic as WireMathDiagnostic, MathDiagnosticSeverity as WireMathDiagnosticSeverity,
    MathDisplayMode as WireMathDisplayMode, MathHybrid, MathSvgConfig as WireMathSvgConfig,
    RenderedMathSvg as WireRenderedMathSvg,
};

#[inline]
const fn from_wire_display(mode: WireMathDisplayMode) -> crate::MathDisplayMode {
    match mode {
        WireMathDisplayMode::Inline => crate::MathDisplayMode::Inline,
        WireMathDisplayMode::Display => crate::MathDisplayMode::Display,
    }
}

#[inline]
const fn to_wire_severity(severity: crate::MathDiagnosticSeverity) -> WireMathDiagnosticSeverity {
    match severity {
        crate::MathDiagnosticSeverity::Warning => WireMathDiagnosticSeverity::Warning,
        crate::MathDiagnosticSeverity::Error => WireMathDiagnosticSeverity::Error,
    }
}

#[inline]
fn to_wire_diagnostic(diag: crate::MathDiagnostic) -> WireMathDiagnostic {
    WireMathDiagnostic {
        severity: to_wire_severity(diag.severity),
        offset: u32::try_from(diag.offset).unwrap_or(u32::MAX),
        message: diag.message,
    }
}

/// Converts a crate-root [`crate::MathSvgConfig`] into the wire [`WireMathSvgConfig`] struct.
#[inline]
#[must_use]
pub fn to_wire_svg_config(config: &crate::MathSvgConfig) -> WireMathSvgConfig {
    WireMathSvgConfig {
        display: match config.display {
            crate::MathDisplayMode::Inline => WireMathDisplayMode::Inline,
            crate::MathDisplayMode::Display => WireMathDisplayMode::Display,
        },
        font_size: config.font_size,
        color: config.color.clone(),
        padding: config.padding,
    }
}

/// Zero-sized stateless Direct-FFI engine implementing [`MathHybrid`].
#[derive(Debug, Default, Clone, Copy)]
pub struct DirectMathEngine;

impl MathHybrid for DirectMathEngine {
    fn tex_to_svg(tex: &str, config: WireMathSvgConfig) -> WireRenderedMathSvg {
        let parsed = crate::parse_math(tex);
        let default_cfg = crate::MathSvgConfig::default();
        let font_size = if config.font_size.is_finite() && config.font_size > 0.0 {
            config.font_size
        } else {
            default_cfg.font_size
        };
        let color = if config.color.is_empty() {
            default_cfg.color
        } else {
            config.color
        };
        let rust_cfg = crate::MathSvgConfig {
            font_size,
            display: from_wire_display(config.display),
            color,
            padding: config.padding,
            aria_label: None,
        };
        let rendered = crate::render_math_svg(&parsed.ast, &rust_cfg);
        let diagnostics = parsed
            .diagnostics
            .into_iter()
            .map(to_wire_diagnostic)
            .collect();
        WireRenderedMathSvg {
            svg: rendered.svg,
            width: rendered.width,
            height: rendered.height,
            baseline: rendered.baseline,
            spoken: rendered.spoken,
            diagnostics,
        }
    }

    fn tex_to_spoken_text(tex: &str) -> String {
        crate::tex_to_spoken_text(tex)
    }

    fn validate_tex(tex: &str) -> Vec<WireMathDiagnostic> {
        let parsed = crate::parse_math(tex);
        if parsed.diagnostics.is_empty() {
            return Vec::new();
        }
        parsed
            .diagnostics
            .into_iter()
            .map(to_wire_diagnostic)
            .collect()
    }
}
