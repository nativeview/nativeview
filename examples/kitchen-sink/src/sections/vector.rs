//! Section 7: Vector Graphics — `nv.svg` drawn with each host's native path API: real Lucide
//! icon files baked at compile time by `svg_picture!` (the app never links an XML parser),
//! theme-driven `currentColor` tints that leave fixed colors alone, nonzero vs even-odd fill
//! rules, open round-capped strokes, quadratic / cubic curves, and `viewBox` `xMidYMid meet`
//! scaling across sizes and aspect ratios.

use std::sync::LazyLock;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_svg::{parse_svg_path_data, FillRule, Paint, SvgPicture, SvgRow, VectorShape};
use nativeview_svg_macros::svg_picture;
use nativeview_tables::tables::AriaRole;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Theme,
};
use nativeview_view::{
    component, table_effect, view, AriaProps, OptProp, OptTextProp, TextProp, View,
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
    let (settings, heart) = (
        svg_picture!("assets/icons/settings.svg"),
        svg_picture!("assets/icons/heart.svg"),
    );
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
        fill_rules: [("nonzero", FillRule::NonZero), ("evenodd", FillRule::EvenOdd)].map(
            |(id, rule)| {
                (
                    id,
                    fill_rule_picture(PENTAGRAM, rule),
                    fill_rule_picture(RINGS, rule),
                )
            },
        ),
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
    #[prop(default)] tint: OptProp<ColorRgba>,
    width: f32,
    height: f32,
    #[prop(into)] label: String,
    #[prop(into)] test_id: String,
    #[prop(default)] caption: OptTextProp,
    #[prop(default = false)] framed: bool,
) -> impl View {
    let tint = tint.into_copy();
    let caption = caption.into_copy();

    view! {
        Node(
            style: TypedStyle::new()
                .flex_col()
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .min_width_px(0.0),
        ) {
            Node(style: move || {
                let theme = use_theme();
                let frame = if framed {
                    TypedStyle::new()
                        .border(1.0, theme.border.default)
                        .bg(theme.surface.subtle)
                        .radius(6.0)
                } else {
                    TypedStyle::new()
                };
                frame.flex_shrink(0.0)
            }) {
                Node(
                    test_id: test_id,
                    aria: AriaProps::new().role(AriaRole::Image).label(label),
                    with: table_effect(
                        move || SvgRow {
                            picture: picture.clone(),
                            tint: tint.get().map(Into::into),
                            mirror_directional: false,
                        },
                        SvgRow::write,
                    ),
                    style: TypedStyle::new().width_px(width).height_px(height),
                )
            }
            if let Some(cap) = caption.get() {
                Text(
                    cap.into_owned(),
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .color(theme.text.tertiary)
                    },
                )
            }
        }
    }
}

#[component]
fn Blurb(text: TextProp) -> impl View {
    view! {
        Text(
            text,
            style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.ui.size)
                    .line_height_ratio(theme.typography.ui.line_height)
                    .color(theme.text.secondary)
            },
        )
    }
}

#[component]
fn CardTitle(title: TextProp, badge: TextProp) -> impl View {
    view! {
        Node(
            style: TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(6.0),
        ) {
            Text(
                title,
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.title.size)
                        .line_height_ratio(theme.typography.title.line_height)
                        .font_weight(700)
                        .color(theme.text.primary)
                },
            )
            Badge(label: badge, variant: BadgeVariant::Neutral)
        }
    }
}

fn row_style() -> TypedStyle {
    TypedStyle::new()
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .gap(12.0)
}

#[component]
pub fn VectorSection(handle: AppHandle) -> impl View {
    let tone = LocalSignal::new(ThemeTone::Text);
    let pictures = &*PICTURES;

    let pseudo = move || handle.read_state().pseudo_locale;

    let icons_list: Vec<(&'static str, SvgPicture)> = pictures.icons.to_vec();
    let fill_rules_list: Vec<(&'static str, SvgPicture, SvgPicture)> = pictures.fill_rules.to_vec();
    let strokes_list: Vec<(&'static str, &'static str, SvgPicture)> = pictures.strokes.to_vec();

    view! {
        Node(
            test_id: "section-vector",
            style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),
        ) {
            SectionHeader(
                title: move || copy("Vector Graphics (SVG)", pseudo()),
                subtitle: move || copy(
                    "nv.svg pictures painted with each platform's native path API: real icon files baked from SVG markup at compile time, theme-driven currentColor tints, fill rules, strokes, curves, and viewBox meet scaling.",
                    pseudo(),
                ),
                tag: format!("{} Vector Demos", GallerySection::Vector.badge_count()),
            )

            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Card(
                        test_id: "ks-svg-icons-card",
                        variant: CardVariant::Outlined,
                        padding: 16.0,
                        gap: 12.0,
                    ) {
                        CardTitle(
                            title: move || copy("Icon Set from SVG Files", pseudo()),
                            badge: "Lucide",
                        )
                        Blurb(
                            text: move || copy(
                                "Upstream icon files (stroke=currentColor) baked at compile time with svg_picture!; the tint follows the selected theme tone and flips with Dark/Light.",
                                pseudo(),
                            ),
                        )
                        Node(style: row_style().gap(6.0)) {
                            for icon in icons_list key |(name, _)| *name {
                                Node(style: move || {
                                    TypedStyle::new()
                                        .width_px(38.0)
                                        .height_px(38.0)
                                        .radius(8.0)
                                        .bg(use_theme().surface.subtle)
                                        .align_items(FlexAlign::Center)
                                        .justify_content(FlexJustify::Center)
                                }) {
                                    SvgTile(
                                        picture: icon.peek().1,
                                        tint: move || Some(tone.get().color(&use_theme())),
                                        width: 24.0,
                                        height: 24.0,
                                        label: icon.peek().0,
                                        test_id: format!("ks-svg-icon-{}", icon.peek().0),
                                    )
                                }
                            }
                        }
                        Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                            for t_sig in ThemeTone::PICKER key |t| t.id() {
                                Button(
                                    test_id: format!("ks-svg-tone-{}", t_sig.peek().id()),
                                    variant: move || {
                                        if tone.get() == t_sig.peek() {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Outline
                                        }
                                    },
                                    size: ButtonSize::Sm,
                                    on_press: move |()| tone.set(t_sig.peek()),
                                ) {
                                    Text(move || copy(t_sig.peek().label(), pseudo()))
                                }
                            }
                        }
                    }
                }

                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Card(
                        test_id: "ks-svg-tint-card",
                        variant: CardVariant::Outlined,
                        padding: 16.0,
                        gap: 12.0,
                    ) {
                        CardTitle(
                            title: move || copy("currentColor vs Fixed Colors", pseudo()),
                            badge: "tint",
                        )
                        Blurb(
                            text: move || copy(
                                "A tint is the CSS color of the picture: only paints authored as currentColor take it, keeping their opacity. Fixed colors stay, like the red badge, and a picture without currentColor ignores the tint entirely.",
                                pseudo(),
                            ),
                        )
                        Node(style: row_style().align_items(FlexAlign::FlexEnd).gap(16.0)) {
                            for t_sig in ThemeTone::MIXED key |t| t.id() {
                                SvgTile(
                                    picture: pictures.notification.clone(),
                                    tint: move || Some(t_sig.peek().color(&use_theme())),
                                    width: 40.0,
                                    height: 40.0,
                                    label: format!("Notification icon tinted {}", t_sig.peek().id()),
                                    test_id: format!("ks-svg-mixed-{}", t_sig.peek().id()),
                                    caption: t_sig.peek().id(),
                                )
                            }
                        }
                        Node(style: row_style().gap(16.0)) {
                            SvgTile(
                                picture: pictures.landscape.clone(),
                                width: 120.0,
                                height: 80.0,
                                label: "Landscape in its own colors",
                                test_id: "ks-svg-tint-own",
                                caption: move || Some(copy("Own colors", pseudo())),
                            )
                            SvgTile(
                                picture: pictures.landscape.clone(),
                                tint: move || Some(use_theme().status.accent.text),
                                width: 120.0,
                                height: 80.0,
                                label: "Landscape tinted with the accent tone",
                                test_id: "ks-svg-tint-accent",
                                caption: move || Some(copy("tint: accent (unchanged)", pseudo())),
                            )
                        }
                        Node(style: row_style()) {
                            for t_sig in ThemeTone::STATUS key |t| t.id() {
                                SvgTile(
                                    picture: pictures.heart.clone(),
                                    tint: move || Some(t_sig.peek().color(&use_theme())),
                                    width: 28.0,
                                    height: 28.0,
                                    label: format!("Heart tinted {}", t_sig.peek().id()),
                                    test_id: format!("ks-svg-tone-heart-{}", t_sig.peek().id()),
                                    caption: t_sig.peek().id(),
                                )
                            }
                        }
                    }
                }
            }

            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Card(
                        test_id: "ks-svg-fill-rule-card",
                        variant: CardVariant::Outlined,
                        padding: 16.0,
                        gap: 12.0,
                    ) {
                        CardTitle(
                            title: move || copy("Fill Rules", pseudo()),
                            badge: "nonzero · evenodd",
                        )
                        Blurb(
                            text: move || copy(
                                "The same self-intersecting star and two same-direction circles: nonzero fills every enclosed region, evenodd leaves regions enclosed an even number of times empty.",
                                pseudo(),
                            ),
                        )
                        for entry in fill_rules_list key |(rule, _, _)| *rule {
                            Node(style: row_style().align_items(FlexAlign::Center).gap(16.0)) {
                                Text(
                                    entry.peek().0,
                                    style: move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .width_px(72.0)
                                            .font_size(theme.typography.ui.size)
                                            .line_height_ratio(theme.typography.ui.line_height)
                                            .font_weight(600)
                                            .color(theme.text.primary)
                                    },
                                )
                                SvgTile(
                                    picture: entry.peek().1,
                                    tint: move || Some(use_theme().status.accent.text),
                                    width: 72.0,
                                    height: 72.0,
                                    label: format!("Pentagram with fill-rule {}", entry.peek().0),
                                    test_id: format!("ks-svg-star-{}", entry.peek().0),
                                )
                                SvgTile(
                                    picture: entry.peek().2,
                                    tint: move || Some(use_theme().status.info.text),
                                    width: 72.0,
                                    height: 72.0,
                                    label: format!("Concentric circles with fill-rule {}", entry.peek().0),
                                    test_id: format!("ks-svg-rings-{}", entry.peek().0),
                                )
                            }
                        }
                    }
                }

                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Card(
                        test_id: "ks-svg-curves-card",
                        variant: CardVariant::Outlined,
                        padding: 16.0,
                        gap: 12.0,
                    ) {
                        CardTitle(
                            title: move || copy("Strokes & Curves", pseudo()),
                            badge: "Q · C",
                        )
                        Blurb(
                            text: move || copy(
                                "Open paths stay open and strokes scale with the picture. Grey lines are the Bézier control polygons: Q has one control point, C has two, and the true curves never touch them.",
                                pseudo(),
                            ),
                        )
                        Node(style: row_style().gap(16.0)) {
                            for stroke in strokes_list key |(id, _, _)| *id {
                                SvgTile(
                                    picture: stroke.peek().2,
                                    width: 128.0,
                                    height: 92.0,
                                    label: stroke.peek().1,
                                    test_id: format!("ks-svg-{}", stroke.peek().0),
                                    caption: move || Some(copy(stroke.peek().1, pseudo())),
                                )
                            }
                        }
                    }
                }
            }

            Card(
                test_id: "ks-svg-sizes-card",
                variant: CardVariant::Outlined,
                padding: 16.0,
                gap: 12.0,
            ) {
                CardTitle(
                    title: move || copy("Sizes & viewBox meet", pseudo()),
                    badge: "xMidYMid meet",
                )
                Blurb(
                    text: move || copy(
                        "One picture at any size stays crisp; in a box of another aspect ratio it scales uniformly to fit and centers (framed boxes show the letterboxing).",
                        pseudo(),
                    ),
                )
                Node(style: row_style().align_items(FlexAlign::FlexEnd).gap(16.0)) {
                    for size_sig in [16.0f32, 20.0, 24.0, 32.0, 48.0, 64.0] key |&s| s.to_bits() {
                        SvgTile(
                            picture: pictures.settings.clone(),
                            tint: move || Some(use_theme().text.primary),
                            width: size_sig.peek(),
                            height: size_sig.peek(),
                            label: format!("Settings icon at {} points", size_sig.peek()),
                            test_id: format!("ks-svg-size-{}", size_sig.peek()),
                            caption: format!("{}", size_sig.peek()),
                        )
                    }
                }
                Node(style: row_style().align_items(FlexAlign::FlexEnd).gap(16.0)) {
                    for box_sig in [
                        ("wide", 168.0f32, 56.0f32),
                        ("tall", 56.0, 112.0),
                        ("square", 96.0, 96.0),
                    ] key |&(id, _, _)| id {
                        SvgTile(
                            picture: pictures.landscape.clone(),
                            width: box_sig.peek().1,
                            height: box_sig.peek().2,
                            label: format!(
                                "3:2 picture in a {} by {} box",
                                box_sig.peek().1,
                                box_sig.peek().2
                            ),
                            test_id: format!("ks-svg-meet-{}", box_sig.peek().0),
                            caption: format!("{}×{}", box_sig.peek().1, box_sig.peek().2),
                            framed: true,
                        )
                    }
                }
            }
        }
    }
}
