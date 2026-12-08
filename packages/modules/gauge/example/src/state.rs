//! Reactive step presets, custom range modes, tint presets, and parameter snapshot
//! for the standalone gauge showcase.

use nativeview_abi::ColorRgba;
use nativeview_gauge::{Gauge, GaugeStyle, GaugeValue};
use nativeview_store::Rgba;

/// Distinct warm gold inherited text color applied on the gauge frame so `GaugeTint::Inherited`
/// (`Gauge::tint = None`) visibly inherits ancestor `Typography::color` across Skia and Web.
pub const INHERITED_TEXT_COLOR: ColorRgba = ColorRgba::rgb(250, 204, 21);

/// Discrete fill percentage presets stepped by the toolbar controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GaugeStep {
    P0,
    P25,
    P50,
    P75,
    P100,
}

impl GaugeStep {
    pub const ALL: [Self; 5] = [Self::P0, Self::P25, Self::P50, Self::P75, Self::P100];

    #[must_use]
    pub const fn percent(self) -> u8 {
        match self {
            Self::P0 => 0,
            Self::P25 => 25,
            Self::P50 => 50,
            Self::P75 => 75,
            Self::P100 => 100,
        }
    }

    #[must_use]
    pub const fn fraction(self) -> f32 {
        match self {
            Self::P0 => 0.0,
            Self::P25 => 0.25,
            Self::P50 => 0.5,
            Self::P75 => 0.75,
            Self::P100 => 1.0,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::P0 => "0%",
            Self::P25 => "25%",
            Self::P50 => "50%",
            Self::P75 => "75%",
            Self::P100 => "100%",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::P0 => "step-btn-0",
            Self::P25 => "step-btn-25",
            Self::P50 => "step-btn-50",
            Self::P75 => "step-btn-75",
            Self::P100 => "step-btn-100",
        }
    }
}

/// Numeric domain presets exercising standard `0..100` and signed custom `-20..120` bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GaugeRange {
    Percent,
    Thermal,
}

impl GaugeRange {
    #[must_use]
    pub const fn bounds(self) -> (f32, f32) {
        match self {
            Self::Percent => (0.0, 100.0),
            Self::Thermal => (-20.0, 120.0),
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Percent => "0..100 (%)",
            Self::Thermal => "-20..120 (°C)",
        }
    }

    #[must_use]
    pub const fn metric_label(self) -> &'static str {
        match self {
            Self::Percent => "System Load",
            Self::Thermal => "Core Temperature",
        }
    }

    #[must_use]
    pub fn value_for(self, step: GaugeStep) -> f32 {
        let (min, max) = self.bounds();
        min + (max - min) * step.fraction()
    }

    #[must_use]
    pub fn format_value(self, step: GaugeStep) -> String {
        let value = self.value_for(step);
        match self {
            Self::Percent => format!("{value:.0}%"),
            Self::Thermal => format!("{value:.0}°C"),
        }
    }

    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Percent => Self::Thermal,
            Self::Thermal => Self::Percent,
        }
    }
}

/// Tint presets selectable in the showcase toolbar (`Inherited` sets `Gauge::tint = None`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GaugeTint {
    Ocean,
    Emerald,
    Amber,
    Inherited,
}

impl GaugeTint {
    pub const ALL: [Self; 4] = [Self::Ocean, Self::Emerald, Self::Amber, Self::Inherited];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ocean => "Ocean",
            Self::Emerald => "Emerald",
            Self::Amber => "Amber",
            Self::Inherited => "Inherited",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Ocean => "tint-btn-ocean",
            Self::Emerald => "tint-btn-emerald",
            Self::Amber => "tint-btn-amber",
            Self::Inherited => "tint-btn-inherited",
        }
    }

    #[must_use]
    pub const fn rgba(self) -> Option<Rgba> {
        match self {
            Self::Ocean => Some(Rgba::rgb(56, 189, 248)),
            Self::Emerald => Some(Rgba::rgb(16, 185, 129)),
            Self::Amber => Some(Rgba::rgb(249, 115, 22)),
            Self::Inherited => None,
        }
    }
}

/// Complete immutable snapshot of interactive gauge showcase controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GaugeParams {
    pub step: GaugeStep,
    pub range: GaugeRange,
    pub tint: GaugeTint,
    pub capacity_style: bool,
}

impl Default for GaugeParams {
    fn default() -> Self {
        Self {
            step: GaugeStep::P50,
            range: GaugeRange::Percent,
            tint: GaugeTint::Ocean,
            capacity_style: false,
        }
    }
}

impl GaugeParams {
    #[must_use]
    pub fn circular_style(self) -> GaugeStyle {
        if self.capacity_style {
            GaugeStyle::CircularCapacity
        } else {
            GaugeStyle::Circular
        }
    }

    #[must_use]
    pub fn linear_style(self) -> GaugeStyle {
        if self.capacity_style {
            GaugeStyle::LinearCapacity
        } else {
            GaugeStyle::Linear
        }
    }

    #[must_use]
    pub fn build_value(self, style: GaugeStyle) -> GaugeValue {
        let (min, max) = self.range.bounds();
        GaugeValue {
            value: self.range.value_for(self.step),
            min,
            max,
            style,
            label: self.range.metric_label().to_owned(),
            value_text: self.range.format_value(self.step),
            tint: self.tint.rgba(),
        }
    }

    #[must_use]
    pub fn normalized_fraction(self) -> f32 {
        let (min, max) = self.range.bounds();
        Gauge::normalize(self.range.value_for(self.step), min, max)
    }
}
