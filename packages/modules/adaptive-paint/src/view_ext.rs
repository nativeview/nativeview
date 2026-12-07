//! Standalone adaptive paint [`Modifier`]s and [`AdaptiveNodeExt`] builders for
//! `nativeview_view::{Node, LeafNode, TextView}` (`feature = "view"`).
//!
//! Writes `Visual` / `Typography` and sparse `AdaptivePaint` directly to `Transaction` with zero
//! table effects and marks `STYLE_COLOR_*` override bits on `MountCx` so reactive `.style(...)`
//! updates and clears never clobber standalone adaptive color modifiers.

use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, Rgba, Transaction};
use nativeview_style::{STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT};
use nativeview_tables::tables::{Typography, Visual};
use nativeview_view::{table_effect, IntoProp, LeafNode, Modifier, MountCx, Node, Prop, TextView};

use crate::{AdaptiveColor, AdaptivePaint, SemanticTone, SystemColor};

/// Target color channel written by [`AdaptivePaintModifier`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdaptiveChannel {
    /// Background color (`Visual::background` + `AdaptivePaint::bg_*` / `dark_bg`).
    Bg,
    /// Foreground text color (`Typography::color` + `AdaptivePaint::fg_*` / `dark_fg`).
    Fg,
    /// Border stroke color (`Visual::border_color` + `AdaptivePaint::border_system` / `dark_border`).
    Border,
}

impl AdaptiveChannel {
    /// Matching `STYLE_COLOR_*` override bit in `nativeview_style`.
    #[inline]
    pub const fn style_color_bit(self) -> u8 {
        match self {
            Self::Bg => STYLE_COLOR_BG,
            Self::Fg => STYLE_COLOR_TEXT,
            Self::Border => STYLE_COLOR_BORDER,
        }
    }
}

/// Disjoint markers for [`IntoAdaptiveColorProp`].
pub mod markers {
    /// Marker for values converted through `nativeview_view::IntoProp<AdaptiveColor, M>`.
    pub struct FromPropMarker;
    /// Marker for static [`crate::SystemColor`] values.
    pub struct FromSystemColorMarker;
    /// Marker for static [`nativeview_abi::ColorRgba`] values.
    pub struct FromColorRgbaMarker;
}

/// Converts [`AdaptiveColor`], [`SystemColor`], [`ColorRgba`], reactive `AdaptiveColor` signals,
/// memos, or closures into a [`Prop<AdaptiveColor>`].
pub trait IntoAdaptiveColorProp<M> {
    /// Converts `self` into a static or reactive [`Prop<AdaptiveColor>`].
    fn into_adaptive_color_prop(self) -> Prop<AdaptiveColor>;
}

impl<T, M> IntoAdaptiveColorProp<(markers::FromPropMarker, M)> for T
where
    T: IntoProp<AdaptiveColor, M>,
{
    #[inline]
    fn into_adaptive_color_prop(self) -> Prop<AdaptiveColor> {
        self.into_prop()
    }
}

impl IntoAdaptiveColorProp<markers::FromSystemColorMarker> for SystemColor {
    #[inline]
    fn into_adaptive_color_prop(self) -> Prop<AdaptiveColor> {
        Prop::Static(AdaptiveColor::system(self))
    }
}

impl IntoAdaptiveColorProp<markers::FromColorRgbaMarker> for ColorRgba {
    #[inline]
    fn into_adaptive_color_prop(self) -> Prop<AdaptiveColor> {
        Prop::Static(AdaptiveColor::fixed(self))
    }
}

#[inline]
fn clear_adaptive_channel(tx: &mut Transaction<'_>, node: NodeId, channel: AdaptiveChannel) {
    if !tx.store().has::<AdaptivePaint>(node) {
        return;
    }
    match channel {
        AdaptiveChannel::Bg => {
            tx.edit::<AdaptivePaint>(node)
                .bg_system(SystemColor::None)
                .bg_tone(SemanticTone::Default)
                .dark_bg(None);
        }
        AdaptiveChannel::Fg => {
            tx.edit::<AdaptivePaint>(node)
                .fg_system(SystemColor::None)
                .fg_tone(SemanticTone::Default)
                .dark_fg(None);
        }
        AdaptiveChannel::Border => {
            tx.edit::<AdaptivePaint>(node)
                .border_system(SystemColor::None)
                .dark_border(None);
        }
    }
    crate::detach_if_empty(tx, node);
}

#[inline]
fn write_adaptive_channel(
    tx: &mut Transaction<'_>,
    node: NodeId,
    channel: AdaptiveChannel,
    color: AdaptiveColor,
) {
    let (light, adaptive) = color.split();
    let light_rgba = Rgba::from(light);
    match channel {
        AdaptiveChannel::Bg => {
            tx.edit::<Visual>(node).background(light_rgba);
            match adaptive {
                Some((sys, tone, dark)) => {
                    tx.edit::<AdaptivePaint>(node)
                        .bg_system(sys)
                        .bg_tone(tone)
                        .dark_bg(dark.map(Rgba::from));
                }
                None => clear_adaptive_channel(tx, node, channel),
            }
        }
        AdaptiveChannel::Fg => {
            tx.edit::<Typography>(node).color(light_rgba);
            match adaptive {
                Some((sys, tone, dark)) => {
                    tx.edit::<AdaptivePaint>(node)
                        .fg_system(sys)
                        .fg_tone(tone)
                        .dark_fg(dark.map(Rgba::from));
                }
                None => clear_adaptive_channel(tx, node, channel),
            }
        }
        AdaptiveChannel::Border => {
            tx.edit::<Visual>(node).border_color(light_rgba);
            match adaptive {
                Some((sys, _tone, dark)) => {
                    tx.edit::<AdaptivePaint>(node)
                        .border_system(sys)
                        .dark_border(dark.map(Rgba::from));
                }
                None => clear_adaptive_channel(tx, node, channel),
            }
        }
    }
}

/// Direct [`Modifier`] writing one adaptive color channel onto `Visual` / `Typography` +
/// sparse `AdaptivePaint` and marking `STYLE_COLOR_*` override protection on `MountCx`.
pub struct AdaptivePaintModifier {
    channel: AdaptiveChannel,
    color: Prop<AdaptiveColor>,
}

impl AdaptivePaintModifier {
    /// Creates a modifier binding `color` to `channel`.
    #[inline]
    pub fn new<M>(channel: AdaptiveChannel, color: impl IntoAdaptiveColorProp<M>) -> Self {
        Self {
            channel,
            color: color.into_adaptive_color_prop(),
        }
    }
}

impl Modifier for AdaptivePaintModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        cx.mark_style_override_color_channels(node, self.channel.style_color_bit());
        let channel = self.channel;
        cx.on_node_cleanup(node, move |tx, n| {
            clear_adaptive_channel(tx, n, channel);
        });
        match self.color {
            Prop::Static(c) => write_adaptive_channel(&mut cx.tx, node, channel, c),
            reactive => {
                table_effect(reactive, move |tx, n, c| {
                    write_adaptive_channel(tx, n, channel, *c);
                })
                .apply(cx, node);
            }
        }
    }
}

/// Creates a standalone background adaptive color [`Modifier`].
#[inline]
pub fn adaptive_bg<M>(color: impl IntoAdaptiveColorProp<M>) -> AdaptivePaintModifier {
    AdaptivePaintModifier::new(AdaptiveChannel::Bg, color)
}

/// Creates a standalone foreground text adaptive color [`Modifier`].
#[inline]
pub fn adaptive_color<M>(color: impl IntoAdaptiveColorProp<M>) -> AdaptivePaintModifier {
    AdaptivePaintModifier::new(AdaptiveChannel::Fg, color)
}

/// Creates a standalone border adaptive color [`Modifier`].
#[inline]
pub fn adaptive_border_color<M>(color: impl IntoAdaptiveColorProp<M>) -> AdaptivePaintModifier {
    AdaptivePaintModifier::new(AdaptiveChannel::Border, color)
}

/// Fluent standalone adaptive paint modifiers for `nativeview_view` nodes (`Node`, `LeafNode`,
/// `TextView`).
pub trait AdaptiveNodeExt: Sized {
    /// Sets an adaptive background color and marks `STYLE_COLOR_BG` overridden.
    fn bg_adaptive<M>(self, color: impl IntoAdaptiveColorProp<M>) -> Self;

    /// Sets an adaptive foreground text color and marks `STYLE_COLOR_TEXT` overridden.
    fn color_adaptive<M>(self, color: impl IntoAdaptiveColorProp<M>) -> Self;

    /// Sets an adaptive border color and marks `STYLE_COLOR_BORDER` overridden.
    fn border_color_adaptive<M>(self, color: impl IntoAdaptiveColorProp<M>) -> Self;
}

macro_rules! impl_adaptive_node_ext {
    ($Ty:ty) => {
        impl AdaptiveNodeExt for $Ty {
            #[inline]
            fn bg_adaptive<M>(self, color: impl IntoAdaptiveColorProp<M>) -> Self {
                self.mark_style_override_color_channels(STYLE_COLOR_BG)
                    .with(adaptive_bg(color))
            }

            #[inline]
            fn color_adaptive<M>(self, color: impl IntoAdaptiveColorProp<M>) -> Self {
                self.mark_style_override_color_channels(STYLE_COLOR_TEXT)
                    .with(adaptive_color(color))
            }

            #[inline]
            fn border_color_adaptive<M>(self, color: impl IntoAdaptiveColorProp<M>) -> Self {
                self.mark_style_override_color_channels(STYLE_COLOR_BORDER)
                    .with(adaptive_border_color(color))
            }
        }
    };
}

impl_adaptive_node_ext!(Node);
impl_adaptive_node_ext!(LeafNode);
impl_adaptive_node_ext!(TextView);
