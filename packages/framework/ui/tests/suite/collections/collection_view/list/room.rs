//! What fits on the screen, and what stays there.

use nativeview_store::Length;
use nativeview_tables::tables::Layout;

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
    // However far people scroll, there are not more nodes.
    let nodes = |phone: &mut Phone, steps: std::ops::Range<u16>| {
        steps.for_each(|step| phone.scroll(f32::from(step) * 5_000.0));
        assert!(rows(phone) < 60, "{}", rows(phone));
        // A line can wait for a later frame to get its content, if the machine is slow.
        phone.settle();
        phone.surface.store().live_count()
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
