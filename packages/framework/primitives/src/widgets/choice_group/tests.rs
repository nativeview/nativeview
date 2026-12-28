//! Comprehensive unit & headless `LaidOutScene` integration tests for [`super`] (`choice_group`).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, KeyEventInput, NodeId, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::FocusModality;
use nativeview_tables::tables::{
    Accessibility, AriaOrientation, AriaRole, AriaTriState, Interaction, Overflow, ScrollAxes,
};
use nativeview_tables::{LayoutDirection, TestIdExt};
use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, ScrollProps, Text, View};

use super::{
    ChoiceActivation, ChoiceRole, Item, MultiRoot, Root, activate_single_value, choice_nav_index,
    choice_nav_index_any_axis, choice_tab_stop, toggle_choice_value, use_choice_item_selected,
};
use crate::focus::Orientation;
use crate::widgets::{radio_group, tabs};

struct Harness {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    frame: u64,
}

impl Harness {
    fn new<V: View + 'static>(app: impl FnOnce() -> V + 'static) -> Self {
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 400.0,
                height: 300.0,
                scale_factor: 1.0,
            },
        );
        let surface = ReactiveSurface::new(SurfaceId::ROOT, app);
        let mut h = Self {
            surface,
            backend,
            frame: 0,
        };
        h.commit();
        h
    }

    fn commit(&mut self) {
        self.frame += 1;
        self.surface
            .commit_to(FrameId(self.frame), &mut self.backend)
            .expect("commit");
    }

    fn node(&self, tid: &str) -> NodeId {
        self.surface
            .store()
            .find_by_test_id(tid)
            .unwrap_or_else(|| panic!("missing test_id `{tid}`"))
    }

    fn maybe_node(&self, tid: &str) -> Option<NodeId> {
        self.surface.store().find_by_test_id(tid)
    }

    fn press(&mut self, tid: &str) {
        let node = self.node(tid);
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, node, TimestampUs(10), 0.0, 0.0);
        self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn keydown_flags(&mut self, node: NodeId, key: &str, flags: EventFlags) {
        let mut batch = EventBatchBuf::new();
        batch.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(20),
            key,
            code: key,
            flags,
            key_code: 0,
        });
        self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn keydown(&mut self, tid: &str, key: &str) {
        let node = self.node(tid);
        self.keydown_flags(node, key, EventFlags::EMPTY);
    }

    fn role(&self, tid: &str) -> Option<AriaRole> {
        self.surface
            .store()
            .try_row::<Accessibility>(self.node(tid))
            .and_then(|a| a.role())
    }

    fn checked(&self, tid: &str) -> Option<AriaTriState> {
        self.surface
            .store()
            .try_row::<Accessibility>(self.node(tid))
            .and_then(|a| a.checked())
    }

    fn selected(&self, tid: &str) -> Option<AriaTriState> {
        self.surface
            .store()
            .try_row::<Accessibility>(self.node(tid))
            .and_then(|a| a.selected())
    }

    fn pressed(&self, tid: &str) -> Option<AriaTriState> {
        self.surface
            .store()
            .try_row::<Accessibility>(self.node(tid))
            .and_then(|a| a.pressed())
    }

    fn tab_index(&self, tid: &str) -> Option<i16> {
        self.surface
            .store()
            .try_row::<Interaction>(self.node(tid))
            .and_then(|i| i.tab_index())
    }

    fn focused(&self) -> Option<NodeId> {
        self.backend.interaction_tracker().focused()
    }
}

#[test]
fn pure_navigation_and_tab_stop_helpers_cover_orientations_rtl_wrap_and_disabled() {
    // [disabled, enabled, disabled, enabled]
    let disabled = [true, false, true, false];
    let is_dis = |i: usize| disabled[i];

    // Horizontal LTR: ArrowRight forward, ArrowLeft backward, Up/Down ignored.
    assert_eq!(
        choice_nav_index(
            4,
            Some(1),
            "ArrowRight",
            Orientation::Horizontal,
            false,
            true,
            is_dis
        ),
        Some(3)
    );
    assert_eq!(
        choice_nav_index(
            4,
            Some(3),
            "ArrowRight",
            Orientation::Horizontal,
            false,
            true,
            is_dis
        ),
        Some(1)
    );
    assert_eq!(
        choice_nav_index(
            4,
            Some(3),
            "ArrowRight",
            Orientation::Horizontal,
            false,
            false,
            is_dis
        ),
        None
    );
    assert_eq!(
        choice_nav_index(
            4,
            Some(1),
            "ArrowLeft",
            Orientation::Horizontal,
            false,
            false,
            is_dis
        ),
        None
    );
    assert_eq!(
        choice_nav_index(
            4,
            Some(1),
            "ArrowLeft",
            Orientation::Horizontal,
            false,
            true,
            is_dis
        ),
        Some(3)
    );
    assert_eq!(
        choice_nav_index(
            4,
            Some(1),
            "ArrowDown",
            Orientation::Horizontal,
            false,
            true,
            is_dis
        ),
        None
    );
    assert_eq!(
        choice_nav_index(
            4,
            Some(1),
            "ArrowUp",
            Orientation::Horizontal,
            false,
            true,
            is_dis
        ),
        None
    );

    // Horizontal RTL mirrors Left/Right.
    assert_eq!(
        choice_nav_index(
            4,
            Some(1),
            "ArrowLeft",
            Orientation::Horizontal,
            true,
            true,
            is_dis
        ),
        Some(3)
    );
    assert_eq!(
        choice_nav_index(
            4,
            Some(3),
            "ArrowRight",
            Orientation::Horizontal,
            true,
            true,
            is_dis
        ),
        Some(1)
    );
    assert_eq!(
        choice_nav_index(
            4,
            Some(3),
            "ArrowLeft",
            Orientation::Horizontal,
            true,
            false,
            is_dis
        ),
        None
    );

    // Vertical: ArrowDown forward, ArrowUp backward, Left/Right ignored.
    assert_eq!(
        choice_nav_index(
            4,
            Some(1),
            "ArrowDown",
            Orientation::Vertical,
            false,
            true,
            is_dis
        ),
        Some(3)
    );
    assert_eq!(
        choice_nav_index(
            4,
            Some(1),
            "ArrowUp",
            Orientation::Vertical,
            false,
            true,
            is_dis
        ),
        Some(3)
    );
    assert_eq!(
        choice_nav_index(
            4,
            Some(1),
            "ArrowRight",
            Orientation::Vertical,
            false,
            true,
            is_dis
        ),
        None
    );

    // Home / End + empty / all-disabled / None current.
    assert_eq!(
        choice_nav_index(
            4,
            Some(3),
            "Home",
            Orientation::Horizontal,
            false,
            false,
            is_dis
        ),
        Some(1)
    );
    assert_eq!(
        choice_nav_index(
            4,
            Some(1),
            "End",
            Orientation::Horizontal,
            false,
            false,
            is_dis
        ),
        Some(3)
    );
    assert_eq!(
        choice_nav_index(
            4,
            None,
            "ArrowRight",
            Orientation::Horizontal,
            false,
            true,
            is_dis
        ),
        Some(1)
    );
    assert_eq!(
        choice_nav_index(
            4,
            None,
            "ArrowLeft",
            Orientation::Horizontal,
            false,
            true,
            is_dis
        ),
        Some(3)
    );
    assert_eq!(
        choice_nav_index(
            0,
            None,
            "ArrowRight",
            Orientation::Horizontal,
            false,
            true,
            |_| false
        ),
        None
    );
    assert_eq!(
        choice_nav_index(
            3,
            Some(0),
            "ArrowRight",
            Orientation::Horizontal,
            false,
            true,
            |_| true
        ),
        None
    );
    assert_eq!(
        choice_nav_index(
            4,
            Some(1),
            "Enter",
            Orientation::Horizontal,
            false,
            true,
            is_dis
        ),
        None
    );

    // Any-axis (RadioGroup) accepts all 4 arrows & mirrors horizontal in RTL.
    assert_eq!(
        choice_nav_index_any_axis(4, Some(1), "ArrowDown", false, true, is_dis),
        Some(3)
    );
    assert_eq!(
        choice_nav_index_any_axis(4, Some(1), "ArrowLeft", true, true, is_dis),
        Some(3)
    );
    assert_eq!(
        choice_nav_index_any_axis(4, Some(3), "ArrowRight", true, true, is_dis),
        Some(1)
    );

    // choice_tab_stop prefers selected enabled, else first enabled, else None.
    assert_eq!(choice_tab_stop(4, |i| i == 3, is_dis), Some(3));
    assert_eq!(choice_tab_stop(4, |i| i == 0, is_dis), Some(1)); // disabled selection ignored
    assert_eq!(choice_tab_stop(4, |_| false, is_dis), Some(1));
    assert_eq!(choice_tab_stop(3, |_| true, |_| true), None);
    assert_eq!(choice_tab_stop(0, |_| true, |_| false), None);

    // Single / Multiple pure transitions.
    assert_eq!(activate_single_value("a", "a", true), None);
    assert_eq!(activate_single_value("a", "a", false), Some(String::new()));
    assert_eq!(activate_single_value("a", "b", true), Some("b".to_owned()));
    assert_eq!(toggle_choice_value(&[], "a"), vec!["a"]);
    assert_eq!(
        toggle_choice_value(&["a".into(), "b".into()], "a"),
        vec!["b"]
    );
    assert_eq!(
        toggle_choice_value(&["a".into(), "b".into()], "c"),
        vec!["a", "b", "c"]
    );
}

#[test]
fn single_select_required_and_optional_deselect_with_role_projections() {
    let req_changes = Rc::new(RefCell::new(Vec::<String>::new()));
    let opt_changes = Rc::new(RefCell::new(Vec::<String>::new()));
    let req_log = Rc::clone(&req_changes);
    let opt_log = Rc::clone(&opt_changes);

    let mut h = Harness::new(move || {
        let req_group = Root::builder()
            .test_id("rg")
            .default_value("a")
            .required(true)
            .role(ChoiceRole::RadioGroup)
            .on_value_change(move |v: String| req_log.borrow_mut().push(v))
            .children(AnyView::new((
                Item::builder()
                    .value("a")
                    .test_id("rg-a")
                    .children(AnyView::new(Text("A")))
                    .build(),
                Item::builder()
                    .value("b")
                    .test_id("rg-b")
                    .children(AnyView::new(Text("B")))
                    .build(),
            )))
            .build();

        let opt_group = Root::builder()
            .test_id("tg")
            .default_value("x")
            .required(false)
            .role(ChoiceRole::ToggleGroup)
            .on_value_change(move |v: String| opt_log.borrow_mut().push(v))
            .children(AnyView::new((
                Item::builder()
                    .value("x")
                    .test_id("tg-x")
                    .children(AnyView::new(Text(move || {
                        if use_choice_item_selected("x") {
                            "X*"
                        } else {
                            "X"
                        }
                    })))
                    .build(),
                Item::builder()
                    .value("y")
                    .test_id("tg-y")
                    .children(AnyView::new(Text("Y")))
                    .build(),
            )))
            .build();

        let tab_group = Root::builder()
            .test_id("tl")
            .default_value("t1")
            .role(ChoiceRole::TabList)
            .children(AnyView::new((
                Item::builder()
                    .value("t1")
                    .test_id("tl-1")
                    .children(AnyView::new(Text("T1")))
                    .build(),
                Item::builder()
                    .value("t2")
                    .test_id("tl-2")
                    .children(AnyView::new(Text("T2")))
                    .build(),
            )))
            .build();

        (req_group, opt_group, tab_group)
    });

    // Verify all 3 ARIA role & state projections + roving_focus_group.
    assert_eq!(h.role("rg"), Some(AriaRole::RadioGroup));
    assert_eq!(h.role("rg-a"), Some(AriaRole::Radio));
    assert_eq!(h.checked("rg-a"), Some(AriaTriState::True));
    assert_eq!(h.selected("rg-a"), None);
    assert_eq!(h.pressed("rg-a"), None);
    assert!(
        h.surface
            .store()
            .try_row::<Interaction>(h.node("rg"))
            .is_some_and(|i| i.roving_focus_group())
    );

    assert_eq!(h.role("tg"), Some(AriaRole::Group));
    assert_eq!(h.role("tg-x"), Some(AriaRole::Button));
    assert_eq!(h.pressed("tg-x"), Some(AriaTriState::True));
    assert_eq!(h.checked("tg-x"), None);
    assert_eq!(h.selected("tg-x"), None);
    assert!(
        h.surface
            .store()
            .try_row::<Interaction>(h.node("tg"))
            .is_some_and(|i| i.roving_focus_group())
    );

    assert_eq!(h.role("tl"), Some(AriaRole::TabList));
    assert_eq!(h.role("tl-1"), Some(AriaRole::Tab));
    assert_eq!(h.selected("tl-1"), Some(AriaTriState::True));
    assert_eq!(h.checked("tl-1"), None);
    assert_eq!(h.pressed("tl-1"), None);

    // required: true keeps active item selected on re-press and ignores Enter on radio.
    h.press("rg-a");
    assert_eq!(h.checked("rg-a"), Some(AriaTriState::True));
    assert!(req_changes.borrow().is_empty());
    h.keydown("rg-b", "Enter");
    assert_eq!(
        h.checked("rg-a"),
        Some(AriaTriState::True),
        "radio ignores Enter"
    );
    h.keydown("rg-b", " ");
    assert_eq!(h.checked("rg-b"), Some(AriaTriState::True));
    assert_eq!(*req_changes.borrow(), vec!["b"]);

    // required: false deselects on re-press to "" and keeps roving tab stop on the item.
    h.press("tg-x");
    assert_eq!(h.pressed("tg-x"), Some(AriaTriState::False));
    assert_eq!(
        h.tab_index("tg-x"),
        Some(0),
        "deselected item keeps roving tab stop"
    );
    assert_eq!(*opt_changes.borrow(), vec![""]);
    h.keydown("tg-y", "Enter");
    assert_eq!(h.pressed("tg-y"), Some(AriaTriState::True));
    assert_eq!(*opt_changes.borrow(), vec!["", "y"]);
    // Arrow navigation in required: false selects rather than deselecting.
    h.keydown("tg-y", "ArrowLeft");
    assert_eq!(h.pressed("tg-x"), Some(AriaTriState::True));
    assert_eq!(h.pressed("tg-y"), Some(AriaTriState::False));
}

#[test]
fn multi_root_toggles_uncontrolled_and_controlled_with_manual_focus_and_ime_guards() {
    let controlled_state = Rc::new(RefCell::new(Vec::<Vec<String>>::new()));
    let log = Rc::clone(&controlled_state);

    let mut h = Harness::new(move || {
        let ctrl_vals = LocalSignal::new(vec!["rust".to_owned()]);
        let uncontrolled = MultiRoot::builder()
            .test_id("pills-u")
            .default_values(vec!["a".to_owned()])
            .children(AnyView::new((
                Item::builder()
                    .value("a")
                    .test_id("pu-a")
                    .children(AnyView::new(Text("A")))
                    .build(),
                Item::builder()
                    .value("b")
                    .test_id("pu-b")
                    .disabled(true)
                    .children(AnyView::new(Text("B")))
                    .build(),
                Item::builder()
                    .value("c")
                    .test_id("pu-c")
                    .children(AnyView::new(Text("C")))
                    .build(),
            )))
            .build();

        let controlled = MultiRoot::builder()
            .test_id("pills-c")
            .values(move || Some(ctrl_vals.get()))
            .on_values_change(move |next: Vec<String>| {
                log.borrow_mut().push(next.clone());
                ctrl_vals.set(next);
            })
            .children(AnyView::new((
                Item::builder()
                    .value("rust")
                    .test_id("pc-rust")
                    .children(AnyView::new(Text("Rust")))
                    .build(),
                Item::builder()
                    .value("swift")
                    .test_id("pc-swift")
                    .children(AnyView::new(Text("Swift")))
                    .build(),
            )))
            .build();

        (uncontrolled, controlled)
    });

    // Uncontrolled starts with ["a"], Manual activation: ArrowRight moves roving tab stop to "c"
    // (skipping disabled "b") WITHOUT changing selection!
    assert_eq!(h.pressed("pu-a"), Some(AriaTriState::True));
    assert_eq!(h.pressed("pu-c"), Some(AriaTriState::False));
    assert_eq!(h.tab_index("pu-a"), Some(0));
    assert_eq!(h.tab_index("pu-b"), Some(-1));
    assert_eq!(h.tab_index("pu-c"), Some(-1));

    // Focus pu-a and press ArrowRight -> focus & tab stop move to pu-c, selection stays ["a"].
    let pu_a = h.node("pu-a");
    let pu_c = h.node("pu-c");
    h.backend
        .set_focus(h.surface.store(), Some(pu_a), FocusModality::Keyboard);
    h.keydown("pu-a", "ArrowRight");
    assert_eq!(
        h.focused(),
        Some(pu_c),
        "manual ArrowRight must move real focus to pu-c"
    );
    assert_eq!(h.tab_index("pu-a"), Some(-1));
    assert_eq!(h.tab_index("pu-c"), Some(0));
    assert_eq!(
        h.pressed("pu-c"),
        Some(AriaTriState::False),
        "manual nav does not toggle selection"
    );

    // IME composing and modifier keys are ignored.
    h.keydown_flags(pu_c, " ", EventFlags::COMPOSING);
    h.keydown_flags(pu_c, "Enter", EventFlags::MOD_META);
    h.keydown_flags(pu_c, "ArrowLeft", EventFlags::MOD_CTRL);
    h.keydown_flags(pu_c, "ArrowLeft", EventFlags::MOD_ALT);
    h.keydown_flags(pu_c, " ", EventFlags::MOD_REPEAT);
    assert_eq!(h.pressed("pu-c"), Some(AriaTriState::False));
    assert_eq!(h.tab_index("pu-c"), Some(0));

    // Space toggles "c" ON (now ["a", "c"]), Enter toggles "c" OFF (now ["a"]),
    // ArrowLeft + Space toggles "a" OFF -> empty state [] while keeping tab stop on "a".
    h.keydown("pu-c", " ");
    assert_eq!(h.pressed("pu-a"), Some(AriaTriState::True));
    assert_eq!(h.pressed("pu-c"), Some(AriaTriState::True));
    h.keydown("pu-c", "Enter");
    assert_eq!(h.pressed("pu-c"), Some(AriaTriState::False));
    h.keydown("pu-c", "ArrowLeft");
    assert_eq!(h.focused(), Some(pu_a));
    h.keydown("pu-a", " ");
    assert_eq!(h.pressed("pu-a"), Some(AriaTriState::False));
    assert_eq!(
        h.tab_index("pu-a"),
        Some(0),
        "empty multi-select keeps tab stop on focused item"
    );

    // Controlled MultiRoot updates via on_values_change.
    h.press("pc-swift");
    assert_eq!(h.pressed("pc-rust"), Some(AriaTriState::True));
    assert_eq!(h.pressed("pc-swift"), Some(AriaTriState::True));
    h.press("pc-rust");
    assert_eq!(h.pressed("pc-rust"), Some(AriaTriState::False));
    assert_eq!(h.pressed("pc-swift"), Some(AriaTriState::True));
    assert_eq!(
        *controlled_state.borrow(),
        vec![
            vec!["rust".to_owned(), "swift".to_owned()],
            vec!["swift".to_owned()]
        ]
    );
}

#[test]
fn rtl_vertical_non_wrapping_and_all_disabled_edge_cases() {
    let mut h = Harness::new(|| {
        let rtl = Root::builder()
            .test_id("rtl")
            .default_value("first")
            .role(ChoiceRole::TabList)
            .orientation(Orientation::Horizontal)
            .direction(Some(LayoutDirection::Rtl))
            .loop_navigation(false)
            .children(AnyView::new((
                Item::builder()
                    .value("first")
                    .test_id("rtl-1")
                    .children(AnyView::new(Text("1")))
                    .build(),
                Item::builder()
                    .value("second")
                    .test_id("rtl-2")
                    .children(AnyView::new(Text("2")))
                    .build(),
            )))
            .build();

        let vert = Root::builder()
            .test_id("vert")
            .default_value("top")
            .role(ChoiceRole::ToggleGroup)
            .orientation(Orientation::Vertical)
            .activation(ChoiceActivation::Automatic)
            .children(AnyView::new((
                Item::builder()
                    .value("top")
                    .test_id("v-top")
                    .children(AnyView::new(Text("Top")))
                    .build(),
                Item::builder()
                    .value("bot")
                    .test_id("v-bot")
                    .children(AnyView::new(Text("Bot")))
                    .build(),
            )))
            .build();

        let all_dis = Root::builder()
            .test_id("all-dis")
            .children(AnyView::new((
                Item::builder()
                    .value("d1")
                    .test_id("d1")
                    .disabled(true)
                    .children(AnyView::new(Text("D1")))
                    .build(),
                Item::builder()
                    .value("d2")
                    .test_id("d2")
                    .disabled(true)
                    .children(AnyView::new(Text("D2")))
                    .build(),
            )))
            .build();

        (rtl, vert, all_dis)
    });

    // RTL horizontal: ArrowLeft advances forward to "second"; at boundary with loop_navigation=false
    // another ArrowLeft does not wrap.
    assert_eq!(h.selected("rtl-1"), Some(AriaTriState::True));
    h.keydown("rtl-1", "ArrowRight"); // backward at start with wrap=false -> no change
    assert_eq!(h.selected("rtl-1"), Some(AriaTriState::True));
    h.keydown("rtl-1", "ArrowLeft"); // forward in RTL -> "second"
    assert_eq!(h.selected("rtl-2"), Some(AriaTriState::True));
    h.keydown("rtl-2", "ArrowLeft"); // forward at end with wrap=false -> no wrap
    assert_eq!(h.selected("rtl-2"), Some(AriaTriState::True));
    h.keydown("rtl-2", "ArrowRight"); // backward in RTL -> "first"
    assert_eq!(h.selected("rtl-1"), Some(AriaTriState::True));

    // Vertical orientation accepts Up/Down and ignores Left/Right.
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(h.node("vert"))
            .and_then(|a| a.orientation()),
        Some(AriaOrientation::Vertical)
    );
    h.keydown("v-top", "ArrowRight");
    assert_eq!(h.pressed("v-top"), Some(AriaTriState::True));
    h.keydown("v-top", "ArrowDown");
    assert_eq!(h.pressed("v-bot"), Some(AriaTriState::True));

    // All-disabled items have tab_index = -1 and ignore events cleanly.
    assert_eq!(h.tab_index("d1"), Some(-1));
    assert_eq!(h.tab_index("d2"), Some(-1));
    h.keydown("d1", "ArrowRight");
    assert_eq!(h.checked("d1"), Some(AriaTriState::False));
}

#[test]
fn arrow_navigation_in_horizontal_scroll_container_scrolls_focused_item_into_view() {
    let mut h = Harness::new(|| {
        let items: Vec<AnyView> = (0..8)
            .map(|i| {
                let val = format!("p{i}");
                let tid = format!("pill-{i}");
                AnyView::new(
                    Item::builder()
                        .value(val)
                        .test_id(tid)
                        .nv_style(
                            TypedStyle::new()
                                .width_px(80.0)
                                .height_px(36.0)
                                .flex_shrink(0.0),
                        )
                        .children(AnyView::new(Text(format!("Pill {i}"))))
                        .build(),
                )
            })
            .collect();

        let strip = Root::builder()
            .test_id("strip")
            .default_value("p0")
            .role(ChoiceRole::ToggleGroup)
            .orientation(Orientation::Horizontal)
            .activation(ChoiceActivation::Automatic)
            .nv_style(TypedStyle::new().flex_row().flex_shrink(0.0))
            .children(AnyView::new(items))
            .build();

        Node::new()
            .test_id("h-scroller")
            .style(
                TypedStyle::new()
                    .width_px(200.0)
                    .height_px(48.0)
                    .overflow_x(Overflow::Scroll)
                    .flex_row(),
            )
            .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
            .child(strip)
    });

    let scroller = h.node("h-scroller");
    let p0 = h.node("pill-0");
    h.backend
        .set_focus(h.surface.store(), Some(p0), FocusModality::Keyboard);
    assert_eq!(h.backend.scroll_offset(scroller).0, 0.0);

    // Step across pills 0 -> 1 -> 2 -> 3 -> 4 -> 5; pills >= 3 start beyond the 200px viewport.
    for next_idx in 1..=5 {
        let cur = h.focused().expect("focused pill");
        h.keydown_flags(cur, "ArrowRight", EventFlags::EMPTY);
        let expected = h.node(&format!("pill-{next_idx}"));
        assert_eq!(
            h.focused(),
            Some(expected),
            "focus must move to pill-{next_idx}"
        );
        let sx = h.backend.scroll_offset(scroller).0;
        let view = h.backend.layout_of(scroller).expect("scroller rect");
        let rect = h.backend.layout_of(expected).expect("pill rect");
        let vis_x0 = rect.x - sx;
        let vis_x1 = vis_x0 + rect.width;
        assert!(
            vis_x0 >= view.x - 1e-2 && vis_x1 <= view.x + view.width + 1e-2,
            "pill-{next_idx} must be scrolled into view: vis=[{vis_x0}, {vis_x1}] view=[{}, {}] sx={sx}",
            view.x,
            view.x + view.width
        );
    }
    assert!(
        h.backend.scroll_offset(scroller).0 >= 279.0,
        "horizontal scroll offset must advance to reveal pill-5, got {}",
        h.backend.scroll_offset(scroller).0
    );

    // End jumps to pill-7 (far right); Home returns to pill-0 and scrolls back to x=0.
    let cur = h.focused().expect("focused");
    h.keydown_flags(cur, "End", EventFlags::EMPTY);
    assert_eq!(h.focused(), Some(h.node("pill-7")));
    assert!(h.backend.scroll_offset(scroller).0 >= 439.0);

    let cur = h.focused().expect("focused");
    h.keydown_flags(cur, "Home", EventFlags::EMPTY);
    assert_eq!(h.focused(), Some(p0));
    assert!(
        h.backend.scroll_offset(scroller).0.abs() < 1e-2,
        "Home must scroll back to start, got {}",
        h.backend.scroll_offset(scroller).0
    );
}

#[test]
fn projected_radio_group_and_tabs_primitives_share_choice_group_roving_and_navigation() {
    let mut h = Harness::new(|| {
        let rg = radio_group::Root::builder()
            .test_id("pr-rg")
            .default_value("a")
            .children(AnyView::new((
                radio_group::Item::builder()
                    .value("a")
                    .test_id("pr-a")
                    .children(AnyView::new(
                        radio_group::Indicator::builder()
                            .children(ChildrenFn::new(|| Node::new().test_id("ind-a")))
                            .build(),
                    ))
                    .build(),
                radio_group::Item::builder()
                    .value("b")
                    .test_id("pr-b")
                    .children(AnyView::new(
                        radio_group::Indicator::builder()
                            .children(ChildrenFn::new(|| Node::new().test_id("ind-b")))
                            .build(),
                    ))
                    .build(),
            )))
            .build();

        let t = tabs::Root::builder()
            .default_value("one")
            .id("pt")
            .children(AnyView::new((
                tabs::List::builder()
                    .children(AnyView::new((
                        tabs::Trigger::builder()
                            .value("one")
                            .test_id("pt-1")
                            .children(AnyView::new(Text("1")))
                            .build(),
                        tabs::Trigger::builder()
                            .value("two")
                            .test_id("pt-2")
                            .children(AnyView::new(Text("2")))
                            .build(),
                    )))
                    .build(),
                tabs::Panel::builder()
                    .value("one")
                    .test_id("pp-1")
                    .children(ChildrenFn::new(|| Text("Panel 1")))
                    .build(),
                tabs::Panel::builder()
                    .value("two")
                    .test_id("pp-2")
                    .children(ChildrenFn::new(|| Text("Panel 2")))
                    .build(),
            )))
            .build();

        (rg, t)
    });

    // RadioGroup projection: indicator mounts only for selected radio + arrow navigation works.
    assert!(h.maybe_node("ind-a").is_some());
    assert!(h.maybe_node("ind-b").is_none());
    assert_eq!(h.tab_index("pr-a"), Some(0));
    assert_eq!(h.tab_index("pr-b"), Some(-1));
    h.keydown("pr-a", "ArrowDown");
    assert!(h.maybe_node("ind-a").is_none());
    assert!(h.maybe_node("ind-b").is_some());
    assert_eq!(h.tab_index("pr-a"), Some(-1));
    assert_eq!(h.tab_index("pr-b"), Some(0));

    // Tabs projection: arrow navigation switches panel & roving tab stop.
    assert!(h.maybe_node("pp-1").is_some());
    assert!(h.maybe_node("pp-2").is_none());
    assert_eq!(h.tab_index("pt-1"), Some(0));
    assert_eq!(h.tab_index("pt-2"), Some(-1));
    h.keydown("pt-1", "ArrowRight");
    assert!(h.maybe_node("pp-1").is_none());
    assert!(h.maybe_node("pp-2").is_some());
    assert_eq!(h.tab_index("pt-1"), Some(-1));
    assert_eq!(h.tab_index("pt-2"), Some(0));
}
