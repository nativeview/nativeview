//! Deep integration tests for `:hover`, `:focus`, `:focus-visible`, `:active`, `:disabled`,
//! and [`CursorKind`] resolution inside [`HeadlessBackend`] over `NodeStore` word tables.

use nativeview_abi::{ColorRgba, InteractionEvent, SurfaceId};
use nativeview_backend_headless::{
    CursorKind, FocusModality, HeadlessBackend, InteractionState, RowPatch, StylePatchExt,
};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{Interaction, Layout, Responsive, Visual};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};

#[test]
fn headless_interaction_hover_active_focus_disabled_and_cursor() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
    );

    let rules = vec![
        StyleRule::state(
            InteractionState::HOVER,
            RowPatch::new()
                .bg(ColorRgba::rgb(30, 64, 175))
                .cursor(CursorKind::Pointer),
        ),
        StyleRule::state(
            InteractionState::ACTIVE,
            RowPatch::new().bg(ColorRgba::rgb(29, 78, 216)),
        ),
        StyleRule::state(
            InteractionState::DISABLED,
            RowPatch::new()
                .opacity(0.4)
                .cursor(CursorKind::NotAllowed),
        ),
    ];

    let mut tx = store.tx();
    let btn = tx.create();
    let input = tx.create();
    tx.set_children(NodeId::ROOT, &[btn, input]);

    tx.edit::<Layout>(btn)
        .width(Length::points(120.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(btn).background(Rgba::rgb(15, 23, 42));
    tx.edit::<Interaction>(btn)
        .listen(InteractionEvent::Press)
        .cursor(CursorKind::Pointer);
    tx.edit::<Responsive>(btn).style_rules(Some(&StyleRules::new(rules)));

    tx.edit::<Layout>(input)
        .width(Length::points(200.0))
        .height(Length::points(36.0));
    tx.edit::<Interaction>(input).captures_text_keys(true);
    tx.commit_into(&mut changes);

    backend.commit(&store, &changes).unwrap();

    // Base state: pointer on btn, text cursor on input.
    assert_eq!(backend.effective_cursor(&store, btn), CursorKind::Pointer);
    assert_eq!(backend.effective_cursor(&store, input), CursorKind::Text);
    assert_eq!(
        backend.effective_visual(&store, btn).background,
        ColorRgba::rgb(15, 23, 42)
    );

    // Hover btn -> hover rule activates on btn and propagates `:hover` up the ancestor chain.
    let (r, _) = backend.dispatch_mouse(&store, InteractionEvent::PointerMove, 50.0, 20.0);
    assert!(r.changed);
    assert_eq!(backend.interaction_tracker().last_dirty(), &[NodeId::ROOT, btn]);
    assert!(backend.interaction_state(NodeId::ROOT).contains(InteractionState::HOVER));
    assert!(backend.interaction_state(btn).contains(InteractionState::HOVER));
    assert_eq!(
        backend.effective_visual(&store, btn).background,
        ColorRgba::rgb(30, 64, 175)
    );

    // Pointer down -> active rule overrides hover.
    let _ = backend.dispatch_mouse(&store, InteractionEvent::PointerDown, 50.0, 20.0);
    assert_eq!(
        backend.effective_visual(&store, btn).background,
        ColorRgba::rgb(29, 78, 216)
    );
    let (up, events) = backend.dispatch_mouse(&store, InteractionEvent::PointerUp, 50.0, 20.0);
    assert_eq!(up.clicked, Some(btn));
    assert!(events.as_validated().iter().any(|e| e.interaction() == Some(InteractionEvent::Press) && e.node() == btn));

    // Keyboard focus -> focus + focus-visible.
    let _ = backend.set_focus(&store, Some(btn), FocusModality::Keyboard);
    assert!(backend
        .interaction_state(btn)
        .contains(InteractionState::FOCUS_VISIBLE));

    // Disable via NodeStore Interaction table -> disabled rule + NotAllowed cursor.
    let mut tx = store.tx();
    tx.edit::<Interaction>(btn).disabled(true);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).unwrap();

    assert!(backend
        .interaction_state(btn)
        .contains(InteractionState::DISABLED));
    assert_eq!(backend.effective_cursor(&store, btn), CursorKind::NotAllowed);
    assert!((backend.effective_visual(&store, btn).opacity - 0.4).abs() < 1e-4);
}
