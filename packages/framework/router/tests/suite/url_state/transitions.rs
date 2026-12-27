use super::*;
use nativeview_tables::tables::{SharedTransition, Transform};

fn x(surface: &ReactiveSurface, name: &str) -> f32 {
    let store = surface.store();
    let node = store.find_by_test_id(name).unwrap();
    let wrapper = store.parent(node).unwrap();
    store
        .try_row::<Transform>(wrapper)
        .map_or(0.0, |row| row.translate_x())
}

#[test]
fn nested_swipe_moves_only_the_page_and_back_finishes_from_the_finger() {
    for rtl in [false, true] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let mut surface = ReactiveSurface::new(SID, move || {
            RouterProvider::new(doc("a"), move |_| {
                out.set(Some((use_router::<App>(), use_back_gesture_state())));
                Node::new().test_id("frame").child(
                    Outlet::nested(nested, |page| Node::new().test_id(page.to_path()))
                        .retention(RetentionPolicy::Unmount),
                )
            })
            .with_edge_swipe_back(EdgeSwipeConfig::new().rtl(rtl))
        });
        surface.reconcile(FrameId(1));
        let (nav, gesture) = handle.get().unwrap();
        let page = surface.store().find_by_test_id("/documents/a").unwrap();
        let wrapper = surface.store().parent(page).unwrap();
        let pane = surface.store().parent(wrapper).unwrap();
        let mut batch = EventBatchBuf::new();
        batch.push_layout(nativeview_abi::LayoutEventInput {
            surface: SID, node: pane, timestamp: TimestampUs(1),
            x: 100.0, y: 0.0, width: 400.0, height: 600.0,
        });
        surface.dispatch_events(batch.as_validated());
        surface.run_in_runtime(|| {
            gesture.set_viewport_width(900.0);
            nav.push(doc("b")).unwrap();
        });
        surface.reconcile(FrameId(2));
        let dir = if rtl { -1.0 } else { 1.0 };
        assert_eq!(x(&surface, "/documents/b"), dir * 400.0);
        assert_eq!(x(&surface, "frame"), 0.0);
        for i in 3..70 {
            surface.tick(i * 16);
            surface.reconcile(FrameId(i));
        }
        assert!(surface.store().find_by_test_id("/documents/a").is_none());
        surface.run_in_runtime(|| gesture.apply_external_progress(0.5, true));
        surface.reconcile(FrameId(70));
        assert_eq!(x(&surface, "frame"), 0.0);
        assert_eq!(x(&surface, "/documents/b"), dir * 200.0);
        assert!((x(&surface, "/documents/a") + dir * 60.0).abs() < 0.01);
        surface.run_in_runtime(|| {
            nav.pop().unwrap();
        });
        surface.reconcile(FrameId(71));
        assert!(!surface.run_in_runtime(|| gesture.is_active()));
        assert_eq!(x(&surface, "/documents/b"), dir * 200.0);
        for i in 72..140 {
            surface.tick(i * 16);
            surface.reconcile(FrameId(i));
        }
        assert!(surface.store().find_by_test_id("/documents/b").is_none());
        assert_eq!(x(&surface, "/documents/a"), 0.0);
        surface.run_in_runtime(|| {
            gesture.set_config(EdgeSwipeConfig::new().reduced_motion(true));
            nav.push(doc("c")).unwrap();
        });
        surface.reconcile(FrameId(140));
        assert_eq!(x(&surface, "/documents/c"), 0.0);
        assert!(surface.store().find_by_test_id("/documents/a").is_none());
    }
}

#[test]
fn zoom_dismissal_follows_guard_changes_without_remounting_the_destination() {
    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let asked = Rc::new(RefCell::new(None));
    let question = asked.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        RouterProvider::new(App::Home, move |route| {
            let dirty = Signal::new(false);
            out.set(Some((use_router::<App>(), dirty)));
            let question = question.clone();
            if *route == App::Home {
                return AnyView::new(Text("home"));
            }
            use_leave_guard(
                move || dirty.get(),
                move |attempt| {
                    question.replace(Some(attempt));
                },
            );
            AnyView::new(Hero::zoom_destination("cover", Text("detail")).test_id("zoom"))
        })
    });
    surface.reconcile(FrameId(1));
    let nav = handle.get().unwrap().0;
    surface.run_in_runtime(|| nav.push(doc("a")).unwrap());
    surface.reconcile(FrameId(2));
    let dirty = handle.get().unwrap().1;
    let node = surface.store().find_by_test_id("zoom").unwrap();
    for (i, held) in [false, true, false, true].into_iter().enumerate() {
        surface.run_in_runtime(|| dirty.set(held));
        surface.reconcile(FrameId(3 + i as u64));
        assert_eq!(
            surface
                .store()
                .try_row::<SharedTransition>(node)
                .unwrap()
                .prevent_dismiss(),
            held
        );
    }
    surface.run_in_runtime(|| {
        assert_eq!(nav.pop(), Err(NavigationError::Held));
        let rejected = asked.take().unwrap();
        assert_eq!(nav.pop(), Err(NavigationError::Held));
        assert!(!rejected.proceed());
        assert!(asked.take().unwrap().proceed());
        assert_eq!(nav.current_route(), App::Home);
    });
}
