//! Opt-in [`nativeview_style::TypedStyle`] extension for OS adaptive system colors and
//! Light/Dark pairs (`feature = "style"`).

use std::any::Any;
use std::sync::Arc;

use nativeview_store::{NodeId, Rgba, Transaction};
use nativeview_style::{
    StyleExtension, TypedStyle, STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT,
};

use crate::{AdaptiveColor, AdaptivePaint, AdaptivePaintSpec, SemanticTone, SystemColor};

impl StyleExtension for AdaptivePaintSpec {
    fn clone_arc(&self) -> Arc<dyn StyleExtension> {
        Arc::new(*self)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased TypedStyle extension equality check: runs only when both styles carry an extension"
    )]
    fn eq_ext(&self, other: &dyn StyleExtension) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|o| o == self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased TypedStyle extension merge: runs only when at least one side carries an adaptive paint spec"
    )]
    fn merge_from(&mut self, other: Option<&dyn StyleExtension>, overridden_channels: u8) -> bool {
        let other_ap = other.and_then(|o| o.as_any().downcast_ref::<Self>());
        if overridden_channels & STYLE_COLOR_BG != 0 {
            match other_ap.filter(|ap| ap.has_bg()) {
                Some(src) => {
                    self.bg_system = src.bg_system;
                    self.bg_tone = src.bg_tone;
                    self.dark_bg = src.dark_bg;
                }
                None => self.clear_bg(),
            }
        }
        if overridden_channels & STYLE_COLOR_TEXT != 0 {
            match other_ap.filter(|ap| ap.has_fg()) {
                Some(src) => {
                    self.fg_system = src.fg_system;
                    self.fg_tone = src.fg_tone;
                    self.dark_fg = src.dark_fg;
                }
                None => self.clear_fg(),
            }
        }
        if overridden_channels & STYLE_COLOR_BORDER != 0 {
            match other_ap.filter(|ap| ap.has_border()) {
                Some(src) => {
                    self.border_system = src.border_system;
                    self.dark_border = src.dark_border;
                }
                None => self.clear_border(),
            }
        }
        !self.is_empty()
    }

    fn clear_color_channels(&mut self, channels: u8) -> bool {
        if channels & STYLE_COLOR_BG != 0 {
            self.clear_bg();
        }
        if channels & STYLE_COLOR_TEXT != 0 {
            self.clear_fg();
        }
        if channels & STYLE_COLOR_BORDER != 0 {
            self.clear_border();
        }
        !self.is_empty()
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased TypedStyle diff against previous AdaptivePaintSpec on style commit"
    )]
    fn apply_to_tx(
        &self,
        prev: Option<&dyn StyleExtension>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        override_color_channels: u8,
    ) {
        let write_bg = (override_color_channels & STYLE_COLOR_BG) == 0;
        let write_fg = (override_color_channels & STYLE_COLOR_TEXT) == 0;
        let write_border = (override_color_channels & STYLE_COLOR_BORDER) == 0;
        if !write_bg && !write_fg && !write_border {
            return;
        }

        let writes_any_adaptive = (write_bg && self.has_bg())
            || (write_fg && self.has_fg())
            || (write_border && self.has_border());

        let prev_ap = prev.and_then(|p| p.as_any().downcast_ref::<Self>());
        if let Some(p) = prev_ap {
            let bg_eq = !write_bg
                || (p.bg_system == self.bg_system
                    && p.bg_tone == self.bg_tone
                    && p.dark_bg == self.dark_bg);
            let fg_eq = !write_fg
                || (p.fg_system == self.fg_system
                    && p.fg_tone == self.fg_tone
                    && p.dark_fg == self.dark_fg);
            let border_eq = !write_border
                || (p.border_system == self.border_system && p.dark_border == self.dark_border);
            if bg_eq && fg_eq && border_eq {
                return;
            }
            if !writes_any_adaptive && !tx.store().has::<AdaptivePaint>(node) {
                return;
            }
        } else if !writes_any_adaptive {
            // Every adaptive channel in `self` is overridden by a standalone modifier; avoid
            // allocating an empty `AdaptivePaint` row on fresh mount.
            return;
        }

        if write_bg && write_fg && write_border {
            self.write(tx, node);
        } else {
            let mut row = tx.edit::<AdaptivePaint>(node);
            if write_bg {
                row = row
                    .bg_system(self.bg_system)
                    .bg_tone(self.bg_tone)
                    .dark_bg(self.dark_bg);
            }
            if write_fg {
                row = row
                    .fg_system(self.fg_system)
                    .fg_tone(self.fg_tone)
                    .dark_fg(self.dark_fg);
            }
            if write_border {
                row = row
                    .border_system(self.border_system)
                    .dark_border(self.dark_border);
            }
            let _ = row;
        }
        crate::detach_if_empty(tx, node);
    }

    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId, override_color_channels: u8) {
        if !tx.store().has::<AdaptivePaint>(node) {
            return;
        }
        if override_color_channels == 0 {
            tx.detach::<AdaptivePaint>(node);
            return;
        }
        let clear_bg = (override_color_channels & STYLE_COLOR_BG) == 0 && self.has_bg();
        let clear_fg = (override_color_channels & STYLE_COLOR_TEXT) == 0 && self.has_fg();
        let clear_border = (override_color_channels & STYLE_COLOR_BORDER) == 0 && self.has_border();
        if !clear_bg && !clear_fg && !clear_border {
            return;
        }
        {
            let mut row = tx.edit::<AdaptivePaint>(node);
            if clear_bg {
                row = row
                    .bg_system(SystemColor::None)
                    .bg_tone(SemanticTone::Default)
                    .dark_bg(None);
            }
            if clear_fg {
                row = row
                    .fg_system(SystemColor::None)
                    .fg_tone(SemanticTone::Default)
                    .dark_fg(None);
            }
            if clear_border {
                row = row.border_system(SystemColor::None).dark_border(None);
            }
            let _ = row;
        }
        crate::detach_if_empty(tx, node);
    }
}

/// Extension trait adding OS adaptive system colors and Light/Dark pairs onto
/// [`nativeview_style::TypedStyle`].
///
/// Passing [`AdaptiveColor::Fixed`] writes only the core `Visual`/`Typography` RGBA with **0 heap
/// allocations** and **0 `AdaptivePaint` rows**.
///
/// # Examples
///
/// ```rust
/// use nativeview_adaptive_paint::{SystemColor, TypedStyleAdaptiveExt};
/// use nativeview_style::TypedStyle;
///
/// let style = TypedStyle::new()
///     .bg_adaptive(SystemColor::SurfaceElevated)
///     .color_adaptive(SystemColor::LabelPrimary);
/// assert!(style.adaptive_paint().is_some());
/// ```
pub trait TypedStyleAdaptiveExt: Sized {
    /// Read-only view of the attached [`AdaptivePaintSpec`] when any channel is adaptive.
    fn adaptive_paint(&self) -> Option<&AdaptivePaintSpec>;

    /// Sets background color using an [`AdaptiveColor`] (`ColorRgba`, `SystemColor`, or pair).
    fn bg_adaptive(self, color: impl Into<AdaptiveColor>) -> Self;

    /// Sets foreground text color using an [`AdaptiveColor`].
    fn color_adaptive(self, color: impl Into<AdaptiveColor>) -> Self;

    /// Sets border width and border color using an [`AdaptiveColor`].
    fn border_adaptive(self, width: f32, color: impl Into<AdaptiveColor>) -> Self;

    /// Sets border color using an [`AdaptiveColor`].
    fn border_color_adaptive(self, color: impl Into<AdaptiveColor>) -> Self;
}

#[nativeview_style::origins(writes)]
impl TypedStyleAdaptiveExt for TypedStyle {
    #[inline]
    fn adaptive_paint(&self) -> Option<&AdaptivePaintSpec> {
        self.extension::<AdaptivePaintSpec>()
    }

    #[inline]
    fn bg_adaptive(mut self, color: impl Into<AdaptiveColor>) -> Self {
        let color: AdaptiveColor = color.into();
        let (light, adaptive) = color.split();
        self = self.bg(light);
        if let Some((sys, tone, dark)) = adaptive {
            let ap = self.extension_mut::<AdaptivePaintSpec>();
            ap.bg_system = sys;
            ap.bg_tone = tone;
            ap.dark_bg = dark.map(Rgba::from);
        }
        self
    }

    #[inline]
    fn color_adaptive(mut self, color: impl Into<AdaptiveColor>) -> Self {
        let color: AdaptiveColor = color.into();
        let (light, adaptive) = color.split();
        self = self.color(light);
        if let Some((sys, tone, dark)) = adaptive {
            let ap = self.extension_mut::<AdaptivePaintSpec>();
            ap.fg_system = sys;
            ap.fg_tone = tone;
            ap.dark_fg = dark.map(Rgba::from);
        }
        self
    }

    #[inline]
    fn border_adaptive(self, width: f32, color: impl Into<AdaptiveColor>) -> Self {
        self.border_width(width).border_color_adaptive(color)
    }

    #[inline]
    fn border_color_adaptive(mut self, color: impl Into<AdaptiveColor>) -> Self {
        let color: AdaptiveColor = color.into();
        let (light, adaptive) = color.split();
        self = self.border_color(light);
        if let Some((sys, _tone, dark)) = adaptive {
            let ap = self.extension_mut::<AdaptivePaintSpec>();
            ap.border_system = sys;
            ap.dark_border = dark.map(Rgba::from);
        }
        self
    }
}
