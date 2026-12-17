//! Invariants of `Theme::from_theme_context`, `ToastQueue`, and `TypedStyle` / `SurfaceStyleExt`.

use std::collections::BTreeMap;

use nativeview_abi::ColorRgba;
use nativeview_interop::{ColorScheme, ContrastLevel, ThemeContext};
use nativeview_ui::prelude::*;
use nativeview_ui::{wcag_contrast, Hex, Oklch};

#[test]
fn theme_context_bridge_toast_queue_and_typed_style_invariants() {
    // ThemeContext accent override keeps the brand hue but forces a maximum-contrast
    // high-contrast solid with an AAA foreground.
    let bright = Theme::from_theme_context(
        &ThemeContext {
            color_scheme: Some(ColorScheme::Light),
            contrast: ContrastLevel::High,
            accent_rgba: 0xFACC_15FF,
            tokens: BTreeMap::new(),
        },
        ColorScheme::Dark,
        AppBrand::Default,
    );
    assert!(!bright.is_dark() && bright.is_high_contrast());
    let hue = Oklch::from_srgb(bright.status.accent.solid).h;
    assert!((80.0..115.0).contains(&hue), "yellow hue preserved, got {hue}");
    assert!(wcag_contrast(bright.status.accent.on_solid, bright.status.accent.solid) >= 7.0);
    assert_eq!(Hex(ColorRgba::rgba(0x11, 0x22, 0x33, 0x80)).to_string(), "#11223380");
    assert_eq!(ColorRgba::rgb(0x09, 0x09, 0x0b).hex().to_string(), "#09090b");

    // ToastQueue max_visible eviction + tick expiration.
    let mut q = ToastQueue::new(2);
    let id1 = q.push(ToastOptions::new("t1").with_duration_ms(Some(500)));
    let id2 = q.push(ToastOptions::new("t2").with_duration_ms(Some(1000)));
    let id3 = q.push(ToastOptions::new("t3").with_duration_ms(None));
    assert_eq!(q.len(), 2);
    assert!(!q.dismiss(id1)); // evicted by max_visible=2
    assert_eq!(q.tick(1000), vec![id2]);
    assert_eq!(q.items().len(), 1);
    assert_eq!(q.items()[0].id, id3);

    // TypedStyle + SurfaceStyleExt sanitizes non-finite numbers and emits full visual property sets.
    let st = TypedStyle::new()
        .width_px(f32::NAN)
        .height_px(f32::INFINITY)
        .surface(TypedSurfaceStyle {
            background: ColorRgba::WHITE,
            border_width: 0.0,
            border_color: ColorRgba::TRANSPARENT,
            border_radius: 8.0,
            opacity: 1.0,
            box_shadow: None,
        });
    assert_eq!(st.layout().width, nativeview_abi::Dimension::Points(0.0));
    assert_eq!(st.layout().height, nativeview_abi::Dimension::Points(0.0));
    assert_eq!(st.style().background, ColorRgba::WHITE);
    assert_eq!(st.style().border_width, 0.0);
    assert_eq!(st.style().border_color, ColorRgba::TRANSPARENT);
    assert_eq!(st.style().border_radius, 8.0);
    assert_eq!(st.style().opacity, 1.0);
    assert_eq!(st.extra().and_then(|e| e.box_shadows.as_deref()), Some(&[][..]));
}
