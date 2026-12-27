//! Pure-vector icons and atmospheric Reel poster scenes for the Double-Tap Like Burst showcase.
//!
//! Zero external image URLs or network assets: every icon (including the multi-stop linear
//! gradient heart) and every cinematic Reel backdrop is composed from typed `TypedStyle` gradients
//! and `IconSource` vector geometry.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{Overflow, PointerEvents};
use nativeview_ui::{Icon, IconSize, IconSource};
use nativeview_view::{AnyView, IntoAnyView, Node};

/// Total number of selectable atmospheric Reel scenes in the showcase.
pub const REEL_COUNT: usize = 3;

/// Metadata for a single atmospheric Reel poster scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReelScene {
    /// Short episode or study title announced on scene changes.
    pub title: &'static str,
    /// Creator handle displayed above the caption.
    pub handle: &'static str,
    /// One- or two-letter circular avatar monogram.
    pub monogram: &'static str,
    /// Circular avatar background color.
    pub avatar_bg: ColorRgba,
    /// Subtle audio track subtitle shown with a musical note.
    pub audio: &'static str,
    /// Single-line bottom caption.
    pub caption: &'static str,
}

/// Three curated pure-vector atmospheric Reel scenes.
pub const REELS: [ReelScene; REEL_COUNT] = [
    ReelScene {
        title: "Dark Matter — Season 2, Episode 1",
        handle: "@Apple",
        monogram: "A",
        avatar_bg: ColorRgba::rgb(0x16, 0x1B, 0x24),
        audio: "Original Score · Dark Matter",
        caption: "Dark Matter · Season 2, Episode 1",
    },
    ReelScene {
        title: "Kyoto Rain — Midnight Loop",
        handle: "@StudioNorth",
        monogram: "SN",
        avatar_bg: ColorRgba::rgb(0x2A, 0x14, 0x30),
        audio: "Shibuya Drift · Ambient",
        caption: "Kyoto Rain · Midnight Loop",
    },
    ReelScene {
        title: "Solstice Ridge — Aerial Study",
        handle: "@HighlandFilm",
        monogram: "HF",
        avatar_bg: ColorRgba::rgb(0x14, 0x26, 0x42),
        audio: "Horizon Pulse · Score",
        caption: "Solstice Ridge · Aerial Study",
    },
];

/// Classic full rounded SF/Instagram heart path in a `0 0 24 24` viewBox, shared verbatim by both
/// the filled linear-gradient heart and the pixel-matched stroked outline heart.
pub const HEART_PATH: &str = "M12 21.15 C11.65 21.15 11.32 21.03 11.04 20.82 \
    C7.12 17.88 2.25 14.08 2.25 9.15 C2.25 5.42 5.08 2.85 8.28 2.85 \
    C10.05 2.85 11.34 3.68 12 4.62 C12.66 3.68 13.95 2.85 15.72 2.85 \
    C18.92 2.85 21.75 5.42 21.75 9.15 C21.75 14.08 16.88 17.88 12.96 20.82 \
    C12.68 21.03 12.35 21.15 12 21.15 Z";

/// Diagonal purple-magenta → crimson → coral → amber stops for the Instagram-style gradient heart.
pub const HEART_GRADIENT_STOPS: [(f32, ColorRgba); 4] = [
    (0.00, ColorRgba::rgb(0x9B, 0x2F, 0xFF)),
    (0.42, ColorRgba::rgb(0xF6, 0x2B, 0x66)),
    (0.76, ColorRgba::rgb(0xFF, 0x57, 0x33)),
    (1.00, ColorRgba::rgb(0xFF, 0x9F, 0x1C)),
];

const COMMENT_PATH: &str = "M12 3.2 C6.92 3.2 2.9 6.86 2.9 11.42 C2.9 13.38 3.66 15.18 4.94 16.58 \
    L3.65 20.45 L7.92 19.04 C9.18 19.44 10.56 19.65 12 19.65 \
    C17.08 19.65 21.1 15.99 21.1 11.42 C21.1 6.86 17.08 3.2 12 3.2 Z";

const REPOST_PATHS: &[&str] = &[
    "M17 3.8 L20.4 7.2 L17 10.6",
    "M4.4 11.4 V9.4 C4.4 8.18 5.38 7.2 6.6 7.2 H20.1",
    "M7 20.2 L3.6 16.8 L7 13.4",
    "M19.6 12.6 V14.6 C19.6 15.82 18.62 16.8 17.4 16.8 H3.9",
];

const SHARE_PATHS: &[&str] = &[
    "M21 3.4 L10.2 14.2",
    "M21 3.4 L14.4 20.8 L10.2 14.2 L3.2 9.8 L21 3.4 Z",
];

const BOOKMARK_PATH: &str = "M6 3.5 H18 C18.55 3.5 19 3.95 19 4.5 V20.6 L12 16.1 L5 20.6 V4.5 C5 3.95 5.45 3.5 6 3.5 Z";

const MORE_DOTS_PATH: &str =
    "M5.2 12 A1.7 1.7 0 1 0 8.6 12 A1.7 1.7 0 1 0 5.2 12 Z \
     M10.3 12 A1.7 1.7 0 1 0 13.7 12 A1.7 1.7 0 1 0 10.3 12 Z \
     M15.4 12 A1.7 1.7 0 1 0 18.8 12 A1.7 1.7 0 1 0 15.4 12 Z";

const CHEVRON_LEFT_PATH: &str = "M15 5.5 L8.5 12 L15 18.5";
const PLUS_PATHS: &[&str] = &["M12 5 V19", "M5 12 H19"];

/// Builds the linear-gradient filled heart [`IconSource`] (`(22, 2) -> (2, 22)`).
#[must_use]
pub fn gradient_heart_icon() -> IconSource {
    IconSource::from_linear_gradient_paths(
        24.0,
        24.0,
        (22.0, 2.0),
        (2.0, 22.0),
        &HEART_GRADIENT_STOPS,
        &[HEART_PATH],
    )
    .unwrap_or_default()
}

/// Builds the pixel-matched stroked white outline heart [`IconSource`].
#[must_use]
pub fn stroked_heart_icon() -> IconSource {
    IconSource::from_stroked_paths(24.0, 24.0, 1.9, &[HEART_PATH])
}

/// Builds the speech-bubble comment icon.
#[must_use]
pub fn comment_icon() -> IconSource {
    IconSource::from_stroked_paths(24.0, 24.0, 1.9, &[COMMENT_PATH])
}

/// Builds the repost loop arrows icon.
#[must_use]
pub fn repost_icon() -> IconSource {
    IconSource::from_stroked_paths(24.0, 24.0, 1.9, REPOST_PATHS)
}

/// Builds the angled paper-plane share icon.
#[must_use]
pub fn share_icon() -> IconSource {
    IconSource::from_stroked_paths(24.0, 24.0, 1.9, SHARE_PATHS)
}

/// Builds the outlined bookmark ribbon icon.
#[must_use]
pub fn bookmark_outline_icon() -> IconSource {
    IconSource::from_stroked_paths(24.0, 24.0, 1.9, &[BOOKMARK_PATH])
}

/// Builds the solid filled bookmark ribbon icon in warm amber.
#[must_use]
pub fn bookmark_filled_icon() -> IconSource {
    IconSource::from_filled_paths(24.0, 24.0, &[(BOOKMARK_PATH, ColorRgba::rgb(0xFB, 0xBF, 0x24))])
        .unwrap_or_default()
}

/// Builds the horizontal three-dot overflow icon.
#[must_use]
pub fn more_icon() -> IconSource {
    IconSource::from_filled_paths(24.0, 24.0, &[(MORE_DOTS_PATH, ColorRgba::WHITE)])
        .unwrap_or_default()
}

/// Builds the leading `<` chevron icon for switching to the previous Reel (mirrors in RTL).
#[must_use]
pub fn chevron_left_icon() -> IconSource {
    match IconSource::from_stroked_paths(24.0, 24.0, 2.2, &[CHEVRON_LEFT_PATH]) {
        IconSource::Picture { picture, .. } => IconSource::Picture {
            picture,
            mirror_rtl: true,
        },
        other => other,
    }
}

/// Builds the trailing `+` icon for cycling to the next Reel.
#[must_use]
pub fn plus_icon() -> IconSource {
    IconSource::from_stroked_paths(24.0, 24.0, 2.2, PLUS_PATHS)
}

/// Renders the hero flying gradient heart (`px × px`) with subtle warm ambient glow.
#[must_use]
pub fn hero_heart_view(compact: impl Fn() -> bool + 'static) -> AnyView {
    let heart = gradient_heart_icon();
    Node::new()
        .style(move || {
            let sz = if compact() { 70.0 } else { 104.0 };
            TypedStyle::new()
                .width_px(104.0)
                .height_px(104.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .scale(sz / 104.0)
                .drop_shadow(0.0, 10.0, 22.0, ColorRgba::rgba(0xF6, 0x2B, 0x66, 0x48))
                .pointer_events(PointerEvents::None)
        })
        .child(
            Icon::new(heart)
                .size(IconSize::Px(104.0))
                .nv_style(
                    TypedStyle::new()
                        .width_px(104.0)
                        .height_px(104.0)
                        .pointer_events(PointerEvents::None),
                ),
        )
        .into_any_view()
}

fn filled_layer_svg(vb_w: f32, vb_h: f32, layers: &[(&str, ColorRgba)]) -> AnyView {
    let src = IconSource::from_filled_paths(vb_w, vb_h, layers).unwrap_or_default();
    Icon::new(src)
        .size(IconSize::Px(vb_w.max(vb_h)))
        .nv_style(
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .width_pct(100.0)
                .height_pct(100.0)
                .pointer_events(PointerEvents::None),
        )
        .into_any_view()
}

/// Scene 0: Iconic split-world doorway ("Dark Matter — Season 2, Episode 1") — arctic teal/slate
/// left chamber with cool flashlight beam vs. warm amber/ochre right chamber with warm beam and
/// sharp obsidian vertical center divider.
fn dark_matter_poster() -> AnyView {
    let left_layers: &[(&str, ColorRgba)] = &[
        ("M0 0 H180 V380 H0 Z", ColorRgba::rgba(0x07, 0x12, 0x1A, 0x00)),
        ("M0 0 H34 V380 H0 Z", ColorRgba::rgba(0x05, 0x0E, 0x15, 0x9C)),
        ("M34 32 H180 V62 H34 Z", ColorRgba::rgba(0x0A, 0x20, 0x2E, 0x92)),
        ("M52 62 H180 V88 H52 Z", ColorRgba::rgba(0x11, 0x30, 0x42, 0x7A)),
        ("M34 32 H54 V342 H34 Z", ColorRgba::rgba(0x0B, 0x22, 0x31, 0xA8)),
        ("M54 62 H70 V320 H54 Z", ColorRgba::rgba(0x16, 0x3B, 0x4E, 0x80)),
        ("M0 304 L180 288 V380 H0 Z", ColorRgba::rgba(0x06, 0x11, 0x19, 0xC8)),
        ("M0 356 L180 296 V336 L0 374 Z", ColorRgba::rgba(0x6D, 0xA8, 0xBD, 0x2A)),
        // Three feathered volumetric flashlight cones extending edge-to-edge (`x = 0`).
        ("M112 207 L0 94 V276 L112 216 Z", ColorRgba::rgba(0xB8, 0xE6, 0xF5, 0x1E)),
        ("M112 208 L0 128 V248 L112 215 Z", ColorRgba::rgba(0xD4, 0xF2, 0xFC, 0x26)),
        ("M112 209 L0 160 V224 L112 214 Z", ColorRgba::rgba(0xEC, 0xFA, 0xFF, 0x2C)),
        // Sculpted coat-draped silhouette facing left with extended flashlight arm.
        ("M144.5 161 A10.5 12.5 0 1 0 165.5 161 A10.5 12.5 0 1 0 144.5 161 Z", ColorRgba::rgb(0x07, 0x11, 0x19)),
        ("M149 172 H161 L164 177 C170 179 175 184 176 194 L178 268 C172 271 164 271 155 270 C145 271 136 270 131 267 L135 214 L112 216 L110 207 L136 198 L139 183 C141 178 145 175 149 172 Z", ColorRgba::rgb(0x06, 0x0F, 0x17)),
        ("M139 266 H153 L149 322 H137 C135 322 134 320 136 318 Z M157 266 H171 L175 322 H162 Z", ColorRgba::rgb(0x05, 0x0C, 0x13)),
        ("M104 211 A6.5 6.5 0 1 0 117 211 A6.5 6.5 0 1 0 104 211 Z", ColorRgba::rgba(0xC8, 0xF4, 0xFF, 0x45)),
        ("M107.5 211 A3.5 3.5 0 1 0 114.5 211 A3.5 3.5 0 1 0 107.5 211 Z", ColorRgba::rgba(0xF0, 0xFC, 0xFF, 0xF2)),
        ("M174 0 H180 V380 H174 Z", ColorRgba::rgba(0x7E, 0xC4, 0xDA, 0x30)),
    ];

    let right_layers: &[(&str, ColorRgba)] = &[
        ("M146 0 H180 V380 H146 Z", ColorRgba::rgba(0x16, 0x09, 0x03, 0x9C)),
        ("M0 32 H146 V62 H0 Z", ColorRgba::rgba(0x2E, 0x14, 0x06, 0x8A)),
        ("M0 62 H128 V88 H0 Z", ColorRgba::rgba(0x52, 0x27, 0x0B, 0x6E)),
        ("M126 32 H146 V342 H126 Z", ColorRgba::rgba(0x2D, 0x14, 0x06, 0xA4)),
        ("M110 62 H126 V320 H110 Z", ColorRgba::rgba(0x5C, 0x2C, 0x0D, 0x7A)),
        ("M0 288 L180 304 V380 H0 Z", ColorRgba::rgba(0x17, 0x0A, 0x03, 0xC6)),
        ("M0 296 L180 356 V374 L0 336 Z", ColorRgba::rgba(0xF5, 0xA2, 0x45, 0x2C)),
        // Three feathered volumetric warm flashlight cones extending edge-to-edge (`x = 180`).
        ("M68 207 L180 94 V276 L68 216 Z", ColorRgba::rgba(0xFF, 0xC4, 0x70, 0x22)),
        ("M68 208 L180 128 V248 L68 215 Z", ColorRgba::rgba(0xFF, 0xDB, 0x99, 0x28)),
        ("M68 209 L180 160 V224 L68 214 Z", ColorRgba::rgba(0xFF, 0xEE, 0xC6, 0x30)),
        // Mirrored coat-draped silhouette facing right with extended flashlight arm.
        ("M14.5 161 A10.5 12.5 0 1 0 35.5 161 A10.5 12.5 0 1 0 14.5 161 Z", ColorRgba::rgb(0x16, 0x09, 0x03)),
        ("M19 172 H31 C35 175 39 178 41 183 L44 198 L70 207 L68 216 L45 214 L49 267 C44 270 35 271 25 270 C16 271 8 271 2 268 L4 194 C5 184 10 179 16 177 Z", ColorRgba::rgb(0x14, 0x08, 0x03)),
        ("M9 266 H23 L18 322 H5 Z M27 266 H41 L44 318 C46 320 45 322 43 322 H31 Z", ColorRgba::rgb(0x11, 0x06, 0x02)),
        ("M63 211 A6.5 6.5 0 1 0 76 211 A6.5 6.5 0 1 0 63 211 Z", ColorRgba::rgba(0xFF, 0xDC, 0x9E, 0x4A)),
        ("M65.5 211 A3.5 3.5 0 1 0 72.5 211 A3.5 3.5 0 1 0 65.5 211 Z", ColorRgba::rgba(0xFF, 0xF6, 0xDC, 0xF5)),
        ("M0 0 H6 V380 H0 Z", ColorRgba::rgba(0xFF, 0xB8, 0x5C, 0x34)),
    ];

    let left_world = Node::new()
        .style(
            TypedStyle::new()
                .position_relative()
                .flex_grow(1.0)
                .height_pct(100.0)
                .linear_gradient(
                    165.0,
                    vec![
                        GradientStop::new(0.0, ColorRgba::rgb(0x07, 0x12, 0x1A)),
                        GradientStop::new(0.48, ColorRgba::rgb(0x18, 0x3E, 0x52)),
                        GradientStop::new(0.86, ColorRgba::rgb(0x5B, 0x8D, 0xA0)),
                        GradientStop::new(1.0, ColorRgba::rgb(0x12, 0x2C, 0x3B)),
                    ],
                )
                .overflow(Overflow::Hidden),
        )
        .child(
            Node::new().style(
                TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_right_px(0.0)
                    .inset_bottom_px(0.0)
                    .inset_left_px(0.0)
                    .radial_gradient(
                        0.72,
                        0.46,
                        0.68,
                        vec![
                            GradientStop::new(0.0, ColorRgba::rgba(0x98, 0xD6, 0xEA, 0x55)),
                            GradientStop::new(0.55, ColorRgba::rgba(0x2F, 0x6B, 0x84, 0x24)),
                            GradientStop::new(1.0, ColorRgba::rgba(0x07, 0x12, 0x1A, 0x00)),
                        ],
                    ),
            ),
        )
        .child(filled_layer_svg(180.0, 380.0, left_layers));

    let right_world = Node::new()
        .style(
            TypedStyle::new()
                .position_relative()
                .flex_grow(1.0)
                .height_pct(100.0)
                .linear_gradient(
                    195.0,
                    vec![
                        GradientStop::new(0.0, ColorRgba::rgb(0x18, 0x0B, 0x04)),
                        GradientStop::new(0.46, ColorRgba::rgb(0x75, 0x3D, 0x13)),
                        GradientStop::new(0.84, ColorRgba::rgb(0xE5, 0x87, 0x2B)),
                        GradientStop::new(1.0, ColorRgba::rgb(0x3B, 0x1C, 0x08)),
                    ],
                )
                .overflow(Overflow::Hidden),
        )
        .child(
            Node::new().style(
                TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_right_px(0.0)
                    .inset_bottom_px(0.0)
                    .inset_left_px(0.0)
                    .radial_gradient(
                        0.28,
                        0.46,
                        0.68,
                        vec![
                            GradientStop::new(0.0, ColorRgba::rgba(0xFF, 0xC9, 0x78, 0x5E)),
                            GradientStop::new(0.55, ColorRgba::rgba(0xC2, 0x64, 0x1A, 0x28)),
                            GradientStop::new(1.0, ColorRgba::rgba(0x18, 0x0B, 0x04, 0x00)),
                        ],
                    ),
            ),
        )
        .child(filled_layer_svg(180.0, 380.0, right_layers));

    let center_divider = Node::new().style(
        TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left(nativeview_abi::Dimension::Percent(50.0))
            .translate_x(-1.5)
            .width_px(3.0)
            .bg(ColorRgba::rgb(0x05, 0x07, 0x0A))
            .pointer_events(PointerEvents::None),
    );

    Node::new()
        .test_id("like-burst-dark-matter-poster")
        .style(
            TypedStyle::row()
                .direction(LayoutDirection::Ltr)
                .position_relative()
                .width_pct(100.0)
                .height_pct(100.0)
                .overflow(Overflow::Hidden)
                .pointer_events(PointerEvents::None),
        )
        .children((left_world, right_world, center_divider))
        .into_any_view()
}

/// Scene 1: "Kyoto Rain — Midnight Loop" — deep indigo rain reflections, glowing neon rose and
/// amber signage columns, and architectural wooden eaves.
fn kyoto_rain_poster() -> AnyView {
    let layers: &[(&str, ColorRgba)] = &[
        ("M0 110 H96 V380 H0 Z", ColorRgba::rgb(0x0D, 0x11, 0x26)),
        ("M258 92 H360 V380 H258 Z", ColorRgba::rgb(0x0B, 0x0F, 0x22)),
        ("M0 92 Q64 114 134 118 L126 130 Q58 124 0 108 Z", ColorRgba::rgb(0x07, 0x09, 0x16)),
        ("M360 76 Q296 102 224 108 L234 120 Q300 112 360 92 Z", ColorRgba::rgb(0x07, 0x09, 0x16)),
        ("M0 162 Q52 174 108 176 L104 185 Q48 182 0 172 Z", ColorRgba::rgb(0x09, 0x0C, 0x1C)),
        ("M58 128 H84 V224 H58 Z", ColorRgba::rgba(0xF4, 0x3F, 0x5E, 0xD8)),
        ("M64 138 H78 V214 H64 Z", ColorRgba::rgba(0xFF, 0xC2, 0xD1, 0x90)),
        ("M276 118 H304 V216 H276 Z", ColorRgba::rgba(0xF5, 0x9E, 0x0B, 0xD6)),
        ("M282 128 H298 V206 H282 Z", ColorRgba::rgba(0xFE, 0xF3, 0xC7, 0x8A)),
        ("M116 142 A11 14 0 1 0 138 142 A11 14 0 1 0 116 142 Z", ColorRgba::rgb(0xFB, 0x71, 0x85)),
        ("M222 134 A11 14 0 1 0 244 134 A11 14 0 1 0 222 134 Z", ColorRgba::rgb(0xFB, 0xBF, 0x24)),
        ("M0 264 H360 V380 H0 Z", ColorRgba::rgba(0x07, 0x0A, 0x17, 0xD8)),
        ("M54 274 H92 V284 H54 Z M48 294 H96 V305 H48 Z M58 318 H88 V328 H58 Z", ColorRgba::rgba(0xF4, 0x3F, 0x5E, 0x4E)),
        ("M268 272 H308 V282 H268 Z M264 294 H314 V304 H264 Z M274 316 H302 V326 H274 Z", ColorRgba::rgba(0xF5, 0x9E, 0x0B, 0x48)),
        ("M148 286 H212 V294 H148 Z M136 310 H224 V318 H136 Z", ColorRgba::rgba(0x81, 0x8C, 0xF8, 0x2A)),
        ("M42 26 L36 68 H38 L44 26 Z M118 40 L112 88 H114 L120 40 Z M184 18 L178 72 H180 L186 18 Z \
          M244 46 L238 96 H240 L246 46 Z M312 22 L306 76 H308 L314 22 Z \
          M152 146 L146 204 H148 L154 146 Z M208 164 L202 222 H204 L210 164 Z", ColorRgba::rgba(0xE0, 0xE7, 0xFF, 0x38)),
    ];

    Node::new()
        .style(
            TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .height_pct(100.0)
                .linear_gradient(
                    180.0,
                    vec![
                        GradientStop::new(0.0, ColorRgba::rgb(0x06, 0x09, 0x19)),
                        GradientStop::new(0.45, ColorRgba::rgb(0x13, 0x1B, 0x3A)),
                        GradientStop::new(0.74, ColorRgba::rgb(0x28, 0x17, 0x3A)),
                        GradientStop::new(1.0, ColorRgba::rgb(0x08, 0x0B, 0x18)),
                    ],
                )
                .overflow(Overflow::Hidden)
                .pointer_events(PointerEvents::None),
        )
        .child(
            Node::new().style(
                TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_right_px(0.0)
                    .inset_bottom_px(0.0)
                    .inset_left_px(0.0)
                    .radial_gradient(
                        0.22,
                        0.48,
                        0.42,
                        vec![
                            GradientStop::new(0.0, ColorRgba::rgba(0xF4, 0x3F, 0x5E, 0x48)),
                            GradientStop::new(1.0, ColorRgba::rgba(0xF4, 0x3F, 0x5E, 0x00)),
                        ],
                    ),
            ),
        )
        .child(filled_layer_svg(360.0, 380.0, layers))
        .into_any_view()
}

/// Scene 2: "Solstice Ridge — Aerial Study" — deep midnight cobalt peaks with coral-gold alpenglow.
fn solstice_ridge_poster() -> AnyView {
    let layers: &[(&str, ColorRgba)] = &[
        ("M58 46 A1.5 1.5 0 1 0 61 46 A1.5 1.5 0 1 0 58 46 Z \
          M142 32 A1.8 1.8 0 1 0 145.6 32 A1.8 1.8 0 1 0 142 32 Z \
          M248 54 A1.4 1.4 0 1 0 250.8 54 A1.4 1.4 0 1 0 248 54 Z \
          M308 38 A1.6 1.6 0 1 0 311.2 38 A1.6 1.6 0 1 0 308 38 Z", ColorRgba::rgba(0xE2, 0xE8, 0xF0, 0x88)),
        ("M0 214 L74 166 L146 198 L224 148 L302 186 L360 158 V380 H0 Z", ColorRgba::rgb(0x2D, 0x37, 0x5A)),
        ("M224 148 L252 170 L228 176 Z M74 166 L98 184 L78 188 Z", ColorRgba::rgba(0xF6, 0xAD, 0x67, 0xA8)),
        ("M0 256 L58 202 L126 238 L194 182 L276 236 L336 196 L360 214 V380 H0 Z", ColorRgba::rgb(0x16, 0x22, 0x3D)),
        ("M194 182 L224 214 L198 220 Z M58 202 L82 224 L62 228 Z", ColorRgba::rgba(0xE0, 0x7A, 0x5F, 0x80)),
        ("M0 296 L92 246 L186 292 L284 242 L360 282 V380 H0 Z", ColorRgba::rgb(0x09, 0x10, 0x20)),
    ];

    Node::new()
        .style(
            TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .height_pct(100.0)
                .linear_gradient(
                    180.0,
                    vec![
                        GradientStop::new(0.0, ColorRgba::rgb(0x08, 0x14, 0x2B)),
                        GradientStop::new(0.38, ColorRgba::rgb(0x1B, 0x35, 0x5E)),
                        GradientStop::new(0.62, ColorRgba::rgb(0xC9, 0x5B, 0x48)),
                        GradientStop::new(0.76, ColorRgba::rgb(0xF4, 0xA2, 0x59)),
                        GradientStop::new(1.0, ColorRgba::rgb(0x09, 0x10, 0x20)),
                    ],
                )
                .overflow(Overflow::Hidden)
                .pointer_events(PointerEvents::None),
        )
        .child(
            Node::new().style(
                TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_right_px(0.0)
                    .inset_bottom_px(0.0)
                    .inset_left_px(0.0)
                    .radial_gradient(
                        0.55,
                        0.60,
                        0.55,
                        vec![
                            GradientStop::new(0.0, ColorRgba::rgba(0xFF, 0xC8, 0x7C, 0x62)),
                            GradientStop::new(1.0, ColorRgba::rgba(0xFF, 0xC8, 0x7C, 0x00)),
                        ],
                    ),
            ),
        )
        .child(filled_layer_svg(360.0, 380.0, layers))
        .into_any_view()
}

/// Renders the atmospheric pure-vector poster scene for `reel_idx % REEL_COUNT`.
#[must_use]
pub fn poster_artwork_view(reel_idx: usize) -> AnyView {
    match reel_idx % REEL_COUNT {
        0 => dark_matter_poster(),
        1 => kyoto_rain_poster(),
        _ => solstice_ridge_poster(),
    }
}

/// Compact zero-CPU gallery preview card showing an aspect-locked miniature Reel frame with the
/// split-world doorway scene, glowing tilted gradient heart, and miniature action rail.
#[must_use]
pub fn preview_artwork() -> AnyView {
    let mini_rail = Node::new()
        .style(
            TypedStyle::col()
                .position_absolute()
                .inset_right_px(10.0)
                .inset_bottom_px(14.0)
                .gap(7.0)
                .align_items(FlexAlign::Center)
                .pointer_events(PointerEvents::None),
        )
        .children((
            Icon::new(gradient_heart_icon())
                .size(IconSize::Px(16.0))
                .nv_style(TypedStyle::new().width_px(16.0).height_px(16.0)),
            Icon::new(comment_icon())
                .size(IconSize::Px(15.0))
                .tint(ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0xD8))
                .nv_style(TypedStyle::new().width_px(15.0).height_px(15.0)),
            Icon::new(share_icon())
                .size(IconSize::Px(15.0))
                .tint(ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0xD8))
                .nv_style(TypedStyle::new().width_px(15.0).height_px(15.0)),
        ));

    let hero_heart = Node::new()
        .style(
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .pointer_events(PointerEvents::None),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .rotate(-14.0)
                        .translate(-12.0, -10.0)
                        .drop_shadow(0.0, 8.0, 16.0, ColorRgba::rgba(0xF6, 0x2B, 0x66, 0x52)),
                )
                .child(
                    Icon::new(gradient_heart_icon())
                        .size(IconSize::Px(56.0))
                        .nv_style(TypedStyle::new().width_px(56.0).height_px(56.0)),
                ),
        );

    // Aspect-locked poster (`360:380`) inside a sleek miniature Reel phone frame so both halves
    // match their `180×380` SVG viewBox with zero gaps or floating cutouts at every card width.
    let reel_frame = Node::new()
        .style(
            TypedStyle::col()
                .position_relative()
                .width_px(196.0)
                .height_px(286.0)
                .radius(22.0)
                .border(1.0, ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0x1E))
                .bg(ColorRgba::BLACK)
                .justify_content(FlexJustify::Center)
                .align_items(FlexAlign::Center)
                .overflow(Overflow::Hidden),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .position_relative()
                        .width_pct(100.0)
                        .aspect_ratio(360.0 / 380.0)
                        .overflow(Overflow::Hidden),
                )
                .child(dark_matter_poster()),
        )
        .child(hero_heart)
        .child(mini_rail);

    Node::new()
        .test_id("like-burst-preview")
        .style(
            TypedStyle::row()
                .position_relative()
                .width_pct(100.0)
                .height_pct(100.0)
                .min_height_px(240.0)
                .bg(ColorRgba::rgb(0x0A, 0x0C, 0x10))
                .overflow(Overflow::Hidden)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center),
        )
        .child(reel_frame)
        .into_any_view()
}
