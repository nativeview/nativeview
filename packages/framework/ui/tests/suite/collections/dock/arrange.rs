//! Taking a panel to another place, with the pointer and with the keyboard.

use nativeview_abi::InteractionEvent::{PointerCancel, PointerDown, PointerMove, PointerUp};
use nativeview_abi::NV_POINTER_TYPE_TOUCH;

use super::*;

const NONE: EventFlags = EventFlags::EMPTY;

impl Dock {
    /// Drags the tab along `at` without letting go.
    pub(super) fn lift(&mut self, tab: &str, at: &[(f32, f32)]) {
        self.pointer(tab, PointerDown, 550.0, 10.0, NONE);
        for &(x, y) in at {
            self.pointer(tab, PointerMove, x, y, NONE);
        }
    }

    /// Where the panel goes, if that is in or beside a group.
    fn target(&mut self) -> Option<(u32, DockZone)> {
        let zone = |target| if let DockDropTarget::Zone { group, zone } = target { Some((group.0, zone)) } else { None };
        self.aim().map(|target| zone(target).expect("a zone of a group"))
    }

    pub(super) fn aim(&mut self) -> Option<DockDropTarget> {
        self.run(|dock| dock.drag_session()?.target)
    }

    pub(super) fn preview(&self) -> Option<DockRect> {
        self.h.maybe_find("d-drop-preview").and_then(|_| self.rect("d-drop-preview"))
    }

    pub(super) fn group_of(&mut self, panel: &str) -> u32 {
        self.run(|dock| dock.find_panel(&id(panel))).expect("docked").0.0
    }
}

#[test]
fn the_preview_is_the_place_that_the_panel_then_has_for_every_zone() {
    let places = [
        ((250.0, 300.0), DockZone::Center),
        ((20.0, 300.0), DockZone::Beside(Side::Left)),
        ((480.0, 300.0), DockZone::Beside(Side::Right)),
        ((250.0, 60.0), DockZone::Beside(Side::Top)),
        ((250.0, 590.0), DockZone::Beside(Side::Bottom)),
    ];
    // `c` leaves another tab behind. `solo` leaves a group that goes, so the rest of the dock moves too.
    let solo = || split(LEFT, 0.5, group(&["a"]), split(LEFT, 0.5, group(&["b"]), group(&["solo"])));
    for (make, tab, panel) in [(&two as &dyn Fn() -> _, "d-tab-2-1", "c"), (&solo, "d-tab-3-0", "solo")] {
        for ((x, y), zone) in places {
            let mut d = Dock::new(make());
            d.lift(tab, &[(500.0, 20.0), (x, y)]);
            assert_eq!(d.target(), Some((1, zone)));
            let preview = d.preview().expect("preview");
            d.pointer(tab, PointerUp, x, y, NONE);
            assert_eq!(d.preview(), None);
            let now_in = DockGroupId(d.group_of(panel));
            let rect = d.run(|dock| dock.geometry().group(now_in).copied()).expect("group").rect;
            assert_eq!(preview, rect, "{panel} to {zone:?}");
            let moved = DockAction::Moved { panel: id(panel), target_group: DockGroupId(1), zone };
            assert_eq!(d.take_actions(), [moved]);
            assert!(d.mounts.borrow().values().all(|&mounts| mounts == 1), "nothing is mounted again");
        }
    }
}

#[test]
fn a_drag_can_turn_round_and_ends_without_a_change_where_it_began() {
    let mut d = Dock::new(two());
    let before = d.run(|dock| dock.snapshot());
    d.lift("d-tab-2-0", &[(20.0, 300.0), (480.0, 300.0), (980.0, 300.0), (700.0, 10.0)]);
    assert!(d.run(|dock| dock.drag_session()).is_some());
    assert_eq!(d.preview(), None, "over its own tabs a drop does nothing");
    d.pointer("d-tab-2-0", PointerUp, 700.0, 10.0, NONE);
    assert_eq!(d.run(|dock| dock.snapshot()), before);
    assert_eq!(d.take_actions(), []);

    // The only panel of a group has no sides of its own to go to.
    d.lift("d-tab-1-0", &[(20.0, 300.0)]);
    assert_eq!(d.target(), None);
    d.pointer("d-tab-1-0", PointerMove, 980.0, 300.0, NONE);
    assert_eq!(d.target(), Some((2, DockZone::Beside(Side::Right))));
    d.pointer("d-tab-1-0", PointerUp, 2000.0, 300.0, NONE);
    assert_eq!(d.run(|dock| dock.snapshot()), before, "let go outside of the dock");
}

#[test]
fn escape_and_a_lost_pointer_end_a_drag_for_good() {
    let mut d = Dock::new(two());
    let before = d.run(|dock| dock.snapshot());
    d.lift("d-tab-2-1", &[(20.0, 300.0)]);
    assert!(d.preview().is_some());
    assert!(d.key("d-tab-2-1", "Escape"));
    assert_eq!(d.preview(), None);
    d.pointer("d-tab-2-1", PointerMove, 480.0, 300.0, NONE);
    assert_eq!(d.preview(), None, "the pointer is still down, but the drag is over");
    d.pointer("d-tab-2-1", PointerUp, 480.0, 300.0, NONE);
    d.press("d-tab-2-1", 1);
    assert_eq!(d.run(|dock| dock.snapshot()), before, "letting go is no click");
    d.lift("d-tab-2-1", &[(20.0, 300.0)]);
    d.pointer("d-tab-2-1", PointerCancel, 20.0, 300.0, NONE);
    assert_eq!((d.preview(), d.run(|dock| dock.snapshot())), (None, before));
    assert!(!d.key("d-tab-2-1", "Escape"), "there is nothing to cancel: a dialog around may close");
    d.pointer("d-tab-2-1", PointerDown, 550.0, 10.0, NONE);
    d.pointer("d-tab-2-1", PointerUp, 550.0, 10.0, NONE);
    d.press("d-tab-2-1", 1);
    assert_eq!(d.run(|dock| dock.active_panel(DockGroupId(2))), Some(id("c")), "a click still works");
}

#[test]
fn only_the_main_button_on_a_tab_lifts_and_a_finger_scrolls_sideways() {
    let mut d = Dock::new(two());
    d.pointer("d-tab-2-0", PointerDown, 550.0, 10.0, NONE.with_pointer_button(2));
    d.pointer("d-tab-2-0", PointerMove, 20.0, 300.0, NONE);
    assert_eq!(d.run(|dock| dock.drag_session()), None);
    d.pointer("d-tab-2-0", PointerDown, 550.0, 10.0, NONE);
    d.pointer("d-tab-2-0", PointerUp, 550.0, 10.0, NONE);
    d.pointer("d-panel-2-0", PointerDown, 700.0, 300.0, NONE);
    d.pointer("d-panel-2-0", PointerMove, 20.0, 300.0, NONE);
    assert_eq!(d.run(|dock| dock.drag_session()), None, "a pointer in a panel is the panel's");
    d.pointer("d-panel-2-0", PointerUp, 20.0, 300.0, NONE);

    let finger = |d: &mut Dock, kind, x, y| d.pointer_of("d-tab-2-0", kind, x, y, NONE, NV_POINTER_TYPE_TOUCH);
    finger(&mut d, PointerDown, 550.0, 10.0);
    finger(&mut d, PointerMove, 500.0, 14.0);
    assert_eq!(d.run(|dock| dock.drag_session()), None);
    finger(&mut d, PointerMove, 540.0, 80.0);
    assert!(d.run(|dock| dock.drag_session()).is_some());
    finger(&mut d, PointerCancel, 540.0, 80.0);
    assert_eq!(d.run(|dock| dock.drag_session()), None);
}

#[test]
fn from_right_to_left_the_pointer_and_the_labels_mean_what_people_see() {
    let mut d = Dock::with(two(), Options { rtl: true, ..Options::default() });
    // Group 1 is on the right. Its left edge is where it ends.
    d.lift("d-tab-2-1", &[(515.0, 300.0)]);
    assert_eq!(d.target(), Some((1, DockZone::Beside(Side::Right))));
    assert!(d.visible_text().contains("Dock left"), "{}", d.visible_text());
    d.assert_rect("d-drop-preview", [506.0, 0.0, 247.0, HEIGHT]);
    d.pointer("d-tab-2-1", PointerUp, 515.0, 300.0, NONE);
    d.assert_rect("d-panel-3-0", [506.0, d.header(), 247.0, HEIGHT - d.header()]);

    assert!(d.key("d-tab-3-0", " "));
    assert!(d.key("d-tab-3-0", "ArrowLeft"));
    assert!(d.visible_text().contains("Dock left"), "{}", d.visible_text());
}

#[test]
fn space_lifts_arrows_and_tab_choose_enter_drops_and_the_focus_follows() {
    let mut d = Dock::new(two());
    assert!(d.key("d-tab-2-1", " "));
    assert_eq!(d.target(), Some((1, DockZone::Center)));
    assert!(d.key_with("d-tab-2-1", " ", EventFlags::from_modifiers(false, false, false, false, true)), "a key that is held down drops nothing");
    assert!(d.preview().is_some());
    assert!(d.key("d-tab-2-1", "ArrowUp"));
    assert_eq!(d.target(), Some((1, DockZone::Beside(Side::Top))));
    assert!(d.key("d-tab-2-1", "ArrowDown"));
    assert_eq!(d.target(), Some((1, DockZone::Center)));
    assert!(d.key("d-tab-2-1", "ArrowRight"));
    assert_eq!(d.target(), Some((1, DockZone::Beside(Side::Right))));
    assert!(d.key("d-tab-2-1", "ArrowRight"));
    assert_eq!(d.target(), Some((2, DockZone::Beside(Side::Left))));
    assert!(d.key("d-tab-2-1", "ArrowRight"));
    assert_eq!(d.target(), Some((2, DockZone::Beside(Side::Right))), "the middle of its own group is no place");
    assert!(d.key("d-tab-2-1", "ArrowRight"));
    assert_eq!(d.aim(), Some(DockDropTarget::Edge(Side::Right)));
    assert!(d.key("d-tab-2-1", "ArrowRight"));
    assert_eq!(d.aim(), Some(DockDropTarget::Edge(Side::Right)), "nothing is further right");
    assert!(d.key("d-tab-2-1", "Tab"));
    assert_eq!(d.target(), Some((1, DockZone::Center)));
    assert_eq!(d.run(|dock| dock.active_panel(DockGroupId(2))), Some(id("b")), "the tabs stay meanwhile");
    assert!(d.key("d-tab-2-1", "ArrowLeft"));
    assert!(d.key("d-tab-2-1", "Enter"));
    assert_eq!(d.group_of("c"), 3);
    assert!(d.wants_focus("d-tab-3-0"));
    assert_eq!(
        d.take_actions(),
        [DockAction::Moved { panel: id("c"), target_group: DockGroupId(1), zone: DockZone::Beside(Side::Left) }]
    );
    assert!(d.mounts.borrow().values().all(|&mounts| mounts == 1));
}

#[test]
fn escape_and_a_lost_focus_end_the_keyboard_mode() {
    let mut d = Dock::new(two());
    let before = d.run(|dock| dock.snapshot());
    assert!(d.key("d-tab-2-0", " "));
    assert!(d.key("d-tab-2-0", "Escape"));
    assert_eq!(d.preview(), None);
    assert!(d.key("d-tab-2-0", " "));
    d.h.blur("d-tab-2-0");
    assert_eq!((d.preview(), d.run(|dock| dock.snapshot())), (None, before));

    // The only panel of the dock has no other place.
    let mut alone = Dock::new(group(&["a"]));
    alone.key("d-tab-1-0", " ");
    assert_eq!(alone.run(|dock| dock.drag_session()), None);
}

#[test]
fn a_drop_on_a_spine_opens_it_and_a_drop_beside_a_maximized_group_shows_both() {
    let mut d = Dock::new(two());
    assert!(d.run(|dock| dock.collapse_group(DockGroupId(1))));
    d.lift("d-tab-2-1", &[(20.0, 300.0)]);
    assert_eq!(d.target(), Some((1, DockZone::Center)));
    d.assert_rect("d-drop-preview", [0.0, 0.0, 500.0, HEIGHT]);
    d.pointer("d-tab-2-1", PointerUp, 20.0, 300.0, NONE);
    assert!(!d.run(|dock| dock.is_group_collapsed(DockGroupId(1))));

    let mut d = Dock::new(two());
    assert!(d.run(|dock| dock.toggle_maximize(DockGroupId(2))));
    d.lift("d-tab-2-1", &[(980.0, 300.0)]);
    d.pointer("d-tab-2-1", PointerUp, 980.0, 300.0, NONE);
    assert_eq!(d.run(|dock| dock.maximized_group()), None);
    assert!(d.rect("d-panel-3-0").is_some());
}
