use super::*;
use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::TestIdExt;
use nativeview_view::{ReactiveSurface, Text};

#[test]
fn active_tab_reselect_scrolls_matching_panel_to_top() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        TabsRoot::builder()
            .default_value("a")
            .id_prefix("t")
            .children(AnyView::new((
                TabList::builder()
                    .children(AnyView::new((
                        TabTrigger::builder()
                            .value("a")
                            .test_id("ta")
                            .children(AnyView::new(Text("A")))
                            .build(),
                        TabTrigger::builder()
                            .value("b")
                            .test_id("tb")
                            .children(AnyView::new(Text("B")))
                            .build(),
                    )))
                    .build(),
                TabPanel::builder()
                    .value("a")
                    .test_id("pa")
                    .children(ChildrenFn::new(|| AnyView::new(Text("PA"))))
                    .build(),
                TabPanel::builder()
                    .value("b")
                    .test_id("pb")
                    .children(ChildrenFn::new(|| AnyView::new(Text("PB"))))
                    .build(),
            )))
            .build()
    });
    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("frame 1");
    let (ta, tb) = (
        surface.store().find_by_test_id("ta").expect("ta"),
        surface.store().find_by_test_id("tb").expect("tb"),
    );
    let pa = surface.store().find_by_test_id("pa").expect("pa");
    assert_eq!(
        surface
            .store()
            .try_row::<Scroll>(pa)
            .map_or(0, |s| s.requested_scroll_seq()),
        0
    );

    let press = |surf: &mut ReactiveSurface, be: &mut HeadlessBackend, node, ts, frame| {
        let mut b = EventBatchBuf::new();
        b.push_press(SurfaceId::ROOT, node, TimestampUs(ts), 4.0, 4.0);
        assert!(surf.dispatch_events(b.as_validated()));
        surf.commit_to(FrameId(frame), be).expect("commit");
    };
    press(&mut surface, &mut backend, ta, 10, 2);
    let sc = surface
        .store()
        .try_row::<Scroll>(pa)
        .expect("scroll row on reselect");
    assert_eq!(sc.requested_scroll_y(), Some(0.0));
    assert!(sc.requested_scroll_seq() > 0);
    let seq1 = sc.requested_scroll_seq();

    // Switching to "b" and back to "a" must NOT spuriously trigger scroll-to-top.
    press(&mut surface, &mut backend, tb, 20, 3);
    let pb = surface.store().find_by_test_id("pb").expect("pb");
    assert_eq!(
        surface
            .store()
            .try_row::<Scroll>(pb)
            .map_or(0, |s| s.requested_scroll_seq()),
        0
    );
    press(&mut surface, &mut backend, ta, 30, 4);
    let pa2 = surface.store().find_by_test_id("pa").expect("pa2");
    assert_eq!(
        surface
            .store()
            .try_row::<Scroll>(pa2)
            .map_or(0, |s| s.requested_scroll_seq()),
        0
    );

    // Re-tapping "a" after switch-back advances requested_scroll_seq again.
    press(&mut surface, &mut backend, ta, 40, 5);
    let sc2 = surface
        .store()
        .try_row::<Scroll>(pa2)
        .expect("scroll row on 2nd reselect");
    assert_eq!(sc2.requested_scroll_y(), Some(0.0));
    assert!(sc2.requested_scroll_seq() > seq1);
}
