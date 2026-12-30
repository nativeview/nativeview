//! The preview is visible while swiping, but never a keyboard destination.
use super::*;
use nativeview_view::use_frame_loop;

#[test]
fn the_previous_page_ticks_only_when_visible() {
    let ticks = Rc::new(Cell::new(0));
    let out = ticks.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        EdgeSwipeBack::new(true, |()| {})
            .previous(LazyChildren::new(move || {
                let clock = use_frame_loop(move |_| {
                    out.set(out.get() + 1);
                    true
                });
                clock.start();
                page("previous")
            }))
            .child(page("detail"))
    });
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    h.frames(60);
    assert_eq!(ticks.get(), 0);
    h.down((6., 200.));
    h.drag((106., 200.));
    h.frames(10);
    assert!(ticks.get() > 0);
    h.send(h.id, PointerCancel, (106., 200.));
    h.frames(60);
    let stopped = ticks.get();
    h.frames(60);
    assert_eq!(ticks.get(), stopped);
}

#[test]
fn the_hidden_page_cannot_receive_global_shortcuts() {
    let calls = Rc::new(Cell::new(0));
    let out = calls.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        EdgeSwipeBack::new(true, |()| {})
            .previous(page("list").global_key_target(true).on_key(KeyDown, move |cx| {
                if cx.event().key() == "k" {
                    out.set(out.get() + 1);
                }
            }))
            .child(page("detail"))
    });
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    key(&mut h, "k");
    assert_eq!(calls.get(), 0);
    h.down((6., 200.));
    h.drag((106., 200.));
    h.send(h.id, PointerCancel, (106., 200.));
    h.frames(60);
    key(&mut h, "k");
    assert_eq!(calls.get(), 0);
}

#[test]
fn tab_stays_on_the_foreground_during_a_drag() {
    let selected = Rc::new(Cell::new(None));
    let out = selected.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let control = |name| page(name).with(table_fn(|tx, node| {
            tx.edit::<Interaction>(node).focusable(true).tab_index(Some(0));
        }));
        EdgeSwipeBack::new(true, |()| {})
            .previous(control("list"))
            .child(control("detail").with(table_fn(move |_, node| out.set(Some(node)))))
    });
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    h.down((6., 200.));
    h.drag((106., 200.));
    for direction in [nativeview_abi::FocusMove::Next, nativeview_abi::FocusMove::Prev] {
        let focused = h.rt.traverse_focus(selected.get(), direction, Default::default()).expect("Tab");
        assert_eq!(focused.target, selected.get());
    }
}
