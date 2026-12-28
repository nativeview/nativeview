//! Self-contained, optically balanced `24×24` monochrome vector icons for the mobile-craft demo.
//!
//! Every icon paints exclusively with [`Paint::CURRENT_COLOR`] so untinted icons inherit active
//! typography color across light/dark polarity and state transitions without rebuilding geometry,
//! and each [`SvgPicture`] is cached once via [`LazyLock`] so reactive closures never re-parse or
//! re-hash paths.

use std::sync::LazyLock;

use nativeview_ui::nativeview_svg::{
    FillRule, Paint, StrokeCap, StrokeJoin, SvgPicture, VectorShape, parse_svg_path_data,
};

const ICON_VIEW_BOX: (f32, f32, f32, f32) = (0.0, 0.0, 24.0, 24.0);

macro_rules! cached_icon {
    ($expr:expr) => {{
        static PIC: LazyLock<SvgPicture> = LazyLock::new(|| $expr);
        PIC.clone()
    }};
}

#[inline]
fn stroked(stroke_width: f32, paths: &[&str]) -> SvgPicture {
    let shapes = paths
        .iter()
        .map(|d| {
            VectorShape::stroked(parse_svg_path_data(d), Paint::CURRENT_COLOR, stroke_width)
                .with_stroke_cap(StrokeCap::Round)
                .with_stroke_join(StrokeJoin::Round)
        })
        .collect::<Vec<_>>();
    SvgPicture::new(ICON_VIEW_BOX, shapes)
}

#[inline]
fn filled_even_odd(d: &str) -> SvgPicture {
    let shape = VectorShape::filled(parse_svg_path_data(d), Paint::CURRENT_COLOR)
        .with_fill_rule(FillRule::EvenOdd);
    SvgPicture::new(ICON_VIEW_BOX, vec![shape])
}

/// Solid rounded house silhouette with a centered circular window and arched bottom doorway cutout.
#[must_use]
pub fn home_filled() -> SvgPicture {
    cached_icon!(filled_even_odd(
        "M10.45 3.65\
         C11.35 2.92 12.65 2.92 13.55 3.65\
         L19.15 8.20\
         C19.82 8.74 20.20 9.55 20.20 10.42\
         V18.30\
         C20.20 19.68 19.08 20.80 17.70 20.80\
         H16.20\
         C15.86 20.80 15.60 20.54 15.56 20.20\
         C15.32 18.25 13.84 16.85 12.00 16.85\
         C10.16 16.85 8.68 18.25 8.44 20.20\
         C8.40 20.54 8.14 20.80 7.80 20.80\
         H6.30\
         C4.92 20.80 3.80 19.68 3.80 18.30\
         V10.42\
         C3.80 9.55 4.18 8.74 4.85 8.20\
         Z\
         M12.00 10.25\
         A2.15 2.15 0 1 0 12.00 14.55\
         A2.15 2.15 0 1 0 12.00 10.25\
         Z",
    ))
}

/// Outlined counterpart to [`home_filled`]: soft rounded house with centered doorway arch.
#[must_use]
pub fn home_outline() -> SvgPicture {
    cached_icon!(stroked(
        1.9,
        &[
            "M4.2 10.3 C4.2 9.55 4.54 8.85 5.12 8.38 L10.62 3.92 C11.42 3.27 12.58 3.27 13.38 3.92 L18.88 8.38 C19.46 8.85 19.8 9.55 19.8 10.3 V18.2 C19.8 19.42 18.82 20.4 17.6 20.4 H6.4 C5.18 20.4 4.2 19.42 4.2 18.2 Z",
            "M9.0 20.4 V16.2 A3.0 3.0 0 0 1 15.0 16.2 V20.4",
        ],
    ))
}

/// Clean rounded inbox tray outline with a sculpted central dip.
#[must_use]
pub fn inbox_outline() -> SvgPicture {
    cached_icon!(stroked(
        1.9,
        &[
            "M6.55 5.65 C6.96 4.78 7.84 4.22 8.80 4.22 H15.20 C16.16 4.22 17.04 4.78 17.45 5.65 L20.15 11.42 C20.38 11.91 20.50 12.44 20.50 12.98 V17.45 C20.50 18.86 19.36 20.00 17.95 20.00 H6.05 C4.64 20.00 3.50 18.86 3.50 17.45 V12.98 C3.50 12.44 3.62 11.91 3.85 11.42 Z",
            "M3.75 12.85 H7.85 C8.50 12.85 9.08 13.24 9.35 13.84 C9.80 14.82 10.80 15.48 12.00 15.48 C13.20 15.48 14.20 14.82 14.65 13.84 C14.92 13.24 15.50 12.85 16.15 12.85 H20.25",
        ],
    ))
}

/// Filled active counterpart to [`inbox_outline`] with an EvenOdd upper opening cutout.
#[must_use]
pub fn inbox_filled() -> SvgPicture {
    cached_icon!(filled_even_odd(
        "M6.30 5.35\
         C6.78 4.35 7.79 3.72 8.90 3.72\
         H15.10\
         C16.21 3.72 17.22 4.35 17.70 5.35\
         L20.52 11.30\
         C20.77 11.84 20.90 12.42 20.90 13.02\
         V17.45\
         C20.90 19.13 19.53 20.50 17.85 20.50\
         H6.15\
         C4.47 20.50 3.10 19.13 3.10 17.45\
         V13.02\
         C3.10 12.42 3.23 11.84 3.48 11.30\
         Z\
         M8.90 5.62\
         C8.52 5.62 8.18 5.84 8.02 6.18\
         L5.48 11.55\
         H8.10\
         C9.02 11.55 9.86 12.08 10.24 12.92\
         C10.55 13.60 11.22 14.04 12.00 14.04\
         C12.78 14.04 13.45 13.60 13.76 12.92\
         C14.14 12.08 14.98 11.55 15.90 11.55\
         H18.52\
         L15.98 6.18\
         C15.82 5.84 15.48 5.62 15.10 5.62\
         Z",
    ))
}

/// Outlined compass icon for explore / discovery navigation tabs.
#[must_use]
pub fn compass_outline() -> SvgPicture {
    cached_icon!(stroked(
        1.9,
        &[
            "M12 3.2 A8.8 8.8 0 1 0 12 20.8 A8.8 8.8 0 1 0 12 3.2 Z",
            "M15.8 8.2 L13.7 13.7 L8.2 15.8 L10.3 10.3 Z",
        ],
    ))
}

/// Filled active compass icon with an EvenOdd diamond needle cutout.
#[must_use]
pub fn compass_filled() -> SvgPicture {
    cached_icon!(filled_even_odd(
        "M12 2.8 A9.2 9.2 0 1 0 12 21.2 A9.2 9.2 0 1 0 12 2.8 Z\
         M16.1 7.9 L13.8 13.8 L7.9 16.1 L10.2 10.2 Z",
    ))
}

/// Outlined circular plus action icon (`+` inside a clean ring).
#[must_use]
pub fn plus_circle() -> SvgPicture {
    cached_icon!(stroked(
        1.9,
        &[
            "M12 3.2 A8.8 8.8 0 1 0 12 20.8 A8.8 8.8 0 1 0 12 3.2 Z",
            "M12 8.2 V15.8",
            "M8.2 12 H15.8",
        ],
    ))
}

/// Crisp standalone plus glyph (`+`) for circular compose / quick-action buttons.
#[must_use]
pub fn plus() -> SvgPicture {
    cached_icon!(stroked(2.1, &["M12 5.2 V18.8", "M5.2 12 H18.8"]))
}

/// Clean magnifying-glass search icon (`stroke-width: 2.0`, round caps/joins).
#[must_use]
pub fn search() -> SvgPicture {
    cached_icon!(stroked(
        2.0,
        &[
            "M10.7 4.2 A6.5 6.5 0 1 0 10.7 17.2 A6.5 6.5 0 1 0 10.7 4.2 Z",
            "M15.5 15.5 L19.8 19.8",
        ],
    ))
}

/// Clean rounded notification bell with semicircular clapper arc.
#[must_use]
pub fn bell() -> SvgPicture {
    cached_icon!(stroked(
        2.0,
        &[
            "M18.4 16.6 H5.6 C4.95 16.6 4.55 15.92 4.86 15.35 C5.45 14.28 5.95 12.95 5.95 10.5 C5.95 7.16 8.66 4.45 12.0 4.45 C15.34 4.45 18.05 7.16 18.05 10.5 C18.05 12.95 18.55 14.28 19.14 15.35 C19.45 15.92 19.05 16.6 18.4 16.6 Z",
            "M9.45 16.8 A2.65 2.65 0 0 0 14.55 16.8",
        ],
    ))
}

/// Person silhouette paired with a bottom-right `+` glyph (matches the dashed `Invite` button).
#[must_use]
pub fn user_plus() -> SvgPicture {
    cached_icon!(stroked(
        1.9,
        &[
            "M10.2 4.6 A3.3 3.3 0 1 0 10.2 11.2 A3.3 3.3 0 1 0 10.2 4.6 Z",
            "M12.4 18.8 H5.2 C4.55 18.8 4.10 18.22 4.24 17.58 C4.84 14.88 7.26 13.45 10.20 13.45 C11.35 13.45 12.42 13.68 13.32 14.12",
            "M17.5 14.1 V19.3",
            "M14.9 16.7 H20.1",
        ],
    ))
}

/// Clean rounded camcorder outline (matches the `orbit-launch` channel icon).
#[must_use]
pub fn video() -> SvgPicture {
    cached_icon!(stroked(
        2.0,
        &[
            "M5.8 6.4 H13.0 C14.33 6.4 15.4 7.47 15.4 8.8 V15.2 C15.4 16.53 14.33 17.6 13.0 17.6 H5.8 C4.47 17.6 3.4 16.53 3.4 15.2 V8.8 C3.4 7.47 4.47 6.4 5.8 6.4 Z",
            "M15.4 10.3 L19.45 7.95 C20.05 7.60 20.8 8.03 20.8 8.72 V15.28 C20.8 15.97 20.05 16.40 19.45 16.05 L15.4 13.7",
        ],
    ))
}

/// Clean rounded padlock with centered vertical keyhole stroke (matches the `studio-ops` icon).
#[must_use]
pub fn lock() -> SvgPicture {
    cached_icon!(stroked(
        2.0,
        &[
            "M7.4 10.6 H16.6 C17.82 10.6 18.8 11.58 18.8 12.8 V18.0 C18.8 19.22 17.82 20.2 16.6 20.2 H7.4 C6.18 20.2 5.2 19.22 5.2 18.0 V12.8 C5.2 11.58 6.18 10.6 7.4 10.6 Z",
            "M8.3 10.6 V7.7 A3.7 3.7 0 0 1 15.7 7.7 V10.6",
            "M12.0 14.2 V16.6",
        ],
    ))
}

/// Clean wireframe globe with equator, curved meridians, and central vertical axis (matches the
/// `halden-website` icon).
#[must_use]
pub fn globe() -> SvgPicture {
    cached_icon!(stroked(
        2.0,
        &[
            "M12 3.6 A8.4 8.4 0 1 0 12 20.4 A8.4 8.4 0 1 0 12 3.6 Z",
            "M3.6 12 H20.4",
            "M12 3.6 V20.4",
            "M12 3.6 C9.2 6.0 7.9 8.9 7.9 12 C7.9 15.1 9.2 18.0 12 20.4 C14.8 18.0 16.1 15.1 16.1 12 C16.1 8.9 14.8 6.0 12 3.6 Z",
        ],
    ))
}

/// Studio microphone outline for live audio room controls.
#[must_use]
pub fn mic() -> SvgPicture {
    cached_icon!(stroked(
        1.9,
        &[
            "M12 3.5 A3.1 3.1 0 0 1 15.1 6.6 V11.4 A3.1 3.1 0 0 1 8.9 11.4 V6.6 A3.1 3.1 0 0 1 12 3.5 Z",
            "M6.0 11.2 A6.0 6.0 0 0 0 18.0 11.2",
            "M12 17.2 V20.5",
            "M8.8 20.5 H15.2",
        ],
    ))
}

/// Muted microphone outline with diagonal slash.
#[must_use]
pub fn mic_off() -> SvgPicture {
    cached_icon!(stroked(
        1.9,
        &[
            "M8.9 8.9 V11.4 A3.1 3.1 0 0 0 14.1 13.7",
            "M15.1 10.6 V6.6 A3.1 3.1 0 0 0 9.6 4.7",
            "M6.0 11.2 A6.0 6.0 0 0 0 16.2 15.5",
            "M12 17.2 V20.5",
            "M8.8 20.5 H15.2",
            "M4.2 4.2 L19.8 19.8",
        ],
    ))
}

/// Overhead studio headphones outline for live audio listening state.
#[must_use]
pub fn headphones() -> SvgPicture {
    cached_icon!(stroked(
        1.9,
        &[
            "M4.2 14.2 V12.0 A7.8 7.8 0 0 1 19.8 12.0 V14.2",
            "M4.2 14.0 H6.4 C7.17 14.0 7.8 14.63 7.8 15.4 V18.4 C7.8 19.17 7.17 19.8 6.4 19.8 H5.8 C4.92 19.8 4.2 19.08 4.2 18.2 Z",
            "M19.8 14.0 H17.6 C16.83 14.0 16.2 14.63 16.2 15.4 V18.4 C16.2 19.17 16.83 19.8 17.6 19.8 H18.2 C19.08 19.8 19.8 19.08 19.8 18.2 Z",
        ],
    ))
}

/// Clean right-pointing disclosure chevron.
#[must_use]
pub fn chevron_right() -> SvgPicture {
    cached_icon!(stroked(2.0, &["M9.4 6.2 L15.2 12.0 L9.4 17.8"]))
}

/// Crisp sun icon for light polarity toggle.
#[must_use]
pub fn sun() -> SvgPicture {
    cached_icon!(stroked(
        1.9,
        &[
            "M12 8.0 A4.0 4.0 0 1 0 12 16.0 A4.0 4.0 0 1 0 12 8.0 Z",
            "M12 3.2 V5.0",
            "M12 19.0 V20.8",
            "M3.2 12 H5.0",
            "M19.0 12 H20.8",
            "M5.78 5.78 L7.05 7.05",
            "M16.95 16.95 L18.22 18.22",
            "M18.22 5.78 L16.95 7.05",
            "M7.05 16.95 L5.78 18.22",
        ],
    ))
}

/// Smooth crescent moon icon for dark polarity toggle.
#[must_use]
pub fn moon() -> SvgPicture {
    cached_icon!(stroked(
        1.9,
        &[
            "M19.4 14.3 A7.6 7.6 0 0 1 9.7 4.6 A7.8 7.8 0 1 0 19.4 14.3 Z",
        ],
    ))
}

/// Crisp checkmark icon for completed / copied confirmation feedback.
#[must_use]
pub fn check() -> SvgPicture {
    cached_icon!(stroked(2.1, &["M5.4 12.4 L10.0 17.0 L18.8 7.4"]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_icons_are_valid_24x24_current_color_pictures() {
        let all: [(&str, SvgPicture); 21] = [
            ("home_filled", home_filled()),
            ("home_outline", home_outline()),
            ("inbox_outline", inbox_outline()),
            ("inbox_filled", inbox_filled()),
            ("compass_outline", compass_outline()),
            ("compass_filled", compass_filled()),
            ("plus_circle", plus_circle()),
            ("plus", plus()),
            ("search", search()),
            ("bell", bell()),
            ("user_plus", user_plus()),
            ("video", video()),
            ("lock", lock()),
            ("globe", globe()),
            ("mic", mic()),
            ("mic_off", mic_off()),
            ("headphones", headphones()),
            ("chevron_right", chevron_right()),
            ("sun", sun()),
            ("moon", moon()),
            ("check", check()),
        ];
        let mut hashes = Vec::with_capacity(all.len());
        for (name, pic) in all {
            assert_eq!(pic.view_box, ICON_VIEW_BOX, "{name} viewBox");
            assert!(pic.shape_count() >= 1, "{name} shape_count");
            assert!(pic.has_current_color(), "{name} must use currentColor");
            assert_ne!(pic.content_hash, 0, "{name} content_hash");
            let html = pic.to_inline_svg_html(24.0, 24.0, None);
            assert!(html.contains("viewBox=\"0 0 24 24\""), "{name} html");
            hashes.push((name, pic.content_hash));
        }
        for i in 0..hashes.len() {
            for j in (i + 1)..hashes.len() {
                assert_ne!(
                    hashes[i].1, hashes[j].1,
                    "icon hashes must be distinct: {} vs {}",
                    hashes[i].0, hashes[j].0
                );
            }
        }
        assert_eq!(globe().shape_count(), 4, "globe includes central vertical meridian");
        assert_eq!(globe().content_hash, globe().content_hash);
    }
}
