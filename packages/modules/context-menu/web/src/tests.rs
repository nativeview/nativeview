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
    let mut html = String::new();
    render_cascade_panel_html(&cached, &nav, &mut html);
    assert_eq!(top_level_children(&html), cascade.len());
}

#[test]
fn web_accessory_placement_viewport_clamping_and_rtl_mirroring() {
    use nativeview_context_menu::policy::menu_viewport_margin;
    use nativeview_context_menu::{
        AccessoryAlignment, AccessoryEdge, AccessoryLocation, MenuAccessory, PreviewConfig,
        StackRect,
    };

    use crate::{WebStackSizes, build_popover_css, layout_web_stack, preview_border_radius};

    fn overlaps(a: StackRect, b: StackRect) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let trigger = tx.create();
    let pv_node = tx.create();
    let acc_top = tx.create();
    let acc_between = tx.create();
    let acc_menu_trailing = tx.create();
    let acc_menu_bottom = tx.create();
    tx.set_children(
        NodeId::ROOT,
        &[trigger, pv_node, acc_top, acc_between, acc_menu_trailing, acc_menu_bottom],
    );

    let spec = ContextMenuSpec::new(vec![
        MenuAction::new(1, "Pin").into(),
        MenuAction::new(2, "Delete").destructive().into(),
    ])
    .preview(PreviewConfig::custom(pv_node).size(260.0, 110.0).border_radius(16.0))
    .accessories(vec![
        MenuAccessory::new(acc_top)
            .location(AccessoryLocation::Preview)
            .edge(AccessoryEdge::Top)
            .alignment(AccessoryAlignment::Center)
            .offset(0.0, -10.0)
            .interactive(true),
        MenuAccessory::new(acc_between)
            .location(AccessoryLocation::Preview)
            .edge(AccessoryEdge::Bottom)
            .alignment(AccessoryAlignment::Start)
            .offset(0.0, 6.0)
            .interactive(false),
        MenuAccessory::new(acc_menu_trailing)
            .location(AccessoryLocation::Menu)
            .edge(AccessoryEdge::Trailing)
            .alignment(AccessoryAlignment::Center)
            .offset(8.0, 0.0)
            .interactive(true),
        MenuAccessory::new(acc_menu_bottom)
            .location(AccessoryLocation::Menu)
            .edge(AccessoryEdge::Bottom)
            .alignment(AccessoryAlignment::End)
            .offset(0.0, 8.0)
            .interactive(true),
    ]);
    ContextMenuValue {
        spec: Some(spec),
        deferred_resolution: None,
        disabled: false,
        label: String::new(),
        dismiss_revision: 0,
    }
    .write(&mut tx, trigger);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<ContextMenu>(trigger).expect("row");
    let cached = CachedMenuSpec::from_views(
        read_context_menu_spec(&store, row.spec()).expect("spec"),
        None,
    );
    assert_eq!(cached.preview.and_then(|p| p.custom_node_id), Some(pv_node));
    assert_eq!(cached.accessories.len(), 4);
    assert_eq!(preview_border_radius(&cached.preview.unwrap()), 16.0);
    assert_eq!(preview_border_radius(&PreviewConfig::default()), 14.0);

    let sizes = WebStackSizes {
        menu: (220.0, 180.0),
        preview: Some((200.0, 90.0)),
        accessories: vec![
            (0, (140.0, 36.0)),
            (1, (150.0, 28.0)),
            (2, (72.0, 44.0)),
            (3, (120.0, 32.0)),
        ],
    };

    // Open at extreme bottom-right corner -> rigid clamping keeps entire stack in viewport.
    let layout = layout_web_stack(&cached, 1270.0, 790.0, (1280.0, 800.0), &sizes, false);
    let pv = layout.preview.expect("preview rect");
    assert_eq!((pv.w, pv.h), (260.0, 110.0), "explicit PreviewConfig size overrides measured");
    let margin = menu_viewport_margin();
    let mut rects = vec![layout.menu, pv];
    for (_, r) in &layout.accessories {
        rects.push(*r);
    }
    for (i, a) in rects.iter().enumerate() {
        assert!(
            a.x >= margin - 0.01 && a.right() <= 1280.0 - margin + 0.01,
            "rect X out of viewport: {a:?}"
        );
        assert!(
            a.y >= margin - 0.01 && a.bottom() <= 800.0 - margin + 0.01,
            "rect Y out of viewport: {a:?}"
        );
        for b in &rects[i + 1..] {
            assert!(!overlaps(*a, *b), "stack rects must never overlap: {a:?} vs {b:?}");
        }
    }
    // Trailing accessory sits to the right of menu in LTR, left of menu in RTL.
    let trailing_ltr = layout.accessories[2].1;
    assert!(trailing_ltr.x >= layout.menu.right() + 7.9);

    let rtl = layout_web_stack(&cached, 500.0, 400.0, (1280.0, 800.0), &sizes, true);
    let trailing_rtl = rtl.accessories[2].1;
    assert!(
        trailing_rtl.right() <= rtl.menu.x - 7.9,
        "RTL Trailing(+8) must stay 8px outward to the left of menu: {trailing_rtl:?} vs {:?}",
        rtl.menu
    );
    assert!(!overlaps(trailing_rtl, rtl.menu));

    let css = build_popover_css();
    assert!(css.contains(".nv-cm-preview-slot{position:fixed;inset:auto;margin:0;padding:0;display:flex;flex-direction:column;"));
    assert!(css.contains("flex:1 1 auto !important;width:100% !important;box-sizing:border-box !important;border-radius:inherit !important;"));
    assert!(css.contains(
        ".nv-cm-accessory-slot[data-interactive='false'],.nv-cm-accessory-slot[data-interactive='false'] *{pointer-events:none !important;}"
    ));
    assert!(css.contains(".nv-cm-accessory-slot[data-interactive='true']{pointer-events:auto;}"));
}

#[test]
fn web_dismiss_revision_tracks_updates_across_commits() {
    use crate::dismiss_revision_changed;

    assert!(!dismiss_revision_changed(None, 0));
    assert!(!dismiss_revision_changed(Some(0), 0));
    assert!(dismiss_revision_changed(Some(0), 1));
    assert!(dismiss_revision_changed(Some(1), 2));

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let card = tx.create();
    tx.set_children(NodeId::ROOT, &[card]);
    ContextMenuValue {
        spec: Some(ContextMenuSpec::new(vec![MenuAction::new(1, "Pin").into()])),
        deferred_resolution: None,
        disabled: false,
        label: String::new(),
        dismiss_revision: 0,
    }
    .write(&mut tx, card);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let sys = ContextMenuWebSystem::new();
    let mut backend = WebBackend::new();
    backend.register_table_system(sys.clone());
    backend.commit(&store, &changes).expect("initial commit");
    assert_eq!(sys.dismiss_revision(card), Some(0));

    // Bump only `dismiss_revision` without changing `spec`.
    let mut tx2 = store.tx();
    tx2.edit::<ContextMenu>(card).dismiss_revision(1);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    backend.commit(&store, &changes2).expect("dismiss commit");
    assert_eq!(sys.dismiss_revision(card), Some(1));
    assert_eq!(sys.cached_spec(card).expect("cached").dismiss_revision, 1);
}
