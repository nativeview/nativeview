//! How people go around, with fingers and keys.

use nativeview_accessibility::SetSemantics;

use super::*;

#[test]
fn headings_stay_at_the_top_while_their_records_scroll() {
    let mut phone = Phone::new(deep());
    let more = (0..60).map(|at| {
        let stage = if at < 40 { "lead" } else { "won" };
        row(&format!("n{at:02}"), &[("title", text(&format!("N{at}"))), ("stage", text(stage))])
    });
    phone.get(more, 2, true);
    phone.scroll(1_200.0);
    assert!(!phone.has("deals-line-0"), "the heading itself is far above");
    let pinned = phone.tag("deals-pinned-0");
    assert_eq!(attribute(&pinned, "aria-hidden"), "true");
    assert!(phone.html().contains(">40<"));
    // It closes there, and does not leave people somewhere in the next group.
    phone.tap("deals-pinned-0");
    phone.frame();
    assert_eq!(phone.act(|table| table.lines()), 22);
    assert_eq!(phone.asked_to_scroll(), Some(0.0));
    phone.scroll(0.0);
    assert_eq!(attribute(&phone.tag("deals-line-0"), "aria-expanded"), "false");
}

/// Groups beside each other take turns at the top. Only a group in another one has its place below that.
#[test]
fn the_next_heading_takes_the_place_of_the_last_one() {
    let more = (0..60).map(|at| {
        let (stage, owner) = (if at < 40 { "lead" } else { "won" }, if at % 40 < 10 { "ann" } else { "bob" });
        let fields = [("title", text(&format!("N{at}"))), ("stage", text(stage)), ("owner", EntityValue::Ref(owner.into()))];
        row(&format!("n{at:02}"), &fields)
    });
    let pinned = |phone: &Phone| {
        let html = phone.html();
        [0, 1].map(|depth| html.matches(&marker(&format!("deals-pinned-{depth}"))).count())
    };
    let one = ViewSpec { groups: vec![Group::new("stage")], ..seeing(&["title"]) };
    let two = ViewSpec { groups: vec![Group::new("stage"), Group::new("owner")], ..one.clone() };
    for (spec, expected) in [(one, [1, 0]), (two, [1, 1])] {
        let mut phone = Phone::new(spec);
        phone.get(more.clone(), 2, true);
        // Every line has the height that is assumed until it is measured, so the second stage begins after 41 or 43.
        for line in [2, 12, 30, 45, 48, 56] {
            phone.scroll(line as f32 * 62.0);
            assert_eq!(pinned(&phone), expected, "{line}");
        }
    }
}

#[test]
fn a_tap_selects_and_opens() {
    let mut phone = Phone::new(seeing(&["title", "amount"]));
    phone.tap("deals-line-1");
    assert_eq!((phone.selected(), phone.opened()), (vec![1], "b".to_owned()));
    // With Shift, all in between are selected, and nothing opens.
    phone.click("deals-line-3", 1, EventFlags::MOD_SHIFT);
    assert_eq!((phone.selected(), phone.opened()), (vec![1, 2, 3], String::new()));
    phone.tap("deals-line-0");
    assert_eq!((phone.selected(), phone.opened()), (vec![0], "a".to_owned()));

    // Without a place to open it, it is only selected.
    let mut sheet = Sheet::show("list", seeing(&["title"]));
    sheet.resize("deals-grid", 390.0, 600.0);
    sheet.click("deals-line-2", 1, EventFlags::EMPTY);
    assert_eq!(sheet.act(|table| table.selection(|selection| selection.cursor())), Some(CellAt { record: 2, field: 0 }));
}

#[test]
fn keys_go_from_line_to_line() {
    let mut phone = Phone::new(deep());
    phone.keys("ArrowDown");
    assert_eq!((phone.cursor().as_str(), phone.selected()), ("deals-line-0", vec![]));
    phone.keys("ArrowDown ArrowDown");
    assert_eq!((phone.cursor().as_str(), phone.selected()), ("deals-line-2", vec![2]));
    // Over a heading, the selection stays with the record.
    phone.keys("ArrowDown ArrowDown");
    assert_eq!((phone.cursor().as_str(), phone.selected()), ("deals-line-4", vec![3]));
    phone.keys("ArrowDown");
    assert_eq!((phone.cursor().as_str(), phone.selected()), ("deals-line-5", vec![5]));
    for (key, line) in [("End", 6), ("ArrowDown", 6), ("Home", 0), ("ArrowUp", 0), ("PageDown", 6), ("PageUp", 0), ("Meta+ArrowDown", 6)] {
        phone.keys(key);
        assert_eq!(phone.cursor(), format!("deals-line-{line}"), "{key}");
    }
    // Shift takes the others along.
    phone.keys("Home ArrowDown Shift+ArrowDown Shift+ArrowDown");
    assert_eq!((phone.cursor().as_str(), phone.selected()), ("deals-line-3", vec![1, 2, 3]));
    phone.keys("Shift+End");
    assert_eq!(phone.selected(), [1, 2, 3, 5, 6]);
    phone.keys("Escape");
    assert_eq!(phone.selected(), [1]);
    phone.keys("Meta+a");
    assert_eq!(phone.selected(), [1, 2, 3, 5, 6]);
    // Tab leaves the list, and letters mean nothing in it.
    let before = phone.cursor();
    phone.keys("Tab x");
    assert_eq!((phone.cursor(), phone.opened()), (before, String::new()));
}

#[test]
fn keys_open_and_close() {
    let mut phone = Phone::new(deep());
    phone.keys("ArrowDown ArrowDown Enter Space");
    assert_eq!(phone.opened(), "aa");
    // To the heading, and closed.
    phone.keys("ArrowLeft");
    assert_eq!(phone.cursor(), "deals-line-0");
    phone.keys("ArrowLeft");
    assert_eq!((phone.lines().as_str(), phone.cursor().as_str()), ("Lead Won C D", "deals-line-0"));
    phone.keys("ArrowLeft");
    assert_eq!(phone.lines(), "Lead Won C D");
    phone.keys("ArrowRight ArrowRight");
    assert_eq!((phone.lines().as_str(), phone.cursor().as_str()), ("Lead A B E Won C D", "deals-line-1"));
    phone.keys("Home Enter");
    assert_eq!(phone.lines(), "Lead Won C D");
    phone.keys("Space");
    assert_eq!((phone.lines().as_str(), phone.opened().as_str()), ("Lead A B E Won C D", ""));
}

#[test]
fn keys_delete_and_undo() {
    let mut phone = Phone::new(deep());
    phone.keys("ArrowDown ArrowDown Shift+ArrowDown Delete");
    assert_eq!((phone.lines().as_str(), phone.selected()), ("Lead E Won C D", vec![1]));
    phone.keys("Meta+z");
    assert_eq!(phone.lines(), "Lead A B E Won C D");
    phone.keys("Meta+Shift+z");
    assert_eq!(phone.lines(), "Lead E Won C D");
    // On a heading, the record that is still selected is not meant.
    phone.keys("Home Delete Backspace");
    assert_eq!(phone.lines(), "Lead E Won C D");
    rules(&mut phone, |rules| rules.delete = false);
    phone.keys("ArrowDown Delete");
    assert_eq!(phone.lines(), "Lead E Won C D");
}

#[test]
fn a_list_is_one_stop_that_says_where_people_are() {
    let mut phone = Phone::new(deep());
    let html = phone.html();
    let grid = phone.tag("deals-grid");
    assert_eq!((attribute(&grid, "role"), attribute(&grid, "tabindex"), attribute(&grid, "aria-label")), ("tree".into(), "0".into(), "Records".into()));
    assert_eq!(html.matches("tabindex=\"0\"").count(), 1, "{html}");
    let place = |phone: &Phone, line: usize| {
        let id = format!("deals-line-{line}");
        let (tag, row) = (phone.tag(&id), phone.surface.store().try_row::<SetSemantics>(phone.node(&id)).unwrap());
        format!("{} {} {} {}", attribute(&tag, "role"), attribute(&tag, "aria-level"), row.pos_in_set(), row.set_size())
    };
    let places = [0, 1, 3, 4, 6].map(|line| place(&phone, line));
    // The third group is the one of those without a stage. It has no records, so it is not there.
    assert_eq!(places, ["treeitem 1 1 2", "treeitem 2 1 3", "treeitem 2 3 3", "treeitem 1 2 2", "treeitem 2 2 2"]);
    assert_eq!(phone.cursor(), "");
    // The first line is where the keys start.
    let node = phone.node("deals-grid");
    phone.send(|batch, at| batch.push_focus_with_flags(SurfaceId::ROOT, node, at, EventFlags::FOCUS_VISIBLE));
    assert_eq!(phone.cursor(), "deals-line-0");
    phone.act(|table| table.spec().with_mut(|spec| spec.groups.clear()));
    assert_eq!(place(&phone, 4), "treeitem 1 5 5");
}

#[test]
fn the_list_goes_where_people_go() {
    let mut phone = long(300);
    phone.act(|table| table.select(CellAt { record: 200, field: 0 }));
    let asked = phone.asked_to_scroll().unwrap();
    assert!(asked > 5_000.0, "{asked}");
    // Many records fit on the screen, and a page further goes past them.
    phone.keys("Home PageDown");
    let cursor: usize = phone.act(|table| table.selection(|selection| selection.cursor())).unwrap().record;
    assert!((5..13).contains(&cursor), "{cursor}");
}

#[test]
fn from_right_to_left_all_is_the_other_way_round() {
    let traits = TraitOverrides::new().with::<Locale>(Locale::new("ar"));
    let mut phone = Phone::with(deep(), traits, CollectionLook::default());
    phone.keys("ArrowDown ArrowRight");
    assert_eq!(phone.lines(), "Lead Won C D");
    phone.keys("ArrowLeft");
    assert_eq!(phone.lines(), "Lead A B E Won C D");
    phone.pull(1, TOUCH, 90.0);
    assert!(phone.pulled(1) > 70.0, "{}", phone.pulled(1));
    phone.pull(2, TOUCH, -90.0);
    assert_eq!(phone.pulled(2), 0.0);
    assert!(phone.tag("deals-root").contains("rtl"));
}
