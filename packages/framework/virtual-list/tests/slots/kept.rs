//! The slot of an item that people hold on to while it scrolls away.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_reactive::{Memo, on_cleanup, untrack};
use nativeview_tables::TestIdExt;
use nativeview_view::{IntoAnyView, KeyedRemount, Node};
use nativeview_virtual_list::{
    ItemKey, ItemType, RecyclePoolConfig, RecycledSlot, RenderStack, RowContent, SlotId, SlotRequest, VirtualList,
    VirtualListController, VirtualListControllerConfig,
};

use super::support::{Host, NO_OVERSCAN};

fn stack(max_pool_size: usize, max_per_type: usize) -> RenderStack {
    RenderStack::new(RecyclePoolConfig { max_pool_size, max_per_type })
}

/// Which slots the items get. All are of the same type, except those from 100 on.
fn shown(stack: &mut RenderStack, items: &[u64]) -> Vec<SlotId> {
    let request = |&item: &u64| SlotRequest {
        index: item as usize,
        key: ItemKey::from_u64(item),
        item_type: ItemType::new(u16::from(item >= 100)),
    };
    stack.sync_requests(items.iter().map(request), |_| None, |_, _| 0).iter().map(|slot| slot.slot_id).collect()
}

fn key(item: u64) -> Option<ItemKey> {
    Some(ItemKey::from_u64(item))
}

#[test]
fn no_other_item_gets_the_slot_of_one_that_is_kept() {
    let mut stack = stack(8, 4);
    let [kept, other] = shown(&mut stack, &[1, 2])[..] else { panic!("two slots") };
    stack.keep(key(1));
    // One of the two that left goes on, and it is the one that nobody keeps.
    let now = shown(&mut stack, &[3, 4]);
    assert!(now.contains(&other) && !now.contains(&kept), "{now:?}");
    for item in 5..40 {
        assert!(!shown(&mut stack, &[item, item + 1, item + 2]).contains(&kept), "{item}");
    }
    // It comes back as it was, and not as one that is used again.
    assert_eq!(shown(&mut stack, &[1, 40])[0], kept);
    assert_eq!((stack.active_slots()[0].recycle_epoch, stack.active_slots()[0].reused), (0, false));
}

#[test]
fn a_slot_that_nobody_keeps_any_more_is_one_as_all_others() {
    let mut stack = stack(8, 4);
    let kept = shown(&mut stack, &[1])[0];
    stack.keep(key(1));
    assert!(!shown(&mut stack, &[2]).contains(&kept));
    stack.keep(None);
    assert!(shown(&mut stack, &[2, 3]).contains(&kept));
    assert_eq!(stack.pooled_count(), 0);
}

#[test]
fn the_bounds_of_the_pool_do_not_drop_it() {
    for (max_pool_size, max_per_type) in [(0, 0), (1, 1), (1, 4), (4, 1), (2, 2)] {
        let mut stack = stack(max_pool_size, max_per_type);
        let kept = shown(&mut stack, &[1, 2, 3, 100, 101, 102])[0];
        stack.keep(key(1));
        for item in 4..12 {
            assert!(shown(&mut stack, &[item, 100 + item]).iter().all(|slot| *slot != kept));
        }
        assert!(shown(&mut stack, &[]).is_empty());
        // The others keep to them.
        assert!(stack.pooled_count_for(ItemType::new(0)) <= max_per_type + 1, "{max_pool_size} {max_per_type}");
        assert!(stack.pooled_count() <= max_pool_size.max(1) + 1, "{max_pool_size} {max_per_type}");
        assert_eq!(shown(&mut stack, &[1])[0], kept, "{max_pool_size} {max_per_type}");
    }
}

/// What was mounted for an item and is not there any more, and what is.
#[derive(Default)]
struct Seen {
    mounted: Vec<usize>,
    gone: Vec<usize>,
}

/// What an app leaves in the slot stays mounted, however far people scroll.
#[test]
fn what_is_in_it_stays_mounted_while_it_is_scrolled_away() {
    let seen = Rc::new(RefCell::new(Seen::default()));
    let found = Rc::new(RefCell::new(None));
    let mut host = Host::new({
        let (seen, found) = (Rc::clone(&seen), Rc::clone(&found));
        move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 1_000,
                fixed_item_size: Some(40.0),
                overscan: NO_OVERSCAN,
                row_content: RowContent::Exact,
                ..VirtualListControllerConfig::default()
            });
            *found.borrow_mut() = Some(list);
            VirtualList::builder()
                .controller(list)
                .viewport_override(400.0)
                .test_id("list")
                .render_recycled_item(move |slot: RecycledSlot| {
                    let seen = Rc::clone(&seen);
                    // The third one is held, so it does not go with its place.
                    let shown = Memo::new(move || {
                        let index = slot.index.get();
                        (slot.active.get() || index == 3).then_some(index)
                    });
                    KeyedRemount::new(move || shown.get(), move |shown: &Option<usize>| match *shown {
                        Some(index) => {
                            seen.borrow_mut().mounted.push(index);
                            let seen = Rc::clone(&seen);
                            on_cleanup(move || seen.borrow_mut().gone.push(index));
                            Node::new().test_id(format!("item-{index}")).into_any_view()
                        }
                        None => ().into_any_view(),
                    })
                    .into_any_view()
                })
                .build()
        }
    });
    let list = found.borrow().expect("a list");
    let node = host.find("list");
    let held = host.find("item-3");
    host.surface.runtime().run(|| list.keep(Some(ItemKey::from_u64(3))));
    for step in 1..30 {
        host.scroll(node, 0.0, step as f32 * 390.0);
        host.settle();
        assert_eq!(host.find("item-3"), held, "{step}");
    }
    assert!(!seen.borrow().gone.contains(&3) && seen.borrow().gone.contains(&4));
    // Back at the top, it is in its place, and there once.
    host.scroll(node, 0.0, 0.0);
    host.settle();
    assert_eq!(host.find("item-3"), held);
    assert_eq!(seen.borrow().mounted.iter().filter(|index| **index == 3).count(), 1);
    assert!(host.surface.runtime().run(|| untrack(|| list.visible_range().get())).contains(&3));
    // Without anybody who holds it, its place goes to others.
    host.surface.runtime().run(|| list.keep(None));
    for step in 1..30 {
        host.scroll(node, 0.0, step as f32 * 390.0);
        host.settle();
    }
    assert!(host.surface.store().find_by_test_id("item-3").is_none());
}
