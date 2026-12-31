//! Integration tests for non-modal [`BottomSheet`] (`modal: false`), three-detent programmatic
//! control (`active_detent`), `bottom_offset_px`, zero scrim/focus-trap passthrough semantics, and
//! [`use_sheet_obstruction_height`].

#![cfg(feature = "overlays")]

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::{LocalSignal, create_effect};
use nativeview_store::{Length, NodeId, Rgba};
use nativeview_tables::tables::{
    Accessibility, DebugId, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer,
};
use nativeview_view::{AnyView, ChildrenFn, LazyChildren, Node, ReactiveSurface, Text};

use nativeview_ui::components::overlays::bottom_sheet::{
    BottomSheet, SheetDetent, SheetObstructionProvider, use_sheet_obstruction_height,
};
use nativeview_ui::components::overlays::sheet::SheetPresenter;

fn find_by_test_id(surface: &ReactiveSurface, tid: &str) -> Option<NodeId> {
    surface.store().live_nodes().find(|&id| {
        surface
            .store()
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id() == tid)
    })
}

#[test]
fn non_modal_bottom_sheet_has_no_scrim_no_focus_trap_and_publishes_obstruction_height() {
    let open_cell: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let detent_cell: Rc<Cell<Option<LocalSignal<usize>>>> = Rc::new(Cell::new(None));
    let open_cap = Rc::clone(&open_cell);
    let detent_cap = Rc::clone(&detent_cell);
    let observed_height = Rc::new(Cell::new(-1.0f32));
    let observed_cb = Rc::clone(&observed_height);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let open = LocalSignal::new(true);
        let detent_idx = LocalSignal::new(0usize);
        open_cap.set(Some(open));
        detent_cap.set(Some(detent_idx));
        let observed_cb = Rc::clone(&observed_cb);
        SheetPresenter::builder()
            .children(AnyView::new(LazyChildren::new(move || {
                let observed_cb = Rc::clone(&observed_cb);
                create_effect(move || {
                    observed_cb.set(use_sheet_obstruction_height());
                });
                Node::new()
                    .child(Node::new().test_id("behind-content").child(Text("Article")))
                    .child(
                        BottomSheet::builder()
                            .open(move || open.get())
                            .modal(false)
                            .dismissible(false)
                            .detents(vec![
                                SheetDetent::Px(58.0),
                                SheetDetent::Fraction(0.51),
                                SheetDetent::Fraction(0.84),
                            ])
                            .initial_detent(0)
                            .active_detent(move || Some(detent_idx.get()))
                            .viewport_height(800.0)
                            .bottom_offset_px(58.0)
                            .test_id("margin-sheet")
                            .children(ChildrenFn::new(|| AnyView::new(Text("Notes"))))
                            .build(),
                    )
            })))
            .build()
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let panel = find_by_test_id(&surface, "margin-sheet").expect("bottom sheet mounted");
    let ov = surface.store().try_row::<Overlay>(panel).expect("overlay row");
    assert_eq!(ov.layer(), OverlayLayer::Hint, "non-modal sheet uses Hint layer (passthrough above)");
    assert!(ov.options().contains(OverlayFlags::OPEN));
    assert!(!ov.options().contains(OverlayFlags::BACKDROP_SCRIM));
    assert_eq!(ov.backdrop_color(), Rgba::TRANSPARENT);

    let a11y = surface.store().try_row::<Accessibility>(panel).expect("a11y");
    assert!(!a11y.modal(), "aria-modal must be false for non-modal BottomSheet");

    let inter = surface.store().try_row::<Interaction>(panel).expect("interaction");
    assert!(!inter.autofocus(), "non-modal BottomSheet must not steal focus via autofocus");

    let layout = surface.store().try_row::<Layout>(panel).expect("layout");
    assert_eq!(layout.inset_bottom(), Length::points(58.0));

    // At detent 0 (Px(58.0)), obstruction height equals 58.0 dp.
    assert!((observed_height.get() - 58.0).abs() < 0.5, "got {}", observed_height.get());

    // Switching to detent 1 (51% of 800 = 408 dp) updates obstruction height reactively.
    surface.in_root_scope(|| {
        detent_cell.get().expect("detent signal").set(1);
    });
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert!((observed_height.get() - 408.0).abs() < 1.0, "got {}", observed_height.get());

    // Switching to detent 2 (84% of 800 = 672 dp) updates obstruction height reactively.
    surface.in_root_scope(|| {
        detent_cell.get().expect("detent signal").set(2);
    });
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    assert!((observed_height.get() - 672.0).abs() < 1.0, "got {}", observed_height.get());

    // Closing the sheet drops obstruction height cleanly back to 0.0.
    surface.in_root_scope(|| {
        open_cell.get().expect("open signal").set(false);
    });
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4");
    assert_eq!(observed_height.get(), 0.0);
}

#[test]
fn standalone_sheet_obstruction_provider_works_without_sheet_presenter() {
    let observed = Rc::new(Cell::new(-1.0f32));
    let observed_cb = Rc::clone(&observed);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let observed_cb = Rc::clone(&observed_cb);
        SheetObstructionProvider::builder()
            .children(AnyView::new(LazyChildren::new(move || {
                let observed_cb = Rc::clone(&observed_cb);
                create_effect(move || observed_cb.set(use_sheet_obstruction_height()));
                BottomSheet::builder()
                    .open(true)
                    .modal(false)
                    .detents(vec![SheetDetent::Px(72.0), SheetDetent::Half, SheetDetent::Full])
                    .initial_detent(0)
                    .viewport_height(844.0)
                    .test_id("standalone-sheet")
                    .children(ChildrenFn::new(|| AnyView::new(Text("Peek"))))
                    .build()
            })))
            .build()
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    assert!((observed.get() - 72.0).abs() < 0.5, "got {}", observed.get());
}
