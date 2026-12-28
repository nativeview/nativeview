//! Self-contained stylized vector portrait avatars (`64×64` viewBox) for the mobile-craft demo.
//!
//! Zero external URLs or raster bitmaps: every avatar is a lightweight, clipped [`SvgPicture`]
//! with soft radial pastel backdrops and layered vector facial geometry cached once via
//! [`LazyLock`] so Skia, Web, Apple, Android, and Flutter render identically without re-parsing
//! or re-hashing on reactive updates.

use std::sync::{Arc, LazyLock};

use nativeview_abi::ColorRgba;
use nativeview_ui::nativeview_svg::{
    Affine2D, FillRule, GradientStop, LinearGradient, RadialGradient, SpreadMethod, StrokeCap,
    StrokeJoin, SvgItem, SvgPicture, VectorPathCmd, VectorShape, parse_svg_path_data,
};

const AVATAR_VIEW_BOX: (f32, f32, f32, f32) = (0.0, 0.0, 64.0, 64.0);

#[inline]
const fn rgb(r: u8, g: u8, b: u8) -> ColorRgba {
    ColorRgba::rgb(r, g, b)
}

#[inline]
const fn rgba(r: u8, g: u8, b: u8, a: u8) -> ColorRgba {
    ColorRgba::rgba(r, g, b, a)
}

fn filled(d: &str, color: ColorRgba) -> SvgItem {
    SvgItem::Shape(VectorShape::filled(parse_svg_path_data(d), color))
}

fn stroked(d: &str, color: ColorRgba, width: f32) -> SvgItem {
    SvgItem::Shape(
        VectorShape::stroked(parse_svg_path_data(d), color, width)
            .with_stroke_cap(StrokeCap::Round)
            .with_stroke_join(StrokeJoin::Round),
    )
}

fn circle_cmds(cx: f32, cy: f32, r: f32) -> Vec<VectorPathCmd> {
    let k = r * 0.552_284_8;
    vec![
        VectorPathCmd::MoveTo(cx, cy - r),
        VectorPathCmd::CubicTo(cx + k, cy - r, cx + r, cy - k, cx + r, cy),
        VectorPathCmd::CubicTo(cx + r, cy + k, cx + k, cy + r, cx, cy + r),
        VectorPathCmd::CubicTo(cx - k, cy + r, cx - r, cy + k, cx - r, cy),
        VectorPathCmd::CubicTo(cx - r, cy - k, cx - k, cy - r, cx, cy - r),
        VectorPathCmd::Close,
    ]
}

fn ellipse_cmds(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<VectorPathCmd> {
    let kx = rx * 0.552_284_8;
    let ky = ry * 0.552_284_8;
    vec![
        VectorPathCmd::MoveTo(cx, cy - ry),
        VectorPathCmd::CubicTo(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy),
        VectorPathCmd::CubicTo(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry),
        VectorPathCmd::CubicTo(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy),
        VectorPathCmd::CubicTo(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry),
        VectorPathCmd::Close,
    ]
}

fn linear_filled(
    d: &str,
    p1: (f32, f32),
    p2: (f32, f32),
    top: ColorRgba,
    bot: ColorRgba,
) -> SvgItem {
    let grad = LinearGradient {
        x1: p1.0,
        y1: p1.1,
        x2: p2.0,
        y2: p2.1,
        stops: Arc::from([GradientStop::new(0.0, top), GradientStop::new(1.0, bot)]),
        spread: SpreadMethod::Pad,
        transform: Affine2D::IDENTITY,
    };
    SvgItem::Shape(VectorShape::filled_gradient(parse_svg_path_data(d), grad))
}

fn backdrop_circle(center: ColorRgba, mid: ColorRgba, edge: ColorRgba) -> SvgItem {
    let grad = RadialGradient {
        cx: 32.0,
        cy: 30.0,
        r: 34.0,
        fx: 28.0,
        fy: 22.0,
        fr: 0.0,
        stops: Arc::from([
            GradientStop::new(0.0, center),
            GradientStop::new(0.66, mid),
            GradientStop::new(1.0, edge),
        ]),
        spread: SpreadMethod::Pad,
        transform: Affine2D::IDENTITY,
    };
    SvgItem::Shape(VectorShape::filled_gradient(circle_cmds(32.0, 32.0, 32.0), grad))
}

fn push_ears_and_neck(
    out: &mut Vec<SvgItem>,
    ear_col: ColorRgba,
    neck_col: ColorRgba,
    shirt_col: ColorRgba,
) {
    out.push(SvgItem::Shape(VectorShape::filled(
        ellipse_cmds(17.6, 36.2, 3.0, 4.4),
        ear_col,
    )));
    out.push(SvgItem::Shape(VectorShape::filled(
        ellipse_cmds(46.4, 36.2, 3.0, 4.4),
        ear_col,
    )));
    out.push(filled(
        "M26.5 47.0 H37.5 V57.5 C37.5 60.5 26.5 60.5 26.5 57.5 Z",
        neck_col,
    ));
    out.push(filled(
        "M14.0 64.0 C15.8 56.8 22.2 53.8 32.0 53.8 C41.8 53.8 48.2 56.8 50.0 64.0 Z",
        shirt_col,
    ));
}

fn face_oval(top_col: ColorRgba, bot_col: ColorRgba, rx: f32, ry: f32, cy: f32) -> SvgItem {
    let grad = RadialGradient {
        cx: 32.0,
        cy: cy - 3.5,
        r: ry * 1.15,
        fx: 29.0,
        fy: cy - 6.5,
        fr: 0.0,
        stops: Arc::from([
            GradientStop::new(0.0, top_col),
            GradientStop::new(0.72, top_col),
            GradientStop::new(1.0, bot_col),
        ]),
        spread: SpreadMethod::Pad,
        transform: Affine2D::IDENTITY,
    };
    SvgItem::Shape(VectorShape::filled_gradient(
        ellipse_cmds(32.0, cy, rx, ry),
        grad,
    ))
}

fn push_cheeks(out: &mut Vec<SvgItem>, y: f32, col: ColorRgba) {
    out.push(SvgItem::Shape(VectorShape::filled(
        ellipse_cmds(22.6, y, 3.6, 2.2),
        col,
    )));
    out.push(SvgItem::Shape(VectorShape::filled(
        ellipse_cmds(41.4, y, 3.6, 2.2),
        col,
    )));
}

fn push_eyes(out: &mut Vec<SvgItem>, y: f32, spread: f32, iris_col: ColorRgba) {
    for sx in [-1.0_f32, 1.0_f32] {
        let cx = 32.0 + sx * spread;
        // Sclera
        out.push(SvgItem::Shape(VectorShape::filled(
            ellipse_cmds(cx, y, 3.1, 2.7),
            rgb(255, 255, 255),
        )));
        // Iris
        out.push(SvgItem::Shape(VectorShape::filled(
            circle_cmds(cx, y + 0.1, 2.0),
            iris_col,
        )));
        // Pupil
        out.push(SvgItem::Shape(VectorShape::filled(
            circle_cmds(cx, y + 0.15, 1.05),
            rgb(24, 26, 32),
        )));
        // Specular catchlight
        out.push(SvgItem::Shape(VectorShape::filled(
            circle_cmds(cx - 0.75, y - 0.7, 0.62),
            rgb(255, 255, 255),
        )));
    }
}

fn push_round_glasses(
    out: &mut Vec<SvgItem>,
    y: f32,
    spread: f32,
    r: f32,
    frame_col: ColorRgba,
    stroke_w: f32,
) {
    let lens_fill = rgba(255, 255, 255, 58);
    for sx in [-1.0_f32, 1.0_f32] {
        let cx = 32.0 + sx * spread;
        out.push(SvgItem::Shape(
            VectorShape::filled(circle_cmds(cx, y, r), lens_fill)
                .with_stroke(frame_col, stroke_w)
                .with_stroke_cap(StrokeCap::Round)
                .with_stroke_join(StrokeJoin::Round),
        ));
    }
    let bridge_cmds = vec![
        VectorPathCmd::MoveTo(32.0 - spread + r, y - 0.3),
        VectorPathCmd::QuadTo(32.0, y - 1.5, 32.0 + spread - r, y - 0.3),
    ];
    out.push(SvgItem::Shape(
        VectorShape::stroked(bridge_cmds, frame_col, stroke_w * 0.92)
            .with_stroke_cap(StrokeCap::Round)
            .with_stroke_join(StrokeJoin::Round),
    ));
}

fn clipped_avatar(items: Vec<SvgItem>) -> SvgPicture {
    let clip = SvgItem::Clip {
        path: Arc::from(circle_cmds(32.0, 32.0, 32.0)),
        fill_rule: FillRule::NonZero,
        children: Arc::from(items),
    };
    SvgPicture::from_items(AVATAR_VIEW_BOX, vec![clip])
}

/// **Ines**: warm pink pastel backdrop (`#FFB5C8`), wavy chestnut hair, pink-rimmed glasses,
/// blue-grey eyes, soft freckles, and a warm smile.
#[must_use]
pub fn avatar_ines() -> SvgPicture {
    static PIC: LazyLock<SvgPicture> = LazyLock::new(|| {
        let mut items = Vec::with_capacity(28);
        items.push(backdrop_circle(
            rgb(255, 206, 220),
            rgb(255, 181, 200),
            rgb(248, 152, 179),
        ));

        // Flowing wavy chestnut back hair framing the cheeks and curling beneath the chin.
        items.push(linear_filled(
            "M15.8 25.5 C13.6 33.5 11.4 43.2 14.2 51.0 C15.8 55.2 20.6 56.4 24.4 54.6 C27.2 56.2 36.8 56.2 39.6 54.6 C43.4 56.4 48.2 55.2 49.8 51.0 C52.6 43.2 50.4 33.5 48.2 25.5 C46.4 16.5 40.4 11.8 32.0 11.8 C23.6 11.8 17.6 16.5 15.8 25.5 Z",
            (32.0, 12.0),
            (32.0, 56.0),
            rgb(122, 80, 44),
            rgb(76, 46, 24),
        ));

        // Neck & soft rose sweater peeking cleanly at the base.
        items.push(filled(
            "M27.4 46.8 H36.6 V56.5 C36.6 59.0 27.4 59.0 27.4 56.5 Z",
            rgb(232, 184, 156),
        ));
        items.push(filled(
            "M17.5 64.0 C19.5 57.8 24.5 55.2 32.0 55.2 C39.5 55.2 44.5 57.8 46.5 64.0 Z",
            rgb(236, 122, 156),
        ));

        // Soft warm oval face + rosy cheeks + delicate freckles.
        items.push(face_oval(rgb(253, 225, 206), rgb(239, 190, 162), 13.8, 16.2, 34.8));
        push_cheeks(&mut items, 39.4, rgba(242, 130, 154, 88));
        for (fx, fy) in [(22.4, 38.6), (24.5, 39.6), (39.5, 39.6), (41.6, 38.6)] {
            items.push(SvgItem::Shape(VectorShape::filled(
                circle_cmds(fx, fy, 0.55),
                rgba(182, 118, 86, 130),
            )));
        }

        // Soft chestnut brows, blue-grey eyes, pink-rimmed glasses, nose, and warm smile.
        items.push(stroked("M21.8 30.2 Q25.6 28.4 29.0 29.8", rgb(118, 78, 46), 1.45));
        items.push(stroked("M35.0 29.8 Q38.4 28.4 42.2 30.2", rgb(118, 78, 46), 1.45));
        push_eyes(&mut items, 35.0, 6.2, rgb(82, 128, 146));
        push_round_glasses(&mut items, 35.4, 6.3, 5.1, rgb(234, 92, 142), 1.55);
        items.push(stroked("M30.8 40.4 Q32.0 41.3 33.2 40.4", rgb(206, 152, 126), 1.1));
        items.push(stroked("M27.8 44.2 Q32.0 46.8 36.2 44.2", rgb(202, 102, 118), 1.65));

        // Swept wavy chestnut top crown & front framing strands with honey sheen.
        items.push(linear_filled(
            "M16.2 29.0 C16.6 19.6 23.0 13.0 32.2 13.0 C41.6 13.0 47.4 19.4 47.8 29.2 C43.4 27.6 38.8 23.2 35.2 19.6 C31.0 23.2 24.4 23.6 19.6 26.8 C18.2 27.8 17.2 28.6 16.2 29.0 Z",
            (24.0, 13.0),
            (42.0, 30.0),
            rgb(164, 114, 68),
            rgb(104, 66, 36),
        ));
        items.push(stroked(
            "M24.2 16.6 Q32.0 13.8 39.8 17.4",
            rgba(222, 178, 124, 145),
            1.7,
        ));

        clipped_avatar(items)
    });
    PIC.clone()
}

/// **Theo**: soft lavender backdrop (`#D2C6FF`), styled dark hair, round dark frames, and a calm
/// gentle smile.
#[must_use]
pub fn avatar_theo() -> SvgPicture {
    static PIC: LazyLock<SvgPicture> = LazyLock::new(|| {
        let mut items = Vec::with_capacity(24);
        items.push(backdrop_circle(
            rgb(228, 219, 255),
            rgb(210, 198, 255),
            rgb(189, 173, 250),
        ));

        push_ears_and_neck(
            &mut items,
            rgb(226, 178, 142),
            rgb(218, 168, 134),
            rgb(52, 58, 74),
        );
        items.push(face_oval(rgb(246, 212, 184), rgb(225, 178, 142), 14.0, 16.4, 35.6));
        push_cheeks(&mut items, 40.4, rgba(226, 142, 122, 65));

        // Styled dark espresso hair swept neatly up into a soft textured quiff.
        items.push(linear_filled(
            "M17.2 31.8 C16.0 23.2 19.2 16.8 25.0 14.2 C25.8 11.4 30.8 10.0 35.8 11.4 C41.6 13.0 46.8 17.8 46.8 26.8 L46.2 32.0 C44.6 25.2 41.2 21.6 34.4 21.2 C27.2 20.8 21.4 23.6 18.6 31.8 Z",
            (26.0, 10.0),
            (40.0, 32.0),
            rgb(56, 39, 28),
            rgb(28, 19, 14),
        ));
        items.push(stroked(
            "M26.5 15.2 Q33.5 12.6 40.2 16.4",
            rgba(116, 88, 66, 120),
            1.5,
        ));

        // Brows, warm hazel-brown eyes, round dark frames, subtle nose, gentle smile.
        items.push(stroked("M21.4 30.6 Q25.2 29.2 28.8 30.4", rgb(54, 38, 28), 1.7));
        items.push(stroked("M35.2 30.4 Q38.8 29.2 42.6 30.6", rgb(54, 38, 28), 1.7));
        push_eyes(&mut items, 35.4, 6.2, rgb(92, 66, 44));
        push_round_glasses(&mut items, 35.8, 6.3, 5.2, rgb(52, 46, 42), 1.65);
        items.push(stroked("M30.8 41.0 Q32.0 42.0 33.2 41.0", rgb(186, 138, 106), 1.15));
        items.push(stroked("M27.6 45.2 Q32.0 47.4 36.4 45.2", rgb(172, 114, 92), 1.65));

        clipped_avatar(items)
    });
    PIC.clone()
}

/// **Kai**: soft sky-blue backdrop (`#B7E4FF`), light brown hair, slim round glasses, and a joyful
/// open smile.
#[must_use]
pub fn avatar_kai() -> SvgPicture {
    static PIC: LazyLock<SvgPicture> = LazyLock::new(|| {
        let mut items = Vec::with_capacity(28);
        items.push(backdrop_circle(
            rgb(212, 240, 255),
            rgb(183, 228, 255),
            rgb(150, 211, 250),
        ));

        push_ears_and_neck(
            &mut items,
            rgb(234, 188, 156),
            rgb(226, 178, 146),
            rgb(56, 122, 206),
        );
        items.push(face_oval(rgb(250, 218, 194), rgb(232, 184, 152), 14.0, 16.4, 35.4));
        push_cheeks(&mut items, 40.0, rgba(242, 138, 132, 78));

        // Light sandy-chestnut swept hair with warm highlight.
        items.push(linear_filled(
            "M17.4 31.0 C16.6 21.8 21.8 14.4 31.8 13.6 C41.8 12.8 47.4 19.6 46.6 31.0 C44.6 25.0 40.6 22.0 33.8 21.8 C27.0 21.6 21.6 24.4 18.6 31.0 Z",
            (24.0, 13.0),
            (42.0, 31.0),
            rgb(156, 118, 84),
            rgb(108, 76, 50),
        ));
        items.push(stroked(
            "M24.8 17.0 Q32.6 14.8 40.4 17.8",
            rgba(204, 168, 128, 140),
            1.5,
        ));

        // Raised cheerful brows, eyes, slim dark-graphite round glasses, joyful open smile.
        items.push(stroked("M21.4 29.8 Q25.2 28.0 28.8 29.4", rgb(120, 86, 58), 1.55));
        items.push(stroked("M35.2 29.4 Q38.8 28.0 42.6 29.8", rgb(120, 86, 58), 1.55));
        push_eyes(&mut items, 34.8, 6.2, rgb(76, 62, 52));
        push_round_glasses(&mut items, 35.2, 6.3, 5.1, rgb(48, 52, 60), 1.45);
        items.push(stroked("M30.9 40.0 Q32.0 40.9 33.1 40.0", rgb(196, 146, 116), 1.1));

        // Joyful open laugh: dark warm interior + crisp upper teeth + soft tongue arc.
        items.push(filled(
            "M26.2 43.4 Q32.0 44.2 37.8 43.4 C37.4 47.8 35.0 49.8 32.0 49.8 C29.0 49.8 26.6 47.8 26.2 43.4 Z",
            rgb(102, 42, 46),
        ));
        items.push(filled(
            "M27.3 43.7 Q32.0 44.3 36.7 43.7 L36.3 45.4 Q32.0 45.9 27.7 45.4 Z",
            rgb(255, 255, 255),
        ));
        items.push(filled(
            "M29.2 48.0 Q32.0 46.7 34.8 48.0 C34.0 49.2 33.1 49.6 32.0 49.6 C30.9 49.6 30.0 49.2 29.2 48.0 Z",
            rgb(228, 124, 138),
        ));

        clipped_avatar(items)
    });
    PIC.clone()
}

/// **Noah**: soft mint-green backdrop (`#B9F3D0`), textured curly dark hair, warm golden-brown
/// complexion, and a friendly grin.
#[must_use]
pub fn avatar_noah() -> SvgPicture {
    static PIC: LazyLock<SvgPicture> = LazyLock::new(|| {
        let mut items = Vec::with_capacity(28);
        items.push(backdrop_circle(
            rgb(214, 251, 229),
            rgb(185, 243, 208),
            rgb(148, 229, 182),
        ));

        push_ears_and_neck(
            &mut items,
            rgb(168, 108, 68),
            rgb(158, 100, 62),
            rgb(42, 114, 86),
        );
        items.push(face_oval(rgb(206, 144, 98), rgb(166, 106, 66), 14.2, 16.0, 36.0));
        push_cheeks(&mut items, 40.4, rgba(214, 108, 86, 64));

        // Layered curly hair silhouette crowning forehead and temples.
        let curl_dark = rgb(36, 26, 22);
        let curl_mid = rgb(52, 38, 32);
        for (cx, cy, r, col) in [
            (21.0, 22.8, 6.2, curl_dark),
            (26.5, 17.5, 6.8, curl_dark),
            (33.5, 16.8, 7.0, curl_dark),
            (40.2, 19.2, 6.6, curl_dark),
            (44.2, 24.4, 5.6, curl_dark),
            (19.2, 27.2, 4.4, curl_mid),
            (25.6, 20.6, 4.8, curl_mid),
            (32.8, 19.8, 5.2, curl_mid),
            (39.4, 21.8, 4.6, curl_mid),
        ] {
            items.push(SvgItem::Shape(VectorShape::filled(circle_cmds(cx, cy, r), col)));
        }

        // Brows, lively dark eyes, subtle nose, warm bright smile.
        items.push(stroked("M21.8 31.0 Q25.6 29.4 29.0 30.8", rgb(40, 28, 22), 1.7));
        items.push(stroked("M35.0 30.8 Q38.4 29.4 42.2 31.0", rgb(40, 28, 22), 1.7));
        push_eyes(&mut items, 35.6, 6.2, rgb(54, 36, 26));
        items.push(stroked("M30.4 40.8 Q32.0 42.0 33.6 40.8", rgb(138, 84, 50), 1.25));
        items.push(filled(
            "M26.6 44.2 Q32.0 45.2 37.4 44.2 C36.8 47.4 34.6 48.8 32.0 48.8 C29.4 48.8 27.2 47.4 26.6 44.2 Z",
            rgb(255, 255, 255),
        ));
        items.push(stroked(
            "M26.6 44.2 Q32.0 45.2 37.4 44.2",
            rgb(122, 68, 48),
            1.1,
        ));

        clipped_avatar(items)
    });
    PIC.clone()
}

/// **Sara**: soft sky-cyan backdrop (`#B5E6FF`), sleek dark bob with subtle cool sheen, gold stud
/// earrings, and a warm poised smile.
#[must_use]
pub fn avatar_sara() -> SvgPicture {
    static PIC: LazyLock<SvgPicture> = LazyLock::new(|| {
        let mut items = Vec::with_capacity(26);
        items.push(backdrop_circle(
            rgb(208, 240, 255),
            rgb(181, 230, 255),
            rgb(147, 214, 252),
        ));

        // Sleek shoulder-length dark bob back silhouette.
        items.push(linear_filled(
            "M15.4 28.0 C14.4 37.5 14.8 46.8 18.6 52.8 C22.0 54.4 42.0 54.4 45.4 52.8 C49.2 46.8 49.6 37.5 48.6 28.0 C47.6 17.8 41.4 12.2 32.0 12.2 C22.6 12.2 16.4 17.8 15.4 28.0 Z",
            (32.0, 12.0),
            (32.0, 54.0),
            rgb(44, 48, 68),
            rgb(24, 27, 40),
        ));

        // Neck & crisp cobalt-slate top.
        items.push(filled(
            "M27.4 46.8 H36.6 V56.5 C36.6 59.0 27.4 59.0 27.4 56.5 Z",
            rgb(218, 170, 138),
        ));
        items.push(filled(
            "M16.5 64.0 C18.5 57.6 24.0 54.8 32.0 54.8 C40.0 54.8 45.5 57.6 47.5 64.0 Z",
            rgb(58, 108, 198),
        ));

        // Warm light-medium oval face + gold studs + soft apricot blush.
        items.push(face_oval(rgb(243, 206, 178), rgb(222, 175, 142), 13.6, 16.0, 35.0));
        push_cheeks(&mut items, 39.6, rgba(238, 136, 126, 78));
        for ex in [18.4, 45.6] {
            items.push(SvgItem::Shape(VectorShape::filled(
                circle_cmds(ex, 40.4, 1.35),
                rgb(244, 202, 106),
            )));
        }

        // Graceful dark brows, bright eyes, delicate nose, warm poised smile.
        items.push(stroked("M21.8 30.6 Q25.4 29.0 28.8 30.3", rgb(36, 38, 52), 1.45));
        items.push(stroked("M35.2 30.3 Q38.6 29.0 42.2 30.6", rgb(36, 38, 52), 1.45));
        push_eyes(&mut items, 35.2, 6.0, rgb(48, 44, 56));
        items.push(stroked("M30.9 40.4 Q32.0 41.3 33.1 40.4", rgb(192, 144, 114), 1.1));
        items.push(stroked("M27.6 44.4 Q32.0 47.0 36.4 44.4", rgb(198, 102, 108), 1.65));

        // Glossy asymmetric side-swept fringe with subtle cool highlight.
        items.push(linear_filled(
            "M16.2 30.2 C16.4 19.4 23.0 12.8 32.0 12.8 C41.0 12.8 47.6 19.4 47.8 30.2 C44.2 26.8 39.2 23.8 34.4 20.6 C29.4 24.4 22.8 25.8 16.2 30.2 Z",
            (22.0, 13.0),
            (44.0, 30.0),
            rgb(52, 58, 82),
            rgb(26, 30, 44),
        ));
        items.push(stroked(
            "M24.4 16.8 Q32.2 14.0 39.6 17.6",
            rgba(148, 182, 242, 95),
            1.6,
        ));

        clipped_avatar(items)
    });
    PIC.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_avatars_are_valid_clipped_64x64_fixed_color_illustrations() {
        let avatars: [(&str, SvgPicture); 5] = [
            ("ines", avatar_ines()),
            ("theo", avatar_theo()),
            ("kai", avatar_kai()),
            ("noah", avatar_noah()),
            ("sara", avatar_sara()),
        ];

        let mut hashes = Vec::with_capacity(avatars.len());
        for (name, pic) in avatars {
            assert_eq!(pic.view_box, AVATAR_VIEW_BOX, "{name} viewBox");
            assert!(pic.shape_count() >= 12, "{name} shape_count");
            assert!(
                !pic.has_current_color(),
                "{name} must use fixed portrait colors (tint-invariant)"
            );
            assert!(pic.has_defs(), "{name} should include radial/clip defs");
            assert_ne!(pic.content_hash, 0, "{name} content_hash");
            let html = pic.to_inline_svg_html(64.0, 64.0, None);
            assert!(html.contains("viewBox=\"0 0 64 64\""), "{name} html");
            assert!(html.contains("<clipPath"), "{name} circular clip");
            hashes.push(pic.content_hash);
        }

        for i in 0..hashes.len() {
            for j in (i + 1)..hashes.len() {
                assert_ne!(hashes[i], hashes[j], "avatar hashes must be distinct");
            }
        }
    }
}
