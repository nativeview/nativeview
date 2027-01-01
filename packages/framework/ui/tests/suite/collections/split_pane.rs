//! `SplitPane` with real events: snap detents of the app, the free position with Alt/Option, keys in logical pixels, collapsing by a
//! drag and by key, and the way back to the initial ratio by double click and by key.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, PointerEventInput, SurfaceId, TimestampUs};
use nativeview_interop::traits::Locale;
use nativeview_reactive::Signal;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Text};

use crate::common::UiHarness;

const THIRDS: [f32; 2] = [1.0 / 3.0, 2.0 / 3.0];
const SHIFT: EventFlags = EventFlags::from_modifiers(false, false, true, false, false);

struct Fixture {
    h: UiHarness,
    ratio: Rc<Cell<f32>>,
    reports: Rc<Cell<u32>>,
    detents: Signal<Option<Vec<f32>>>,
}

impl Fixture {
    fn new(collapsible: bool, rtl: bool) -> Self {
        Self::with(collapsible, rtl, Orientation::Horizontal, ResizeSteps::default())
    }

    fn with(collapsible: bool, rtl: bool, orientation: Orientation, steps: ResizeSteps) -> Self {
        let (ratio, reports) = (Rc::new(Cell::new(0.5)), Rc::new(Cell::new(0)));
        let slot = Rc::new(Cell::new(None));
        let (r, n, out) = (Rc::clone(&ratio), Rc::clone(&reports), Rc::clone(&slot));
        let mut h = UiHarness::new(move || {
            let detents = Signal::new(Some(THIRDS.to_vec()));
            out.set(Some(detents));
            let (r, n) = (Rc::clone(&r), Rc::clone(&n));
            let split = SplitPane::builder()
                .test_id("sp")
                .orientation(orientation)
                .keyboard_steps(steps)
                .container_size(906.0)
                .snap_detents(move || detents.get())
                .snap_tolerance_px(10.0)
                .collapsible(collapsible)
                .on_change(move |ratio| {
                    r.set(ratio);
                    n.set(n.get() + 1);
                })
                .primary(AnyView::new(Text("Left")))
                .secondary(AnyView::new(Text("Right")))
                .build();
            ThemeProvider::builder().children(split).build()
        });
        if rtl {
            let traits = h.traits.clone();
            h.surface.in_root_scope(|| traits.set::<Locale>(Locale::new("ar")));
            h.render();
        }
        Self { h, ratio, reports, detents: slot.get().expect("detents") }
    }

    fn pointer(&mut self, kind: InteractionEvent, x: f32, flags: EventFlags) {
        let node = self.h.find("sp-divider");
        let at = TimestampUs(self.h.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(PointerEventInput {
            pointer_id: 1,
            buttons: u16::from(kind != InteractionEvent::PointerUp),
            flags,
            ..PointerEventInput::at(SurfaceId::ROOT, node, at, kind, x, 20.0)
        });
        self.h.dispatch(&batch);
    }

    fn drag(&mut self, xs: &[f32], release: EventFlags) {
        self.pointer(InteractionEvent::PointerDown, xs[0], EventFlags::EMPTY);
        for &x in &xs[1..] {
            self.pointer(InteractionEvent::PointerMove, x, EventFlags::EMPTY);
        }
        self.pointer(InteractionEvent::PointerUp, xs[xs.len() - 1], release);
    }

    fn click(&mut self, count: u32) {
        let node = self.h.find("sp-divider");
        let at = TimestampUs(self.h.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_press_with_detail(SurfaceId::ROOT, node, at, 4.0, 4.0, count);
        self.h.dispatch(&batch);
    }

    fn key(&mut self, key: &str, flags: EventFlags) {
        self.h.keydown_with("sp-divider", key, flags);
    }

    fn now(&self) -> Option<&str> {
        self.h.raw_str(self.h.find("sp-divider"), "ariaValueNow")
    }

    fn is_collapsed(&self) -> bool {
        self.h.raw_str(self.h.find("sp-primary"), "data-collapsed") == Some("true")
    }

    #[track_caller]
    fn assert_px(&self, px: f32) {
        assert!((self.ratio.get() * 900.0 - px).abs() < 0.5, "{} is not {px}", self.ratio.get() * 900.0);
    }
}

#[test]
fn a_released_divider_snaps_unless_alt_is_held() {
    let mut f = Fixture::new(true, false);
    f.drag(&[450.0, 305.0], EventFlags::EMPTY);
    f.assert_px(300.0);
    f.drag(&[300.0, 605.0], EventFlags::MOD_ALT);
    f.assert_px(605.0);
    // There and back in one drag: the release counts, not the farthest point.
    f.drag(&[605.0, 200.0, 595.0], EventFlags::EMPTY);
    f.assert_px(600.0);
}

#[test]
fn a_drag_from_right_to_left_snaps_as_well() {
    let mut f = Fixture::new(true, true);
    f.drag(&[450.0, 305.0], EventFlags::EMPTY);
    f.assert_px(600.0);
}

#[test]
fn detents_can_change_while_the_app_runs() {
    let mut f = Fixture::new(true, false);
    let detents = f.detents;
    f.h.surface.runtime().run(|| detents.set(Some(vec![0.4])));
    f.h.render();
    f.drag(&[450.0, 365.0], EventFlags::EMPTY);
    f.assert_px(360.0);
    f.h.surface.runtime().run(|| detents.set(None));
    f.h.render();
    f.drag(&[360.0, 230.0], EventFlags::EMPTY);
    f.assert_px(225.0);
}

#[test]
fn a_single_click_does_nothing_and_a_double_click_resets() {
    for collapsible in [true, false] {
        let mut f = Fixture::new(collapsible, false);
        f.drag(&[450.0, 520.0], EventFlags::EMPTY);
        f.click(2); // The click that ends the drag, soon after another one.
        f.assert_px(520.0);
        f.click(1);
        f.assert_px(520.0);
        assert!(!f.is_collapsed());
        f.click(2);
        f.assert_px(450.0);
        let reports = f.reports.get();
        f.click(3);
        f.click(2);
        assert_eq!(f.reports.get(), reports, "nothing changes any more");
    }
    let mut f = Fixture::new(true, false);
    f.drag(&[450.0, 520.0], EventFlags::EMPTY);
    f.click(1);
    f.key("Enter", EventFlags::EMPTY);
    f.click(1);
    assert!(f.is_collapsed(), "a click opens nothing");
    f.click(2);
    assert!(!f.is_collapsed());
    f.assert_px(450.0);
}

#[test]
fn keys_move_the_divider_by_pixels() {
    let mut f = Fixture::new(false, false);
    f.key("ArrowRight", EventFlags::EMPTY);
    f.assert_px(466.0);
    assert_eq!(f.now(), Some("51.8"), "a step of a few pixels is heard");
    f.key("ArrowLeft", SHIFT);
    f.assert_px(402.0);
    f.key("ArrowRight", SHIFT);
    f.assert_px(466.0);
    f.key("Home", EventFlags::EMPTY);
    f.assert_px(80.0);
    let reports = f.reports.get();
    f.key("ArrowLeft", EventFlags::EMPTY);
    f.key("ArrowUp", EventFlags::EMPTY);
    f.key("Enter", EventFlags::EMPTY);
    f.key("ArrowRight", EventFlags::from_modifiers(false, true, false, false, false));
    f.assert_px(80.0);
    assert_eq!(f.reports.get(), reports);
    f.key("End", EventFlags::EMPTY);
    f.assert_px(820.0);
    f.key("ArrowRight", SHIFT);
    f.assert_px(820.0);
    f.key("Delete", EventFlags::EMPTY);
    f.assert_px(450.0);
}

#[test]
fn keys_mean_what_people_see_from_right_to_left_and_from_top_to_bottom() {
    let mut f = Fixture::new(true, true);
    f.key("ArrowLeft", EventFlags::EMPTY);
    f.assert_px(466.0);
    f.key("ArrowRight", SHIFT);
    f.assert_px(402.0);
    f.key("Home", EventFlags::EMPTY);
    f.assert_px(80.0);

    for rtl in [false, true] {
        let mut f = Fixture::with(true, rtl, Orientation::Vertical, ResizeSteps::default());
        f.key("ArrowDown", EventFlags::EMPTY);
        f.assert_px(466.0);
        f.key("ArrowUp", SHIFT);
        f.assert_px(402.0);
        f.key("ArrowRight", EventFlags::EMPTY);
        f.assert_px(402.0);
    }
}

#[test]
fn steps_of_the_app_replace_the_default_and_one_that_is_no_distance_does_not() {
    let steps = ResizeSteps { arrow_px: 5.0, shift_px: f32::NAN };
    let mut f = Fixture::with(true, false, Orientation::Horizontal, steps);
    f.key("ArrowRight", EventFlags::EMPTY);
    f.assert_px(455.0);
    f.key("ArrowRight", SHIFT);
    f.assert_px(519.0);
}

#[test]
fn a_collapsed_pane_opens_for_keys_that_make_it_larger() {
    let held = EventFlags::from_modifiers(false, false, false, false, true);
    let mut f = Fixture::new(true, false);
    f.drag(&[450.0, 520.0], EventFlags::EMPTY);
    f.click(1);
    for key in ["Enter", " "] {
        f.key(key, EventFlags::EMPTY);
        assert!(f.is_collapsed());
        assert_eq!(f.now(), Some("0"));
        f.key(key, held);
        assert!(f.is_collapsed(), "a key that is held down does not flicker");
        for smaller in ["ArrowLeft", "Home"] {
            f.key(smaller, EventFlags::EMPTY);
            assert!(f.is_collapsed(), "{smaller}");
        }
        f.key("ArrowRight", EventFlags::EMPTY);
        assert!(!f.is_collapsed());
        f.assert_px(520.0);
    }
    f.key("Enter", EventFlags::EMPTY);
    f.key("End", EventFlags::EMPTY);
    f.assert_px(820.0);
}

#[test]
fn below_half_of_its_least_size_a_drag_collapses_the_pane_and_opens_it_on_the_way_back() {
    let mut f = Fixture::new(true, false);
    f.pointer(InteractionEvent::PointerDown, 450.0, EventFlags::EMPTY);
    f.pointer(InteractionEvent::PointerMove, 41.0, EventFlags::EMPTY);
    f.assert_px(80.0);
    f.pointer(InteractionEvent::PointerMove, 39.0, EventFlags::EMPTY);
    assert!(f.is_collapsed());
    f.assert_px(0.0);
    let reports = f.reports.get();
    f.pointer(InteractionEvent::PointerMove, 10.0, EventFlags::EMPTY);
    assert_eq!(f.reports.get(), reports);
    f.pointer(InteractionEvent::PointerMove, 200.0, EventFlags::EMPTY);
    assert!(!f.is_collapsed());
    f.assert_px(200.0);
    f.pointer(InteractionEvent::PointerMove, -30.0, EventFlags::EMPTY);
    f.pointer(InteractionEvent::PointerUp, -30.0, EventFlags::EMPTY);
    f.click(1);
    assert!(f.is_collapsed());
    f.key("Enter", EventFlags::EMPTY);
    f.assert_px(450.0);

    // From the edge, a touch of the divider opens nothing, and a drag that goes back keeps the old size.
    f.key("Enter", EventFlags::EMPTY);
    f.drag(&[3.0, 30.0], EventFlags::EMPTY);
    f.click(1);
    assert!(f.is_collapsed());
    f.drag(&[3.0, 223.0, 3.0], EventFlags::EMPTY);
    f.click(1);
    assert!(f.is_collapsed());
    f.key("Enter", EventFlags::EMPTY);
    f.assert_px(450.0);

    let mut fixed = Fixture::new(false, false);
    fixed.drag(&[450.0, -50.0], EventFlags::EMPTY);
    assert!(!fixed.is_collapsed());
    fixed.assert_px(80.0);
}

#[test]
fn a_drag_collapses_the_pane_on_the_right_where_people_read_from_right_to_left() {
    let mut f = Fixture::new(true, true);
    f.drag(&[450.0, 870.0], EventFlags::EMPTY);
    assert!(f.is_collapsed());
}

#[test]
fn the_app_sets_how_far_a_drag_goes_until_the_pane_collapses() {
    // 1000 px for both panes, at least 200 for the first one.
    let with = |threshold| {
        let mut st = SplitPaneState::new(Orientation::Horizontal, 1006.0, 0.5)
            .with_divider_size(6.0)
            .with_min_primary(SplitBound::Pixels(200.0));
        st.set_collapse_threshold_px(threshold);
        st
    };
    let drag_to = |st: &mut SplitPaneState, px: f32| {
        let held = st.metrics();
        st.put(held.dragged(&held, px - st.primary_px()));
    };
    // Also above the least size, as in `DockLayout`.
    for (threshold, folds_below) in [(None, 100.0), (Some(30.0), 30.0), (Some(200.0), 200.0), (Some(260.0), 260.0)] {
        let mut st = with(threshold);
        assert_eq!(st.collapse_threshold_px(), folds_below);
        drag_to(&mut st, folds_below);
        assert!(!st.is_collapsed(), "{threshold:?}");
        drag_to(&mut st, folds_below - 1.0);
        assert!(st.is_collapsed(), "{threshold:?}");
        drag_to(&mut st, 300.0);
        assert!(!st.is_collapsed() && (st.primary_px() - 300.0).abs() < 0.1);
    }
    // 0 and what is no distance turn it off. A pane that a key collapsed still opens by a drag.
    for threshold in [0.0, -5.0, f32::NAN, f32::INFINITY] {
        let mut st = with(Some(threshold));
        drag_to(&mut st, -300.0);
        assert!(!st.is_collapsed() && (st.primary_px() - 200.0).abs() < 0.1, "{threshold}");
        st.collapse();
        for (px, collapsed) in [(-10.0, true), (99.0, true), (100.0, false)] {
            drag_to(&mut st, px);
            assert_eq!(st.is_collapsed(), collapsed, "{threshold}, {px}");
        }
    }
    let mut fixed = with(Some(150.0)).with_collapsible(false);
    drag_to(&mut fixed, 0.0);
    assert!(!fixed.is_collapsed());
    assert_eq!(fixed.collapse_threshold_px(), 0.0);
}

#[test]
fn the_threshold_can_change_while_the_app_runs() {
    let slot = Rc::new(Cell::new(None));
    let out = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        let threshold = Signal::new(Some(0.0f32));
        out.set(Some(threshold));
        let split = SplitPane::builder()
            .test_id("sp")
            .container_size(906.0)
            .collapse_threshold_px(move || threshold.get())
            .primary(AnyView::new(Text("Left")))
            .secondary(AnyView::new(Text("Right")))
            .build();
        ThemeProvider::builder().children(split).build()
    });
    let threshold = slot.get().expect("threshold");
    for (px, collapsed) in [(Some(0.0), "false"), (Some(60.0), "true"), (None, "false")] {
        h.surface.runtime().run(|| threshold.set(px));
        h.render();
        for (kind, x) in [
            (InteractionEvent::PointerDown, 450.0),
            (InteractionEvent::PointerMove, 50.0),
            (InteractionEvent::PointerUp, 50.0),
        ] {
            h.pointer_event("sp-divider", kind, x, 20.0, u16::from(kind != InteractionEvent::PointerUp), true);
        }
        assert_eq!(h.raw_str(h.find("sp-primary"), "data-collapsed"), Some(collapsed), "{px:?}");
        h.keydown("sp-divider", "Delete", false);
    }
}

#[test]
fn a_split_without_a_size_keeps_its_ratio_in_a_drag() {
    let mut st = SplitPaneState::new(Orientation::Horizontal, 0.0, 0.4);
    let held = st.metrics();
    assert!(!st.put(held.dragged(&held, -20.0)) && !st.is_collapsed());
    st.set_container_size(1006.0);
    assert!((st.primary_px() - 400.0).abs() < 0.1);
}

#[test]
fn escape_and_a_lost_pointer_put_the_divider_back() {
    let mut f = Fixture::new(true, false);
    for to in [700.0, 5.0] {
        f.pointer(InteractionEvent::PointerDown, 450.0, EventFlags::EMPTY);
        f.pointer(InteractionEvent::PointerMove, to, EventFlags::EMPTY);
        f.key("Escape", EventFlags::EMPTY);
        f.assert_px(450.0);
        f.pointer(InteractionEvent::PointerMove, 600.0, EventFlags::EMPTY);
        f.pointer(InteractionEvent::PointerUp, 600.0, EventFlags::EMPTY);
        f.click(1);
        f.assert_px(450.0);
        f.pointer(InteractionEvent::PointerDown, 450.0, EventFlags::EMPTY);
        f.pointer(InteractionEvent::PointerMove, to, EventFlags::EMPTY);
        f.pointer(InteractionEvent::PointerCancel, to, EventFlags::EMPTY);
        f.assert_px(450.0);
        assert!(!f.is_collapsed());
    }
}

#[test]
fn a_collapsed_pane_neither_stretches_the_split_nor_takes_the_focus() {
    use nativeview_style::TypedStyle;
    use nativeview_view::Node;
    for orientation in [Orientation::Horizontal, Orientation::Vertical] {
        let mut h = UiHarness::new(move || {
            // The long text would be one letter wide and thousands of pixels tall at zero width.
            let long = "Drag the divider or press the arrows to resize the panes. ".repeat(4);
            let split = SplitPane::builder()
                .test_id("sp")
                .orientation(orientation)
                .container_size(600.0)
                .nv_style(TypedStyle::new().height_auto())
                .primary(AnyView::new(Node::new().test_id("long").child(Text(long))))
                .secondary(AnyView::new(Node::new().style(TypedStyle::new().height_px(40.0))))
                .build();
            ThemeProvider::builder().children(split).build()
        });
        h.keydown("sp-divider", "Enter", false);
        let pane = h.backend.layout_of(h.find("sp-primary")).expect("primary");
        assert_eq!((pane.width, pane.height), (0.0, 0.0), "{orientation:?}");
        if orientation == Orientation::Horizontal {
            let split = h.backend.layout_of(h.find("sp")).expect("split");
            assert!(split.height <= 60.0, "the split is {} px tall", split.height);
        }
        let hidden = |h: &UiHarness| {
            let row = h.surface.store().try_row::<nativeview_tables::tables::Visual>(h.find("sp-primary"));
            row.map(|v| v.visibility()) == Some(nativeview_tables::tables::Visibility::Hidden)
        };
        assert!(hidden(&h));
        h.keydown("sp-divider", "Enter", false);
        assert!(!hidden(&h));
    }
}

#[test]
fn above_the_least_size_a_threshold_folds_only_a_pane_that_gets_smaller() {
    let mut h = UiHarness::new(|| {
        let split = SplitPane::builder()
            .test_id("sp")
            .container_size(1006.0)
            .initial_ratio(0.2)
            .collapse_threshold_px(300.0)
            .primary(AnyView::new(Text("Left")))
            .secondary(AnyView::new(Text("Right")))
            .build();
        ThemeProvider::builder().children(split).build()
    });
    h.pointer_event("sp-divider", InteractionEvent::PointerDown, 200.0, 20.0, 1, true);
    for (x, collapsed) in [(210.0, "false"), (190.0, "true"), (210.0, "false")] {
        h.pointer_event("sp-divider", InteractionEvent::PointerMove, x, 20.0, 1, true);
        assert_eq!(h.raw_str(h.find("sp-primary"), "data-collapsed"), Some(collapsed), "{x}");
    }
}

#[test]
fn a_collapsed_pane_is_at_zero_also_without_any_space() {
    let slot = Rc::new(Cell::new(None));
    let out = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        let size = Signal::new(1006.0f32);
        out.set(Some(size));
        let split = SplitPane::builder()
            .test_id("sp")
            .container_size(move || size.get())
            .primary(AnyView::new(Text("Left")))
            .secondary(AnyView::new(Text("Right")))
            .build();
        ThemeProvider::builder().children(split).build()
    });
    let size = slot.get().expect("size");
    h.keydown("sp-divider", "Enter", false);
    for px in [506.0, 3.0, 90.0, 1006.0] {
        h.surface.runtime().run(|| size.set(px));
        h.render();
        assert_eq!(h.raw_str(h.find("sp-divider"), "ariaValueNow"), Some("0"), "{px}");
    }
    h.keydown("sp-divider", "Enter", false);
    assert_eq!(h.raw_str(h.find("sp-divider"), "ariaValueNow"), Some("50"));
}
