//! [`Avatar`]: a person as a picture or as the initials of their name (with optional inset image
//! ring and concentric solid/dashed outer story rings), and [`AvatarGroup`]: overlapping people
//! separated by true transparent crescent cutouts (`MaskImage::cutout_one`).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_store::Rgba;
use nativeview_style::{BorderStyle, DashPattern, TypedStyle};
use nativeview_tables::tables::{AriaRole, BoxShadow, Overflow, PointerEvents};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp, View,
    component,
};

pub mod group;

pub use self::group::{AvatarGroup, AvatarItem, AvatarPictureFn, overlap_cutout_shape};
use crate::components::roles::accent_indicator;
use crate::theme::{Theme, use_theme};

/// Optional concentric outer ring around an [`Avatar`] (active story ring, dashed invite ring,
/// or custom presence ring).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum AvatarRing {
    /// No outer ring (single-node avatar circle).
    #[default]
    None,
    /// Solid ring painted in `accent_indicator(theme)`.
    Accent {
        /// Transparent gap between the inner avatar and the ring stroke in logical pixels.
        gap: f32,
        /// Ring stroke thickness in logical pixels.
        width: f32,
    },
    /// Evenly distributed rounded-dash ring (`BorderStyle::Dashed` + `DashPattern::rounded_even`).
    Dashed {
        /// Transparent gap between the inner avatar and the dashed stroke in logical pixels.
        gap: f32,
        /// Dashed stroke thickness in logical pixels.
        width: f32,
        /// Dash segment length in logical pixels.
        dash: f32,
        /// Gap length between dashes in logical pixels.
        off: f32,
    },
    /// Solid outer ring painted in an explicit color.
    Custom {
        /// Ring stroke color.
        color: ColorRgba,
        /// Transparent gap between the inner avatar and the ring stroke in logical pixels.
        gap: f32,
        /// Ring stroke thickness in logical pixels.
        width: f32,
    },
}

impl AvatarRing {
    /// Standard solid accent story ring (`gap: 2.5px`, `width: 2.25px`).
    #[inline]
    #[must_use]
    pub const fn accent() -> Self {
        Self::Accent {
            gap: 2.5,
            width: 2.25,
        }
    }

    /// Standard rounded-dash ring (`gap: 2.5px`, `width: 1.75px`, `dash: 6.0px`, `off: 5.5px`).
    #[inline]
    #[must_use]
    pub const fn dashed() -> Self {
        Self::Dashed {
            gap: 2.5,
            width: 1.75,
            dash: 6.0,
            off: 5.5,
        }
    }

    /// Solid custom-color outer ring.
    #[inline]
    #[must_use]
    pub const fn custom(color: ColorRgba, gap: f32, width: f32) -> Self {
        Self::Custom { color, gap, width }
    }

    /// Total outer diameter of an avatar of `inner_size` wrapped in this ring.
    #[inline]
    #[must_use]
    pub const fn outer_size(self, inner_size: f32) -> f32 {
        match self {
            Self::None => inner_size,
            Self::Accent { gap, width }
            | Self::Dashed { gap, width, .. }
            | Self::Custom { gap, width, .. } => {
                let g = if gap.is_finite() && gap > 0.0 {
                    gap
                } else {
                    0.0
                };
                let w = if width.is_finite() && width > 0.0 {
                    width
                } else {
                    0.0
                };
                inner_size + 2.0 * (g + w)
            }
        }
    }

    fn wrapper_style(self, inner_size: f32, theme: &Theme) -> TypedStyle {
        let outer = self.outer_size(inner_size);
        let base = TypedStyle::row()
            .align_items(FlexAlign::Center)
            .justify_content(FlexJustify::Center)
            .position_relative()
            .flex_shrink(0.0)
            .width_px(outer)
            .min_height_px(outer)
            .radius(outer * 0.5)
            .overflow(Overflow::Visible);
        match self {
            Self::None => base,
            Self::Accent { gap, width } => base
                .padding(gap.max(0.0))
                .border(width.max(0.0), accent_indicator(theme)),
            Self::Dashed {
                gap,
                width,
                dash,
                off,
            } => base
                .padding(gap.max(0.0))
                .border(width.max(0.0), theme.border.strong)
                .border_style(BorderStyle::Dashed)
                .border_dash(DashPattern::rounded_even(dash.max(1.0), off.max(1.0))),
            Self::Custom { color, gap, width } => {
                base.padding(gap.max(0.0)).border(width.max(0.0), color)
            }
        }
    }
}

/// The first letters of the first and the last word of `name`, in upper case.
///
/// Words that begin with no letter or digit do not count, such as a remark in brackets. Scripts
/// without upper case give one letter: two of them side by side are no initials there, and Arabic
/// ones would join.
#[must_use]
pub fn initials(name: &str) -> String {
    let mut letters = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .filter(|c| c.is_alphanumeric());
    let Some(first) = letters.next() else {
        return String::new();
    };
    let mut out = upper(first).to_string();
    if first.is_uppercase() || first.is_lowercase() {
        out.extend(letters.next_back().map(upper));
    }
    out
}

/// `ß` and its like have an upper case of two letters, which is no initial.
fn upper(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

#[doc(hidden)]
pub fn circle(size: f32) -> TypedStyle {
    TypedStyle::row()
        .align(FlexAlign::Center)
        .justify_content(FlexJustify::Center)
        .position_relative()
        .flex_shrink(0.0)
        .width_px(size)
        .min_height_px(size)
        .radius(size / 2.0)
        .overflow_clip()
}

#[doc(hidden)]
pub fn lettering(size: f32) -> TypedStyle {
    TypedStyle::new()
        .font_size(size * 0.4)
        .line_height_ratio(1.0)
        .font_weight(600)
}

/// A person in a circle: the initials of `name`, and `picture` over them.
///
/// The initials stand there from the first frame and stay when the picture does not load, so
/// nothing flickers and nothing is missing. Give the picture an empty `alt`: the avatar itself says
/// the name. Where the name stands beside it anyway, set `decorative`, or it is read out twice.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Avatar(
    name: TextProp,
    /// Diameter of the avatar circle in logical pixels.
    #[prop(default = 32.0)]
    size: Prop<f32>,
    /// Fills the circle, for example an `Image` or vector portrait.
    #[prop(optional, strip_option)]
    picture: Option<AnyView>,
    /// Subtle translucent inset perimeter ring over `picture` (defaults to `true` when a picture
    /// is provided so light edges never dissolve into light backgrounds).
    #[prop(default = true)]
    inset_ring: Prop<bool>,
    /// Optional concentric outer ring (`Accent`, `Dashed`, or `Custom`).
    #[prop(default)]
    ring: Prop<AvatarRing>,
    /// Optional explicit backdrop color overriding `theme.status.accent.solid`.
    #[prop(default)]
    bg: OptProp<ColorRgba>,
    #[prop(default = false)] decorative: Prop<bool>,
    /// Said instead of the name.
    #[prop(default)]
    accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let needs_ring_wrapper = ring.is_reactive() || !matches!(ring.get(), AvatarRing::None);
    let (name, size) = (name.into_copy(), size.into_copy());
    let (inset_ring, ring, bg) = (inset_ring.into_copy(), ring.into_copy(), bg.into_copy());
    let (decorative, label, nv_style) = (
        decorative.into_copy(),
        accessibility_label.into_copy(),
        nv_style.into_copy(),
    );

    let role = OptProp::Derived(Box::new(move || {
        (!decorative.get()).then_some(AriaRole::Image)
    }));
    let label = OptTextProp::Derived(Box::new(move || {
        (!decorative.get()).then(|| label.get().unwrap_or_else(|| name.get()))
    }));
    let aria = AriaProps::new()
        .role(role)
        .label(label)
        .hidden(move || decorative.get());

    let mut inner = Node::new()
        .style(move || {
            let theme = use_theme();
            let (fill, fg) = match bg.get() {
                Some(custom) => (
                    custom,
                    nativeview_style::best_foreground(custom, ColorRgba::WHITE, ColorRgba::BLACK),
                ),
                None => {
                    let fill = theme.status.accent.solid;
                    (fill, theme.status.accent.on_solid)
                }
            };
            let st = circle(size.get()).bg(fill).color(fg);
            if !needs_ring_wrapper {
                st.merge_opt(nv_style.get().as_ref())
            } else {
                st
            }
        })
        .child(
            Text(move || initials(&name.get()))
                .aria(AriaProps::new().hidden(true))
                .style(move || lettering(size.get())),
        );

    if let Some(picture) = picture {
        let abs_full = TypedStyle::row()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_left_px(0.0)
            .width_pct(100.0)
            .height_pct(100.0);
        inner = inner
            .child(
                Node::new()
                    .aria(AriaProps::new().hidden(true))
                    .style(abs_full.clone())
                    .child(picture),
            )
            .child(
                Node::new()
                    .aria(AriaProps::new().hidden(true))
                    .data_slot("avatar-inset-ring")
                    .style(move || {
                        let rim = if use_theme().is_dark() {
                            Rgba::new(255, 255, 255, 34)
                        } else {
                            Rgba::new(0, 0, 0, 24)
                        };
                        let mut st = abs_full
                            .clone()
                            .radius(size.get() * 0.5)
                            .pointer_events(PointerEvents::None);
                        if inset_ring.get() {
                            st = st.box_shadows([BoxShadow::new(0.0, 0.0, 0.0, rim)
                                .spread(1.0)
                                .inset()]);
                        }
                        st
                    }),
            );
    }

    if !needs_ring_wrapper {
        return inner
            .test_id(test_id)
            .data_slot("avatar")
            .with(with)
            .aria(aria);
    }

    Node::new()
        .test_id(test_id)
        .data_slot("avatar")
        .with(with)
        .aria(aria)
        .style(move || {
            ring.get()
                .wrapper_style(size.get(), &use_theme())
                .merge_opt(nv_style.get().as_ref())
        })
        .child(inner)
}

#[cfg(test)]
mod tests;
