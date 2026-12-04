//! Opt-in [`TypedStyle`] extension for OS adaptive system colors and Light/Dark pairs
//! (`feature = "dioxus"`).

use std::any::Any;

use nativeview_dioxus::typed_style::{
    StyleExtension, TypedStyle, STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT,
};
use nativeview_store::{NodeId, Rgba, Transaction};

use crate::{AdaptiveColor, AdaptivePaint, AdaptivePaintSpec};

impl StyleExtension for AdaptivePaintSpec {
    fn clone_box(&self) -> Box<dyn StyleExtension> {
        Box::new(*self)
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
    ) {
        if prev
            .and_then(|p| p.as_any().downcast_ref::<Self>())
            .is_some_and(|p| p == self)
        {
            return;
        }
        tx.edit::<AdaptivePaint>(node)
            .bg_system(self.bg_system)
            .fg_system(self.fg_system)
            .border_system(self.border_system)
            .bg_tone(self.bg_tone)
            .fg_tone(self.fg_tone)
            .dark_bg(self.dark_bg.map(Rgba::from))
            .dark_fg(self.dark_fg.map(Rgba::from))
            .dark_border(self.dark_border.map(Rgba::from));
    }

    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId) {
        tx.detach::<AdaptivePaint>(node);
    }
}

/// Extension trait adding OS adaptive system colors and Light/Dark pairs onto [`TypedStyle`].
///
/// Passing [`AdaptiveColor::Fixed`] writes only the core `Visual`/`Typography` RGBA with **0 heap
/// allocations** and **0 `AdaptivePaint` rows**.
pub trait AdaptiveStyleExt: Sized {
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

impl AdaptiveStyleExt for TypedStyle {
    #[inline]
    fn adaptive_paint(&self) -> Option<&AdaptivePaintSpec> {
        self.extension::<AdaptivePaintSpec>()
    }

    #[inline]
    fn bg_adaptive(mut self, color: impl Into<AdaptiveColor>) -> Self {
        let (light, adaptive) = color.into().split();
        self = self.bg(light);
        if let Some((sys, tone, dark)) = adaptive {
            let ap = self.extension_mut::<AdaptivePaintSpec>();
            ap.bg_system = sys;
            ap.bg_tone = tone;
            ap.dark_bg = dark;
        }
        self
    }

    #[inline]
    fn color_adaptive(mut self, color: impl Into<AdaptiveColor>) -> Self {
        let (light, adaptive) = color.into().split();
        self = self.color(light);
        if let Some((sys, tone, dark)) = adaptive {
            let ap = self.extension_mut::<AdaptivePaintSpec>();
            ap.fg_system = sys;
            ap.fg_tone = tone;
            ap.dark_fg = dark;
        }
        self
    }

    #[inline]
    fn border_adaptive(self, width: f32, color: impl Into<AdaptiveColor>) -> Self {
        self.border_width(width).border_color_adaptive(color)
    }

    #[inline]
    fn border_color_adaptive(mut self, color: impl Into<AdaptiveColor>) -> Self {
        let (light, adaptive) = color.into().split();
        self = self.border_color(light);
        if let Some((sys, _tone, dark)) = adaptive {
            let ap = self.extension_mut::<AdaptivePaintSpec>();
            ap.border_system = sys;
            ap.dark_border = dark;
        }
        self
    }
}
