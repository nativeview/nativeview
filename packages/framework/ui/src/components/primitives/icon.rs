//! Zero-cost themed vector icon primitive ([`Icon`]) built directly on `nv.svg` (`SvgValue`) and
//! `nativeview-icons` (`IconDef`, `StaticIconPack`, `IconRegistry`).
//!
//! - Static compile-time icons (`IconSource::Def(icon!("lucide:search"))`) borrow `&'static [u32]`
//!   flat words directly with zero runtime parsing, zero hashing, and zero heap allocation.
//! - Dynamic icons (`IconSource::Named("lucide:search".into())`) resolve through a scoped
//!   [`provide_icon_registry`] context or [`IconRegistry::global()`].
//! - Decorative by default (`aria-hidden` when `label` is unset); becomes `AriaRole::Image` with
//!   an accessible label whenever `label` is provided.
//! - Untinted icons inherit `Typography::color` via `currentColor` across theme polarity switches
//!   without rewriting SVG markup.

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::ColorRgba;
pub use nativeview_icons::{
    IconDef, IconFlags, IconPack, IconRegistry, OwnedIconPack, ResolvedIcon, StaticIconPack,
};
use nativeview_reactive::{provide_context, try_use_context};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_svg::{SvgPicture, SvgValue};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    component, table_fn, table_value, AnyModifier, AriaProps, LeafNode, ModifierList, OptProp,
    OptTextProp, Prop, View,
};

use crate::theme::{use_theme, Theme};

/// Semantic size scale for [`Icon`] (automatically scaled with Dynamic Type via
/// `Theme::scaled_control_px`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum IconSize {
    /// 12px base.
    Xs,
    /// 16px base (inline text / compact controls).
    Sm,
    /// 20px base (default UI icon size).
    #[default]
    Md,
    /// 24px base (toolbar / header / primary actions).
    Lg,
    /// 32px base (empty states / prominent callouts).
    Xl,
    /// Explicit base pixel dimension.
    Px(f32),
}

impl IconSize {
    /// Base logical pixel dimension before Dynamic Type scaling.
    #[inline]
    pub const fn base_px(self) -> f32 {
        match self {
            Self::Xs => 12.0,
            Self::Sm => 16.0,
            Self::Md => 20.0,
            Self::Lg => 24.0,
            Self::Xl => 32.0,
            Self::Px(px) => px,
        }
    }

    #[inline]
    fn resolved_px(self, theme: &Theme) -> f32 {
        let base = self.base_px();
        if base.is_finite() && base > 0.0 {
            theme.scaled_control_px(base)
        } else {
            theme.scaled_control_px(20.0)
        }
    }
}

/// Source of an [`Icon`]'s vector geometry.
#[derive(Debug, Clone, PartialEq)]
pub enum IconSource {
    /// Compile-time baked [`IconDef`] (`Copy`, zero decode, zero allocation).
    Def(IconDef),
    /// Direct [`SvgPicture`] with an explicit RTL mirroring default.
    Picture {
        /// Decoded vector picture geometry.
        picture: SvgPicture,
        /// When `true`, mirrors the glyph horizontally in RTL layouts.
        mirror_rtl: bool,
    },
    /// Dynamic Iconify identifier (`"<prefix>:<name>"`) resolved via the scoped or global
    /// [`IconRegistry`].
    Named(Cow<'static, str>),
}

impl Default for IconSource {
    fn default() -> Self {
        Self::Named(Cow::Borrowed(""))
    }
}

impl IconSource {
    /// Builds an [`IconSource::Picture`] from one or more SVG `d="..."` stroked paths using
    /// `currentColor` paint, inheriting typography color or an explicit [`Icon`] `tint`.
    ///
    /// Uses `nativeview-svg`'s zero-XML path parser directly so it works identically on every
    /// native and Web target without requiring runtime XML parsing.
    #[must_use]
    pub fn from_stroked_paths(
        width: f32,
        height: f32,
        stroke_width: f32,
        paths: &[&str],
    ) -> Self {
        Self::Picture {
            picture: SvgPicture::from_stroked_paths(width, height, stroke_width, paths),
            mirror_rtl: false,
        }
    }

    /// Builds a multicolor [`IconSource::Picture`] from `(svg_path_d, fill_color)` layers in a
    /// `0 0 width height` viewBox, returning `None` if dimensions are invalid, `paths` is empty,
    /// or any path string fails parsing.
    ///
    /// Explicit fill colors are preserved intact when rendered by [`Icon`] (fixed paints never
    /// inherit `tint`), enabling crisp multicolor illustrations without runtime XML parsing.
    #[must_use]
    pub fn from_filled_paths(
        width: f32,
        height: f32,
        paths: &[(&str, ColorRgba)],
    ) -> Option<Self> {
        if !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
            || paths.is_empty()
        {
            return None;
        }
        let mut shapes = Vec::with_capacity(paths.len());
        for &(d, color) in paths {
            let cmds = nativeview_svg::parse_svg_path_data(d);
            if cmds.is_empty() {
                return None;
            }
            shapes.push(nativeview_svg::VectorShape::filled(
                cmds,
                nativeview_svg::Paint::Color(color),
            ));
        }
        Some(Self::Picture {
            picture: SvgPicture::new((0.0, 0.0, width, height), shapes),
            mirror_rtl: false,
        })
    }
}

impl From<IconDef> for IconSource {
    #[inline]
    fn from(def: IconDef) -> Self {
        Self::Def(def)
    }
}

impl From<ResolvedIcon> for IconSource {
    #[inline]
    fn from(resolved: ResolvedIcon) -> Self {
        Self::Picture {
            mirror_rtl: resolved.mirror_rtl(),
            picture: resolved.picture,
        }
    }
}

impl From<SvgPicture> for IconSource {
    #[inline]
    fn from(picture: SvgPicture) -> Self {
        Self::Picture {
            picture,
            mirror_rtl: false,
        }
    }
}

impl From<&'static str> for IconSource {
    #[inline]
    fn from(id: &'static str) -> Self {
        Self::Named(Cow::Borrowed(id))
    }
}

impl From<String> for IconSource {
    #[inline]
    fn from(id: String) -> Self {
        Self::Named(Cow::Owned(id))
    }
}

/// Provides a scoped [`IconRegistry`] into the current reactive scope for [`IconSource::Named`].
#[inline]
pub fn provide_icon_registry(registry: Arc<IconRegistry>) {
    provide_context(registry);
}

/// Zero-wrapper [`AnyModifier`] attaching a static [`IconDef`] directly onto any `nv.svg` node.
#[inline]
pub fn icon_modifier(def: IconDef, tint: Option<ColorRgba>) -> AnyModifier {
    let row = SvgValue {
        picture: Some(def.to_picture()),
        tint: tint.map(Rgba::from),
        mirror_directional: def.mirror_rtl(),
    };
    AnyModifier::new(table_fn(move |tx, node| {
        row.write(tx, node);
    }))
}

fn resolve_source(
    source: &IconSource,
    scoped: Option<&Arc<IconRegistry>>,
) -> (Option<SvgPicture>, bool) {
    match source {
        IconSource::Def(def) => (Some(def.to_picture()), def.mirror_rtl()),
        IconSource::Picture {
            picture,
            mirror_rtl,
        } => (Some(picture.clone()), *mirror_rtl),
        IconSource::Named(id) => {
            if id.is_empty() {
                return (None, false);
            }
            let resolved = scoped
                .and_then(|reg| reg.resolve(id))
                .or_else(|| IconRegistry::global().resolve(id));
            match resolved {
                Some(r) => {
                    let mirror = r.mirror_rtl();
                    (Some(r.picture), mirror)
                }
                None => (None, false),
            }
        }
    }
}

/// Zero-cost cross-platform vector icon (`nv.svg`) backed by static [`IconDef`]s or binary
/// `.nvpack` collections.
///
/// Renders with zero extra wrapper nodes directly onto a single [`LeafNode`]. Decorative by
/// default (`aria-hidden` when `label` is `None`); sets `role="img"` + accessible label when
/// `label` is provided.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Icon(
    icon: Prop<IconSource>,
    #[prop(default)] size: Prop<IconSize>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default)] mirror_rtl: OptProp<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let scoped_registry = try_use_context::<Arc<IconRegistry>>();
    let icon_copy = icon.into_copy();
    let size_copy = size.into_copy();
    let tint_copy = tint.into_copy();
    let mirror_copy = mirror_rtl.into_copy();
    let label_copy = label.into_copy();
    let nv_style = nv_style.into_copy();

    let row_prop = Prop::Derived(Box::new(move || {
        let src = icon_copy.get();
        let (picture, default_mirror) = resolve_source(&src, scoped_registry.as_ref());
        SvgValue {
            picture,
            tint: tint_copy.get().map(Rgba::from),
            mirror_directional: mirror_copy.get().unwrap_or(default_mirror),
        }
    }));

    let label_for_hidden = label_copy;
    let aria = AriaProps::new()
        .role(AriaRole::Image)
        .hidden(Prop::Derived(Box::new(move || label_for_hidden.get().is_none())))
        .label(OptTextProp::Derived(Box::new(move || label_copy.get())));

    LeafNode::new()
        .test_id(test_id)
        .aria(aria)
        .with(table_value::<SvgValue, _>(row_prop))
        .style(move || {
            let theme = use_theme();
            let dim = size_copy.get().resolved_px(&theme);
            TypedStyle::new()
                .width_px(dim)
                .height_px(dim)
                .flex_shrink(0.0)
                .merge_opt(nv_style.get().as_ref())
        })
        .with(with)
}

/// Decorative [`Icon`] of `picture` at `px` (Dynamic-Type scaled), painted in a color derived
/// reactively from the active [`Theme`] so it follows theme polarity switches.
pub fn themed_icon(
    picture: impl Into<IconSource>,
    px: f32,
    color: impl Fn(&Theme) -> ColorRgba + 'static,
) -> impl View {
    Icon::new(picture.into())
        .size(IconSize::Px(px))
        .nv_style(move || Some(TypedStyle::new().color(color(&use_theme()))))
}
