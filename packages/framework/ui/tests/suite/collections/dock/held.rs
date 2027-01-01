//! What people hold, and where the focus goes, while the layout changes under it: a drag, a divider and a wish for the
//! focus name panels and groups, and mean what these are now.

use nativeview_abi::InteractionEvent::{PointerDown, PointerMove, PointerUp};
use nativeview_abi::NV_POINTER_TYPE_TOUCH;
use nativeview_test_support::count_allocs;
use nativeview_view::Show;

use super::chrome::html;
use super::*;

const NONE: EventFlags = EventFlags::EMPTY;

fn column() -> DockTreeState<String> {
    split(DOWN, 0.5, group(&["a"]), group(&["b", "c"]))
}

impl Dock {
    fn finger(&mut self, pointer_id: u32, tid: &str, kind: InteractionEvent, x: f32, y: f32) {
        let (node, at) = (self.h.find(tid), TimestampUs(self.h.next_ts()));
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(PointerEventInput {
            pointer_id,
            buttons: u16::from(kind != PointerUp),
            pointer_type: NV_POINTER_TYPE_TOUCH,
            primary: pointer_id == 1,
            ..PointerEventInput::at(SurfaceId::ROOT, node, at, kind, x, y)
        });
        self.h.dispatch_events(batch.as_validated());
        self.h.render();
    }

    fn lifted(&mut self) -> Option<String> {
        self.run(|dock| dock.drag_session()).map(|session| session.panel_id)
    }

    /// The preview, which has to be the place that the panel would get now.
    #[track_caller]
    fn assert_preview_is_true(&mut self) {
        let preview = self.rect("d-drop-preview").expect("preview");
        let (viewport, session, mut tree) =
            self.run(|dock| (dock.geometry().viewport, dock.drag_session().expect("session"), dock.snapshot()));
        let target = session.target.expect("target");
        assert!(match target {
            DockDropTarget::Zone { group, zone } => tree.move_panel(&session.panel_id, group, zone),
            DockDropTarget::Swap { group } => {
                let with = tree.active_panel(group).expect("in front").clone();
                tree.swap_panels(&session.panel_id, &with)
            }
            DockDropTarget::Edge(edge) => tree.move_panel_to_edge(&session.panel_id, edge),
        });
        let (now_in, _) = tree.find_panel(&session.panel_id).expect("docked");
        let geometry = DockLayoutGeometry::of(&tree, viewport);
        assert_eq!(preview, geometry.group(now_in).expect("group").rect);
    }
}

#[test]
fn a_loaded_layout_gives_a_split_of_the_same_id_its_own_axis() {
    let mut d = Dock::new(two());
    d.run(|dock| dock.replace_layout(column()));
    let mut fresh = Dock::new(column());
    for dock in [&mut d, &mut fresh] {
        dock.pointer("d-divider-1", PointerDown, 500.0, 303.0, NONE);
        dock.pointer("d-divider-1", PointerMove, 560.0, 403.0, NONE);
    }
    assert_eq!(d.ratio(), fresh.ratio());
    assert!(d.ratio() > 0.6);
    for dock in [&mut d, &mut fresh] {
        dock.pointer("d-divider-1", PointerUp, 560.0, 403.0, NONE);
        let before = dock.ratio();
        assert!(dock.key("d-divider-1", "ArrowUp"));
        assert!(dock.ratio() < before);
        let page = html(dock);
        assert!(page.contains("Resize vertical dock split") && !page.contains("Resize horizontal dock split"));
    }
}

#[test]
fn a_loaded_layout_ends_what_people_hold() {
    let mut d = Dock::new(two());
    d.pointer("d-divider-1", PointerDown, 503.0, 300.0, NONE);
    d.pointer("d-divider-1", PointerMove, 603.0, 300.0, NONE);
    let next = split(LEFT, 0.3, group(&["a"]), group(&["b", "c"]));
    d.run(|dock| dock.replace_layout(next));
    d.pointer("d-divider-1", PointerMove, 703.0, 300.0, NONE);
    assert!(!d.key("d-divider-1", "Escape"), "there is nothing to put back");
    d.pointer("d-divider-1", PointerUp, 703.0, 300.0, NONE);
    assert!((d.ratio() - 0.3).abs() < 1e-4, "{}", d.ratio());

    d.key("d-tab-2-1", " ");
    assert!(d.lifted().is_some());
    d.run(|dock| dock.replace_layout(two()));
    assert_eq!(d.lifted(), None);
}

#[test]
fn a_second_finger_takes_nothing_from_the_first() {
    let mut d = Dock::new(two());
    d.finger(1, "d-tab-2-0", PointerDown, 550.0, 10.0);
    d.finger(2, "d-tab-1-0", PointerDown, 30.0, 10.0);
    d.finger(1, "d-tab-2-0", PointerMove, 540.0, 300.0);
    assert_eq!(d.lifted(), Some(id("b")), "down before the first one moved");
    d.finger(2, "d-tab-1-0", PointerUp, 30.0, 10.0);
    d.finger(2, "d-tab-2-1", PointerDown, 600.0, 10.0);
    d.finger(1, "d-tab-2-0", PointerMove, 250.0, 300.0);
    assert_eq!(d.lifted(), Some(id("b")));
    d.finger(1, "d-tab-2-0", PointerUp, 250.0, 300.0);
    assert_eq!(d.run(|dock| dock.find_panel(&id("b"))).expect("docked").0, DockGroupId(1));
    assert_eq!(d.run(|dock| dock.find_panel(&id("c"))).expect("docked").0, DockGroupId(2));
    d.finger(2, "d-tab-2-0", PointerUp, 600.0, 10.0);

    // The tab under the second finger is no longer meant when the next one goes down in a panel.
    d.finger(1, "d-panel-2-0", PointerDown, 700.0, 300.0);
    d.finger(1, "d-panel-2-0", PointerMove, 700.0, 200.0);
    assert_eq!(d.lifted(), None);
}

#[test]
fn a_lifted_panel_that_the_app_closes_ends_the_drag() {
    for keyboard in [true, false] {
        let mut d = Dock::new(two());
        if keyboard {
            d.key("d-tab-2-1", " ");
        } else {
            d.pointer("d-tab-2-1", PointerDown, 550.0, 10.0, NONE);
            d.pointer("d-tab-2-1", PointerMove, 100.0, 300.0, NONE);
        }
        assert!(d.h.maybe_find("d-drop-preview").is_some());
        assert!(d.run(|dock| dock.close_panel(&id("c"))));
        assert!(d.h.maybe_find("d-drop-preview").is_none());
        assert_eq!(d.lifted(), None);
        assert!(!d.key("d-tab-2-0", "Escape"), "a dialog around may close");
    }
}

#[test]
fn the_preview_follows_the_size_and_the_tree() {
    for keyboard in [true, false] {
        let mut d = Dock::new(split(LEFT, 0.5, group(&["a"]), split(DOWN, 0.5, group(&["b", "c"]), group(&["e"]))));
        if keyboard {
            d.key("d-tab-2-1", " ");
            d.key("d-tab-2-1", "ArrowLeft");
        } else {
            d.pointer("d-tab-2-1", PointerDown, 550.0, 10.0, NONE);
            d.pointer("d-tab-2-1", PointerMove, 20.0, 300.0, NONE);
        }
        d.assert_preview_is_true();
        d.resize(506.0, 406.0);
        d.assert_preview_is_true();
        d.run(|dock| dock.set_split_ratio(DockSplitId(1), 0.8));
        d.assert_preview_is_true();
        d.run(|dock| dock.collapse_group(DockGroupId(1)));
        d.assert_preview_is_true();
        let spine = DockDropTarget::Zone { group: DockGroupId(1), zone: DockZone::Center };
        assert_eq!(d.aim(), Some(spine), "a spine has no sides");
        // Another panel goes, and with it the group that is the target.
        assert!(d.run(|dock| dock.close_panel(&id("a"))));
        if keyboard {
            d.assert_preview_is_true();
        }
        assert!(d.aim().is_none_or(|target| target.group() != Some(DockGroupId(1))));
    }
}

#[test]
fn a_drag_does_not_outlive_the_layout() {
    for keyboard in [true, false] {
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = UiHarness::new(move || {
            let dock = use_dock_state(two());
            let shown = LocalSignal::new(true);
            slot.set(Some((dock, shown)));
            let layout = move || {
                let render = |panel: String| AnyView::new(Node::new().child(Text(panel)));
                DockLayout::builder().dock(dock).test_id("d").render_panel(render).build()
            };
            ThemeProvider::builder().children(AnyView::new(Show::new(move || shown.get(), layout))).build()
        });
        let (dock, shown) = out.get().expect("dock");
        let mut batch = EventBatchBuf::new();
        batch.push_layout(LayoutEventInput {
            surface: SurfaceId::ROOT, node: h.find("d"), timestamp: TimestampUs(1), x: 0.0, y: 0.0, width: WIDTH, height: HEIGHT,
        });
        h.dispatch(&batch);
        if keyboard {
            h.keydown("d-tab-2-1", " ", false);
        } else {
            h.pointer_event("d-tab-2-1", PointerDown, 550.0, 10.0, 1, false);
            h.pointer_event("d-tab-2-1", PointerMove, 100.0, 300.0, 1, false);
        }
        assert!(h.maybe_find("d-drop-preview").is_some());
        h.surface.runtime().run(|| shown.set(false));
        h.render();
        assert!(h.surface.runtime().run(|| dock.drag_session()).is_none(), "keyboard {keyboard}");
        h.surface.runtime().run(|| shown.set(true));
        h.render();
        assert!(h.maybe_find("d-drop-preview").is_none(), "keyboard {keyboard}");
    }
}

#[test]
fn closing_beside_a_folded_group_gives_the_focus_to_its_spine_and_steals_it_from_nothing_later() {
    let mut d = Dock::new(split(LEFT, 0.3, group(&["side"]), split(LEFT, 0.5, group(&["x"]), group(&["y"]))));
    d.run(|dock| dock.collapse_group(DockGroupId(1)));
    d.press("d-close-3-0", 1);
    assert!(d.wants_focus("d-spine-1"));
    d.run(|dock| dock.uncollapse_group(DockGroupId(1)));
    assert!(!d.wants_focus("d-tab-1-0"), "the app opened the group, not the people");
}

#[test]
fn a_spine_opened_without_headers_gives_the_focus_to_the_panel() {
    let mut d = Dock::with(two(), Options { header_mode: DockHeaderMode::Hidden, ..Options::default() });
    d.run(|dock| dock.collapse_group(DockGroupId(1)));
    assert!(d.key("d-spine-1", "Enter"));
    assert!(d.wants_focus("d-panel-1-0"));
    assert!(!d.wants_focus("d-panel-2-0"));
}

#[test]
fn every_request_for_the_focus_counts_also_round_three_tabs() {
    let mut d = Dock::new(group(&["a", "b", "c"]));
    let request = |d: &Dock, tid: &str| {
        d.h.surface.store().try_row::<Interaction>(d.h.find(tid)).expect("tab").focus_request()
    };
    for step in 0..9 {
        let (from, to) = (format!("d-tab-1-{}", step % 3), format!("d-tab-1-{}", (step + 1) % 3));
        let before = request(&d, &to);
        assert!(d.key(&from, "ArrowRight"));
        assert_ne!(request(&d, &to), before, "step {step}");
    }
}

#[test]
fn a_group_that_a_panel_opens_is_told() {
    let mut d = Dock::new(two());
    let revision = |d: &mut Dock| d.run(|dock| dock.collapse_rev_signal().peek());
    assert!(d.run(|dock| dock.collapse_group(DockGroupId(1))));
    let before = revision(&mut d);
    assert!(d.run(|dock| dock.move_panel(&id("c"), DockGroupId(1), DockZone::Center)));
    assert_ne!(revision(&mut d), before, "moved into it");

    assert!(d.run(|dock| dock.collapse_group(DockGroupId(1))));
    let before = revision(&mut d);
    assert!(d.run(|dock| dock.add_panel(DockGroupId(1), panel("e"), DockZone::Center)).is_some());
    assert_ne!(revision(&mut d), before, "added to it");
    let before = revision(&mut d);
    assert!(d.run(|dock| dock.add_panel(DockGroupId(1), panel("f"), DockZone::Center)).is_some());
    assert_eq!(revision(&mut d), before, "it was open");

    assert!(d.run(|dock| dock.collapse_group(DockGroupId(2))));
    let before = revision(&mut d);
    d.run(|dock| dock.replace_layout(two()));
    assert_ne!(revision(&mut d), before, "loaded open");

    let mut d = Dock::new(two());
    assert!(d.run(|dock| dock.collapse_group(DockGroupId(1))));
    d.pointer("d-tab-2-1", PointerDown, 550.0, 10.0, NONE);
    d.pointer("d-tab-2-1", PointerMove, 20.0, 300.0, NONE);
    d.pointer("d-tab-2-1", PointerUp, 20.0, 300.0, NONE);
    let moved = DockAction::Moved { panel: id("c"), target_group: DockGroupId(1), zone: DockZone::Center };
    let opened = DockAction::Collapsed { group: DockGroupId(1), collapsed: false };
    assert_eq!(d.take_actions(), [moved, opened]);
}

#[test]
fn the_target_is_under_the_pointer_and_not_where_it_came_into_the_zone() {
    let mut d = Dock::new(two());
    d.pointer("d-tab-2-1", PointerDown, 550.0, 10.0, NONE);
    d.pointer("d-tab-2-1", PointerMove, 130.0, 300.0, NONE);
    d.pointer("d-tab-2-1", PointerMove, 370.0, 300.0, NONE);
    d.run(|dock| dock.set_split_ratio(DockSplitId(1), 0.3));
    let under = d.run(|dock| dock.geometry().hit_test(370.0, 300.0));
    assert_eq!(d.aim(), under.map(|(group, zone)| DockDropTarget::Zone { group, zone }));
    d.assert_preview_is_true();
}

#[test]
fn a_move_within_a_zone_allocates_nothing() {
    let mut d = Dock::new(two());
    d.pointer("d-tab-2-1", PointerDown, 550.0, 10.0, NONE);
    for x in [200.0, 201.0, 202.0] {
        d.pointer("d-tab-2-1", PointerMove, x, 300.0, NONE);
    }
    let node = d.h.find("d-tab-2-1");
    let mut moves = EventBatchBuf::new();
    for step in 0..50_u16 {
        let at = TimestampUs(d.h.next_ts());
        moves.push_pointer(PointerEventInput {
            pointer_id: 1,
            buttons: 1,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            ..PointerEventInput::at(SurfaceId::ROOT, node, at, PointerMove, 202.0 + f32::from(step), 300.0)
        });
    }
    let (_, allocs) = count_allocs(|| d.h.surface.dispatch_events(moves.as_validated()));
    assert_eq!(allocs, 0, "50 moves");
    assert_eq!(d.lifted(), Some(id("c")));
}

#[test]
fn a_held_divider_goes_with_its_split() {
    let mut d = Dock::new(two());
    d.pointer("d-divider-1", PointerDown, 503.0, 300.0, NONE);
    d.pointer("d-divider-1", PointerMove, 603.0, 300.0, NONE);
    assert!(d.run(|dock| dock.close_panel(&id("a"))));
    assert!(d.h.maybe_find("d-divider-1").is_none());
    assert!(!d.key("d-tab-2-0", "Escape"), "a dialog around may close");

    let mut d = Dock::new(split(LEFT, 0.5, split(LEFT, 0.5, group(&["a"]), group(&["e"])), group(&["b", "c"])));
    d.pointer("d-divider-2", PointerDown, 250.0, 300.0, NONE);
    assert!(d.run(|dock| dock.close_panel(&id("a"))));
    d.key("d-tab-3-0", " ");
    assert!(d.h.maybe_find("d-drop-preview").is_some());
    d.key("d-tab-3-0", "Escape");
    assert!(d.h.maybe_find("d-drop-preview").is_none(), "the first Escape ends the drag");
}
