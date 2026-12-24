use super::*;

#[test]
fn wire_round_trip_dynamic_island_and_multi_rect() {
    let di = DisplayCutout::dynamic_island(393.0);
    let (buf, len) = di.to_le_bytes();
    assert_eq!(len, 20 + 24);
    assert!(DisplayCutout::is_valid_payload_len(&buf[..len]));
    let decoded = DisplayCutout::decode_le(&buf[..len]).expect("decode");
    assert_eq!(decoded, di);
    assert!(decoded.is_top_dynamic_island());
    assert_eq!(decoded.primary_top_rect().unwrap().width, 126.0);

    let dual = DisplayCutout::new(
        32.0,
        0.0,
        0.0,
        12.0,
        DisplayCutoutKind::PunchHole,
        DisplayCutoutFlags::WATERFALL,
        &[
            NvDisplayCutoutRect::new(
                180.0,
                8.0,
                28.0,
                28.0,
                14.0,
                DisplayCutoutKind::PunchHole,
                DisplayCutoutEdge::Top,
            ),
            NvDisplayCutoutRect::new(
                0.0,
                0.0,
                12.0,
                800.0,
                0.0,
                DisplayCutoutKind::Waterfall,
                DisplayCutoutEdge::Left,
            ),
        ],
    );
    let (buf2, len2) = dual.to_le_bytes();
    assert_eq!(len2, 20 + 48);
    assert_eq!(DisplayCutout::decode_le(&buf2[..len2]), Some(dual));
}

#[test]
fn rejects_malformed_payloads() {
    assert_eq!(DisplayCutout::decode_le(&[]), None);
    assert_eq!(DisplayCutout::decode_le(&[0u8; 19]), None);
    let mut bad_count = [0u8; 20];
    bad_count[17] = 5;
    assert_eq!(DisplayCutout::decode_le(&bad_count), None);
    let mut truncated = [0u8; 24];
    truncated[17] = 1;
    assert_eq!(DisplayCutout::decode_le(&truncated), None);
}

fn iphone(w: f32, h: f32, [top, right, left]: [f32; 3], edge: DisplayCutoutEdge) -> DisplayCutout {
    DisplayCutout::from_iphone_safe_area(w, h, top, right, left, edge)
}

#[test]
fn every_iphone_family_has_one_shape_in_both_orientations() {
    use DisplayCutoutEdge::{Left, None as Unknown, Right, Top};
    // (short side, long side, inset, breadth, depth, gap)
    for (short, long, inset, breadth, depth, gap) in [
        (375.0, 812.0, 44.0, 209.0, 30.0, 0.0),
        (414.0, 896.0, 44.0, 209.0, 30.0, 0.0),
        (414.0, 896.0, 48.0, 162.0, 34.0, 0.0),
        (390.0, 844.0, 47.0, 162.0, 34.0, 0.0),
        (375.0, 812.0, 50.0, 162.0, 34.0, 0.0),
        (393.0, 852.0, 59.0, 126.0, 37.0, 11.0),
        (402.0, 874.0, 62.0, 126.0, 37.0, 14.0),
        (440.0, 956.0, 62.0, 126.0, 37.0, 14.0),
        (420.0, 912.0, 68.0, 126.0, 37.0, 14.0),
    ] {
        let rect = |c: DisplayCutout| {
            let r = c.rects()[0];
            (r.x, r.y, r.width, r.height, r.cutout_edge())
        };
        let along = (short - breadth) * 0.5;
        let portrait = iphone(short, long, [inset, 0.0, 0.0], Unknown);
        assert_eq!(rect(portrait), (along, gap, breadth, depth, Top), "{inset}");
        assert_eq!((portrait.safe_top, portrait.safe_left, portrait.safe_right), (inset, 0.0, 0.0));
        // iOS reports the same inset on both sides in landscape.
        let left = iphone(long, short, [0.0, inset, inset], Left);
        assert_eq!(rect(left), (gap, along, depth, breadth, Left), "{inset}");
        assert_eq!((left.safe_top, left.safe_left, left.safe_right), (0.0, inset, 0.0));
        let right = iphone(long, short, [0.0, inset, inset], Right);
        assert_eq!(rect(right), (long - depth - gap, along, depth, breadth, Right), "{inset}");
        assert_eq!((right.safe_left, right.safe_right), (0.0, inset));
        assert_eq!(iphone(long, short, [0.0, inset, inset], Unknown), left, "a tie goes left");
        assert_eq!(iphone(long, short, [0.0, inset, 0.0], Unknown), right);
        assert_eq!((portrait.kind, portrait.rects()[0].corner_radius), (left.kind, left.rects()[0].corner_radius));
    }
}

#[test]
fn a_named_preset_is_drawn_on_any_window() {
    for width in [320.0, 393.0, 460.0, 461.0, 1280.0, 3840.0] {
        for (cutout, breadth) in [
            (DisplayCutout::dynamic_island(width), 126.0),
            (DisplayCutout::iphone_notch(width), 162.0),
            (DisplayCutout::macbook_notch(width), 196.0),
            (DisplayCutout::android_punch_hole(width), 28.0),
        ] {
            let r = cutout.primary_top_rect().unwrap_or_else(|| panic!("{width}: {:?}", cutout.kind));
            assert_eq!((r.x, r.width), ((width - breadth) * 0.5, breadth), "{width}");
        }
    }
    for width in [0.0, -1.0, f32::NAN] {
        assert_eq!(DisplayCutout::dynamic_island(width).rects()[0].x, 0.0);
    }
    // Only recognising a device from its insets has a limit.
    assert_eq!(iphone(1280.0, 800.0, [59.0, 0.0, 0.0], DisplayCutoutEdge::None), DisplayCutout::NONE);
}

#[test]
fn windows_without_a_cutout_have_none() {
    let none = DisplayCutoutEdge::None;
    for (w, h, insets) in [
        (375.0, 667.0, [20.0, 0.0, 0.0]),    // iPhone SE
        (667.0, 375.0, [0.0, 0.0, 0.0]),     // iPhone SE, landscape
        (1024.0, 768.0, [24.0, 0.0, 0.0]),   // iPad
        (1024.0, 768.0, [59.0, 0.0, 0.0]),   // no iPhone is this wide
        (0.0, 852.0, [59.0, 0.0, 0.0]),
        (393.0, f32::NAN, [59.0, 0.0, 0.0]),
        (393.0, 852.0, [f32::NAN, f32::INFINITY, -59.0]),
    ] {
        assert_eq!(iphone(w, h, insets, none), DisplayCutout::NONE, "{w}x{h} {insets:?}");
    }
}

/// A report of a surface filling its `w` x `h` window.
fn report(source: DisplayCutoutSource, w: f32, h: f32, rects: &[NvDisplayCutoutRect]) -> NvDisplayCutoutReport {
    let mut r = NvDisplayCutoutReport {
        window_width: w,
        window_height: h,
        surface_width: w,
        surface_height: h,
        source: source as u8,
        rect_count: rects.len() as u32,
        ..NvDisplayCutoutReport::default()
    };
    for (slot, rect) in r.rects.iter_mut().zip(rects) {
        *slot = *rect;
    }
    r
}

fn raw_rect(x: f32, y: f32, width: f32, height: f32) -> NvDisplayCutoutRect {
    NvDisplayCutoutRect { x, y, width, height, ..NvDisplayCutoutRect::ZERO }
}

#[test]
fn an_embedded_surface_sees_the_part_of_the_cutout_that_covers_it() {
    let mut r = report(DisplayCutoutSource::Iphone, 393.0, 852.0, &[]);
    r.safe_top = 59.0;
    assert_eq!(DisplayCutout::from_report(&r), DisplayCutout::dynamic_island(393.0));

    // The right half of the window, starting 20 points down: the pill's right part, moved.
    (r.surface_x, r.surface_y, r.surface_width, r.surface_height) = (196.5, 20.0, 196.5, 800.0);
    let half = DisplayCutout::from_report(&r);
    let rect = half.rects()[0];
    assert_eq!((rect.x, rect.y, rect.width, rect.height), (0.0, 0.0, 63.0, 28.0));
    assert_eq!((half.safe_top, half.kind), (39.0, DisplayCutoutKind::DynamicIsland));

    // Below the pill, beside it, empty, or at an unknown place: nothing.
    for (x, y, w, h) in [
        (0.0, 48.0, 393.0, 700.0),
        (0.0, 0.0, 133.0, 852.0),
        (0.0, 0.0, 0.0, 852.0),
        (f32::NAN, 0.0, 393.0, 852.0),
    ] {
        (r.surface_x, r.surface_y, r.surface_width, r.surface_height) = (x, y, w, h);
        assert_eq!(DisplayCutout::from_report(&r), DisplayCutout::NONE, "{x},{y} {w}x{h}");
    }
}

#[test]
fn landscape_insets_shrink_by_the_gap_to_an_embedded_surface() {
    let mut r = report(DisplayCutoutSource::Iphone, 852.0, 393.0, &[]);
    (r.safe_left, r.safe_right) = (59.0, 59.0);
    r.landscape_edge = DisplayCutoutEdge::Right as u8;
    (r.surface_x, r.surface_width) = (400.0, 440.0);
    let c = DisplayCutout::from_report(&r);
    assert_eq!((c.safe_right, c.safe_left, c.safe_top), (47.0, 0.0, 0.0));
    assert_eq!(c.rects()[0].x, 852.0 - 37.0 - 11.0 - 400.0);
}

#[test]
fn a_mac_window_sees_the_camera_housing_only_while_it_is_under_it() {
    let notch = raw_rect(655.0, 0.0, 202.0, 38.0);
    let mut r = report(DisplayCutoutSource::Macbook, 1512.0, 982.0, &[notch]);
    r.safe_top = 38.0;
    let full = DisplayCutout::from_report(&r);
    assert_eq!((full.kind, full.safe_top, full.rects()[0].corner_radius), (DisplayCutoutKind::Notch, 38.0, 10.0));
    (r.surface_x, r.surface_y, r.surface_width, r.surface_height) = (600.0, 24.0, 400.0, 300.0);
    let under = DisplayCutout::from_report(&r);
    assert_eq!((under.rects()[0].x, under.rects()[0].height, under.safe_top), (55.0, 14.0, 14.0));
    r.surface_y = 38.0;
    assert_eq!(DisplayCutout::from_report(&r), DisplayCutout::NONE);
}

#[test]
fn a_mac_that_reports_no_safe_area_has_a_housing_as_deep_as_the_menu_bar_halves() {
    let halves = raw_rect(655.0, 0.0, 202.0, 32.0);
    let mut r = report(DisplayCutoutSource::Macbook, 1512.0, 982.0, &[halves]);
    for (safe_top, depth) in [(38.0, 38.0), (0.0, 32.0), (f32::NAN, 32.0)] {
        r.safe_top = safe_top;
        let c = DisplayCutout::from_report(&r);
        assert_eq!((c.safe_top, c.rects()[0].height), (depth, depth), "{safe_top}");
    }
}

/// Insets are measured from the surface's edges, wherever these are.
#[test]
fn insets_follow_the_edges_of_the_surface() {
    // Curved edges: insets on all sides, no rectangle that could be clipped away.
    let mut base = report(DisplayCutoutSource::Rects, 400.0, 800.0, &[]);
    base.flags = DisplayCutoutFlags::WATERFALL.bits();
    (base.safe_top, base.safe_right, base.safe_bottom, base.safe_left) = (10.0, 20.0, 30.0, 40.0);
    let insets = |x: f32, y: f32, w: f32, h: f32, window: (f32, f32)| {
        let mut r = base;
        (r.surface_x, r.surface_y, r.surface_width, r.surface_height) = (x, y, w, h);
        (r.window_width, r.window_height) = window;
        let c = DisplayCutout::from_report(&r);
        [c.safe_top, c.safe_right, c.safe_bottom, c.safe_left]
    };
    let window = (400.0, 800.0);
    assert_eq!(insets(0.0, 0.0, 400.0, 800.0, window), [10.0, 20.0, 30.0, 40.0], "fills the window");
    assert_eq!(insets(5.0, 4.0, 389.0, 794.0, window), [6.0, 14.0, 28.0, 35.0], "ends inside it");
    assert_eq!(insets(100.0, 100.0, 200.0, 200.0, window), [0.0; 4], "clear of every edge");
    assert_eq!(insets(-5.0, -6.0, 412.0, 814.0, window), [16.0, 27.0, 38.0, 45.0], "reaches past every edge");
    for unknown in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            insets(0.0, 0.0, 400.0, 800.0, (unknown, unknown)),
            [10.0, 20.0, 30.0, 40.0],
            "a window of size {unknown} ends where the surface ends"
        );
    }
    // A side without an inset has none, however far the surface reaches past it.
    base.safe_right = 0.0;
    let mut r = base;
    r.surface_width = 500.0;
    assert_eq!(DisplayCutout::from_report(&r).safe_right, 0.0);
}

#[test]
fn reported_rects_are_classified_unless_the_host_knows_the_kind() {
    let hole = raw_rect(192.0, 10.0, 28.0, 28.0);
    let mut r = report(DisplayCutoutSource::Rects, 412.0, 915.0, &[hole, raw_rect(0.0, 0.0, 0.0, 9.0)]);
    r.safe_top = 42.0;
    let c = DisplayCutout::from_report(&r);
    assert_eq!((c.kind, c.rect_count(), c.rects()[0].corner_radius), (DisplayCutoutKind::PunchHole, 1, 14.0));
    r.rects[0].kind = DisplayCutoutKind::Notch as u8;
    assert_eq!(DisplayCutout::from_report(&r).kind, DisplayCutoutKind::Notch);
    r.rect_count = u32::MAX;
    assert_eq!(DisplayCutout::from_report(&r).rect_count(), 1, "a wrong count reads no further than the record");

    // Curved edges have insets but no rectangle.
    let mut curved = report(DisplayCutoutSource::Rects, 412.0, 915.0, &[]);
    assert_eq!(DisplayCutout::from_report(&curved), DisplayCutout::NONE);
    (curved.safe_left, curved.safe_right) = (8.0, 8.0);
    curved.flags = DisplayCutoutFlags::WATERFALL.bits() | 0x8000;
    let c = DisplayCutout::from_report(&curved);
    assert_eq!((c.kind, c.safe_left, c.safe_right), (DisplayCutoutKind::Waterfall, 8.0, 8.0));
    assert_eq!(c.flags, DisplayCutoutFlags::WATERFALL);
}

#[test]
fn classify_rect_distinguishes_punch_hole_pill_and_notch() {
    let (k1, e1, _) = DisplayCutout::classify_rect(192.0, 10.0, 28.0, 28.0, 412.0, 915.0);
    assert_eq!((k1, e1), (DisplayCutoutKind::PunchHole, DisplayCutoutEdge::Top));

    let (k2, e2, _) = DisplayCutout::classify_rect(133.5, 11.0, 126.0, 37.0, 393.0, 852.0);
    assert_eq!((k2, e2), (DisplayCutoutKind::DynamicIsland, DisplayCutoutEdge::Top));

    let (k3, e3, _) = DisplayCutout::classify_rect(114.0, 0.0, 162.0, 34.0, 390.0, 844.0);
    assert_eq!((k3, e3), (DisplayCutoutKind::Notch, DisplayCutoutEdge::Top));
}
