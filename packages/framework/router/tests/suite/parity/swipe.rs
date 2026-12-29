use nativeview_router::{EdgeSwipeConfig, PageSwipe};

#[test]
fn one_finger_tracks_exactly_and_can_reverse_an_unfinished_spring() {
    for rtl in [true, false] {
        let config = EdgeSwipeConfig::new().rtl(rtl);
        let sign = if rtl { 1. } else { -1. };
        let mut swipe = PageSwipe::new(3, 1, config);
        assert!(swipe.begin(1, 200., 20., 400., 0));
        assert!(!swipe.begin(2, 200., 20., 400., 5));
        assert!(!swipe.drag(2, 0., 20., 10));
        assert!(swipe.drag(1, 200. + sign * 160., 20., 500_000));
        assert_eq!(swipe.progress(), 1.4);
        assert_eq!(swipe.release(2, 200., 20., 510_000), None);
        assert_eq!(swipe.release(1, 200. + sign * 160., 20., 520_000), Some(2));
        assert!(swipe.advance(0.016));
        let mid = swipe.progress();
        assert!(mid > 1.4 && mid < 2.);
        assert!(swipe.begin(3, 200., 20., 400., 550_000));
        assert_eq!(swipe.progress(), mid);
        assert!(swipe.drag(3, 200. - sign * 80., 20., 610_000));
        assert!((swipe.progress() - (mid - 0.2)).abs() < 1e-5);
        assert_eq!(swipe.release(3, 200. - sign * 80., 20., 620_000), Some(1));
        for _ in 0..100 {
            swipe.advance(0.016);
        }
        assert_eq!(swipe.progress(), 1.);
    }
}

#[test]
fn boundaries_resist_but_the_indicator_never_leaves_the_track() {
    let mut swipe = PageSwipe::new(2, 0, EdgeSwipeConfig::new());
    for bad in [0., -1., f32::NAN, f32::INFINITY] {
        assert!(!swipe.begin(1, 10., 20., bad, 0));
    }
    assert!(swipe.begin(1, 10., 20., 320., 0));
    assert!(!swipe.drag(1, 20., 90., 10));
    assert!(!swipe.drag(1, 300., 90., 20));
    assert!(swipe.begin(2, 10., 20., 320., 30));
    assert!(swipe.drag(2, 170., 20., 100_030));
    assert_eq!(swipe.progress(), 0.);
    assert!((-0.5..0.).contains(&swipe.position()));
    assert!(!swipe.drag(2, f32::NAN, 20., 100_045));
    assert_eq!(swipe.release(2, f32::INFINITY, 20., 100_050), None);
    assert!(swipe.position().is_finite());
    assert!(swipe.begin(3, 300., 20., 320., 200_000));
    assert!(swipe.cancel(3));
}

#[test]
fn flick_short_of_threshold_snaps_immediately_with_reduced_motion() {
    let mut swipe = PageSwipe::new(3, 0, EdgeSwipeConfig::new().reduced_motion(true));
    assert!(swipe.begin(7, 300., 20., 400., 0));
    assert!(swipe.drag(7, 270., 20., 20_000));
    assert_eq!(swipe.release(7, 260., 20., 30_000), Some(1));
    assert_eq!(swipe.position(), 1.);
    assert!(!swipe.advance(0.016));
    assert!(swipe.begin(8, 200., 20., 400., 40_000));
    assert!(swipe.drag(8, 170., 20., 540_000));
    assert_eq!(swipe.release(8, 170., 20., 600_000), Some(1));
    assert_eq!(swipe.position(), 1.);
}

#[test]
fn continuous_drag_and_spring_frames_allocate_nothing() {
    let mut swipe = PageSwipe::new(3, 1, EdgeSwipeConfig::default());
    let (page, allocations) = nativeview_test_support::count_allocs(|| {
        swipe.begin(1, 200., 20., 400., 0);
        for x in 1..160 {
            std::hint::black_box(swipe.drag(1, 200. - x as f32, 20., x * 1_000));
        }
        let page = swipe.release(1, 40., 20., 160_000);
        for _ in 0..100 {
            std::hint::black_box(swipe.advance(0.016));
        }
        page
    });
    assert_eq!(page, Some(2));
    assert_eq!(allocations, 0);
}

#[test]
fn resting_before_release_and_reversing_to_origin_never_switch_a_tab() {
    let mut swipe = PageSwipe::new(3, 1, EdgeSwipeConfig::default());
    assert!(swipe.begin(1, 200., 20., 400., 0));
    assert!(swipe.drag(1, 170., 20., 5_000));
    assert_eq!(swipe.release(1, 170., 20., 500_000), Some(1));
    swipe.settle_to(1);
    for _ in 0..100 {
        swipe.advance(0.016);
    }
    assert!(swipe.begin(2, 200., 20., 400., 600_000));
    assert!(swipe.drag(2, 10., 20., 800_000));
    assert_eq!(swipe.release(2, 200., 20., 820_000), Some(1));
}

#[test]
fn invalid_samples_cannot_poison_a_following_sequence_or_select_an_absent_page() {
    for count in [0, 1] {
        let mut swipe = PageSwipe::new(count, usize::MAX, EdgeSwipeConfig::default());
        assert!(!swipe.begin(1, 0., 0., 200., 0));
        assert_eq!(swipe.progress(), 0.);
    }
    let mut swipe = PageSwipe::new(3, 2, EdgeSwipeConfig::default());
    assert!(!swipe.begin(1, f32::NAN, 1., 400., 0));
    assert!(swipe.begin(2, 300., 20., 400., 0));
    assert!(swipe.drag(2, 150., 20., 200_000));
    assert!(swipe.position() > 2. && swipe.position() < 2.375);
    assert_eq!(swipe.progress(), 2.);
    assert_eq!(swipe.release(2, 150., 20., 300_000), Some(2));
    assert!(swipe.begin(3, 300., 20., 400., 300_001));
    let before = swipe.position();
    assert!(swipe.drag(3, 320., 20., 310_001));
    assert!(swipe.position() < before && swipe.position() > 2.);
    assert!(swipe.cancel(3));
    assert!(!swipe.cancel(3));
}
