//! `Ribbon` between two blocks of an app that has no gutter: where it is drawn, when it is not, and that it is only decoration.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, EventBatchBuf};
use nativeview_engine::{LayoutRect, StoreBackend};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_svg::{Svg, SvgPicture, VectorPathCmd};
use nativeview_tables::tables::{Accessibility, PointerEvents};
use nativeview_ui::components::ribbon::{Ribbon, RibbonEnd};
use nativeview_view::{Node, View};

use crate::common::UiHarness;

fn rect(x: f32, y: f32, width: f32, height: f32) -> LayoutRect {
    LayoutRect { x, y, width, height }
}

/// A frame 40 right and 30 down in the window, with two panes that touch and the ribbon below them.
fn page(ends: LocalSignal<Option<[RibbonEnd; 2]>>) -> impl View {
    let pane = |id: &'static str| Node::new().test_id(id).style(TypedStyle::new().width_px(300.0).height_px(400.0));
    let frame = Node::new()
        .test_id("frame")
        .style(TypedStyle::row().position_relative().width_px(600.0).height_px(400.0))
        .child(Ribbon::builder().ends(move || ends.get()).color(ColorRgba::rgb(9, 8, 7)).test_id("ribbon").build())
        .child(pane("left"))
        .child(pane("right"));
    Node::new().style(TypedStyle::new().padding_left(40.0).padding_top(30.0)).child(frame)
}

fn mount() -> (UiHarness, LocalSignal<Option<[RibbonEnd; 2]>>) {
    let slot: Rc<std::cell::OnceCell<LocalSignal<Option<[RibbonEnd; 2]>>>> = Rc::default();
    let filled = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        let ends = LocalSignal::new(None);
        let _ = filled.set(ends);
        page(ends)
    });
    settle(&mut h);
    (h, *slot.get().expect("mounted"))
}

fn settle(h: &mut UiHarness) {
    for _ in 0..3 {
        h.render();
        let mut batch = EventBatchBuf::new();
        h.backend.drain_events(&mut batch);
        h.dispatch_events(batch.as_validated());
    }
    h.render();
}

fn path(h: &UiHarness) -> Option<Vec<VectorPathCmd>> {
    let store = h.surface.store();
    let drawing = store.children(h.find("ribbon"))[0];
    let picture = store.try_row::<Svg>(drawing).and_then(|row| store.resource::<SvgPicture>(row.picture()))?;
    picture.shapes().next().map(|shape| shape.cmds().collect())
}

#[test]
fn it_is_drawn_in_its_parent_wherever_that_stands_and_only_while_the_app_gives_it_ends() {
    let (mut h, ends) = mount();
    assert_eq!(path(&h), None);
    let pair = [
        RibbonEnd { area: rect(40.0, 30.0, 300.0, 400.0), block: rect(60.0, 130.0, 260.0, 50.0) },
        RibbonEnd { area: rect(340.0, 30.0, 300.0, 400.0), block: rect(360.0, 130.0, 260.0, 20.0) },
    ];
    h.surface.in_root_scope(|| ends.set(Some(pair)));
    settle(&mut h);
    let path_now = path(&h).expect("drawn");
    assert_eq!(path_now[0], VectorPathCmd::MoveTo(280.0, 100.0), "at the right edge of the left block");
    assert_eq!(path_now[2], VectorPathCmd::LineTo(320.0, 120.0), "over the padding of both panes");
    h.surface.in_root_scope(|| ends.set(None));
    settle(&mut h);
    assert_eq!(path(&h), None);
}

#[test]
fn it_takes_no_pointer_lies_below_the_panes_and_says_nothing_to_a_screen_reader() {
    let (h, _) = mount();
    let ribbon = h.find("ribbon");
    assert_eq!(h.pointer_events(ribbon), Some(PointerEvents::None));
    let store = h.surface.store();
    assert!(store.try_row::<Accessibility>(ribbon).is_some_and(|row| row.hidden()));
    assert_eq!(store.children(h.find("frame"))[0], ribbon, "the panes are drawn after it");
    assert_eq!(h.backend.layout_of(ribbon).expect("laid out"), h.backend.layout_of(h.find("frame")).expect("laid out"));
    assert_eq!(h.backend.layout_of(h.find("left")).expect("laid out").x, 40.0, "it takes no room");
}
