//! Integration tests for themed cross-container drag-and-drop & sortable UI components
//! (`DndProvider`, `DragOverlay`, `DropLine`, `DroppableContainer`, `SortableList`,
//! `SortableItem`, `DragHandle`).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{ReducedMotion, TraitOverrides};
use nativeview_reactive::{Callback, Signal};
use nativeview_tables::tables::{Interaction, Overlay, OverlayLayer, PointerEvents};
use nativeview_tables::{LayoutDirection, TestIdExt};
use nativeview_ui::prelude::*;
use nativeview_ui::{Theme, ThemeConfig, ThemeMode, ThemeProvider};
use nativeview_view::{view, AnyView, ReactiveSurface, Text, TraitScope};

#[test]
fn kanban_grid_table_to_sidebar_and_rtl_column_reorder_mount_cleanly() {
    let events: Rc<RefCell<Vec<DndEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let events_cb = Rc::clone(&events);
    let coord_slot: Rc<RefCell<Option<DragDropCoordinator>>> = Rc::new(RefCell::new(None));
    let coord_capture = Rc::clone(&coord_slot);
    let dark_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let dark_capture = Rc::clone(&dark_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let dark = Signal::new(false);
        *dark_capture.borrow_mut() = Some(dark);
        let coord = DragDropCoordinator::new(
            DragDropConfig::default(),
            Some(Callback::new(move |ev| events_cb.borrow_mut().push(ev))),
        );
        *coord_capture.borrow_mut() = Some(coord);

        view! {
            ThemeProvider(theme: move || {
                let mode = if dark.get() { ThemeMode::Dark } else { ThemeMode::Light };
                let cfg = ThemeConfig { mode, ..ThemeConfig::default() };
                let mut t = cfg.resolve(Appearance::LIGHT);
                t.text_scale = 2.0; // Dynamic Type 200%
                t
            }) {
                DndProvider(coordinator: coord, test_id: "board-dnd") {
                    Row(gap: 12.0) {
                        SortableList(
                            container_id: "lane-todo",
                            label: "To Do",
                            axis: DndAxis::Vertical,
                            scrollable: true,
                            test_id: "lane-todo",
                        ) {
                            SortableItem(
                                item_id: "task-1",
                                container_id: "lane-todo",
                                index: 0usize,
                                label: "Draft spec",
                                handle_only: true,
                                test_id: "task-1",
                            ) {
                                Row(gap: 6.0) {
                                    DragHandle(test_id: "task-1-handle")
                                    Text("Draft spec")
                                }
                            }
                        }

                        SortableList(
                            container_id: "lane-done",
                            label: "Done",
                            axis: DndAxis::Vertical,
                            is_empty: true,
                            empty_label: "Drop finished cards here",
                            test_id: "lane-done",
                        ) {
                            Text("")
                        }

                        DroppableContainer(
                            container_id: "sidebar-archive",
                            label: "Archive",
                            collapsible: true,
                            zone: DropZoneConfig::NESTED,
                            test_id: "sidebar-archive",
                        ) {
                            Text("Archive")
                        }

                        SortableList(
                            container_id: "widget-grid",
                            label: "Dashboard widgets",
                            axis: DndAxis::Grid,
                            test_id: "widget-grid",
                        ) {
                            SortableItem(
                                item_id: "widget-cpu",
                                container_id: "widget-grid",
                                index: 0usize,
                                label: "CPU Usage",
                                test_id: "widget-cpu",
                            ) {
                                Text("CPU Usage")
                            }
                        }

                        SortableList(
                            container_id: "table-cols",
                            label: "Table columns",
                            axis: DndAxis::Horizontal,
                            direction: LayoutDirection::Rtl,
                            test_id: "table-cols",
                        ) {
                            SortableItem(
                                item_id: "col-status",
                                container_id: "table-cols",
                                index: 0usize,
                                label: "Status column",
                                test_id: "col-status",
                            ) {
                                Text("Status")
                            }
                        }
                    }

                    DragOverlay(test_id: "ui-overlay") {
                        Text("Lifted Preview")
                    }
                }
            }
        }
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit light");

    let store = surface.store();
    assert!(store.get_by_test_id("lane-todo").is_ok());
    assert!(store.get_by_test_id("lane-done").is_ok());
    assert!(store.get_by_test_id("sidebar-archive").is_ok());
    assert!(store.get_by_test_id("widget-grid").is_ok());
    assert!(store.get_by_test_id("table-cols").is_ok());
    assert!(store.get_by_test_id("task-1-handle").is_ok());
    assert!(store.get_by_test_id("ui-overlay").is_err());

    let coord = coord_slot.borrow().expect("coordinator");
    let dark = dark_slot.borrow().expect("dark signal");
    surface.runtime().run(|| {
        coord.update_container_rect(DndContainerId::of("lane-todo"), DndRect::new(0.0, 0.0, 240.0, 300.0));
        coord.update_container_rect(DndContainerId::of("lane-done"), DndRect::new(260.0, 0.0, 240.0, 300.0));
        coord.update_item_rect(DndItemId::of("task-1"), DndRect::new(8.0, 8.0, 224.0, 48.0));
        assert!(coord.handle_key(DndItemId::of("task-1"), " ", 100));
        dark.set(true);
    });
    surface.commit_to(FrameId(2), &mut backend).expect("commit dark dragging");

    let ov_node = surface
        .store()
        .get_by_test_id("ui-overlay")
        .expect("DragOverlay mounts when dragging");
    let ov_row = surface.store().try_row::<Overlay>(ov_node).expect("overlay row");
    assert_eq!(ov_row.layer(), OverlayLayer::Hint);
    let inter_row = surface
        .store()
        .try_row::<Interaction>(ov_node)
        .expect("interaction row");
    assert_eq!(inter_row.pointer_events(), Some(PointerEvents::None));

    surface.runtime().run(|| {
        assert!(coord.handle_key(DndItemId::of("task-1"), "ArrowRight", 120));
        assert!(coord.is_container_over(DndContainerId::of("lane-done")));
        assert!(coord.handle_key(DndItemId::of("task-1"), "Escape", 140));
        assert!(!coord.is_dragging());
    });
    assert!(events.borrow().iter().any(|e| matches!(e, DndEvent::DragCancel { .. })));
}

struct CaptureCoordinator {
    slot: Rc<RefCell<Option<DragDropCoordinator>>>,
}

impl nativeview_view::View for CaptureCoordinator {
    fn mount(
        self,
        cx: &mut nativeview_view::MountCx<'_>,
        target: &mut nativeview_view::ChildTarget<'_>,
    ) {
        *self.slot.borrow_mut() = try_use_dnd_coordinator();
        Text("One").mount(cx, target);
    }
}

#[test]
fn reduced_motion_trait_propagates_to_dnd_provider() {
    let coord_slot: Rc<RefCell<Option<DragDropCoordinator>>> = Rc::new(RefCell::new(None));
    let coord_capture = Rc::clone(&coord_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let probe = CaptureCoordinator {
            slot: Rc::clone(&coord_capture),
        };
        TraitScope::new(
            TraitOverrides::single::<ReducedMotion>(true),
            AnyView::new(
                ThemeProvider::builder()
                    .theme(Theme::DARK)
                    .children(AnyView::new(
                        DndProvider::builder()
                            .children(AnyView::new(
                                SortableList::builder()
                                    .container_id("c1")
                                    .children(AnyView::new(
                                        SortableItem::builder()
                                            .item_id("i1")
                                            .container_id("c1")
                                            .index(0)
                                            .label("One")
                                            .children(AnyView::new(probe))
                                            .build(),
                                    ))
                                    .build(),
                            ))
                            .build(),
                    ))
                    .build(),
            ),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");
    let coord = coord_slot.borrow().expect("coordinator captured inside DndProvider");
    surface.runtime().run(|| {
        coord.update_container_rect(DndContainerId::of("c1"), DndRect::new(0.0, 0.0, 200.0, 200.0));
        coord.update_item_rect(DndItemId::of("i1"), DndRect::new(8.0, 8.0, 184.0, 44.0));
        assert!(coord.handle_key(DndItemId::of("i1"), " ", 10));
        let pose = coord.overlay_pose();
        assert_eq!(pose.scale, 1.0);
        assert_eq!(pose.tilt_deg, 0.0);
    });
}
