//! Section 7: Vector Graphics — `nv.svg` drawn with each host's native path API: real Lucide
//! icon files baked at compile time by `svg_picture!` (the app never links an XML parser),
//! theme-driven `currentColor` tints that leave fixed colors alone, nonzero vs even-odd fill
//! rules, open round-capped strokes, quadratic / cubic curves, and `viewBox` `xMidYMid meet`
//! scaling across sizes and aspect ratios.

use std::sync::LazyLock;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::table_attr;
use nativeview_svg::{parse_svg_path_data, FillRule, Paint, Svg, SvgPicture, SvgRow, VectorShape};
use nativeview_svg_macros::svg_picture;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Theme,
};

use crate::i18n_copy::copy;
use crate::sections::{responsive_two_col, responsive_two_col_cell, SectionHeader};
use crate::shell::AppHandle;
use crate::state::GallerySection;

/// One self-intersecting pentagram plus two same-direction circles: the two shapes whose
/// rendering differs between the fill rules.
const PENTAGRAM: &str = "M50 6 L77 90 L6 38 H94 L23 90 Z";
const RINGS: &str = "M92 50 A42 42 0 1 1 8 50 A42 42 0 1 1 92 50 Z M72 50 A22 22 0 1 1 28 50 A22 22 0 1 1 72 50 Z";

/// A `currentColor`-filled path picture on a 100x100 `viewBox` (built from path data: no markup).
fn fill_rule_picture(d: &str, rule: FillRule) -> SvgPicture {
    let shape = VectorShape::filled(parse_svg_path_data(d), Paint::CURRENT_COLOR).with_fill_rule(rule);
    SvgPicture::new((0.0, 0.0, 100.0, 100.0), vec![shape])
}

struct Pictures {
    icons: [(&'static str, SvgPicture); 10],
    heart: SvgPicture,
    settings: SvgPicture,
    /// `currentColor` outline and 25 % body plus a fixed red badge.
    notification: SvgPicture,
    /// `[(rule, pentagram, rings)]` for `nonzero` then `evenodd`.
    fill_rules: [(&'static str, SvgPicture, SvgPicture); 2],
    strokes: [(&'static str, &'static str, SvgPicture); 3],
    landscape: SvgPicture,
}

/// Decoded once per process from the words baked at compile time: every render shares the same
/// content-hashed pictures (clones share their shapes, so prop and writer comparisons are O(1)).
static PICTURES: LazyLock<Pictures> = LazyLock::new(|| {
    // Lucide icons (ISC, `assets/icons/LICENSE`), baked verbatim from their upstream files.
    let (settings, heart) = (svg_picture!("assets/icons/settings.svg"), svg_picture!("assets/icons/heart.svg"));
    let icons = [
        ("house", svg_picture!("assets/icons/house.svg")),
        ("search", svg_picture!("assets/icons/search.svg")),
        ("settings", settings.clone()),
        ("heart", heart.clone()),
        ("bell", svg_picture!("assets/icons/bell.svg")),
        ("sun", svg_picture!("assets/icons/sun.svg")),
        ("moon", svg_picture!("assets/icons/moon.svg")),
        ("camera", svg_picture!("assets/icons/camera.svg")),
        ("circle-check", svg_picture!("assets/icons/circle-check.svg")),
        ("arrow-right", svg_picture!("assets/icons/arrow-right.svg")),
    ];
    Pictures {
        icons,
        heart,
        settings,
        notification: svg_picture!("assets/illustrations/notification.svg"),
        fill_rules: [("nonzero", FillRule::NonZero), ("evenodd", FillRule::EvenOdd)].map(|(id, rule)| {
            (id, fill_rule_picture(PENTAGRAM, rule), fill_rule_picture(RINGS, rule))
        }),
        // Own-color illustrations: their palettes are content (like images), not themed UI styling.
        strokes: [
            ("round-caps", "Round caps & joins", svg_picture!("assets/illustrations/round-caps.svg")),
            ("quadratic", "Quadratic Q", svg_picture!("assets/illustrations/quadratic.svg")),
            ("cubic", "Cubic C", svg_picture!("assets/illustrations/cubic.svg")),
        ],
        landscape: svg_picture!("assets/illustrations/landscape.svg"),
    }
});

/// A theme color an icon tint follows (`currentColor` driven by the theme).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeTone {
    Text,
    Accent,
    Success,
    Warning,
    Danger,
    Info,
}

impl ThemeTone {
    /// The tones the icon-set picker offers.
    const PICKER: [Self; 4] = [Self::Text, Self::Accent, Self::Success, Self::Danger];
    /// The status tones of the tint ramp.
    const STATUS: [Self; 5] = [Self::Accent, Self::Success, Self::Warning, Self::Danger, Self::Info];
    /// The tones the mixed-paint icon shows.
    const MIXED: [Self; 3] = [Self::Text, Self::Accent, Self::Success];

    const fn id(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Accent => "accent",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Danger => "danger",
            Self::Info => "info",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Text => "Theme text",
            Self::Accent => "Accent",
            Self::Success => "Success",
            Self::Warning => "Warning",
            Self::Danger => "Danger",
            Self::Info => "Info",
        }
    }

    const fn color(self, theme: &Theme) -> ColorRgba {
        match self {
            Self::Text => theme.text.primary,
            Self::Accent => theme.status.accent.text,
            Self::Success => theme.status.success.text,
            Self::Warning => theme.status.warning.text,
            Self::Danger => theme.status.danger.text,
            Self::Info => theme.status.info.text,
        }
    }
}

/// One `nv.svg` node of `width x height`, optionally framed so the `meet` letterboxing shows.
#[component]
fn SvgTile(
    picture: SvgPicture,
    tint: Option<ColorRgba>,
    width: f32,
    height: f32,
    label: String,
    test_id: String,
    #[props(default)] caption: Option<String>,
    #[props(default)] framed: bool,
) -> Element {
    let theme = use_theme();
    // Value-keyed: an unchanged picture + tint is never re-encoded or re-interned on re-render.
    let svg = table_attr::<Svg, _>(
        SvgRow { picture, tint: tint.map(Into::into), mirror_directional: false },
        SvgRow::write,
    );
    let frame = if framed {
        TypedStyle::new()
            .border(1.0, theme.border.default)
            .bg(theme.surface.subtle)
            .radius(6.0)
    } else {
        TypedStyle::new()
    };
    rsx! {
        view {
            nv_style: TypedStyle::new().flex_col().align_items(FlexAlign::Center).gap(6.0).min_width_px(0.0),
            view {
                nv_style: frame.flex_shrink(0.0),
                view {
                    test_id: "{test_id}",
                    accessibility_label: "{label}",
                    accessibility_role: "image",
                    nv_table: svg,
                    nv_style: TypedStyle::new().width_px(width).height_px(height),
                }
            }
            if let Some(caption) = caption {
                text {
                    nv_style: TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .line_height_ratio(theme.typography.caption.line_height)
                        .color(theme.text.tertiary),
                    "{caption}"
                }
            }
        }
    }
}

#[component]
fn Blurb(text: String) -> Element {
    let theme = use_theme();
    rsx! {
        text {
            nv_style: TypedStyle::new()
                .font_size(theme.typography.ui.size)
                .line_height_ratio(theme.typography.ui.line_height)
                .color(theme.text.secondary),
            "{text}"
        }
    }
}

#[component]
fn CardTitle(title: String, badge: String) -> Element {
    let theme = use_theme();
    rsx! {
        view {
            nv_style: TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(6.0),
            text {
                nv_style: TypedStyle::new()
                    .font_size(theme.typography.title.size)
                    .line_height_ratio(theme.typography.title.line_height)
                    .font_weight(700)
                    .color(theme.text.primary),
                "{title}"
            }
            Badge { label: badge, variant: BadgeVariant::Neutral }
        }
    }
}

#[component]
pub fn VectorSection(handle: AppHandle) -> Element {
    let theme = use_theme();
    let snap = handle.read_state();
    let pseudo = snap.pseudo_locale;
    let scale = theme.text_scale;
    let mut tone = use_signal(|| ThemeTone::Text);
    let pictures = &*PICTURES;

    let icon_tint = tone().color(&theme);
    let row = TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(12.0);
    let rule_label = TypedStyle::new()
        .width_px(72.0)
        .font_size(theme.typography.ui.size)
        .line_height_ratio(theme.typography.ui.line_height)
        .font_weight(600)
        .color(theme.text.primary);
    let icon_cell = TypedStyle::new()
        .width_px(38.0)
        .height_px(38.0)
        .radius(8.0)
        .bg(theme.surface.subtle)
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::Center);

    rsx! {
        view {
            test_id: "section-vector",
            nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),

            SectionHeader {
                title: copy("Vector Graphics (SVG)", pseudo),
                subtitle: copy("nv.svg pictures painted with each platform's native path API: real icon files baked from SVG markup at compile time, theme-driven currentColor tints, fill rules, strokes, curves, and viewBox meet scaling.", pseudo),
                tag: format!("{} Vector Demos", GallerySection::Vector.badge_count()),
            }

            view {
                nv_style: responsive_two_col(scale),
                view {
                    nv_style: responsive_two_col_cell(scale),
                    Card {
                        test_id: Some("ks-svg-icons-card".to_owned()),
                        variant: CardVariant::Outlined,
                        padding: Some(16.0),
                        gap: Some(12.0),
                        CardTitle { title: copy("Icon Set from SVG Files", pseudo), badge: "Lucide".to_owned() }
                        Blurb { text: copy("Upstream icon files (stroke=currentColor) baked at compile time with svg_picture!; the tint follows the selected theme tone and flips with Dark/Light.", pseudo) }
                        view {
                            nv_style: row.clone().gap(6.0),
                            for (name, pic) in pictures.icons.iter().cloned() {
                                view {
                                    key: "{name}",
                                    nv_style: icon_cell.clone(),
                                    SvgTile {
                                        picture: pic,
                                        tint: Some(icon_tint),
                                        width: 24.0,
                                        height: 24.0,
                                        label: name.to_owned(),
                                        test_id: format!("ks-svg-icon-{name}"),
                                    }
                                }
                            }
                        }
                        view {
                            nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                            for t in ThemeTone::PICKER {
                                Button {
                                    key: "{t.id()}",
                                    test_id: Some(format!("ks-svg-tone-{}", t.id())),
                                    variant: if tone() == t { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                    size: ButtonSize::Sm,
                                    on_press: move |_| tone.set(t),
                                    text { "{copy(t.label(), pseudo)}" }
                                }
                            }
                        }
                    }
                }
                view {
                    nv_style: responsive_two_col_cell(scale),
                    Card {
                        test_id: Some("ks-svg-tint-card".to_owned()),
                        variant: CardVariant::Outlined,
                        padding: Some(16.0),
                        gap: Some(12.0),
                        CardTitle { title: copy("currentColor vs Fixed Colors", pseudo), badge: "tint".to_owned() }
                        Blurb { text: copy("A tint is the CSS color of the picture: only paints authored as currentColor take it, keeping their opacity. Fixed colors stay, like the red badge, and a picture without currentColor ignores the tint entirely.", pseudo) }
                        view {
                            nv_style: row.clone().align_items(FlexAlign::FlexEnd).gap(16.0),
                            for t in ThemeTone::MIXED {
                                SvgTile {
                                    key: "{t.id()}",
                                    picture: pictures.notification.clone(),
                                    tint: Some(t.color(&theme)),
                                    width: 40.0,
                                    height: 40.0,
                                    label: format!("Notification icon tinted {}", t.id()),
                                    test_id: format!("ks-svg-mixed-{}", t.id()),
                                    caption: Some(t.id().to_owned()),
                                }
                            }
                        }
                        view {
                            nv_style: row.clone().gap(16.0),
                            SvgTile {
                                picture: pictures.landscape.clone(),
                                tint: None,
                                width: 120.0,
                                height: 80.0,
                                label: "Landscape in its own colors".to_owned(),
                                test_id: "ks-svg-tint-own".to_owned(),
                                caption: Some(copy("Own colors", pseudo)),
                            }
                            SvgTile {
                                picture: pictures.landscape.clone(),
                                tint: Some(theme.status.accent.text),
                                width: 120.0,
                                height: 80.0,
                                label: "Landscape tinted with the accent tone".to_owned(),
                                test_id: "ks-svg-tint-accent".to_owned(),
                                caption: Some(copy("tint: accent (unchanged)", pseudo)),
                            }
                        }
                        view {
                            nv_style: row.clone(),
                            for t in ThemeTone::STATUS {
                                SvgTile {
                                    key: "{t.id()}",
                                    picture: pictures.heart.clone(),
                                    tint: Some(t.color(&theme)),
                                    width: 28.0,
                                    height: 28.0,
                                    label: format!("Heart tinted {}", t.id()),
                                    test_id: format!("ks-svg-tone-heart-{}", t.id()),
                                    caption: Some(t.id().to_owned()),
                                }
                            }
                        }
                    }
                }
            }

            view {
                nv_style: responsive_two_col(scale),
                view {
                    nv_style: responsive_two_col_cell(scale),
                    Card {
                        test_id: Some("ks-svg-fill-rule-card".to_owned()),
                        variant: CardVariant::Outlined,
                        padding: Some(16.0),
                        gap: Some(12.0),
                        CardTitle { title: copy("Fill Rules", pseudo), badge: "nonzero · evenodd".to_owned() }
                        Blurb { text: copy("The same self-intersecting star and two same-direction circles: nonzero fills every enclosed region, evenodd leaves regions enclosed an even number of times empty.", pseudo) }
                        for (rule, star, rings) in pictures.fill_rules.iter().cloned() {
                            view {
                                key: "{rule}",
                                nv_style: row.clone().align_items(FlexAlign::Center).gap(16.0),
                                text {
                                    nv_style: rule_label.clone(),
                                    "{rule}"
                                }
                                SvgTile {
                                    picture: star,
                                    tint: Some(theme.status.accent.text),
                                    width: 72.0,
                                    height: 72.0,
                                    label: format!("Pentagram with fill-rule {rule}"),
                                    test_id: format!("ks-svg-star-{rule}"),
                                }
                                SvgTile {
                                    picture: rings,
                                    tint: Some(theme.status.info.text),
                                    width: 72.0,
                                    height: 72.0,
                                    label: format!("Concentric circles with fill-rule {rule}"),
                                    test_id: format!("ks-svg-rings-{rule}"),
                                }
                            }
                        }
                    }
                }
                view {
                    nv_style: responsive_two_col_cell(scale),
                    Card {
                        test_id: Some("ks-svg-curves-card".to_owned()),
                        variant: CardVariant::Outlined,
                        padding: Some(16.0),
                        gap: Some(12.0),
                        CardTitle { title: copy("Strokes & Curves", pseudo), badge: "Q · C".to_owned() }
                        Blurb { text: copy("Open paths stay open and strokes scale with the picture. Grey lines are the Bézier control polygons: Q has one control point, C has two, and the true curves never touch them.", pseudo) }
                        view {
                            nv_style: row.clone().gap(16.0),
                            for (id, caption, pic) in pictures.strokes.iter().cloned() {
                                SvgTile {
                                    key: "{id}",
                                    picture: pic,
                                    tint: None,
                                    width: 128.0,
                                    height: 92.0,
                                    label: caption.to_owned(),
                                    test_id: format!("ks-svg-{id}"),
                                    caption: Some(copy(caption, pseudo)),
                                }
                            }
                        }
                    }
                }
            }

            Card {
                test_id: Some("ks-svg-sizes-card".to_owned()),
                variant: CardVariant::Outlined,
                padding: Some(16.0),
                gap: Some(12.0),
                CardTitle { title: copy("Sizes & viewBox meet", pseudo), badge: "xMidYMid meet".to_owned() }
                Blurb { text: copy("One picture at any size stays crisp; in a box of another aspect ratio it scales uniformly to fit and centers (framed boxes show the letterboxing).", pseudo) }
                view {
                    nv_style: row.clone().align_items(FlexAlign::FlexEnd).gap(16.0),
                    for size in [16.0f32, 20.0, 24.0, 32.0, 48.0, 64.0] {
                        SvgTile {
                            key: "{size}",
                            picture: pictures.settings.clone(),
                            tint: Some(theme.text.primary),
                            width: size,
                            height: size,
                            label: format!("Settings icon at {size} points"),
                            test_id: format!("ks-svg-size-{size}"),
                            caption: Some(format!("{size}")),
                        }
                    }
                }
                view {
                    nv_style: row.clone().align_items(FlexAlign::FlexEnd).gap(16.0),
                    for (id, w, h) in [("wide", 168.0f32, 56.0f32), ("tall", 56.0, 112.0), ("square", 96.0, 96.0)] {
                        SvgTile {
                            key: "{id}",
                            picture: pictures.landscape.clone(),
                            tint: None,
                            width: w,
                            height: h,
                            label: format!("3:2 picture in a {w} by {h} box"),
                            test_id: format!("ks-svg-meet-{id}"),
                            caption: Some(format!("{w}×{h}")),
                            framed: true,
                        }
                    }
                }
            }
        }
    }
}
