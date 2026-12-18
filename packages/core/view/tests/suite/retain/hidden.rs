//! Headless-backend verification that retained hidden rows are invisible to layout, hit testing,
//! accessibility, and focus, and that focus inside a row recovers cleanly when the row is hidden.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{is_focusable_node, StoreBackend, Viewport};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::FocusModality;
use nativeview_tables::semantics::StaticSemanticOracle;
use nativeview_tables::tables::AriaRole;
use nativeview_tables::TestIdExt;
use nativeview_view::prelude::*;
use nativeview_view::{AriaProps, RetainPolicy};

use super::{catalog, probed_row, Item, Probes};

#[test]
fn hidden_rows_absent_from_layout_hit_test_a11y_and_focus() {
    let probes = Probes::default();
    let p = probes.clone();
    let list_sig = Rc::new(RefCell::new(None::<LocalSignal<Vec<Item>>>));
    let ls = Rc::clone(&list_sig);

    let mut retained_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new(catalog(4));
        *ls.borrow_mut() = Some(items);
        let p2 = p.clone();
        Node::new()
            .test_id("list")
            .style(TypedStyle::col().width_px(200.0))
            .child(
                For::from_signal(items, |i| i.id, move |sig| {
                    probed_row(&p2, sig)
                        .aria(AriaProps::new().role(AriaRole::Button))
                        .on_press(|_| {})
                })
                .retain(RetainPolicy::new(16)),
            )
    });

    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
    );
    retained_surface.commit_to(FrameId(1), &mut backend).expect("commit");

    let list_node = retained_surface.store().find_by_test_id("list").unwrap();
    let row0 = retained_surface.store().find_by_test_id("row-0").unwrap();
    let row1 = retained_surface.store().find_by_test_id("row-1").unwrap();
    let row2 = retained_surface.store().find_by_test_id("row-2").unwrap();
    let row3 = retained_surface.store().find_by_test_id("row-3").unwrap();

    // All 4 rows laid out (4 * 20px = 80px).
    assert_eq!(backend.layout_of(list_node).unwrap().height, 80.0);
    let hit_before = backend.hit_test(retained_surface.store(), 10.0, 30.0);
    assert!(
        hit_before == Some(row1)
            || hit_before.and_then(|h| retained_surface.store().parent(h)) == Some(row1),
        "expected hit on row1 or its text child, got {hit_before:?}"
    );

    // Focus row 1 before hiding it.
    let _ = backend.set_focus(retained_surface.store(), Some(row1), FocusModality::Keyboard);
    assert_eq!(backend.interaction_tracker().focused(), Some(row1));
    assert!(is_focusable_node(retained_surface.store(), &StaticSemanticOracle, row1));

    // Hide rows 1 and 3, keeping [0, 2].
    let items = list_sig.borrow().unwrap();
    retained_surface
        .run_in_runtime(|| items.set(vec![Item { id: 0, rank: 0 }, Item { id: 2, rank: 2 }]));
    retained_surface.commit_to(FrameId(2), &mut backend).expect("commit");

    // 1. Layout: parent height shrinks to 40px, row 2 moves up to y=20 — identical to an
    //    unretained list that only ever had [0, 2].
    assert_eq!(backend.layout_of(list_node).unwrap().height, 40.0);
    assert_eq!(backend.layout_of(row0).unwrap().y, 0.0);
    assert_eq!(backend.layout_of(row2).unwrap().y, 20.0);

    // Compare layout rects directly against a fresh non-retained list of [0, 2].
    let plain_probes = Probes::default();
    let mut plain_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let p2 = plain_probes.clone();
        Node::new()
            .test_id("list")
            .style(TypedStyle::col().width_px(200.0))
            .child(For::new(
                vec![Item { id: 0, rank: 0 }, Item { id: 2, rank: 2 }],
                |i| i.id,
                move |sig| {
                    probed_row(&p2, sig)
                        .aria(AriaProps::new().role(AriaRole::Button))
                        .on_press(|_| {})
                },
            ))
    });
    let mut plain_backend = HeadlessBackend::new();
    plain_backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
    );
    plain_surface.commit_to(FrameId(1), &mut plain_backend).expect("commit");
    let plain_list = plain_surface.store().find_by_test_id("list").unwrap();
    assert_eq!(
        backend.layout_of(list_node),
        plain_backend.layout_of(plain_list),
        "retained list with hidden rows must lay out identically to a non-retained list"
    );

    // 2. Hit testing: y=30 hits row 2, y=50 hits nothing (never hidden row 1 or 3).
    let hit_after = backend.hit_test(retained_surface.store(), 10.0, 30.0);
    assert!(
        hit_after == Some(row2)
            || hit_after.and_then(|h| retained_surface.store().parent(h)) == Some(row2),
        "expected hit on row2 or its text child, got {hit_after:?}"
    );
    assert_eq!(backend.hit_test(retained_surface.store(), 10.0, 50.0), None);

    // 3. Focus & accessibility: hidden rows 1 and 3 are neither focusable nor connected to the
    //    tree, and focus did NOT stay stuck on hidden row 1.
    assert!(!is_focusable_node(retained_surface.store(), &StaticSemanticOracle, row1));
    assert!(!is_focusable_node(retained_surface.store(), &StaticSemanticOracle, row3));
    assert!(!retained_surface.store().is_connected(row1));
    assert!(!retained_surface.store().is_connected(row3));
    assert_ne!(
        backend.interaction_tracker().focused(),
        Some(row1),
        "focus inside a row that gets hidden must not remain on the hidden row"
    );
}
