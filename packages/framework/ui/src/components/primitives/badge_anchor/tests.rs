use super::*;
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_tables::tables::{Accessibility, register_core_tables};
use nativeview_view::ReactiveSurface;

#[test]
fn cutout_center_mirrors_cleanly_between_ltr_and_rtl() {
    let (box_w, box_h) = (64.0_f32, 64.0_f32);
    for (placement, offset, exp_ltr, exp_rtl) in [
        (
            BadgeAnchorPlacement::TopEnd,
            (-2.0, 2.0),
            (62.0, 2.0),
            (2.0, 2.0),
        ),
        (
            BadgeAnchorPlacement::BottomEnd,
            (-9.0, -9.0),
            (55.0, 55.0),
            (9.0, 55.0),
        ),
        (
            BadgeAnchorPlacement::TopStart,
            (3.0, 4.0),
            (3.0, 4.0),
            (61.0, 4.0),
        ),
        (
            BadgeAnchorPlacement::BottomStart,
            (8.0, -7.0),
            (8.0, 57.0),
            (56.0, 57.0),
        ),
    ] {
        let (lx, ly) = placement.cutout_center(offset, false);
        assert!(
            (lx.resolve(box_w) - exp_ltr.0).abs() < 1e-4,
            "{placement:?} LTR x"
        );
        assert!(
            (ly.resolve(box_h) - exp_ltr.1).abs() < 1e-4,
            "{placement:?} LTR y"
        );
        let (rx, ry) = placement.cutout_center(offset, true);
        assert!(
            (rx.resolve(box_w) - exp_rtl.0).abs() < 1e-4,
            "{placement:?} RTL x"
        );
        assert!(
            (ry.resolve(box_h) - exp_rtl.1).abs() < 1e-4,
            "{placement:?} RTL y"
        );
        assert!(((lx.resolve(box_w) + rx.resolve(box_w)) - box_w).abs() < 1e-4);
    }
}

#[test]
fn cutout_radius_resolution_and_sanitization() {
    assert_eq!(
        resolve_cutout_radius(false, 10.0, Some(8.0), Some(2.0)),
        None
    );
    assert_eq!(
        resolve_cutout_radius(true, 10.0, Some(7.5), Some(2.0)),
        Some(7.5)
    );
    assert_eq!(
        resolve_cutout_radius(true, 10.0, None, Some(2.5)),
        Some(7.5)
    );
    assert_eq!(
        resolve_cutout_radius(true, 10.0, Some(-1.0), Some(2.0)),
        Some(7.0)
    );
    assert_eq!(
        resolve_cutout_radius(true, 10.0, Some(f32::NAN), None),
        None
    );
    assert_eq!(resolve_cutout_radius(true, 10.0, None, Some(0.0)), None);
}

#[test]
fn wide_count_pill_cutout_emits_centered_stadium_in_ltr_and_rtl() {
    let (box_w, box_h) = (64.0_f32, 64.0_f32);
    let Some(BoxShape::Inset {
        top,
        right,
        bottom,
        left,
        ..
    }) = resolve_cutout_shape(
        BadgeAnchorPlacement::TopEnd,
        (-4.0, 4.0),
        16.0,
        Some(28.0),
        None,
        Some(2.0),
        true,
        false,
    )
    else {
        panic!("expected stadium inset cutout for wide count pill");
    };
    let (l, r_edge) = (left.resolve(box_w), box_w - right.resolve(box_w));
    let (t, b_edge) = (top.resolve(box_h), box_h - bottom.resolve(box_h));
    assert!(((r_edge - l) - 32.0).abs() < 1e-3);
    assert!(((b_edge - t) - 20.0).abs() < 1e-3);
    assert!((((l + r_edge) * 0.5) - 60.0).abs() < 1e-3);
    assert!((((t + b_edge) * 0.5) - 4.0).abs() < 1e-3);

    let Some(BoxShape::Inset {
        right: rr,
        left: rl,
        ..
    }) = resolve_cutout_shape(
        BadgeAnchorPlacement::TopEnd,
        (-4.0, 4.0),
        16.0,
        Some(28.0),
        None,
        Some(2.0),
        true,
        true,
    )
    else {
        panic!("expected RTL stadium inset cutout");
    };
    let rtl_cx = (rl.resolve(box_w) + (box_w - rr.resolve(box_w))) * 0.5;
    assert!((rtl_cx - 4.0).abs() < 1e-3);
}

#[test]
fn badge_count_formatting_and_tones() {
    assert_eq!(format_badge_count(0, 99), "0");
    assert_eq!(format_badge_count(99, 99), "99");
    assert_eq!(format_badge_count(100, 99), "99+");
    assert_eq!(format_badge_count(10, 9), "9+");
    for theme in [Theme::LIGHT, Theme::DARK] {
        for tone in [
            IndicatorTone::Accent,
            IndicatorTone::Success,
            IndicatorTone::Warning,
            IndicatorTone::Danger,
            IndicatorTone::Neutral,
            IndicatorTone::Custom(ColorRgba::rgb(0x3B, 0x8B, 0xF6)),
        ] {
            let (bg, fg) = tone.resolve(&theme);
            assert_ne!(bg.a, 0);
            assert_ne!(fg.a, 0);
        }
    }
}

#[test]
fn indicator_badge_accessibility_distinguishes_decorative_vs_status() {
    register_core_tables();
    let mut decorative = ReactiveSurface::new(SurfaceId::from_raw_or_null(201), || {
        IndicatorBadge::builder().size(9.0).test_id("dot").build()
    });
    decorative.reconcile(FrameId(1));
    assert!(decorative.store().live_nodes().any(|id| {
        decorative
            .store()
            .try_row::<Accessibility>(id)
            .is_some_and(|a| a.hidden())
    }));

    let mut counted = ReactiveSurface::new(SurfaceId::from_raw_or_null(202), || {
        IndicatorBadge::builder()
            .count(4)
            .size(18.0)
            .test_id("unread")
            .build()
    });
    counted.reconcile(FrameId(1));
    assert!(counted.store().live_nodes().any(|id| {
        counted
            .store()
            .try_row::<Accessibility>(id)
            .is_some_and(|a| !a.hidden() && a.role() == Some(AriaRole::Status))
    }));
}
