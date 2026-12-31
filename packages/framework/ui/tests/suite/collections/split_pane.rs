//! `SplitPane`: snap detents of the app, the free position with Alt/Option, and the way back to the
//! initial ratio by double click and by key.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, PointerEventInput, SurfaceId, TimestampUs};
use nativeview_interop::traits::Locale;
use nativeview_reactive::Signal;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Text};

use crate::common::UiHarness;

const THIRDS: [f32; 2] = [1.0 / 3.0, 2.0 / 3.0];

/// 900 px for both panes.
fn state() -> SplitPaneState {
    SplitPaneState::new(Orientation::Horizontal, 906.0, 0.5).with_divider_size(6.0)
}

struct Fixture {
    h: UiHarness,
    ratio: Rc<Cell<f32>>,
    reports: Rc<Cell<u32>>,
    detents: Signal<Option<Vec<f32>>>,
}

impl Fixture {
    fn new(collapsible: bool, rtl: bool) -> Self {
        let (ratio, reports) = (Rc::new(Cell::new(0.5)), Rc::new(Cell::new(0)));
        let slot = Rc::new(Cell::new(None));
        let (r, n, out) = (Rc::clone(&ratio), Rc::clone(&reports), Rc::clone(&slot));
        let mut h = UiHarness::new(move || {
            let detents = Signal::new(Some(THIRDS.to_vec()));
            out.set(Some(detents));
            let (r, n) = (Rc::clone(&r), Rc::clone(&n));
            let split = SplitPane::builder()
                .test_id("sp")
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

    #[track_caller]
    fn assert_px(&self, px: f32) {
        assert!((self.ratio.get() * 900.0 - px).abs() < 0.5, "{} is not {px}", self.ratio.get() * 900.0);
    }
}

#[test]
fn the_nearest_detent_wins_and_the_tolerance_is_in_pixels() {
    let mut st = state();
    st.set_snap_detents(Some(THIRDS.to_vec()));
    st.set_primary_px(311.0);
    assert!(!st.snap_to_nearest_point(10.0), "11 px away");
    st.set_primary_px(309.0);
    assert!(st.snap_to_nearest_point(10.0));
    assert!((st.primary_px() - 300.0).abs() < 0.1);
    assert!(st.step_snap_point(true));
    assert!((st.primary_px() - 600.0).abs() < 0.1);
    assert!(!st.step_snap_point(true), "no detent beyond the last");
    assert!(st.step_snap_point(false));
    assert!((st.primary_px() - 300.0).abs() < 0.1);

    st.set_snap_detents(Some(vec![0.48, 0.5]));
    st.set_primary_px(448.0);
    assert!(st.snap_to_nearest_point(40.0));
    assert!((st.primary_px() - 450.0).abs() < 0.1, "0.5 is nearer than 0.48");
}

#[test]
fn the_tolerance_is_the_same_distance_at_every_size() {
    for usable in [240.0, 900.0, 4000.0] {
        let mut st = SplitPaneState::new(Orientation::Horizontal, usable + 6.0, 0.4).with_divider_size(6.0);
        st.set_primary_px(usable / 2.0 + 9.0);
        assert!(!st.snap_to_nearest_point(8.0), "9 px away on {usable}");
        st.set_primary_px(usable / 2.0 - 7.0);
        assert!(st.snap_to_nearest_point(8.0), "7 px away on {usable}");
        assert!((st.primary_px() - usable / 2.0).abs() < 0.1);
    }
}

#[test]
fn unusable_detents_and_tolerances_do_nothing() {
    let mut st = state();
    st.set_snap_detents(Some(vec![0.75, f32::NAN, 0.25, -0.1, 1.5, 0.25, f32::INFINITY]));
    assert_eq!(st.snap_detents(), [0.25, 0.75]);
    st.set_primary_px(230.0);
    for tolerance in [0.0, -8.0, f32::NAN, f32::INFINITY] {
        assert!(!st.snap_to_nearest_point(tolerance), "{tolerance}");
    }
    st.set_snap_detents(Some(Vec::new()));
    assert!(!st.snap_to_nearest_point(1000.0) && !st.step_snap_point(true));
    st.set_snap_detents(None);
    assert_eq!(st.snap_detents(), SplitPaneState::SNAP_POINTS);

    let mut unmeasured = SplitPaneState::new(Orientation::Horizontal, 0.0, 0.5);
    assert!(!unmeasured.snap_to_nearest_point(8.0));
}

#[test]
fn a_key_brings_the_initial_ratio_back() {
    for key in ["Delete", "Backspace"] {
        let mut st = state();
        assert!(!st.handle_key(key, 24.0), "it is there already");
        st.set_primary_px(700.0);
        assert!(st.handle_key(key, 24.0));
        assert!((st.primary_px() - 450.0).abs() < 0.1);
        assert!(st.collapse());
        assert!(st.handle_key(key, 24.0) && !st.is_collapsed(), "{key} opens a collapsed pane");
        assert!((st.primary_px() - 450.0).abs() < 0.1);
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
fn a_double_click_resets_a_divider_that_does_not_collapse() {
    let mut f = Fixture::new(false, false);
    f.drag(&[450.0, 520.0], EventFlags::EMPTY);
    f.click(1); // The click that ends the drag.
    f.assert_px(520.0);
    f.click(1);
    f.assert_px(520.0);
    f.click(2);
    f.assert_px(450.0);
    let reports = f.reports.get();
    f.click(3);
    f.click(2);
    assert_eq!(f.reports.get(), reports, "nothing changes any more");
}

#[test]
fn a_click_collapses_at_once_and_the_next_one_opens_where_it_was() {
    let mut f = Fixture::new(true, false);
    f.drag(&[450.0, 520.0], EventFlags::EMPTY);
    f.click(1); // The click that ends the drag.
    f.click(1);
    assert_eq!(f.h.raw_str(f.h.find("sp-divider"), "ariaValueNow"), Some("0"));
    f.click(2);
    f.assert_px(520.0);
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
