//! Semantic token groups: color roles, typography, spacing, radius, elevation, motion, z-layers,
//! and breakpoints. All groups are `Copy` so [`super::Theme`] lookups never allocate.

use nativeview_abi::ColorRgba;
use nativeview_interop::traits::{SizeClass, TextScale, UiDensity};
use nativeview_store::Rgba;
use nativeview_tables::tables::BoxShadow;

use super::scale::Tone;

/// Tonal surface stack (Precision Instrument: depth from luminance steps, not shadows).
///
/// Light: tinted `canvas` under crisp white `base`/`raised`/`overlay`. Dark: graphite steps
/// ascending `canvas < base < raised < overlay`. `sunken` is a recessed well (code, inputs);
/// `subtle` is a filled control background (chips, segmented controls).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surface {
    /// Outermost application canvas background.
    pub canvas: ColorRgba,
    /// Primary content surface.
    pub base: ColorRgba,
    /// Elevated card or panel surface.
    pub raised: ColorRgba,
    /// Floating overlay surface (popovers, menus, dialogs).
    pub overlay: ColorRgba,
    /// Recessed well background (code blocks, inputs).
    pub sunken: ColorRgba,
    /// Subtle filled control background (chips, segmented controls).
    pub subtle: ColorRgba,
}

/// Translucent interaction layers composited over any surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateLayer {
    /// Hover overlay tint.
    pub hover: ColorRgba,
    /// Pressed/active overlay tint.
    pub active: ColorRgba,
    /// Selected-state overlay tint.
    pub selected: ColorRgba,
}

/// Semantic foreground text colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text {
    /// High-contrast primary body and heading ink.
    pub primary: ColorRgba,
    /// Muted secondary labels and descriptions.
    pub secondary: ColorRgba,
    /// Low-emphasis helper, placeholder, and metadata text.
    pub tertiary: ColorRgba,
    /// Interactive hyperlink foreground.
    pub link: ColorRgba,
    /// Foreground text painted over solid accent fills.
    pub on_accent: ColorRgba,
}

/// `subtle`/`default` are 1px translucent hairlines; `strong` is the ≥ 3:1 control boundary;
/// `focus` is the keyboard focus ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Border {
    /// Faint structural divider hairline.
    pub subtle: ColorRgba,
    /// Standard component border hairline.
    pub default: ColorRgba,
    /// High-visibility control boundary (WCAG 1.4.11 ≥ 3:1).
    pub strong: ColorRgba,
    /// Keyboard focus ring color.
    pub focus: ColorRgba,
}

/// Semantic status tones; each carries `solid`, `on_solid`, `subtle`, `border`, and `text`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// Brand accent tone.
    pub accent: Tone,
    /// Positive / confirmation status tone.
    pub success: Tone,
    /// Caution / attention status tone.
    pub warning: Tone,
    /// Error / destructive status tone.
    pub danger: Tone,
    /// Informational status tone.
    pub info: Tone,
}

/// Code syntax palette shared by docs code blocks and Studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Syntax {
    /// Unhighlighted source text.
    pub plain: ColorRgba,
    /// Language keywords.
    pub keyword: ColorRgba,
    /// Type and trait identifiers.
    pub type_name: ColorRgba,
    /// String and character literals.
    pub string: ColorRgba,
    /// Comments.
    pub comment: ColorRgba,
    /// Numeric literals.
    pub number: ColorRgba,
    /// Function and method names.
    pub function: ColorRgba,
    /// Macro invocations.
    pub macro_name: ColorRgba,
    /// Attributes and annotations.
    pub attribute: ColorRgba,
    /// Delimiters and operators.
    pub punctuation: ColorRgba,
    /// Diff insertion foreground.
    pub diff_add: ColorRgba,
    /// Diff deletion foreground.
    pub diff_del: ColorRgba,
}

/// Hybrid font strategy: OS system UI sans, editorial serif, and monospace stacks with CSS
/// generic fallbacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontStack {
    /// Native system UI sans-serif font stack.
    UiSans,
    /// Editorial serif stack (`Iowan Old Style`, `Charter`, `Georgia`, `Times New Roman`, `ui-serif`, `serif`).
    Serif,
    /// Monospace code font stack.
    Mono,
}

impl FontStack {
    /// Returns the CSS `font-family` stack string for this font role.
    pub const fn css(self) -> &'static str {
        match self {
            Self::UiSans => {
                "system-ui, -apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif"
            }
            Self::Serif => {
                "\"Iowan Old Style\", \"Charter\", \"Georgia\", \"Times New Roman\", ui-serif, serif"
            }
            Self::Mono => {
                "\"JetBrains Mono\", \"Geist Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace"
            }
        }
    }
}

/// One typographic role: size (px), unitless line height, weight, and tracking (em).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypeStyle {
    /// Font size in logical pixels.
    pub size: f32,
    /// Unitless line-height multiplier.
    pub line_height: f32,
    /// CSS font weight (`100..=900`).
    pub weight: u16,
    /// Letter spacing in `em`.
    pub tracking: f32,
    /// Font family stack.
    pub family: FontStack,
}

impl TypeStyle {
    const fn sans(size: f32, line_height: f32, weight: u16, tracking: f32) -> Self {
        Self {
            size,
            line_height,
            weight,
            tracking,
            family: FontStack::UiSans,
        }
    }

    const fn serif(size: f32, line_height: f32, weight: u16, tracking: f32) -> Self {
        Self {
            size,
            line_height,
            weight,
            tracking,
            family: FontStack::Serif,
        }
    }

    const fn with_size(self, size: f32) -> Self {
        Self { size, ..self }
    }

    /// Absolute line height in px.
    pub const fn line_height_px(&self) -> f32 {
        self.size * self.line_height
    }
}

#[inline]
const fn tapered_size(base: f32, scale: f32, slope: f32, prev: f32, min_step: f32) -> f32 {
    let raw = if scale <= 1.0 {
        base * scale
    } else {
        base * (1.0 + (scale - 1.0) * slope)
    };
    let step = if scale < 1.0 {
        min_step * scale
    } else {
        min_step
    };
    let floor = prev + step;
    if raw >= floor { raw } else { floor }
}

#[inline]
const fn gentle_scale_factor(scale: f32) -> f32 {
    let s = TextScale::sanitize(scale);
    if s >= 1.0 {
        1.0 + (s - 1.0) * 0.25
    } else if s < 0.85 {
        0.85
    } else {
        s
    }
}

/// Type roles: dense UI (13/12/11), reading prose (15, docs 16/1.65, serif 16/1.72), and display (48/36/28).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Typography {
    /// Compact metadata and captions (11px base).
    pub caption: TypeStyle,
    /// Form labels and badges (12px base).
    pub label: TypeStyle,
    /// Dense interactive controls (13px base).
    pub ui: TypeStyle,
    /// Default body copy (15px base).
    pub body: TypeStyle,
    /// Long-form documentation prose (16px base).
    pub docs_body: TypeStyle,
    /// Editorial serif body prose (`16px`, `1.72` line-height, [`FontStack::Serif`]).
    pub serif_body: TypeStyle,
    /// Card and subsection titles (18px base).
    pub title: TypeStyle,
    /// Section headings (24px base).
    pub heading: TypeStyle,
    /// Small display headlines (28px base).
    pub display_sm: TypeStyle,
    /// Medium display headlines (36px base).
    pub display_md: TypeStyle,
    /// Hero display headlines (48px base).
    pub display_lg: TypeStyle,
    /// Inline and block code text (13px monospace base).
    pub code: TypeStyle,
}

impl Typography {
    /// Canonical `1.0×` typography scale.
    pub const DEFAULT: Self = Self {
        caption: TypeStyle::sans(11.0, 1.4, 500, 0.01),
        label: TypeStyle::sans(12.0, 1.35, 500, 0.0),
        ui: TypeStyle::sans(13.0, 1.45, 400, 0.0),
        body: TypeStyle::sans(15.0, 1.55, 400, 0.0),
        docs_body: TypeStyle::sans(16.0, 1.6, 400, 0.0),
        serif_body: TypeStyle::serif(16.0, 1.72, 400, 0.0),
        title: TypeStyle::sans(18.0, 1.35, 600, -0.01),
        heading: TypeStyle::sans(24.0, 1.25, 600, -0.015),
        display_sm: TypeStyle::sans(28.0, 1.15, 600, -0.025),
        display_md: TypeStyle::sans(36.0, 1.1, 600, -0.03),
        display_lg: TypeStyle::sans(48.0, 1.08, 600, -0.035),
        code: TypeStyle {
            size: 13.0,
            line_height: 1.6,
            weight: 400,
            tracking: 0.0,
            family: FontStack::Mono,
        },
    };

    /// Editorial typography preset pairing [`FontStack::Serif`] prose & display hierarchy with
    /// crisp [`FontStack::UiSans`] chrome and [`FontStack::Mono`] code.
    pub const EDITORIAL: Self = Self {
        caption: TypeStyle::sans(11.0, 1.4, 500, 0.06),
        label: TypeStyle::sans(12.0, 1.35, 500, 0.02),
        ui: TypeStyle::sans(13.0, 1.45, 400, 0.0),
        body: TypeStyle::sans(15.0, 1.6, 400, 0.0),
        docs_body: TypeStyle::serif(16.0, 1.72, 400, 0.0),
        serif_body: TypeStyle::serif(16.0, 1.72, 400, 0.0),
        title: TypeStyle::serif(19.0, 1.32, 600, -0.01),
        heading: TypeStyle::serif(25.0, 1.22, 600, -0.015),
        display_sm: TypeStyle::serif(29.0, 1.15, 600, -0.02),
        display_md: TypeStyle::serif(36.0, 1.1, 600, -0.025),
        display_lg: TypeStyle::serif(48.0, 1.06, 600, -0.03),
        code: TypeStyle {
            size: 13.0,
            line_height: 1.6,
            weight: 400,
            tracking: 0.0,
            family: FontStack::Mono,
        },
    };

    /// Computes a strictly-monotonic Dynamic Type ramp for `scale` (sanitized to `[0.5, 3.5]`).
    ///
    /// Reading and UI roles (`caption`, `label`, `ui`, `code`, `body`, `docs_body`, `serif_body`)
    /// scale linearly so 150%–300% Dynamic Type meets WCAG 1.4.4 / 1.4.10 honestly. Display and
    /// title roles taper gently while preserving strict hierarchy order across the entire
    /// `[0.5, 3.5]` range (`caption < label < ui < body < docs_body < title < heading < display_sm
    /// < display_md < display_lg`). Pure `const fn`, strictly 0 heap allocations.
    #[inline]
    pub const fn scaled(scale: f32) -> Self {
        Self::scaled_from(Self::DEFAULT, scale)
    }

    /// Computes a strictly-monotonic Dynamic Type ramp from `base` (preserving each role's
    /// [`FontStack`], weight, tracking, and line-height ratio).
    #[inline]
    pub const fn scaled_from(base: Self, scale: f32) -> Self {
        let s = TextScale::sanitize(scale);
        let d = base;
        let caption = d.caption.size * s;
        let label = d.label.size * s;
        let ui = d.ui.size * s;
        let body = d.body.size * s;
        let docs_body = d.docs_body.size * s;
        let serif_body = d.serif_body.size * s;
        let title = tapered_size(d.title.size, s, 0.80, docs_body, 2.0);
        let heading = tapered_size(d.heading.size, s, 0.60, title, 4.0);
        let display_sm = tapered_size(d.display_sm.size, s, 0.50, heading, 4.0);
        let display_md = tapered_size(d.display_md.size, s, 0.40, display_sm, 6.0);
        let display_lg = tapered_size(d.display_lg.size, s, 0.30, display_md, 8.0);
        let code = d.code.size * s;
        Self {
            caption: d.caption.with_size(caption),
            label: d.label.with_size(label),
            ui: d.ui.with_size(ui),
            body: d.body.with_size(body),
            docs_body: d.docs_body.with_size(docs_body),
            serif_body: d.serif_body.with_size(serif_body),
            title: d.title.with_size(title),
            heading: d.heading.with_size(heading),
            display_sm: d.display_sm.with_size(display_sm),
            display_md: d.display_md.with_size(display_md),
            display_lg: d.display_lg.with_size(display_lg),
            code: d.code.with_size(code),
        }
    }
}

/// Spacing rhythm in logical px, scaled by [`UiDensity`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spacing {
    /// Extra-small spacing step.
    pub xs: f32,
    /// Small spacing step.
    pub sm: f32,
    /// Medium spacing step.
    pub md: f32,
    /// Large spacing step.
    pub lg: f32,
    /// Extra-large spacing step.
    pub xl: f32,
    /// Double-extra-large spacing step.
    pub xxl: f32,
}

impl Spacing {
    /// Cell-aligned spacing scale for [`crate::PlatformLook::Terminal`] (`8×16` cell grid).
    ///
    /// `xs = 4.0` (`ThemeValues::spacing_unit`, half a column) makes `px-2` exactly 1 column
    /// (`8pt`), `p-4` / `px-4` exactly 2 columns / 1 row (`16pt`), and keeps `md = 8.0` /
    /// `lg = 16.0` compact and aligned to whole terminal cells.
    pub const TERMINAL: Self = Self {
        xs: 4.0,
        sm: 8.0,
        md: 8.0,
        lg: 16.0,
        xl: 24.0,
        xxl: 32.0,
    };

    /// Returns the base spacing scale for `density`.
    pub const fn for_density(density: UiDensity) -> Self {
        match density {
            UiDensity::Compact => Self {
                xs: 2.0,
                sm: 4.0,
                md: 6.0,
                lg: 10.0,
                xl: 14.0,
                xxl: 20.0,
            },
            UiDensity::Comfortable => Self {
                xs: 4.0,
                sm: 8.0,
                md: 12.0,
                lg: 16.0,
                xl: 24.0,
                xxl: 32.0,
            },
            UiDensity::Spacious => Self {
                xs: 6.0,
                sm: 10.0,
                md: 16.0,
                lg: 22.0,
                xl: 32.0,
                xxl: 44.0,
            },
        }
    }

    /// Scales every spacing step by a constant multiplier `factor`.
    #[inline]
    pub const fn mul(self, factor: f32) -> Self {
        Self {
            xs: self.xs * factor,
            sm: self.sm * factor,
            md: self.md * factor,
            lg: self.lg * factor,
            xl: self.xl * factor,
            xxl: self.xxl * factor,
        }
    }

    /// Gently scales spacing rhythm with Dynamic Type (`1.0 + (s - 1.0) * 0.25` above `1.0×`).
    #[inline]
    pub const fn scaled(self, scale: f32) -> Self {
        self.mul(gentle_scale_factor(scale))
    }
}

/// Corner radii in logical px (concentric: nested radius = outer − padding).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Radius {
    /// Small corner radius (4px base).
    pub sm: f32,
    /// Medium corner radius (6px base).
    pub md: f32,
    /// Large corner radius (10px base).
    pub lg: f32,
    /// Extra-large corner radius (14px base).
    pub xl: f32,
    /// Full pill / circular corner radius.
    pub full: f32,
}

impl Radius {
    /// Default corner-radius scale.
    pub const DEFAULT: Self = Self {
        sm: 4.0,
        md: 6.0,
        lg: 10.0,
        xl: 14.0,
        full: 999.0,
    };

    /// Gently scales corner radii with Dynamic Type while preserving `full` pill radii.
    #[inline]
    pub const fn scaled(self, scale: f32) -> Self {
        let factor = gentle_scale_factor(scale);
        Self {
            sm: self.sm * factor,
            md: self.md * factor,
            lg: self.lg * factor,
            xl: self.xl * factor,
            full: self.full,
        }
    }

    /// Concentric inner corner radius (`outer - inset`, clamped `>= 0.0`).
    /// Preserves sharp (`<= 0.0`) and pill (`>= 999.0`) radii; ignores non-positive/non-finite insets.
    #[inline]
    pub const fn inner(outer: f32, inset: f32) -> f32 {
        if !outer.is_finite() || outer <= 0.0 {
            return 0.0;
        }
        if outer >= 999.0 || !inset.is_finite() || inset <= 0.0 {
            return outer;
        }
        let r = outer - inset;
        if r > 0.0 { r } else { 0.0 }
    }

    /// Concentric inner corner radius with a lower floor `min_radius` (clamped `<= outer`).
    /// Preserves sharp (`<= 0.0`) and pill (`>= 999.0`) radii.
    #[inline]
    pub const fn inner_min(outer: f32, inset: f32, min_radius: f32) -> f32 {
        if !outer.is_finite() || outer <= 0.0 {
            return 0.0;
        }
        if outer >= 999.0 {
            return outer;
        }
        let base = Self::inner(outer, inset);
        let floor = if min_radius.is_finite() && min_radius > 0.0 {
            min_radius
        } else {
            0.0
        };
        if base < floor {
            if floor < outer { floor } else { outer }
        } else {
            base
        }
    }

    /// Concentric outer corner radius (`inner + inset`, capped at `999.0`).
    /// Preserves sharp (`<= 0.0`) and pill (`>= 999.0`) radii; ignores non-positive/non-finite insets.
    #[inline]
    pub const fn outer(inner: f32, inset: f32) -> f32 {
        if !inner.is_finite() || inner <= 0.0 {
            return 0.0;
        }
        if inner >= 999.0 || !inset.is_finite() || inset <= 0.0 {
            return inner;
        }
        let sum = inner + inset;
        if sum < 999.0 { sum } else { 999.0 }
    }
}

/// Typed shadow per elevation tier. Dark and high-contrast modes keep in-flow tiers flat and
/// reserve shadows for floating layers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Elevation {
    /// Shadow for raised in-flow surfaces (e.g. cards).
    pub raised: Option<BoxShadow>,
    /// Shadow for floating overlays (menus, popovers).
    pub overlay: Option<BoxShadow>,
    /// Shadow for modal dialogs and sheets.
    pub modal: Option<BoxShadow>,
}

impl Elevation {
    /// Standard light-mode shadow set.
    pub const LIGHT: Self = Self {
        raised: Some(BoxShadow::new(0.0, 1.0, 2.0, Rgba::new(9, 9, 11, 15))),
        overlay: Some(BoxShadow::new(0.0, 8.0, 24.0, Rgba::new(9, 9, 11, 26))),
        modal: Some(BoxShadow::new(0.0, 24.0, 48.0, Rgba::new(9, 9, 11, 41))),
    };
    /// Standard dark-mode shadow set (flat in-flow, elevated overlays).
    pub const DARK: Self = Self {
        raised: None,
        overlay: Some(BoxShadow::new(0.0, 8.0, 24.0, Rgba::new(0, 0, 0, 115))),
        modal: Some(BoxShadow::new(0.0, 24.0, 64.0, Rgba::new(0, 0, 0, 153))),
    };
    /// Completely flat elevation set (high-contrast modes).
    pub const FLAT: Self = Self {
        raised: None,
        overlay: None,
        modal: None,
    };
}

pub use nativeview_physics::{CubicBezier, SpringSpec};

/// Functional motion: 110–150 ms ease-out for state changes, springs only for drags.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    /// Fast micro-interaction duration in milliseconds.
    pub fast_ms: u16,
    /// Standard transition duration in milliseconds.
    pub base_ms: u16,
    /// Slower structural transition duration in milliseconds.
    pub slow_ms: u16,
    /// Standard ease-out curve for entrances and state changes.
    pub ease_out: CubicBezier,
    /// Symmetric ease-in-out curve for in-place layout transitions.
    pub ease_in_out: CubicBezier,
    /// Spring specification for interactive drags and detents.
    pub drag: SpringSpec,
}

impl Motion {
    /// Default motion timings and curves.
    pub const DEFAULT: Self = Self {
        fast_ms: 110,
        base_ms: 150,
        slow_ms: 240,
        ease_out: CubicBezier::new(0.2, 0.0, 0.0, 1.0),
        ease_in_out: CubicBezier::new(0.4, 0.0, 0.2, 1.0),
        drag: SpringSpec::from_raw(520.0, 42.0, 1.0),
    };

    /// `prefers-reduced-motion`: durations collapse to zero, springs become critically damped.
    pub const fn reduced(self) -> Self {
        Self {
            fast_ms: 0,
            base_ms: 0,
            slow_ms: 0,
            drag: SpringSpec::from_raw(1000.0, 63.3, 1.0),
            ..self
        }
    }
}

/// Stacking layers replacing ad-hoc `z-index` literals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    /// Base document flow (`z = 0`).
    Base,
    /// Sticky headers and toolbars (`z = 100`).
    Sticky,
    /// Slide-over drawers and sheets (`z = 200`).
    Drawer,
    /// Popovers, dropdowns, and context menus (`z = 300`).
    Popover,
    /// Blocking modal dialogs (`z = 400`).
    Modal,
    /// Toast notification viewport (`z = 500`).
    Toast,
    /// Topmost tooltips (`z = 600`).
    Tooltip,
}

impl Layer {
    /// Returns the numeric `z-index` for this layer.
    pub const fn z(self) -> i32 {
        match self {
            Self::Base => 0,
            Self::Sticky => 100,
            Self::Drawer => 200,
            Self::Popover => 300,
            Self::Modal => 400,
            Self::Toast => 500,
            Self::Tooltip => 600,
        }
    }
}

/// Window-width breakpoints — canonical alias of [`SizeClass`] (`< 600`, `600..1024`, `≥ 1024`).
pub type Breakpoint = SizeClass;

#[cfg(test)]
mod tests;
