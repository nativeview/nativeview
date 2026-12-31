//! Interactive `"media-header"` demo: `MediaHeader` extracting dominant-color washes directly from
//! encoded cover art PNGs (`Midnight`, `Crimson`, `Amber`, `Mono`) plus extraction fallback across
//! Light, Dark, High Contrast, and LTR / RTL layouts with zero telemetry chrome.

use std::sync::{Arc, OnceLock};

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_image::encode_rgba_png;
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaTriState, FlexWrap};
use nativeview_ui::{
    Button, ButtonSize, ButtonVariant, ImageSrc, MediaHeader, MediaWashSource, Row, Theme,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, Node, Text, View, component, view};

use super::source::file_region;

/// Single-sources the `"media-header"` `Code` tab from `snippets/media_header.rs`.
pub fn media_header_source() -> String {
    let body = file_region("snippets/media_header.rs", "media_header");
    format!(
        "use std::sync::Arc;\n\nuse nativeview_reactive::LocalSignal;\nuse nativeview_ui::prelude::*;\nuse nativeview_view::{{AnyView, View, component, view}};\n\n{body}"
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CoverPreset {
    Midnight,
    Crimson,
    Amber,
    Mono,
    Fallback,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SurfacePreset {
    Light,
    Dark,
    ForcedColors,
    HighContrast,
}

struct ReleaseCopy {
    eyebrow_ltr: &'static str,
    title_ltr: &'static str,
    subtitle_ltr: &'static str,
    alt_ltr: &'static str,
    eyebrow_rtl: &'static str,
    title_rtl: &'static str,
    subtitle_rtl: &'static str,
    alt_rtl: &'static str,
}

impl CoverPreset {
    const fn copy(self) -> ReleaseCopy {
        match self {
            Self::Midnight => ReleaseCopy {
                eyebrow_ltr: "ALBUM",
                title_ltr: "Midnight Horizon",
                subtitle_ltr: "Nora Vance • 2026 • 11 tracks",
                alt_ltr: "Cobalt blue geometric cover art for Midnight Horizon",
                eyebrow_rtl: "ألبوم",
                title_rtl: "أفق منتصف الليل",
                subtitle_rtl: "نورا فانس • 2026 • 11 مقطوعة",
                alt_rtl: "غلاف ألبوم أفق منتصف الليل باللون الأزرق الكوبالت",
            },
            Self::Crimson => ReleaseCopy {
                eyebrow_ltr: "EP",
                title_ltr: "Velvet Static",
                subtitle_ltr: "Kieran Sato • 2026 • 5 tracks",
                alt_ltr: "Crimson studio cover art for Velvet Static",
                eyebrow_rtl: "أسطوانة قصيرة",
                title_rtl: "سكون قرمزي",
                subtitle_rtl: "كيران ساتو • 2026 • 5 مقطوعات",
                alt_rtl: "غلاف سكون قرمزي باللون القرمزي",
            },
            Self::Amber => ReleaseCopy {
                eyebrow_ltr: "PLAYLIST",
                title_ltr: "Golden Hour Tape",
                subtitle_ltr: "Curated mix • 24 tracks",
                alt_ltr: "Warm amber sunset cover art for Golden Hour Tape",
                eyebrow_rtl: "قائمة تشغيل",
                title_rtl: "شريط الساعة الذهبية",
                subtitle_rtl: "مختارات • 24 مقطوعة",
                alt_rtl: "غلاف شريط الساعة الذهبية باللون الكهرماني الدافئ",
            },
            Self::Mono => ReleaseCopy {
                eyebrow_ltr: "STUDIO SESSION",
                title_ltr: "Paper & Concrete",
                subtitle_ltr: "Trio Nord • 2025 • Live",
                alt_ltr: "Monochrome graphite cover art for Paper and Concrete",
                eyebrow_rtl: "جلسة استوديو",
                title_rtl: "ورق وخرسانة",
                subtitle_rtl: "تريو نورد • 2025 • مباشر",
                alt_rtl: "غلاف ورق وخرسانة بدرجات الرمادي",
            },
            Self::Fallback => ReleaseCopy {
                eyebrow_ltr: "DRAFT",
                title_ltr: "Untitled Release",
                subtitle_ltr: "Artwork pending • 8 tracks",
                alt_ltr: "Pending artwork",
                eyebrow_rtl: "مسودة",
                title_rtl: "إصدار بدون عنوان",
                subtitle_rtl: "بانتظار الغلاف • 8 مقطوعات",
                alt_rtl: "غلاف قيد الانتظار",
            },
        }
    }
}

/// Renders a clean 96×96 studio-style procedural album sleeve PNG (diagonal field + luminous orb
/// + subtle horizon band) so `MediaHeader` extracts dominant color directly from encoded bytes.
fn build_cover_png(
    base_top: [f32; 3],
    base_bot: [f32; 3],
    orb: [f32; 3],
    accent_band: [f32; 3],
) -> Arc<[u8]> {
    const DIM: u32 = 96;
    let mut rgba = vec![0u8; (DIM * DIM * 4) as usize];
    for y in 0..DIM {
        let fy = y as f32 / (DIM - 1) as f32;
        for x in 0..DIM {
            let fx = x as f32 / (DIM - 1) as f32;
            let diag = (0.35 * fx + 0.65 * fy).clamp(0.0, 1.0);
            let mut r = base_top[0] + (base_bot[0] - base_top[0]) * diag;
            let mut g = base_top[1] + (base_bot[1] - base_top[1]) * diag;
            let mut b = base_top[2] + (base_bot[2] - base_top[2]) * diag;

            // Soft off-center studio glow orb.
            let dx = fx - 0.62;
            let dy = fy - 0.34;
            let dist = (dx * dx + dy * dy).sqrt();
            let glow = (1.0 - (dist / 0.44)).clamp(0.0, 1.0);
            let glow = glow * glow * (3.0 - 2.0 * glow);
            r += (orb[0] - r) * glow * 0.72;
            g += (orb[1] - g) * glow * 0.72;
            b += (orb[2] - b) * glow * 0.72;

            // Subtle architectural horizon band in the lower third.
            if fy > 0.68 && fy < 0.84 {
                let band_t = 1.0 - ((fy - 0.76).abs() / 0.08).clamp(0.0, 1.0);
                let w = band_t * 0.38;
                r += (accent_band[0] - r) * w;
                g += (accent_band[1] - g) * w;
                b += (accent_band[2] - b) * w;
            }

            let off = ((y * DIM + x) * 4) as usize;
            rgba[off] = r.clamp(0.0, 255.0).round() as u8;
            rgba[off + 1] = g.clamp(0.0, 255.0).round() as u8;
            rgba[off + 2] = b.clamp(0.0, 255.0).round() as u8;
            rgba[off + 3] = 255;
        }
    }
    Arc::from(encode_rgba_png(DIM, DIM, &rgba).unwrap_or_default())
}

fn cover_artwork(preset: CoverPreset) -> Option<ImageSrc> {
    static MIDNIGHT: OnceLock<Arc<[u8]>> = OnceLock::new();
    static CRIMSON: OnceLock<Arc<[u8]>> = OnceLock::new();
    static AMBER: OnceLock<Arc<[u8]>> = OnceLock::new();
    static MONO: OnceLock<Arc<[u8]>> = OnceLock::new();

    let bytes = match preset {
        CoverPreset::Midnight => MIDNIGHT.get_or_init(|| {
            build_cover_png(
                [18.0, 58.0, 168.0],
                [30.0, 100.0, 216.0],
                [96.0, 188.0, 252.0],
                [12.0, 32.0, 96.0],
            )
        }),
        CoverPreset::Crimson => CRIMSON.get_or_init(|| {
            build_cover_png(
                [142.0, 24.0, 48.0],
                [217.0, 56.0, 78.0],
                [252.0, 132.0, 148.0],
                [88.0, 16.0, 36.0],
            )
        }),
        CoverPreset::Amber => AMBER.get_or_init(|| {
            build_cover_png(
                [168.0, 82.0, 14.0],
                [234.0, 144.0, 22.0],
                [253.0, 216.0, 96.0],
                [108.0, 48.0, 10.0],
            )
        }),
        CoverPreset::Mono => MONO.get_or_init(|| {
            build_cover_png(
                [56.0, 58.0, 62.0],
                [112.0, 114.0, 118.0],
                [214.0, 216.0, 220.0],
                [34.0, 36.0, 38.0],
            )
        }),
        CoverPreset::Fallback => return None,
    };
    Some(ImageSrc::EncodedBytes(Arc::clone(bytes)))
}

#[component]
fn ControlGroup(label: &'static str, children: AnyView) -> impl View {
    Node::new()
        .class(tw!("flex-row flex-wrap items-center gap-1.5 max-w-full min-w-0"))
        .child(Text(label).class(tw!("shrink-0 text-xs font-medium text-muted-foreground")))
        .child(
            Node::new()
                .class(tw!("flex-row flex-wrap items-center gap-1 min-w-0"))
                .child(children),
        )
}

#[component]
pub fn MediaHeaderDemo() -> impl View {
    let parent_theme = Memo::new(use_theme);
    let cover = LocalSignal::new(CoverPreset::Midnight);
    let surface_override: LocalSignal<Option<SurfacePreset>> = LocalSignal::new(None);
    let direction = LocalSignal::new(LayoutDirection::Ltr);
    let playing = LocalSignal::new(false);
    let saved = LocalSignal::new(false);

    let active_surface = move || {
        surface_override.get().unwrap_or_else(|| {
            let t = parent_theme.get();
            if t.is_high_contrast() {
                SurfacePreset::HighContrast
            } else if t.is_dark() {
                SurfacePreset::Dark
            } else {
                SurfacePreset::Light
            }
        })
    };

    let stage_theme = move || match surface_override.get() {
        None => parent_theme.get(),
        Some(SurfacePreset::Light) => Theme::LIGHT,
        Some(SurfacePreset::Dark | SurfacePreset::ForcedColors) => Theme::DARK,
        Some(SurfacePreset::HighContrast) => Theme::HIGH_CONTRAST_DARK,
    };

    view! {
        Node(
            test_id: "pg-media-header-root",
            style: TypedStyle::col()
                .width_pct(100.0)
                .align_items(FlexAlign::Center)
                .padding_xy(16.0, 14.0)
                .gap(14.0),
        ) {
            Node(
                style: TypedStyle::row()
                    .width_pct(100.0)
                    .max_width_px(600.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(10.0),
            ) {
                ControlGroup(label: "Cover") {
                    Button(
                        test_id: "pg-media-header-cover-midnight",
                        label: "Midnight",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if cover.get() == CoverPreset::Midnight { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if cover.get() == CoverPreset::Midnight { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        on_press: move |()| cover.set(CoverPreset::Midnight),
                    )
                    Button(
                        test_id: "pg-media-header-cover-crimson",
                        label: "Crimson",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if cover.get() == CoverPreset::Crimson { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if cover.get() == CoverPreset::Crimson { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        on_press: move |()| cover.set(CoverPreset::Crimson),
                    )
                    Button(
                        test_id: "pg-media-header-cover-amber",
                        label: "Amber",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if cover.get() == CoverPreset::Amber { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if cover.get() == CoverPreset::Amber { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        on_press: move |()| cover.set(CoverPreset::Amber),
                    )
                    Button(
                        test_id: "pg-media-header-cover-mono",
                        label: "Mono",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if cover.get() == CoverPreset::Mono { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if cover.get() == CoverPreset::Mono { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        on_press: move |()| cover.set(CoverPreset::Mono),
                    )
                    Button(
                        test_id: "pg-media-header-cover-fallback",
                        label: "No cover",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if cover.get() == CoverPreset::Fallback { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if cover.get() == CoverPreset::Fallback { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        on_press: move |()| cover.set(CoverPreset::Fallback),
                    )
                }
                ControlGroup(label: "Surface") {
                    Button(
                        test_id: "pg-media-header-surface-light",
                        label: "Light",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if active_surface() == SurfacePreset::Light { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if active_surface() == SurfacePreset::Light { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        on_press: move |()| surface_override.set(Some(SurfacePreset::Light)),
                    )
                    Button(
                        test_id: "pg-media-header-surface-dark",
                        label: "Dark",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if active_surface() == SurfacePreset::Dark { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if active_surface() == SurfacePreset::Dark { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        on_press: move |()| surface_override.set(Some(SurfacePreset::Dark)),
                    )
                    Button(
                        test_id: "pg-media-header-surface-forced",
                        label: "Forced colors",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if active_surface() == SurfacePreset::ForcedColors { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if active_surface() == SurfacePreset::ForcedColors { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        on_press: move |()| surface_override.set(Some(SurfacePreset::ForcedColors)),
                    )
                    Button(
                        test_id: "pg-media-header-surface-hc",
                        label: "High contrast",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if active_surface() == SurfacePreset::HighContrast { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if active_surface() == SurfacePreset::HighContrast { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        on_press: move |()| surface_override.set(Some(SurfacePreset::HighContrast)),
                    )
                }
                ControlGroup(label: "Direction") {
                    Button(
                        test_id: "pg-media-header-dir-ltr",
                        label: "LTR",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if direction.get() == LayoutDirection::Ltr { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if direction.get() == LayoutDirection::Ltr { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        on_press: move |()| direction.set(LayoutDirection::Ltr),
                    )
                    Button(
                        test_id: "pg-media-header-dir-rtl",
                        label: "RTL",
                        size: ButtonSize::Sm,
                        aria_pressed: move || Some(if direction.get() == LayoutDirection::Rtl { AriaTriState::True } else { AriaTriState::False }),
                        variant: move || if direction.get() == LayoutDirection::Rtl { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        on_press: move |()| direction.set(LayoutDirection::Rtl),
                    )
                }
            }

            ThemeProvider(theme: stage_theme) {
                Node(
                    test_id: "pg-media-header-stage",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .max_width_px(600.0)
                            .padding(16.0)
                            .radius(theme.radius.xl)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.subtle)
                    },
                ) {
                    MediaHeader(
                        test_id: "pg-media-header-preview",
                        eyebrow: move || {
                            let c = cover.get().copy();
                            if direction.get().is_rtl() { Some(c.eyebrow_rtl) } else { Some(c.eyebrow_ltr) }
                        },
                        title: move || {
                            let c = cover.get().copy();
                            if direction.get().is_rtl() { c.title_rtl } else { c.title_ltr }
                        },
                        subtitle: move || {
                            let c = cover.get().copy();
                            if direction.get().is_rtl() { Some(c.subtitle_rtl) } else { Some(c.subtitle_ltr) }
                        },
                        artwork_src: move || cover_artwork(cover.get()),
                        artwork_alt: move || {
                            let c = cover.get().copy();
                            if direction.get().is_rtl() { c.alt_rtl } else { c.alt_ltr }
                        },
                        artwork_size: 104.0,
                        wash_source: MediaWashSource::Auto,
                        direction: move || Some(direction.get()),
                        forced_colors: move || active_surface() == SurfacePreset::ForcedColors,
                        actions: AnyView::new(view! {
                            Row(gap: 8.0) {
                                Button(
                                    test_id: "pg-media-header-play",
                                    label: move || match (direction.get().is_rtl(), playing.get()) {
                                        (false, false) => "Play",
                                        (false, true) => "Pause",
                                        (true, false) => "تشغيل",
                                        (true, true) => "إيقاف",
                                    },
                                    variant: ButtonVariant::Primary,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| playing.set(!playing.get()),
                                )
                                Button(
                                    test_id: "pg-media-header-save",
                                    label: move || match (direction.get().is_rtl(), saved.get()) {
                                        (false, false) => "Save",
                                        (false, true) => "Saved",
                                        (true, false) => "حفظ",
                                        (true, true) => "تم الحفظ",
                                    },
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| saved.set(!saved.get()),
                                )
                            }
                        }),
                    )
                }
            }
        }
    }
}
