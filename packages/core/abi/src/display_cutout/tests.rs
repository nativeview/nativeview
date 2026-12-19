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

#[test]
fn ios_safe_area_inference_handles_portrait_and_landscape() {
    let di = DisplayCutout::from_ios_safe_area(393.0, 852.0, 59.0, 0.0, 34.0, 0.0);
    assert_eq!(di.kind, DisplayCutoutKind::DynamicIsland);
    assert!(di.is_top_dynamic_island());
    assert!((di.primary_top_rect().unwrap().x - 133.5).abs() < 0.01);

    let di_land = DisplayCutout::from_ios_safe_area(852.0, 393.0, 0.0, 0.0, 21.0, 59.0);
    assert_eq!(di_land.kind, DisplayCutoutKind::DynamicIsland);
    assert_eq!(di_land.rects()[0].cutout_edge(), DisplayCutoutEdge::Left);

    let notch = DisplayCutout::from_ios_safe_area(390.0, 844.0, 47.0, 0.0, 34.0, 0.0);
    assert_eq!(notch.kind, DisplayCutoutKind::Notch);
    assert!(notch.is_top_notch());

    let ipad = DisplayCutout::from_ios_safe_area(1024.0, 768.0, 24.0, 0.0, 20.0, 0.0);
    assert_eq!(ipad, DisplayCutout::NONE);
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
