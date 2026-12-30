//! [`OverlayLimits::fit`] has the precedence of CSS. The expected sizes were measured in Chrome 159.

use nativeview_layout::overlay::{OverlayLimits, OwnSize, Size};

/// 232 wide and 300 high, 20 lower for each 10 that it is wider.
fn fit(limits: OverlayLimits, own: OwnSize) -> (f32, f32) {
    let size = limits.fit(&own, |width| 300.0 - 2.0 * (width - own.size.width));
    (size.width, size.height)
}

fn own() -> OwnSize {
    OwnSize::from(Size::new(232.0, 300.0))
}

const NONE: OverlayLimits = OverlayLimits::NONE;

#[test]
fn without_limits_it_has_its_own_size() {
    assert_eq!(fit(NONE, own()), (232.0, 300.0));
    let never = |_: f32| -> f32 { panic!("the height at its own width is known") };
    assert_eq!(OverlayLimits { min_width: 232.0, ..NONE }.fit(&own(), never), Size::new(232.0, 300.0));
}

#[test]
fn it_grows_to_its_anchor_and_the_height_follows() {
    assert_eq!(fit(OverlayLimits { min_width: 252.0, ..NONE }, own()), (252.0, 260.0));
    assert_eq!(fit(OverlayLimits { min_width: 200.0, ..NONE }, own()), (232.0, 300.0));
}

#[test]
fn min_beats_max_and_the_room_beats_every_width() {
    let own = OwnSize { min: Size::new(150.0, 280.0), max: Size::new(240.0, 290.0), ..own() };
    assert_eq!(fit(OverlayLimits { min_width: 252.0, ..NONE }, own), (252.0, 280.0));
    assert_eq!(fit(OverlayLimits { min_width: 252.0, max_width: 100.0, ..NONE }, own), (100.0, 290.0));
    assert_eq!(fit(OverlayLimits { max_height: 100.0, ..NONE }, own), (232.0, 280.0), "a `min_height` counts more");
}

#[test]
fn it_matches_its_anchor_as_far_as_its_style_allows() {
    let own = OwnSize { min: Size::new(150.0, 40.0), max: Size::new(240.0, 290.0), ..own() };
    let matching = |width: f32, height: f32| OverlayLimits { width: Some(width), height: Some(height), ..NONE };
    assert_eq!(fit(matching(200.0, 100.0), own), (200.0, 100.0));
    assert_eq!(fit(matching(100.0, 10.0), own), (150.0, 40.0));
    assert_eq!(fit(matching(500.0, 500.0), own), (240.0, 290.0));
    assert_eq!(fit(OverlayLimits { height: Some(100.0), ..NONE }, own), (232.0, 100.0));
}

#[test]
fn no_box_is_smaller_than_its_padding() {
    let own = OwnSize { insets: Size::new(60.0, 50.0), ..own() };
    assert_eq!(fit(OverlayLimits { max_width: 20.0, max_height: 20.0, ..NONE }, own), (60.0, 50.0));
}
