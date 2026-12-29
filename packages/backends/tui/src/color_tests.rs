use super::*;

#[test]
fn env_color_depth_detection() {
    assert_eq!(
        ColorDepth::detect_with(|k| match k {
            "NO_COLOR" => Some("1".into()),
            "COLORTERM" => Some("truecolor".into()),
            _ => None,
        }),
        ColorDepth::NoColor
    );
    assert_eq!(
        ColorDepth::detect_with(|k| (k == "COLORTERM").then(|| "24bit".into())),
        ColorDepth::TrueColor
    );
    assert_eq!(
        ColorDepth::detect_with(|k| (k == "TERM").then(|| "xterm-256color".into())),
        ColorDepth::Ansi256
    );
    assert_eq!(
        ColorDepth::detect_with(|k| (k == "TERM").then(|| "xterm".into())),
        ColorDepth::Ansi16
    );
    assert_eq!(
        ColorDepth::detect_with(|k| (k == "TERM").then(|| "dumb".into())),
        ColorDepth::NoColor
    );
}

#[test]
fn quantizer_exact_endpoints_and_gray_ramp() {
    assert_eq!(rgb_to_xterm256(0, 0, 0), 16);
    assert_eq!(rgb_to_xterm256(255, 255, 255), 231);
    assert_eq!(rgb_to_xterm256(255, 0, 0), 196);
    assert_eq!(rgb_to_xterm256(0, 255, 0), 46);
    assert_eq!(rgb_to_xterm256(0, 0, 255), 21);
    assert_eq!(rgb_to_xterm256(128, 128, 128), 244);

    assert_eq!(rgb_to_ansi16(0, 0, 0), 0);
    assert_eq!(rgb_to_ansi16(255, 255, 255), 15);
    assert_eq!(rgb_to_ansi16(250, 70, 70), 9);
    assert_eq!(rgb_to_ansi16(0, 180, 0), 2);
}

#[test]
fn blend_over_and_opacity() {
    let bg = ColorRgba::rgba(0, 0, 0, 255);
    let fg = apply_opacity(ColorRgba::rgba(200, 100, 50, 255), 0.5);
    let mixed = blend_over(fg, bg);
    assert!((mixed.r as i16 - 100).abs() <= 1);
    assert!((mixed.g as i16 - 50).abs() <= 1);
    assert!((mixed.b as i16 - 25).abs() <= 1);
    assert_eq!(mixed.a, 255);
}

#[test]
fn contrast_helpers_enforce_wcag_ratios() {
    let light_bg = ColorRgba::WHITE;
    let dark_bg = ColorRgba::rgb(30, 41, 59);
    assert!(contrast_ratio(muted_glyph_color(false), light_bg) >= 4.5);
    assert!(contrast_ratio(muted_glyph_color(true), dark_bg) >= 4.5);
    let cyan = ColorRgba::rgb(0x11, 0xBF, 0xF0);
    let adj_light = ensure_min_contrast(cyan, light_bg, 3.0);
    assert!(contrast_ratio(adj_light, light_bg) >= 3.0);
    assert_eq!(ensure_min_contrast(cyan, dark_bg, 3.0), cyan);
    assert_eq!(contrasting_ink(ColorRgba::rgb(37, 99, 235)), ColorRgba::WHITE);
    assert_eq!(contrasting_ink(ColorRgba::WHITE), ColorRgba::rgb(0x0F, 0x17, 0x2A));
    for bg in [
        ColorRgba::BLACK,
        ColorRgba::WHITE,
        ColorRgba::rgb(37, 99, 235),
        ColorRgba::rgb(59, 130, 246),
        ColorRgba::rgb(96, 165, 250),
        ColorRgba::rgb(250, 204, 21),
        ColorRgba::rgb(128, 128, 128),
    ] {
        let ink = contrasting_ink(bg);
        assert!(
            contrast_ratio(ink, bg) >= 4.5,
            "contrasting_ink({bg:?}) = {ink:?} ratio={:.2}",
            contrast_ratio(ink, bg)
        );
    }
    let dark_focus_bg = ColorRgba::rgb(15, 23, 42);
    let dark_fg = ColorRgba::rgb(30, 41, 59);
    assert!(contrast_ratio(ensure_focus_contrast(dark_fg, dark_focus_bg), dark_focus_bg) >= 3.0);
    let light_fg = ColorRgba::rgb(241, 245, 249);
    assert!(contrast_ratio(ensure_focus_contrast(light_fg, light_bg), light_bg) >= 3.0);
}

#[test]
fn blend_mode_rgba_matches_w3c_formulas() {
    let gray = ColorRgba::rgb(128, 128, 128);
    let red = ColorRgba::rgb(255, 0, 0);
    let mul = blend_mode_rgba(red, gray, BlendMode::Multiply);
    assert!((mul.r as i16 - 128).abs() <= 1 && mul.g == 0 && mul.b == 0);

    let diff = blend_mode_rgba(ColorRgba::WHITE, ColorRgba::rgb(0, 0, 255), BlendMode::Difference);
    assert_eq!((diff.r, diff.g, diff.b), (255, 255, 0));

    let scr = blend_mode_rgba(ColorRgba::rgb(128, 0, 0), gray, BlendMode::Screen);
    assert!((scr.r as i16 - 192).abs() <= 2 && scr.g == 128 && scr.b == 128);

    let plus = blend_mode_rgba(ColorRgba::rgb(200, 64, 0), gray, BlendMode::PlusLighter);
    assert_eq!((plus.r, plus.g, plus.b), (255, 192, 128));

    // Semi-transparent PlusLighter over transparent must unpremultiply back to straight alpha.
    let semi = blend_mode_rgba(
        ColorRgba::rgba(200, 100, 50, 128),
        ColorRgba::TRANSPARENT,
        BlendMode::PlusLighter,
    );
    assert_eq!(semi.a, 128);
    assert!((semi.r as i16 - 200).abs() <= 1, "r={}", semi.r);
    assert!((semi.g as i16 - 100).abs() <= 1, "g={}", semi.g);
    assert!((semi.b as i16 - 50).abs() <= 1, "b={}", semi.b);

    // Semi-transparent PlusLighter over semi-transparent backdrop:
    // premul = (200*0.5 + 0*0.25) = 100, out_a = 0.75 -> straight r = 100/0.75 ~= 133.
    let semi_both = blend_mode_rgba(
        ColorRgba::rgba(200, 0, 0, 128),
        ColorRgba::rgba(0, 100, 0, 64),
        BlendMode::PlusLighter,
    );
    assert!((semi_both.a as i16 - 192).abs() <= 1, "a={}", semi_both.a);
    assert!((semi_both.r as i16 - 133).abs() <= 2, "r={}", semi_both.r);
    assert!((semi_both.g as i16 - 33).abs() <= 2, "g={}", semi_both.g);
}
