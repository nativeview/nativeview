//! [`IconTile`]: continuous-squircle pastel icon container with layered inner glow, specular top
//! highlight, tinted hairline border, and polarity-adaptive monochrome [`Icon`].
//!
//! Requires the `icons` feature (matches [`crate::components::primitives::icon`]).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{AriaRole, BoxShadow};
use nativeview_view::{AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View, component};

use crate::components::primitives::icon::{Icon, IconSize, IconSource};
use crate::theme::use_theme;
pub use crate::theme::{IconTilePalette, IconTileTone};

#[inline]
const fn to_rgba(c: ColorRgba) -> Rgba {
    Rgba::new(c.r, c.g, c.b, c.a)
}

#[inline]
const fn sanitize_size(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        fallback
    }
}

/// Continuous-squircle tinted icon tile with layered inner glow, top specular highlight,
/// translucent hairline border, and polarity-aware monochrome [`Icon`].
#[component]
#[allow(clippy::too_many_arguments)]
pub fn IconTile(
    /// Vector icon geometry rendered in the tile's saturated ink tone.
    icon: Prop<IconSource>,
    /// Pastel/jewel color tone.
    #[prop(default)]
    tone: Prop<IconTileTone>,
    /// Outer square tile dimension in logical pixels.
    #[prop(default = 48.0)]
    size: Prop<f32>,
    /// Optional explicit icon glyph dimension in logical pixels (defaults to `size * 0.46`).
    #[prop(default)]
    icon_size: OptProp<f32>,
    /// Optional explicit corner radius; when `None`, uses continuous concentric squircle rounding
    /// with a proportional floor (`size * 0.29`).
    #[prop(default)]
    radius: OptProp<f32>,
    /// Accessible label; decorative (`aria-hidden`) when omitted.
    #[prop(default)]
    label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tone = tone.into_copy();
    let size = size.into_copy();
    let icon_size = icon_size.into_copy();
    let radius = radius.into_copy();
    let label = label.into_copy();
    let nv_style = nv_style.into_copy();

    let role = OptProp::Derived(Box::new(move || {
        label.get().is_some().then_some(AriaRole::Image)
    }));
    let hidden = move || label.get().is_none();

    let glyph = Icon::builder()
        .icon(icon)
        .size(move || {
            let dim = sanitize_size(size.get(), 48.0);
            let px = icon_size
                .get()
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(dim * 0.46);
            IconSize::Px(px)
        })
        .tint(move || Some(tone.get().palette(&use_theme()).ink))
        .build();

    Node::new()
        .test_id(test_id)
        .data_slot("icon-tile")
        .with(with)
        .aria(
            AriaProps::new()
                .role(role)
                .label(OptTextProp::Derived(Box::new(move || label.get())))
                .hidden(hidden),
        )
        .style(move || {
            let theme = use_theme();
            let dim = theme.scaled_control_px(sanitize_size(size.get(), 48.0));
            let pal = tone.get().palette(&theme);
            let base_r = (dim * 0.29).max(6.0);
            let mut st = TypedStyle::row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .flex_shrink(0.0)
                .width_px(dim)
                .min_height_px(dim)
                .squircle()
                .overflow_clip()
                .linear_gradient(
                    180.0,
                    vec![
                        GradientStop::new(0.0, pal.bg_top),
                        GradientStop::new(1.0, pal.bg_bottom),
                    ],
                )
                .border(1.0, pal.border)
                .box_shadows([
                    BoxShadow::new(0.0, 1.0, 1.5, to_rgba(pal.top_highlight)).inset(),
                    BoxShadow::new(0.0, 0.0, 9.0, to_rgba(pal.inner_glow))
                        .spread(1.5)
                        .inset(),
                ]);
            if let Some(explicit_r) = radius.get().filter(|v| v.is_finite() && *v >= 0.0) {
                st = st.radius(explicit_r);
            } else {
                st = st.rounded_concentric_min(base_r);
            }
            st.merge_opt(nv_style.get().as_ref())
        })
        .child(glyph)
}
