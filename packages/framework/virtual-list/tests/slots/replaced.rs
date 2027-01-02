//! Lists whose items become others all at once, as when people sort or filter them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_view::{IntoAnyView, Text};
use nativeview_virtual_list::{
    ItemKey, ScrollAlign, StickyMode, StickySpec, VirtualList, VirtualListController, VirtualListControllerConfig,
};

use crate::support::{Host, NO_OVERSCAN};

/// 100 items of 40 px with the keys 0 to 99, ten of them on the screen.
fn list(with_keys: bool, mode: StickyMode, pinned: &[(usize, u16)]) -> (Host, VirtualListController, Rc<RefCell<Vec<u64>>>) {
    let items: Rc<RefCell<Vec<u64>>> = Rc::new(RefCell::new((0..100).collect()));
    let (made, slot) = (Rc::new(Cell::new(None)), Rc::clone(&items));
    let out = Rc::clone(&made);
    let pinned: Arc<[StickySpec]> = pinned.iter().map(|&(index, level)| StickySpec { index, level }).collect();
    let host = Host::new(move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 100,
            fixed_item_size: Some(40.0),
            overscan: NO_OVERSCAN,
            sticky_mode: mode,
            ..VirtualListControllerConfig::default()
        });
        out.set(Some(ctrl));
        let shown = Rc::clone(&slot);
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(400.0)
            .sticky_headers(Arc::clone(&pinned))
            .keyboard_navigation(with_keys)
            .test_id("list")
            .get_key(move |at: usize| ItemKey(slot.borrow()[at]))
            .render_item(move |at: usize| Text(format!("item {}", shown.borrow()[at])).into_any_view())
            .build()
    });
    let ctrl = made.get().expect("made while the list was mounted");
    (host, ctrl, items)
}

/// The first item on the screen, and how far the list is scrolled.
fn top(host: &Host, ctrl: VirtualListController, items: &Rc<RefCell<Vec<u64>>>) -> (u64, f64) {
    host.surface.runtime().run(|| {
        let first = ctrl.visible_range().get().start;
        (items.borrow()[first], ctrl.scroll_offset().get())
    })
}

#[test]
fn what_is_on_the_screen_stays_there() {
    let (mut host, ctrl, items) = list(true, StickyMode::Push, &[]);
    let scroller = host.find("list");
    host.scroll(scroller, 0.0, 800.0);
    // While a finger moves the list, nothing else does.
    host.rest();
    assert_eq!(top(&host, ctrl, &items), (20, 800.0));

    // Five new ones above it, and two of those above it gone.
    let replace = |host: &mut Host, next: Vec<u64>| {
        let count = next.len();
        *items.borrow_mut() = next;
        host.surface.runtime().run(|| ctrl.replace_items(count));
        host.commit();
    };
    replace(&mut host, (200..205).chain(2..100).collect());
    assert_eq!(top(&host, ctrl, &items), (20, 920.0));

    // As many as before, in another order.
    let mut next = items.borrow().clone();
    next.rotate_right(10);
    replace(&mut host, next);
    assert_eq!(top(&host, ctrl, &items), (20, 1_320.0));

    // The end of the list comes closer than where people are.
    replace(&mut host, (0..15).collect());
    assert_eq!(top(&host, ctrl, &items).1, 200.0);
    replace(&mut host, Vec::new());
    assert_eq!(host.surface.runtime().run(|| ctrl.item_count().get()), 0);
}

#[test]
fn people_get_to_an_item_right_after_the_list_became_shorter() {
    for (index, expected) in [(0, 0.0), (3, 120.0), (14, 200.0)] {
        let (mut host, ctrl, items) = list(true, StickyMode::Push, &[]);
        let scroller = host.find("list");
        // The list still glides.
        host.scroll(scroller, 0.0, 2_000.0);
        *items.borrow_mut() = (0..15).collect();
        host.surface.runtime().run(|| ctrl.replace_items(15));
        host.surface.runtime().run(|| ctrl.scroll_to_index(index, ScrollAlign::Nearest));
        host.commit();
        assert_eq!(top(&host, ctrl, &items).1, expected, "{index}");
    }
}

#[test]
fn keys_can_be_left_to_somebody_else() {
    for (with_keys, expected) in [(true, 3_600.0), (false, 0.0)] {
        let (mut host, ctrl, items) = list(with_keys, StickyMode::Push, &[]);
        let node = host.find("list");
        let mut batch = EventBatchBuf::new();
        batch.push_key(InteractionEvent::KeyDown, KeyEventInput {
            surface: SurfaceId::ROOT, node, timestamp: TimestampUs(16_000), key: "End", code: "End",
            flags: EventFlags::EMPTY, key_code: 0,
        });
        let _ = host.surface.dispatch_events(batch.as_validated());
        host.commit();
        assert_eq!(top(&host, ctrl, &items).1, expected, "{with_keys}");
    }
}

#[test]
fn pinned_headers_do_not_cover_what_people_go_to() {
    let deep = StickyMode::Stack { max_depth: 3 };
    let flat = [(0, 0), (30, 0), (60, 0)];
    let nested = [(0, 0), (1, 1), (30, 0), (31, 1), (32, 2), (50, 1), (60, 0)];
    // The item, and how far the list is scrolled for it from the end.
    for (mode, pinned, index, expected) in [
        (StickyMode::Push, &flat[..], 45, 44.0),
        (StickyMode::Push, &flat, 31, 30.0),
        (StickyMode::Push, &flat, 30, 30.0),
        (StickyMode::Push, &flat, 5, 4.0),
        (StickyMode::Push, &flat, 0, 0.0),
        (StickyMode::Push, &[], 45, 45.0),
        (deep, &flat, 45, 44.0),
        (deep, &flat, 30, 30.0),
        (deep, &nested, 45, 42.0),
        (deep, &nested, 55, 53.0),
        (deep, &nested, 50, 49.0),
        (deep, &nested, 30, 30.0),
        (StickyMode::Stack { max_depth: 2 }, &nested, 45, 43.0),
    ] {
        let (mut host, ctrl, items) = list(true, mode, pinned);
        host.surface.runtime().run(|| ctrl.scroll_to_end());
        host.commit();
        host.surface.runtime().run(|| ctrl.scroll_to_index(index, ScrollAlign::Nearest));
        host.commit();
        assert_eq!(top(&host, ctrl, &items).1, expected * 40.0, "{mode:?} {index}");
        // There already, it stays.
        host.surface.runtime().run(|| ctrl.scroll_to_index(index, ScrollAlign::Nearest));
        host.commit();
        assert_eq!(top(&host, ctrl, &items).1, expected * 40.0);
    }
    // Downwards, nothing is in the way.
    let (mut host, ctrl, items) = list(true, StickyMode::Push, &flat);
    host.surface.runtime().run(|| ctrl.scroll_to_index(45, ScrollAlign::Nearest));
    host.commit();
    assert_eq!(top(&host, ctrl, &items).1, 36.0 * 40.0);
}

#[test]
fn delayed_fling_settle_job_cannot_cancel_a_new_idle_prepare() {
    let (mut host, ctrl, _) = list(false, StickyMode::Push, &[]);
    let node = host.find("list");
    host.scroll(node, 0.0, 400.0);
    host.tick_for(120_000);
    // The controller can reconcile before the pending frame job gets CPU time.
    host.surface.in_root_scope(|| ctrl.tick(1_000));
    host.announce(node, [0.0, 800.0, 400.0, 400.0]);
    let shown = |host: &Host| host.surface.in_root_scope(|| ctrl.visible_range().get());
    assert_eq!(shown(&host), 10..30);
    host.tick_for(120_000);
    assert_eq!(shown(&host), 10..30, "the time of the scroll is over, that of the new window is not");
    host.rest();
    assert_eq!(shown(&host), 10..20);
}
