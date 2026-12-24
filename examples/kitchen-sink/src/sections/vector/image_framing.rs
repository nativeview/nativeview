//! Image framing card: one generated 4x2 "sheet" shown whole, as a sprite-sheet frame, as a
//! cropped avatar, aligned with `position`, and with a view box reaching past the image. Used for
//! live verification of `view_box` / `position` on every host.

use std::sync::LazyLock;

use nativeview_image::encode_rgba_png;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{
    use_theme, Button, ButtonSize, ButtonVariant, Image, ImageFit, ImageSampling, ImageSrc,
    ObjectPosition, ViewBox,
};
use nativeview_view::{component, view, View};

use crate::i18n_copy::copy;
use crate::sections::animation_card::row;
use crate::sections::DemoStage;
use crate::shell::AppHandle;

const CELL: u32 = 32;
const COLS: u32 = 4;
const ROWS: u32 = 2;
const HUES: [[u8; 3]; 8] = [
    [229, 57, 53],
    [251, 140, 0],
    [253, 216, 53],
    [67, 160, 71],
    [0, 172, 193],
    [30, 136, 229],
    [94, 53, 177],
    [216, 27, 96],
];

/// `data:` URI of a 128x64 PNG: eight 32x32 cells, each a solid colour with `index + 1` white pips along its
/// bottom edge and a white top-left corner mark, so crops and frame numbers read at a glance.
#[expect(clippy::expect_used, reason = "the size of the sheet is a constant")]
static SHEET: LazyLock<String> = LazyLock::new(|| {
    let (w, h) = (CELL * COLS, CELL * ROWS);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (cx, cy) = (x % CELL, y % CELL);
            let index = (y / CELL) * COLS + x / CELL;
            let corner = cx < 6 && cy < 6;
            let pip = (22..28).contains(&cy) && cx >= 2 && (cx - 2) % 4 < 2 && (cx - 2) / 4 <= index;
            let [r, g, b] = if corner || pip { [255, 255, 255] } else { HUES[index as usize] };
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    let png = encode_rgba_png(w, h, &rgba).expect("encode sheet");
    format!("data:image/png;base64,{}", base64(&png))
});

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if i <= chunk.len() { TABLE[(n >> shift & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn sheet() -> ImageSrc {
    ImageSrc::Url(SHEET.clone())
}

fn framed_box(w: f32, h: f32) -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .width_px(w)
        .height_px(h)
        .bg(theme.surface.sunken)
        .border(1.0, theme.border.subtle)
}

/// Image framing card of the Vector & media section.
#[component]
pub fn ImageFramingCard(handle: AppHandle) -> impl View {
    let pseudo = move || handle.read_state().pseudo_locale;
    let t = move |s: &'static str| move || copy(s, pseudo());
    let frame = LocalSignal::new(5u32);

    view! {
        DemoStage(test_id: "ks-image-framing-card", title: t("Image Framing")) {
            Text(
                t("view_box picks the part of an image that is shown (CSS object-view-box); position aligns the fitted image (object-position)."),
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.tertiary),
            )
            Node(style: row().gap(16.0)) {
                Image(
                    test_id: "ks-framing-sheet",
                    src: sheet,
                    alt: t("Sprite sheet"),
                    fit: ImageFit::Contain,
                    sampling: ImageSampling::Nearest,
                    nv_style: move || framed_box(128.0, 64.0),
                )
                Image(
                    test_id: "ks-framing-sprite",
                    src: sheet,
                    alt: move || format!("Frame {}", frame.get() + 1),
                    fit: ImageFit::Contain,
                    sampling: ImageSampling::Nearest,
                    view_box: move || ViewBox::grid_cell(COLS, ROWS, frame.get() % COLS, frame.get() / COLS),
                    nv_style: move || framed_box(64.0, 64.0),
                )
                Button(
                    test_id: "ks-framing-next",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| frame.set((frame.peek() + 1) % (COLS * ROWS)),
                ) {
                    Text(move || format!("{} {}", copy("Frame", pseudo()), frame.get() + 1))
                }
                Image(
                    test_id: "ks-framing-avatar",
                    src: sheet,
                    alt: t("Cropped avatar"),
                    fit: ImageFit::Cover,
                    sampling: ImageSampling::Nearest,
                    view_box: ViewBox::from_px(16.0, 0.0, 48.0, 32.0, 128.0, 64.0),
                    nv_style: move || framed_box(56.0, 56.0).radius(28.0),
                )
            }
            Node(style: row().gap(16.0)) {
                for pos in [("left", ObjectPosition::LEFT), ("center", ObjectPosition::CENTER), ("right", ObjectPosition::RIGHT)] key |&(id, _)| id {
                    Image(
                        test_id: format!("ks-framing-pos-{}", pos.peek().0),
                        src: sheet,
                        alt: format!("Aligned {}", pos.peek().0),
                        fit: ImageFit::Contain,
                        sampling: ImageSampling::Nearest,
                        position: pos.peek().1,
                        nv_style: move || framed_box(112.0, 40.0),
                    )
                }
                Image(
                    test_id: "ks-framing-past",
                    src: sheet,
                    alt: t("View box wider than the image"),
                    fit: ImageFit::Contain,
                    sampling: ImageSampling::Nearest,
                    view_box: ViewBox::new(-0.25, 0.0, 1.5, 1.0),
                    nv_style: move || framed_box(112.0, 40.0),
                )
            }
        }
    }
}
