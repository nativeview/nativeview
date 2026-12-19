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

#[test]
fn island_toast_viewport_adapts_to_cutout_glass_action_and_live_region() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{DisplayCutout, FrameId, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_interop::traits::{ReactiveTraitStore, TraitStore};
    use nativeview_tables::tables::{Accessibility, AriaLive, AriaRole, Layout, Overlay, OverlayFlags};
    use nativeview_tables::TestIdExt;
    use nativeview_view::{AnyView, LazyChildren, ReactiveSurface, TraitProvider};

    let ctrl_slot: Rc<Cell<Option<ToastController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let hits = Rc::new(Cell::new(0u32));
    let hits_cb = Rc::clone(&hits);

    let mut raw = TraitStore::new();
    raw.set::<DisplayCutout>(DisplayCutout::dynamic_island(393.0));
    raw.set::<SafeAreaInsets>(SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0));
    let store = ReactiveTraitStore::new_root(raw);
    let store_mount = store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cap = Rc::clone(&ctrl_cap);
        let h = Rc::clone(&hits_cb);
        TraitProvider::new(
            store_mount,
            ToastProvider::builder()
                .presentation(ToastPresentation::Island)
                .test_id("island-vp")
                .children(AnyView::new(LazyChildren(move || {
                    let ctrl = use_toast();
                    cap.set(Some(ctrl));
                    ctrl.push(
                        ToastOptions::new("Upload Failed")
                            .with_description("Network dropped")
                            .with_variant(ToastVariant::Danger)
                            .with_glass()
                            .with_action("Retry", move |()| h.set(h.get() + 1)),
                    );
                })))
                .build(),
        )
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let vp = surface.store().get_by_test_id("island-vp").expect("viewport");
    let ov = surface.store().try_row::<Overlay>(vp).expect("overlay");
    assert!(ov.options().contains(OverlayFlags::OPEN | OverlayFlags::MANUAL));

    let shell = surface.store().get_by_test_id("island-vp-shell").expect("shell");
    let aria = surface.store().try_row::<Accessibility>(shell).expect("aria");
    assert_eq!(aria.role(), Some(AriaRole::Alert));
    assert_eq!(aria.live(), Some(AriaLive::Assertive));

    // Dynamic Island top anchoring: shell top matches Dynamic Island y=11pt and pads content below 37pt pill.
    let layout = surface.store().try_row::<Layout>(shell).expect("layout");
    assert_eq!(layout.inset_top().value(), 11.0);
    assert!(layout.padding_top().value() >= 43.0);

    // Glass modifier attached when ToastOptions::with_glass() is set.
    assert!(surface.store().try_row::<nativeview_glass::Glass>(shell).is_some());

    // Action button present & interactive.
    assert!(surface.store().find_by_test_id("island-vp-action").is_some());

    // Switch to Android punch-hole: shell shifts cleanly below the 28pt punch-hole at y=10..38.
    surface.run_in_runtime(|| {
        store.set::<DisplayCutout>(DisplayCutout::android_punch_hole(412.0));
        store.set::<SafeAreaInsets>(SafeAreaInsets::new(24.0, 0.0, 0.0, 0.0));
    });
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    let layout2 = surface.store().try_row::<Layout>(shell).expect("layout after punch-hole");
    assert!(
        layout2.inset_top().value() >= 44.0,
        "IslandToast must clear Android punch-hole (y+h=38pt), got {}",
        layout2.inset_top().value()
    );
}
