use nativeview_backend_web::{WebBackend, WebStoreRenderer};
use nativeview_context_menu::{
    ContextMenu, ContextMenuDeferred, ContextMenuItem, ContextMenuSpec, ContextMenuValue,
    MenuAction, MenuItemState, MenuSubmenu, read_context_menu_deferred, read_context_menu_spec,
};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore};

use crate::{
    CachedMenuSpec, ContextMenuWebSystem, MenuNavOutcome, MenuNavState, render_menu_html,
};

#[test]
fn ssr_attributes_preserve_node_tag_and_children() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let card = tx.create();
    let child = tx.create();
    tx.set_children(NodeId::ROOT, &[card]);
    tx.set_children(card, &[child]);
    ContextMenuValue {
        spec: Some(ContextMenuSpec::new(vec![MenuAction::new(1, "Copy").into()])),
        deferred_resolution: None,
        disabled: false,
        label: "Card actions".to_owned(),
        dismiss_revision: 0,
    }
    .write(&mut tx, card);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut backend = WebBackend::new();
    backend.register_table_system(ContextMenuWebSystem::new());
    backend.commit(&store, &changes).expect("commit");

    let ssr = backend.render_ssr(&store);
    let html = &ssr.html;
    assert!(html.contains("data-nv-context-menu"), "missing attr: {html}");
    assert!(html.contains("aria-haspopup=\"menu\""), "missing aria-haspopup: {html}");
    assert!(html.contains("aria-label=\"Card actions\""), "missing aria-label: {html}");
}

#[test]
fn roving_focus_submenus_deferred_splicing_and_html_rendering() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    let spec = ContextMenuSpec::new(vec![
        MenuAction::new(1, "Pin")
            .subtitle("Keep at top")
            .state(MenuItemState::On)
            .keeps_menu_presented()
            .into(),
        MenuAction::new(2, "Unavailable").disabled().into(),
        MenuSubmenu::new(
            10,
            "Share",
            vec![
                MenuAction::new(11, "Copy Link").into(),
                MenuAction::new(12, "Delete Share").destructive().into(),
            ],
        )
        .into(),
        ContextMenuItem::Separator,
        ContextMenuItem::Deferred { deferred_id: 55 },
        MenuAction::new(99, "Delete").destructive().into(),
    ])
    .title("Item Menu");
    ContextMenuValue {
        spec: Some(spec),
        deferred_resolution: Some(ContextMenuDeferred::single(
            1,
            55,
            vec![MenuAction::new(56, "Translate").state(MenuItemState::Mixed).into()],
        )),
        disabled: false,
        label: String::new(),
        dismiss_revision: 0,
    }
    .write(&mut tx, n);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<ContextMenu>(n).expect("row");
    let cached = CachedMenuSpec::from_views(
        read_context_menu_spec(&store, row.spec()).expect("spec"),
        read_context_menu_deferred(&store, row.deferred_resolution()),
    );
    assert!(cached.pending_deferred_ids.is_empty());

    // Viewport clamping keeps menu within 8px margin.
    let mut nav = MenuNavState::open(&cached, 980.0, 740.0, 220.0, 200.0, 1000.0, 760.0);
    assert!(nav.anchor_x <= 772 && nav.anchor_y <= 552);
    assert_eq!(nav.focused_index, Some(0));

    // ArrowDown skips disabled index 1 and lands on submenu trigger at index 2.
    assert_eq!(nav.handle_key(&cached, "ArrowDown"), MenuNavOutcome::Updated);
    assert_eq!(nav.focused_index, Some(2));

    // ArrowRight enters submenu "Share" and focuses "Copy Link" (idx 0).
    assert_eq!(nav.handle_key(&cached, "ArrowRight"), MenuNavOutcome::Updated);
    assert_eq!(nav.submenu_path, vec![10]);
    assert_eq!(nav.focused_index, Some(0));

    // ArrowDown to "Delete Share", Enter activates it.
    assert_eq!(nav.handle_key(&cached, "ArrowDown"), MenuNavOutcome::Updated);
    assert_eq!(
        nav.handle_key(&cached, "Enter"),
        MenuNavOutcome::Activate {
            item_id: 12,
            keep_open: false,
        }
    );

    // ArrowLeft returns to root and restores focus to submenu trigger.
    assert_eq!(nav.handle_key(&cached, "ArrowLeft"), MenuNavOutcome::Updated);
    assert!(nav.submenu_path.is_empty());
    assert_eq!(nav.focused_index, Some(2));

    // Home returns to "Pin" (keeps_menu_presented = true).
    assert_eq!(nav.handle_key(&cached, "Home"), MenuNavOutcome::Updated);
    assert_eq!(
        nav.handle_key(&cached, " "),
        MenuNavOutcome::Activate {
            item_id: 1,
            keep_open: true,
        }
    );

    // End moves to "Delete".
    assert_eq!(nav.handle_key(&cached, "End"), MenuNavOutcome::Updated);
    assert_eq!(
        nav.handle_key(&cached, "Enter"),
        MenuNavOutcome::Activate {
            item_id: 99,
            keep_open: false,
        }
    );
    assert_eq!(nav.handle_key(&cached, "Escape"), MenuNavOutcome::Close);

    // Accessible HTML contains menuitemcheckbox, aria-checked="true" / "mixed", data-destructive.
    let mut html = String::new();
    render_menu_html(&cached, &nav, &mut html);
    assert!(html.contains("role=\"menuitemcheckbox\""));
    assert!(html.contains("aria-checked=\"true\""));
    assert!(html.contains("aria-checked=\"mixed\""));
    assert!(html.contains("data-destructive=\"true\""));
    assert!(html.contains("data-nv-cm-submenu=\"10\""));

    let mut renderer = WebStoreRenderer::new();
    renderer.register_table_system(ContextMenuWebSystem::new());
    let _ = renderer;
}

#[test]
fn web_cascade_corridor_holds_diagonal_and_switches_outside_or_on_click() {
    use crate::cascade::{CascadeHoverAction, CascadeHoverState};
    use nativeview_layout::overlay::{Point, Rect};

    let sub_rect = Rect::new(200.0, 100.0, 180.0, 200.0);
    let mut state = CascadeHoverState::default();

    // Open Export (10) on hover at (140, 116).
    assert_eq!(
        state.on_row_hover(Some(10), Point::new(140.0, 116.0), None),
        CascadeHoverAction::Open(10)
    );

    // Move diagonally across Share (20) toward PDF inside Export's safe polygon -> Hold!
    assert_eq!(
        state.on_row_hover(Some(20), Point::new(175.0, 155.0), Some(sub_rect)),
        CascadeHoverAction::Hold
    );
    assert_eq!(state.open_submenu_id(), Some(10));

    // Move straight down onto Share (20) outside safe polygon -> switch immediately!
    assert_eq!(
        state.on_row_hover(Some(20), Point::new(115.0, 165.0), Some(sub_rect)),
        CascadeHoverAction::Open(20)
    );
    assert_eq!(state.open_submenu_id(), Some(20));

    // Click priority while holding corridor.
    assert_eq!(
        state.on_row_hover(Some(10), Point::new(140.0, 116.0), None),
        CascadeHoverAction::Open(10)
    );
    assert_eq!(
        state.on_row_hover(Some(20), Point::new(175.0, 155.0), Some(sub_rect)),
        CascadeHoverAction::Hold
    );
    assert_eq!(state.on_row_click(Some(20)), CascadeHoverAction::Open(20));
}

/// Top-level children of rendered panel HTML: every child is a `<button>` or `<div>`, and their
/// contents are only `<span>`s.
fn top_level_children(html: &str) -> usize {
    html.matches("<button").count() + html.matches("<div").count()
}

#[test]
fn panel_hits_name_every_rendered_child_in_order() {
    use crate::menu::render_cascade_panel_html;
    use crate::PanelHit;

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    ContextMenuValue {
        spec: Some(
            ContextMenuSpec::new(vec![
                MenuAction::new(1, "Pin").keeps_menu_presented().into(),
                MenuAction::new(2, "Unavailable").disabled().into(),
                MenuSubmenu::new(10, "Share", vec![MenuAction::new(11, "Copy Link").into()]).into(),
                ContextMenuItem::Separator,
                ContextMenuItem::Deferred { deferred_id: 55 },
                MenuAction::new(99, "Delete").destructive().into(),
            ])
            .title("Item Menu"),
        ),
        deferred_resolution: None,
        disabled: false,
        label: String::new(),
        dismiss_revision: 0,
    }
    .write(&mut tx, n);
    tx.commit_into(&mut ChangeSet::default());
    let row = store.try_row::<ContextMenu>(n).expect("row");
    let cached = CachedMenuSpec::from_views(
        read_context_menu_spec(&store, row.spec()).expect("spec"),
        read_context_menu_deferred(&store, row.deferred_resolution()),
    );

    // Root panel: title, then one child per row.
    let mut nav = MenuNavState::open(&cached, 10.0, 10.0, 220.0, 200.0, 1000.0, 760.0);
    let hits = nav.panel_hits(&cached, true);
    assert_eq!(
        hits,
        [
            PanelHit::Inert,
            PanelHit::Action { id: 1, keep_open: true },
            PanelHit::DisabledAction,
            PanelHit::Submenu(10),
            PanelHit::Inert,
            PanelHit::Inert,
            PanelHit::Action { id: 99, keep_open: false },
        ]
    );
    let mut html = String::new();
    render_menu_html(&cached, &nav, &mut html);
    assert_eq!(top_level_children(&html), hits.len());

    // Drilled into "Share": the Back button leads, the cascade panel of the same level has rows only.
    assert_eq!(nav.handle_key(&cached, "ArrowDown"), MenuNavOutcome::Updated);
    assert_eq!(nav.handle_key(&cached, "ArrowRight"), MenuNavOutcome::Updated);
    let hits = nav.panel_hits(&cached, true);
    assert_eq!(hits, [PanelHit::Back, PanelHit::Action { id: 11, keep_open: false }]);
    html.clear();
    render_menu_html(&cached, &nav, &mut html);
    assert_eq!(top_level_children(&html), hits.len());
    let cascade = nav.panel_hits(&cached, false);
    assert_eq!(cascade, [PanelHit::Action { id: 11, keep_open: false }]);
    html.clear();
    render_cascade_panel_html(&cached, &nav, &mut html);
    assert_eq!(top_level_children(&html), cascade.len());
}
