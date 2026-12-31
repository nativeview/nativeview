//! Dominant-color [`MediaHeader`] primitive (`#[cfg(feature = "image")]`) backed by
//! [`nativeview_image::extract_cover_wash_palette`] / [`CoverWashPalette`]: paints a WCAG AA
//! (`>= 4.5:1`) contrast-safe gradient wash behind adjacent artwork, title, and chrome with
//! reactive light/dark polarity, forced-colors / high-contrast opaque fallback, RTL gradient
//! mirroring, `plus-lighter` / `multiply` chromatic muted metadata text, and automatic extraction
//! from inline `ImageSrc::EncodedBytes` artwork with neutral fallback.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify};
use nativeview_image::{ALPHA_THRESHOLD, decode_encoded_bytes_scaled, sniff_image_mime};
pub use nativeview_image::{
    CoverWashPalette, DEFAULT_NEUTRAL_DOMINANT, PixelFormat, PolarityWash, cover_wash_from_color,
    extract_cover_wash_from_image, extract_cover_wash_palette,
};
use nativeview_interop::traits::{HighContrast, SizeClass, use_trait};
use nativeview_reactive::{LocalSignal, Memo, create_effect, untrack};
use nativeview_style::{StyleSpec, TypedStyle, tw};
use nativeview_tables::LayoutDirection;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{AriaRole, BlendMode, OverflowWrap, PointerEvents, TextAlign};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp,
    View, component,
};

use crate::components::primitives::{Image, ImageFit, ImageSrc};
use crate::parts::use_reading_direction;
use crate::surface::{SurfaceStyleExt, TypedTextStyle};
use crate::theme::{Theme, use_theme};

/// Streaming-downscale edge cap when [`MediaWashSource::Auto`] decodes inline
/// `ImageSrc::EncodedBytes` cover art (matches `nativeview_image`'s ~128×128 histogram grid so
/// large encoded covers stay fast and memory-bounded).
const AUTO_EXTRACT_MAX_EDGE: u32 = 128;

/// Input source used by [`MediaHeader`] to derive its WCAG AA contrast-safe [`CoverWashPalette`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MediaWashSource {
    /// Automatically extracts a dominant-color wash from inline `artwork_src` bytes
    /// (`ImageSrc::EncodedBytes`) via `nativeview-image`, falling back to
    /// [`DEFAULT_NEUTRAL_DOMINANT`] when artwork is absent, a remote URL, or fails to decode.
    #[default]
    Auto,
    /// Pre-computed [`CoverWashPalette`] (zero extraction cost at render time).
    Palette(CoverWashPalette),
    /// Known dominant sRGB color synthesized into contrast-safe light & dark washes.
    Dominant(ColorRgba),
    /// Shared raw pixel buffer extracted directly via [`extract_cover_wash_palette`] with O(1)
    /// clone cost and zero heap allocations.
    Pixels {
        /// Shared tightly packed or strided 4-byte-per-pixel image bytes.
        pixels: Arc<[u8]>,
        /// Image width in pixels.
        width: u32,
        /// Image height in pixels.
        height: u32,
        /// Row stride in bytes (`>= width * 4`).
        stride_bytes: usize,
        /// Channel layout (`Rgba8`, `Bgra8`, or premultiplied variants).
        format: PixelFormat,
    },
    /// Explicit neutral WCAG AA fallback wash (never decodes `artwork_src`).
    Fallback,
}

impl MediaWashSource {
    /// Constructs a shared [`Self::Pixels`] source from any buffer convertible to `Arc<[u8]>`
    /// (`Arc<[u8]>`, `Vec<u8>`, `Box<[u8]>`, or `&[u8]`).
    #[must_use]
    pub fn from_pixels(
        pixels: impl Into<Arc<[u8]>>,
        width: u32,
        height: u32,
        stride_bytes: usize,
        format: PixelFormat,
    ) -> Self {
        Self::Pixels {
            pixels: pixels.into(),
            width,
            height,
            stride_bytes,
            format,
        }
    }

    /// Resolves this source into a WCAG AA contrast-safe [`CoverWashPalette`] with **zero heap
    /// allocations** (returns the neutral fallback wash for [`Self::Auto`] and [`Self::Fallback`]).
    #[must_use]
    pub fn resolve_palette(&self) -> CoverWashPalette {
        match self {
            Self::Palette(p) => *p,
            Self::Dominant(c) => {
                if c.a < ALPHA_THRESHOLD {
                    cover_wash_from_color(DEFAULT_NEUTRAL_DOMINANT, true)
                } else {
                    cover_wash_from_color(*c, false)
                }
            }
            Self::Pixels {
                pixels,
                width,
                height,
                stride_bytes,
                format,
            } => extract_cover_wash_palette(pixels, *width, *height, *stride_bytes, *format),
            Self::Auto | Self::Fallback => cover_wash_from_color(DEFAULT_NEUTRAL_DOMINANT, true),
        }
    }

    /// Resolves this source and reports whether inline `ImageSrc::EncodedBytes` decoding failed
    /// under [`Self::Auto`], avoiding a second decode pass when validating artwork mountability.
    #[must_use]
    fn resolve_palette_with_status(
        &self,
        artwork_src: Option<&ImageSrc>,
    ) -> (CoverWashPalette, bool) {
        match self {
            Self::Auto => match artwork_src {
                Some(ImageSrc::EncodedBytes(bytes)) if !bytes.is_empty() => {
                    match decode_encoded_bytes_scaled(bytes, Some(AUTO_EXTRACT_MAX_EDGE)) {
                        Ok(decoded) => (extract_cover_wash_from_image(&decoded), false),
                        Err(_) => (cover_wash_from_color(DEFAULT_NEUTRAL_DOMINANT, true), true),
                    }
                }
                _ => (cover_wash_from_color(DEFAULT_NEUTRAL_DOMINANT, true), false),
            },
            _ => (self.resolve_palette(), false),
        }
    }

    /// Resolves this source into a WCAG AA contrast-safe [`CoverWashPalette`], decoding inline
    /// `ImageSrc::EncodedBytes` artwork automatically when `self` is [`Self::Auto`].
    #[must_use]
    pub fn resolve_palette_with_artwork(
        &self,
        artwork_src: Option<&ImageSrc>,
    ) -> CoverWashPalette {
        self.resolve_palette_with_status(artwork_src).0
    }
}

/// Resolved paint tokens for [`MediaHeader`] honoring theme polarity, forced colors, and high
/// contrast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaHeaderWashColors {
    /// Leading gradient stop (or opaque surface under forced-colors/high-contrast).
    pub wash_start: ColorRgba,
    /// Trailing gradient stop smoothly settling into the surface.
    pub wash_end: ColorRgba,
    /// Translucent scrim used for the artwork placeholder backdrop (and optional cover-bleed
    /// overlays composed by callers).
    pub scrim: ColorRgba,
    /// WCAG AA (`>= 4.5:1`) foreground title ink.
    pub foreground: ColorRgba,
    /// Secondary muted ink (paired with [`Self::muted_blend`]).
    pub muted_foreground: ColorRgba,
    /// Blend mode applied to secondary metadata labels (`PlusLighter` / `Multiply` on chromatic
    /// wash, `Normal` under forced-colors or high-contrast).
    pub muted_blend: BlendMode,
    /// Border stroke color framing the header surface.
    pub border: ColorRgba,
    /// `true` when opaque high-contrast / forced-colors fallback is active.
    pub opaque_fallback: bool,
}

/// Resolves contrast-safe [`MediaHeaderWashColors`] for `(palette, theme, forced_colors)` with
/// **zero heap allocations**.
#[must_use]
pub fn resolve_media_header_wash(
    palette: CoverWashPalette,
    theme: &Theme,
    forced_colors: bool,
) -> MediaHeaderWashColors {
    if forced_colors || theme.is_high_contrast() {
        return MediaHeaderWashColors {
            wash_start: theme.surface.raised,
            wash_end: theme.surface.base,
            scrim: theme.surface.raised,
            foreground: theme.text.primary,
            muted_foreground: theme.text.secondary,
            muted_blend: BlendMode::Normal,
            border: theme.border.strong,
            opaque_fallback: true,
        };
    }
    let pw = palette.for_polarity(theme.is_dark());
    let muted_fg = if theme.is_dark() {
        pw.suggested_foreground.with_alpha(0xB8)
    } else {
        pw.suggested_foreground.with_alpha(0xCC)
    };
    MediaHeaderWashColors {
        wash_start: pw.wash_start,
        wash_end: pw.wash_end,
        scrim: pw.scrim,
        foreground: pw.suggested_foreground,
        muted_foreground: muted_fg,
        muted_blend: theme.chromatic_muted_text_blend(false),
        border: theme.border.subtle,
        opaque_fallback: false,
    }
}

/// Resolves the CSS linear-gradient angle in degrees for [`MediaHeader`], normalizing finite
/// values into `[0.0, 360.0)` (sanitizing non-finite values to `135.0` and `-0.0` to `0.0`) and
/// mirroring across the vertical axis in RTL (`(360.0 - angle).rem_euclid(360.0)`) so `wash_start`
/// anchors behind the leading artwork edge in both LTR and RTL.
#[must_use]
#[inline]
pub fn resolve_media_header_gradient_angle(angle_deg: f32, is_rtl: bool) -> f32 {
    let angle = if angle_deg.is_finite() {
        angle_deg.rem_euclid(360.0)
    } else {
        135.0
    };
    let resolved = if is_rtl {
        (360.0 - angle).rem_euclid(360.0)
    } else {
        angle
    };
    if resolved == 0.0 || resolved >= 360.0 {
        0.0
    } else {
        resolved
    }
}

/// Dominant-color media hero header painting a WCAG AA (`>= 4.5:1`) contrast-safe gradient wash
/// behind adjacent artwork, title, metadata, and optional action chrome.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn MediaHeader(
    /// Primary title rendered in WCAG AA `suggested_foreground`.
    title: TextProp,
    /// Optional secondary subtitle rendered in chromatic muted ink.
    #[prop(default)]
    subtitle: OptTextProp,
    /// Optional leading eyebrow label (e.g. `"ALBUM"`, `"PLAYLIST"`).
    #[prop(default)]
    eyebrow: OptTextProp,
    /// Optional artwork image source; renders a neutral artwork placeholder when absent.
    #[prop(default)]
    artwork_src: OptProp<ImageSrc>,
    /// Accessible alternative text for the artwork image.
    #[prop(default = "Artwork")]
    artwork_alt: TextProp,
    /// Square artwork dimension in logical pixels (default `96.0`, scaled smoothly with Dynamic Type).
    #[prop(default = 96.0)]
    artwork_size: Prop<f32>,
    /// Dominant-color extraction input (`Auto`, `Palette`, `Dominant`, `Pixels`, or `Fallback`).
    #[prop(default)]
    wash_source: Prop<MediaWashSource>,
    /// Gradient angle in degrees in LTR (default `135.0`; mirrored horizontally in RTL).
    #[prop(default = 135.0)]
    gradient_angle_deg: Prop<f32>,
    /// Explicit reading direction (`Ltr` / `Rtl`); defaults to ambient `Locale` direction.
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Forces opaque high-contrast surface fallback (in addition to ambient `HighContrast` trait).
    #[prop(default = false)]
    forced_colors: Prop<bool>,
    /// Optional trailing/footer actions slot (e.g. Play / Follow buttons).
    #[prop(optional, strip_option)]
    actions: Option<AnyView>,
    /// Optional additional metadata children below subtitle.
    #[prop(optional, strip_option)]
    children: Option<AnyView>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let title_copy = title.into_copy();
    let subtitle_copy = subtitle.into_copy();
    let eyebrow_copy = eyebrow.into_copy();
    let artwork_src_copy = artwork_src.into_copy();
    let artwork_alt_copy = artwork_alt.into_copy();
    let artwork_size_copy = artwork_size.into_copy();
    let wash_source_copy = wash_source.into_copy();
    let angle_copy = gradient_angle_deg.into_copy();
    let direction_copy = direction.into_copy();
    let forced_colors_copy = forced_colors.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let artwork_src_memo = Memo::new(move || artwork_src_copy.get());
    let palette_status_memo = Memo::new(move || {
        wash_source_copy.with(|src| match src {
            MediaWashSource::Auto => {
                artwork_src_memo.with(|art| src.resolve_palette_with_status(art.as_ref()))
            }
            _ => (src.resolve_palette(), false),
        })
    });
    let colors_memo = Memo::new(move || {
        let theme = use_theme();
        let forced = forced_colors_copy.get() || use_trait::<HighContrast>();
        resolve_media_header_wash(palette_status_memo.get().0, &theme, forced)
    });

    let artwork_failed = LocalSignal::new(false);
    let prev_artwork_src: Rc<RefCell<Option<Option<ImageSrc>>>> = Rc::new(RefCell::new(None));
    let prev_artwork_src_fx = Rc::clone(&prev_artwork_src);
    create_effect(move || {
        let current = artwork_src_memo.get();
        let mut prev = prev_artwork_src_fx.borrow_mut();
        let changed = prev.as_ref().is_some_and(|last| last != &current);
        *prev = Some(current);
        drop(prev);
        if changed && untrack(|| artwork_failed.try_with(|v| *v).unwrap_or(false)) {
            let _ = artwork_failed.try_set(false);
        }
    });
    let has_valid_artwork = move || {
        !artwork_failed.try_with(|v| *v).unwrap_or(false)
            && !palette_status_memo.get().1
            && artwork_src_memo.with(|src| {
                src.as_ref().is_some_and(|s| match s {
                    ImageSrc::Url(u) => !u.trim().is_empty(),
                    ImageSrc::EncodedBytes(b) => !b.is_empty() && sniff_image_mime(b).is_some(),
                })
            })
    };

    // Base artwork frame renders the scrim placeholder underneath (matching `Avatar`) so loading
    // or decode failure never flashes blank, while loaded artwork uses `Image::inset_ring`
    // (disabled under high-contrast / forced-colors where `artwork_border_overlay` frames it).
    let artwork_image = Show::new(has_valid_artwork, move || {
        Image::builder()
            .src(Prop::Derived(Box::new(move || {
                artwork_src_memo
                    .get()
                    .unwrap_or_else(|| ImageSrc::Url(String::new()))
            })))
            .alt(TextProp::Derived(Box::new(move || artwork_alt_copy.get())))
            .fit(ImageFit::Cover)
            .inset_ring(Prop::Derived(Box::new(move || {
                !colors_memo.get().opaque_fallback
            })))
            .on_error(move |()| {
                let _ = artwork_failed.try_set(true);
            })
            .nv_style(OptProp::Derived(Box::new(move || {
                let theme = use_theme();
                Some(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_left_px(0.0)
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .squircle()
                        .rounded_concentric_min(theme.radius.md),
                )
            })))
            .build()
    });

    // Crisp 1px perimeter border for high-contrast / forced-colors and absent-artwork placeholder
    // states. Always mounted as a layout-neutral overlay (toggling border width 0 <-> 1) so SSR
    // appearance variants (`prefers-contrast: more`) and forced-colors toggles preserve identical
    // DOM structure with zero layout shift.
    let artwork_border_overlay = Node::new()
        .data_slot("media-header-artwork-border")
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let theme = use_theme();
            let c = colors_memo.get();
            let active = c.opaque_fallback || !has_valid_artwork();
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_left_px(0.0)
                .width_pct(100.0)
                .height_pct(100.0)
                .pointer_events(PointerEvents::None)
                .border(
                    if active { 1.0 } else { 0.0 },
                    if active {
                        c.border
                    } else {
                        ColorRgba::TRANSPARENT
                    },
                )
                .squircle()
                .rounded_concentric_min(theme.radius.md)
        });

    let artwork_view = Node::new()
        .data_slot("media-header-artwork")
        .style(move || {
            let theme = use_theme();
            let raw = artwork_size_copy.get();
            let dim = if raw.is_finite() && raw > 0.0 {
                theme.scaled_control_px(raw)
            } else {
                theme.scaled_control_px(96.0)
            };
            let c = colors_memo.get();
            TypedStyle::row()
                .position_relative()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .width_px(dim)
                .height_px(dim)
                .flex_shrink(0.0)
                .overflow_clip()
                .bg(c.scrim)
                .radius(theme.radius.md)
                .squircle()
                .rounded_concentric_min(theme.radius.md)
        })
        .child(artwork_image)
        .child(artwork_border_overlay);

    let eyebrow_view = Show::new(
        move || eyebrow_copy.get().is_some(),
        move || {
            Text(move || eyebrow_copy.get().unwrap_or(Cow::Borrowed("")))
                .data_slot("media-header-eyebrow")
                .style(move || {
                    let theme = use_theme();
                    let c = colors_memo.get();
                    TypedStyle::new()
                        .min_width_px(0.0)
                        .letter_spacing(0.8)
                        .line_height_ratio(theme.typography.caption.line_height)
                        .text_style(TypedTextStyle {
                            color: c.muted_foreground,
                            font_size: theme.typography.caption.size,
                            font_weight: 600,
                            text_align: TextAlign::Start,
                            opacity: 1.0,
                        })
                        .mix_blend_mode(c.muted_blend)
                })
        },
    );

    let subtitle_view = Show::new(
        move || subtitle_copy.get().is_some(),
        move || {
            Text(move || subtitle_copy.get().unwrap_or(Cow::Borrowed("")))
                .data_slot("media-header-subtitle")
                .style(move || {
                    let theme = use_theme();
                    let c = colors_memo.get();
                    TypedStyle::new()
                        .min_width_px(0.0)
                        .overflow_wrap(OverflowWrap::BreakWord)
                        .line_height_ratio(theme.typography.ui.line_height)
                        .text_style(TypedTextStyle {
                            color: c.muted_foreground,
                            font_size: theme.typography.ui.size,
                            font_weight: 500,
                            text_align: TextAlign::Start,
                            opacity: 1.0,
                        })
                        .mix_blend_mode(c.muted_blend)
                })
        },
    );

    let mut meta_col = Node::new()
        .data_slot("media-header-meta")
        .style(move || {
            let compact = matches!(use_trait::<SizeClass>(), SizeClass::Compact);
            let mut st = TypedStyle::col()
                .position_relative()
                .min_width_px(0.0)
                .gap(4.0);
            if !compact {
                st = st.flex_grow(1.0).flex_shrink(1.0);
            }
            st
        })
        .child(eyebrow_view)
        .child(
            Text(move || title_copy.get())
                .data_slot("media-header-title")
                .aria(AriaProps::new().role(AriaRole::Heading))
                .style(move || {
                    let theme = use_theme();
                    let c = colors_memo.get();
                    TypedStyle::new()
                        .min_width_px(0.0)
                        .overflow_wrap(OverflowWrap::BreakWord)
                        .line_height_ratio(theme.typography.title.line_height)
                        .text_style(TypedTextStyle {
                            color: c.foreground,
                            font_size: theme.typography.title.size,
                            font_weight: 700,
                            text_align: TextAlign::Start,
                            opacity: 1.0,
                        })
                }),
        )
        .child(subtitle_view);

    if let Some(extra) = children {
        meta_col = meta_col.child(extra);
    }
    if let Some(act) = actions {
        meta_col = meta_col.child(
            Node::new()
                .data_slot("media-header-actions")
                .class(tw!("flex flex-row flex-wrap items-center gap-2 pt-2"))
                .child(act),
        );
    }

    Node::new()
        .test_id(test_id)
        .data_slot("media-header")
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(OptTextProp::Derived(Box::new(move || {
                    Some(title_copy.get())
                }))),
        )
        .class(move || tw!("relative w-full min-w-0 overflow-hidden").merge(class_copy.get()))
        .style(move || {
            let theme = use_theme();
            let c = colors_memo.get();
            let compact = matches!(use_trait::<SizeClass>(), SizeClass::Compact);
            let dir = use_reading_direction(direction_copy.get());
            let angle = resolve_media_header_gradient_angle(angle_copy.get(), dir.is_rtl());
            let mut st = TypedStyle::new()
                .position_relative()
                .direction(dir)
                .flex_direction(if compact {
                    FlexDirection::Column
                } else {
                    FlexDirection::Row
                })
                .align_items(if compact {
                    FlexAlign::Stretch
                } else {
                    FlexAlign::Center
                })
                .gap(theme.spacing.lg)
                .padding(theme.spacing.lg)
                .radius(theme.radius.lg)
                .squircle()
                .border(if theme.is_high_contrast() { 2.0 } else { 1.0 }, c.border);
            if c.opaque_fallback && !theme.is_high_contrast() {
                st = st.ring(1.0, c.border).ring_inset(true);
            }
            st = if c.opaque_fallback {
                st.bg(c.wash_start)
            } else {
                st.linear_gradient(
                    angle,
                    vec![
                        GradientStop::new(0.0, c.wash_start),
                        GradientStop::new(1.0, c.wash_end),
                    ],
                )
            };
            st.merge_opt(nv_style_copy.get().as_ref())
        })
        .with(with)
        .child(artwork_view)
        .child(meta_col)
}
