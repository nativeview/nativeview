//! Section 7: Vector Graphics — `nve.svg` drawn with each host's native path API: real Lucide
//! icon files parsed by `SvgPicture::from_markup`, theme-driven `currentColor` tints, nonzero vs
//! even-odd fill rules, open round-capped strokes, quadratic / cubic curves, and `viewBox`
//! `xMidYMid meet` scaling across sizes and aspect ratios.

use std::sync::LazyLock;

use nve_abi::{ColorRgba, FlexAlign, FlexJustify};
use nve_dioxus::prelude::*;
use nve_dioxus::table_attr_fn;
use nve_svg::{Svg, SvgPicture};
use nve_ui::{use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant};

use crate::i18n_copy::copy;
use crate::sections::{responsive_two_col, responsive_two_col_cell, SectionHeader};
use crate::shell::AppHandle;

/// Lucide icons (ISC, `assets/icons/LICENSE`), embedded verbatim as their upstream files.
const ICON_FILES: [(&str, &str); 10] = [
    ("house", include_str!("../../assets/icons/house.svg")),
    ("search", include_str!("../../assets/icons/search.svg")),
    ("settings", include_str!("../../assets/icons/settings.svg")),
    ("heart", include_str!("../../assets/icons/heart.svg")),
    ("bell", include_str!("../../assets/icons/bell.svg")),
    ("sun", include_str!("../../assets/icons/sun.svg")),
    ("moon", include_str!("../../assets/icons/moon.svg")),
    ("camera", include_str!("../../assets/icons/camera.svg")),
    ("circle-check", include_str!("../../assets/icons/circle-check.svg")),
    ("arrow-right", include_str!("../../assets/icons/arrow-right.svg")),
];

/// One self-intersecting pentagram plus two same-direction circles: the two shapes whose
/// rendering differs between the fill rules.
const PENTAGRAM: &str = "M50 6 L77 90 L6 38 H94 L23 90 Z";
const RINGS: &str = "M92 50 A42 42 0 1 1 8 50 A42 42 0 1 1 92 50 Z M72 50 A22 22 0 1 1 28 50 A22 22 0 1 1 72 50 Z";

/// Own-color illustrations: their palettes are content (like images), not themed UI styling.
const ROUND_CAPS: &str = include_str!("../../assets/illustrations/round-caps.svg");
const QUADRATIC: &str = include_str!("../../assets/illustrations/quadratic.svg");
const CUBIC: &str = include_str!("../../assets/illustrations/cubic.svg");
const LANDSCAPE: &str = include_str!("../../assets/illustrations/landscape.svg");

fn fill_rule_picture(d: &str, rule: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><path d="{d}" fill-rule="{rule}"/></svg>"#)
}

struct Pictures {
    icons: Vec<(&'static str, SvgPicture)>,
    /// `[(rule, pentagram, rings)]` for `nonzero` then `evenodd`.
    fill_rules: [(&'static str, SvgPicture, SvgPicture); 2],
    strokes: [(&'static str, &'static str, SvgPicture); 3],
    landscape: SvgPicture,
}

fn parse(markup: &str) -> SvgPicture {
    // Fixed markup checked by `kitchen_sink_tests`; a failure is a programming error.
    SvgPicture::from_markup(markup).unwrap_or_else(|e| unreachable!("kitchen-sink SVG: {e}"))
}

/// Parsed once per process: every render shares the same content-hashed pictures.
static PICTURES: LazyLock<Pictures> = LazyLock::new(|| Pictures {
    icons: ICON_FILES.iter().map(|&(name, svg)| (name, parse(svg))).collect(),
    fill_rules: ["nonzero", "evenodd"].map(|rule| {
        (rule, parse(&fill_rule_picture(PENTAGRAM, rule)), parse(&fill_rule_picture(RINGS, rule)))
    }),
    strokes: [
        ("round-caps", "Round caps & joins", parse(ROUND_CAPS)),
        ("quadratic", "Quadratic Q", parse(QUADRATIC)),
        ("cubic", "Cubic C", parse(CUBIC)),
    ],
    landscape: parse(LANDSCAPE),
});

/// Theme tone driving the icon set's tint (`currentColor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IconTone {
    Text,
    Accent,
    Success,
    Danger,
}

impl IconTone {
    const ALL: [Self; 4] = [Self::Text, Self::Accent, Self::Success, Self::Danger];

    const fn id(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Accent => "accent",
            Self::Success => "success",
            Self::Danger => "danger",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Text => "Theme text",
            Self::Accent => "Accent",
            Self::Success => "Success",
            Self::Danger => "Danger",
        }
    }
}

/// One `nve.svg` node of `width x height`, optionally framed so the `meet` letterboxing shows.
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
    let svg = table_attr_fn(move |tx, node| {
        tx.edit::<Svg>(node).picture(Some(picture.clone())).tint(tint.map(Into::into));
    });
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
            nve_style: TypedStyle::new().flex_col().align_items(FlexAlign::Center).gap(6.0).min_width_px(0.0),
            view {
                nve_style: frame.flex_shrink(0.0),
                view {
                    test_id: "{test_id}",
                    accessibility_label: "{label}",
                    accessibility_role: "image",
                    nve_table: svg,
                    nve_style: TypedStyle::new().width_px(width).height_px(height),
                }
            }
            if let Some(caption) = caption {
                text {
                    nve_style: TypedStyle::new()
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
            nve_style: TypedStyle::new()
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
            nve_style: TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(6.0),
            text {
                nve_style: TypedStyle::new()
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
    let mut tone = use_signal(|| IconTone::Text);
    let pictures = &*PICTURES;

    let tone_color = |t: IconTone| match t {
        IconTone::Text => theme.text.primary,
        IconTone::Accent => theme.status.accent.text,
        IconTone::Success => theme.status.success.text,
        IconTone::Danger => theme.status.danger.text,
    };
    let icon_tint = tone_color(tone());
    let status_tones = [
        ("accent", theme.status.accent.text),
        ("success", theme.status.success.text),
        ("warning", theme.status.warning.text),
        ("danger", theme.status.danger.text),
        ("info", theme.status.info.text),
    ];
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
            nve_style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),

            SectionHeader {
                title: copy("Vector Graphics (SVG)", pseudo),
                subtitle: copy("nve.svg pictures painted with each platform's native path API: real icon files parsed from SVG markup, theme-driven currentColor tints, fill rules, strokes, curves, and viewBox meet scaling.", pseudo),
                tag: "5 Vector Demos".to_owned(),
            }

            view {
                nve_style: responsive_two_col(scale),
                view {
                    nve_style: responsive_two_col_cell(scale),
                    Card {
                        test_id: Some("ks-svg-icons-card".to_owned()),
                        variant: CardVariant::Outlined,
                        padding: Some(16.0),
                        gap: Some(12.0),
                        CardTitle { title: copy("Icon Set from SVG Files", pseudo), badge: "Lucide".to_owned() }
                        Blurb { text: copy("Upstream icon files (stroke=currentColor) parsed once with SvgPicture::from_markup; the tint follows the selected theme tone and flips with Dark/Light.", pseudo) }
                        view {
                            nve_style: row.clone().gap(6.0),
                            for (name, pic) in pictures.icons.iter().cloned() {
                                view {
                                    key: "{name}",
                                    nve_style: icon_cell.clone(),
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
                            nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                            for t in IconTone::ALL {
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
                    nve_style: responsive_two_col_cell(scale),
                    Card {
                        test_id: Some("ks-svg-tint-card".to_owned()),
                        variant: CardVariant::Outlined,
                        padding: Some(16.0),
                        gap: Some(12.0),
                        CardTitle { title: copy("Picture Colors vs Tint", pseudo), badge: "tint".to_owned() }
                        Blurb { text: copy("Without a tint a picture keeps its own fills; a tint recolors every fill and stroke it has (and never adds one), like CSS currentColor.", pseudo) }
                        view {
                            nve_style: row.clone().gap(16.0),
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
                                caption: Some(copy("tint: accent", pseudo)),
                            }
                        }
                        view {
                            nve_style: row.clone(),
                            for (name, color) in status_tones {
                                SvgTile {
                                    key: "{name}",
                                    picture: pictures.icons[3].1.clone(),
                                    tint: Some(color),
                                    width: 28.0,
                                    height: 28.0,
                                    label: format!("Heart tinted {name}"),
                                    test_id: format!("ks-svg-tone-heart-{name}"),
                                    caption: Some(name.to_owned()),
                                }
                            }
                        }
                    }
                }
            }

            view {
                nve_style: responsive_two_col(scale),
                view {
                    nve_style: responsive_two_col_cell(scale),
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
                                nve_style: row.clone().align_items(FlexAlign::Center).gap(16.0),
                                text {
                                    nve_style: rule_label.clone(),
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
                    nve_style: responsive_two_col_cell(scale),
                    Card {
                        test_id: Some("ks-svg-curves-card".to_owned()),
                        variant: CardVariant::Outlined,
                        padding: Some(16.0),
                        gap: Some(12.0),
                        CardTitle { title: copy("Strokes & Curves", pseudo), badge: "Q · C".to_owned() }
                        Blurb { text: copy("Open paths stay open and strokes scale with the picture. Grey lines are the Bézier control polygons: Q has one control point, C has two, and the true curves never touch them.", pseudo) }
                        view {
                            nve_style: row.clone().gap(16.0),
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
                    nve_style: row.clone().align_items(FlexAlign::FlexEnd).gap(16.0),
                    for size in [16.0f32, 20.0, 24.0, 32.0, 48.0, 64.0] {
                        SvgTile {
                            key: "{size}",
                            picture: pictures.icons[2].1.clone(),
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
                    nve_style: row.clone().align_items(FlexAlign::FlexEnd).gap(16.0),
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
