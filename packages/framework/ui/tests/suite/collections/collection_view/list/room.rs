//! What fits on the screen, and what stays there.

use nativeview_store::Length;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Layout;
use nativeview_view::Node;

use super::*;

#[test]
fn nothing_of_the_system_covers_the_last_record() {
    let safe = SafeAreaInsets::new(59.0, 20.0, 34.0, 10.0);
    let height = |phone: &Phone, id: &str| phone.surface.store().row::<Layout>(phone.node(id)).min_height();
    let window = ContainerSize::new(390.0, 844.0);
    let traits = |keyboard: f32| {
        TraitOverrides::new()
            .with::<SafeAreaInsets>(safe)
            .with::<ContainerSize>(window)
            .with::<KeyboardInsets>(KeyboardInsets::new(keyboard, 250, KeyboardInsetFlags::VISIBLE))
    };
    // Below the footer.
    let phone = Phone::with(seeing(&["title"]), traits(0.0), CollectionLook::default());
    assert_eq!(height(&phone, "deals-below"), Length::points(34.0));
    assert!(!phone.has("deals-room"));
    // Without one, the records go on below the bar of the system, and the last one comes to stand above it.
    let bare = CollectionLook { is_footer_hidden: true, ..CollectionLook::default() };
    let phone = Phone::with(seeing(&["title"]), traits(0.0), bare);
    assert_eq!((height(&phone, "deals-below"), height(&phone, "deals-room")), (Length::points(0.0), Length::points(34.0)));
    // A keyboard takes the room away for good.
    let phone = Phone::with(seeing(&["title"]), traits(300.0), bare);
    assert_eq!(height(&phone, "deals-below"), Length::points(300.0));
}

/// A list keeps clear of the part of a keyboard that is over it. In a page that goes on below the window, what people type
/// in is scrolled above the keyboard, and the list keeps its height.
#[test]
fn a_keyboard_takes_only_the_room_that_it_covers() {
    let below = |top: f32| {
        let sheet = Sheet::on(Some(screen(390.0, 844.0)), deals(), seeing(&["title"]), move |table| {
            let traits = TraitOverrides::new()
                .with::<ContainerSize>(ContainerSize::new(390.0, 844.0))
                .with::<KeyboardInsets>(KeyboardInsets::new(300.0, 250, KeyboardInsetFlags::VISIBLE));
            let look = CollectionLook::default();
            let list = CollectionView::builder().table(table).test_id("deals").look(look).build().into_any_view();
            let space = Node::new().style(move || TypedStyle::new().height_px(top).flex_shrink(0.0));
            let list = Node::new().style(|| TypedStyle::new().height_px(400.0).flex_shrink(0.0)).child(list);
            let page = Node::new().style(|| TypedStyle::new().flex_col().width_px(390.0)).child(space).child(list);
            TraitScope::new(traits, page).into_any_view()
        });
        let mut phone = Phone { sheet, opened: Rc::default() };
        phone.settle();
        phone.surface.store().row::<Layout>(phone.node("deals-below")).min_height()
    };
    assert_eq!(below(0.0), Length::points(0.0), "the keyboard begins at 544");
    assert_eq!(below(244.0), Length::points(100.0));
    assert_eq!(below(444.0), Length::points(300.0), "down to the end of the window");
    assert_eq!(below(500.0), Length::points(0.0), "in a page that is higher than the window");
    assert_eq!(below(4_000.0), Length::points(0.0));
}

#[test]
fn a_long_list_only_has_what_is_on_the_screen() {
    let mut phone = long(100_000);
    assert_eq!(phone.act(|table| table.lines()), 100_000);
    let rows = |phone: &Phone| phone.html().matches("role=\"treeitem\"").count();
    assert!(rows(&phone) < 40, "{}", rows(&phone));
    phone.keys("End");
    assert_eq!(phone.cursor(), "deals-add");
    phone.keys("ArrowUp");
    assert_eq!((phone.cursor().as_str(), phone.selected().len()), ("deals-line-99999", 0));
    // However far people scroll, there are not more nodes. Lines that nobody needs any more go away after a while, by the
    // clock of the machine, so this is about the most there ever are.
    let nodes = |phone: &mut Phone, steps: std::ops::Range<u16>| {
        let most = steps.map(|step| {
            phone.scroll(f32::from(step) * 5_000.0);
            phone.surface.store().live_count()
        });
        let most = most.max().expect("a step");
        assert!(rows(phone) < 60, "{}", rows(phone));
        phone.catch_up();
        most.max(phone.surface.store().live_count())
    };
    let few = nodes(&mut phone, 1..20);
    let many = nodes(&mut phone, 20..80);
    assert!(many <= few + few / 10, "{few} {many}");
}

#[test]
fn what_is_on_the_screen_stays_there() {
    let mut phone = long(300);
    phone.scroll(6_000.0);
    phone.scroll(6_000.0);
    let first = |phone: &Phone| (0..300).find(|at| phone.has(&format!("deals-line-{at}"))).unwrap();
    let before = first(&phone);
    let node = phone.node(&format!("deals-line-{}", before + 3));
    // Someone else adds a record above.
    phone.get([row("a0", &[("title", text("New"))])], 3, false);
    assert_eq!(phone.node(&format!("deals-line-{}", before + 4)), node, "the same line one further");
    // At the top, people see what comes.
    phone.scroll(0.0);
    phone.scroll(0.0);
    phone.get([row("a1", &[("title", text("Newer"))])], 4, false);
    assert!(phone.has("deals-line-0"));
    // Another order starts at its top.
    phone.scroll(6_000.0);
    phone.act(|table| table.spec().with_mut(|spec| spec.sort_by("amount", Some(Order::Descending), false)));
    assert_eq!(phone.asked_to_scroll(), Some(0.0));
}
