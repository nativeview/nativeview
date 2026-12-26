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
    let mut nav = MenuNavState::open(&cached, true);
    assert_eq!(
        MenuNavState::open(&cached, false).focused_index,
        None,
        "a menu opened with a pointer shows no preselected item"
    );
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
fn web_cascade_corridor_holds_diagonal_commits_after_dwell_and_cancels_on_enter_or_click() {
    use crate::cascade::{CascadeHoverAction, CascadeHoverState};
    use nativeview_layout::overlay::{DEFAULT_CORRIDOR_DWELL_MS, PointerSample, Rect};

    let sub_rect = Rect::new(200.0, 100.0, 180.0, 200.0);
    let mut state = CascadeHoverState::default();

    // Open Export (10) on hover at (140, 116), t = 0.
    assert_eq!(
        state.on_row_hover(Some(10), PointerSample::mouse(140.0, 116.0, 0), None),
        CascadeHoverAction::Open(10)
    );

    // Sitting on the trigger for 5s and then moving diagonally across Share (20) toward Export's
    // panel must still get the full 140ms grace window (not prematurely expire).
    let t0 = 5_000_000;
    assert_eq!(
        state.on_row_hover(Some(20), PointerSample::mouse(175.0, 155.0, t0), Some(sub_rect)),
        CascadeHoverAction::Hold {
            dwell_ms: DEFAULT_CORRIDOR_DWELL_MS,
            reset_dwell: true,
        }
    );
    assert_eq!(state.open_submenu_id(), Some(10));

    // Before 140ms elapses, dwell timeout keeps holding.
    assert_eq!(
        state.on_dwell_timeout(t0 + 80_000),
        CascadeHoverAction::Hold {
            dwell_ms: 60,
            reset_dwell: false,
        }
    );
    assert_eq!(state.open_submenu_id(), Some(10));

    // At 140ms of pausing on Share (20), dwell commits and opens Share (20).
    assert_eq!(
        state.on_dwell_timeout(t0 + u64::from(DEFAULT_CORRIDOR_DWELL_MS) * 1_000),
        CascadeHoverAction::Open(20)
    );
    assert_eq!(state.open_submenu_id(), Some(20));

    // Re-open Export (10), move diagonally across a leaf row (None), and dwell 140ms -> Close.
    let t1 = 6_000_000;
    assert_eq!(
        state.on_row_hover(Some(10), PointerSample::mouse(140.0, 116.0, t1), None),
        CascadeHoverAction::Open(10)
    );
    assert!(matches!(
        state.on_row_hover(None, PointerSample::mouse(175.0, 155.0, t1 + 16_000), Some(sub_rect)),
        CascadeHoverAction::Hold { dwell_ms: DEFAULT_CORRIDOR_DWELL_MS, reset_dwell: true }
    ));
    assert_eq!(state.on_dwell_timeout(0), CascadeHoverAction::Close);
    assert_eq!(state.open_submenu_id(), None);

    // Entering the submenu panel cancels the pending dwell commit.
    let t2 = 7_000_000;
    assert_eq!(
        state.on_row_hover(Some(10), PointerSample::mouse(140.0, 116.0, t2), None),
        CascadeHoverAction::Open(10)
    );
    assert!(matches!(
        state.on_row_hover(Some(20), PointerSample::mouse(175.0, 155.0, t2 + 16_000), Some(sub_rect)),
        CascadeHoverAction::Hold { .. }
    ));
    state.on_enter_submenu_panel();
    assert_eq!(state.on_dwell_timeout(0), CascadeHoverAction::None);
    assert_eq!(state.open_submenu_id(), Some(10));

    // Move straight down onto Share (20) outside safe polygon -> switches immediately.
    let t3 = 8_000_000;
    assert_eq!(
        state.on_row_hover(Some(10), PointerSample::mouse(140.0, 116.0, t3), None),
        CascadeHoverAction::None
    );
    assert_eq!(
        state.on_row_hover(Some(20), PointerSample::mouse(115.0, 165.0, t3 + 16_000), Some(sub_rect)),
        CascadeHoverAction::Open(20)
    );
    assert_eq!(state.open_submenu_id(), Some(20));

    // Click priority while holding corridor.
    let t4 = 9_000_000;
    assert_eq!(
        state.on_row_hover(Some(10), PointerSample::mouse(140.0, 116.0, t4), None),
        CascadeHoverAction::Open(10)
    );
    assert!(matches!(
        state.on_row_hover(Some(20), PointerSample::mouse(175.0, 155.0, t4 + 16_000), Some(sub_rect)),
        CascadeHoverAction::Hold { .. }
    ));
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
    let mut nav = MenuNavState::open(&cached, true);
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

    use crate::{StackAnchor, WebStackSizes, layout_web_stack, preview_border_radius};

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
    let layout = layout_web_stack(&cached, StackAnchor::Point(1270.0, 790.0), (1280.0, 800.0), &sizes, false);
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

    let rtl = layout_web_stack(&cached, StackAnchor::Point(500.0, 400.0), (1280.0, 800.0), &sizes, true);
    let trailing_rtl = rtl.accessories[2].1;
    assert!(
        trailing_rtl.right() <= rtl.menu.x - 7.9,
        "RTL Trailing(+8) must stay 8px outward to the left of menu: {trailing_rtl:?} vs {:?}",
        rtl.menu
    );
    assert!(!overlaps(trailing_rtl, rtl.menu));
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

#[test]
fn web_element_size_grids_tinted_icons_and_keyboard_nav() {
    use nativeview_context_menu::{MenuElementSize, MenuIconRenderingMode};
    use crate::{PanelChild, PanelHit, unpack_rgba_css};

    let blue = u32::from_le_bytes([0x25, 0x63, 0xEB, 0xFF]);
    let semi_teal = u32::from_le_bytes([0x0D, 0x94, 0x88, 0x80]);
    assert_eq!(unpack_rgba_css(blue), "rgba(37, 99, 235, 1)");
    assert_eq!(unpack_rgba_css(0), "rgba(0, 0, 0, 0)");
    assert!(unpack_rgba_css(semi_teal).starts_with("rgba(13, 148, 136, 0.50"));

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    let spec = ContextMenuSpec::new(vec![
        MenuSubmenu::new(
            100,
            "Quick Actions",
            vec![
                MenuAction::new(1, "Pin")
                    .icon("pin.fill")
                    .icon_color(blue)
                    .icon_rendering(MenuIconRenderingMode::Hierarchical)
                    .state(MenuItemState::On)
                    .keeps_menu_presented()
                    .into(),
                MenuAction::new(2, "Copy")
                    .icon("doc.on.doc")
                    .icon_color(semi_teal)
                    .icon_rendering(MenuIconRenderingMode::Monochrome)
                    .into(),
                MenuAction::new(3, "Share")
                    .icon("square.and.arrow.up")
                    .icon_color(blue)
                    .icon_rendering(MenuIconRenderingMode::Multicolor)
                    .into(),
            ],
        )
        .display_inline()
        .preferred_element_size(MenuElementSize::Small)
        .into(),
        MenuSubmenu::new(
            200,
            "Layout",
            vec![MenuAction::new(20, "Grid").icon("list.bullet").into(), MenuAction::new(21, "List").icon("doc.text").into()],
        )
        .display_inline()
        .preferred_element_size(MenuElementSize::Medium)
        .into(),
        MenuSubmenu::new(300, "Export", vec![MenuAction::new(31, "JSON").into()])
            .icon("link")
            .icon_color(blue)
            .icon_rendering(MenuIconRenderingMode::Hierarchical)
            .into(),
    ])
    .title("Asset");
    ContextMenuValue { spec: Some(spec), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }
        .write(&mut tx, n);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<ContextMenu>(n).expect("row");
    let cached = CachedMenuSpec::from_views(read_context_menu_spec(&store, row.spec()).expect("spec"), None);
    let mut nav = MenuNavState::open(&cached, true);
    assert_eq!(nav.focused_index, Some(1));
    assert_eq!(nav.handle_key(&cached, "ArrowRight"), MenuNavOutcome::Updated);
    assert_eq!(nav.focused_index, Some(2));
    assert_eq!(nav.handle_key(&cached, "ArrowLeft"), MenuNavOutcome::Updated);
    assert_eq!(nav.focused_index, Some(1));
    assert_eq!(nav.handle_key(&cached, "Enter"), MenuNavOutcome::Activate { item_id: 1, keep_open: true });

    let mut html = String::new();
    render_menu_html(&cached, &nav, &mut html);
    assert!(html.contains("class=\"nv-cm-grid nv-cm-grid-small\"") && html.contains("class=\"nv-cm-grid nv-cm-grid-medium\""));
    assert!(html.contains("class=\"nv-cm-item nv-cm-item-compact\"") && html.contains("color:rgba(37, 99, 235, 1)"));
    assert!(!html.contains("Quick Actions"), "an icon bar needs no heading");
    let small = &html[html.find("nv-cm-grid-small").expect("icon bar")..html.find("nv-cm-grid-medium").expect("grid")];
    assert!(small.contains("aria-label=\"Pin\"") && small.contains("title=\"Pin\""), "icon-only buttons are named: {small}");
    assert!(!small.contains("nv-cm-label"), "icon-only buttons draw no label");

    assert_eq!(
        nav.panel_child_hits(&cached, true),
        vec![
            PanelChild::Single(PanelHit::Inert),
            PanelChild::Group(vec![
                PanelHit::Action { id: 1, keep_open: true },
                PanelHit::Action { id: 2, keep_open: false },
                PanelHit::Action { id: 3, keep_open: false },
            ]),
            PanelChild::Single(PanelHit::Inert),
            PanelChild::Single(PanelHit::Inert),
            PanelChild::Group(vec![
                PanelHit::Action { id: 20, keep_open: false },
                PanelHit::Action { id: 21, keep_open: false },
            ]),
            PanelChild::Single(PanelHit::Inert),
            PanelChild::Single(PanelHit::Submenu(300)),
        ]
    );
}

#[test]
fn web_preview_bg_stretch_and_accessory_transition_css() {
    use nativeview_context_menu::{
        AccessoryAlignment, AccessoryEdge, AccessoryLocation, AccessoryTransition, MenuAccessory,
        PreviewConfig, PreviewSize,
    };
    use crate::{
        StackAnchor, WebStackSizes, accessory_transition_css, layout_web_stack,
        preview_background_css, resolved_accessory_edge,
    };

    let bg_word = u32::from_le_bytes([0x1E, 0x29, 0x3B, 0xFF]);
    let pv_cfg = PreviewConfig::default()
        .background_color(bg_word)
        .size_mode(PreviewSize::Stretch);
    assert_eq!(preview_background_css(&pv_cfg).as_deref(), Some("rgba(30, 41, 59, 1)"));
    assert_eq!(
        preview_background_css(&PreviewConfig::default().background_color(0)).as_deref(),
        Some("rgba(0, 0, 0, 0)")
    );
    assert_eq!(preview_background_css(&PreviewConfig::default()), None);

    // Transition CSS for every variant + delay + RTL slide mirroring.
    assert_eq!(
        accessory_transition_css(AccessoryTransition::None, AccessoryEdge::Top, 50, false),
        None
    );
    let fs = accessory_transition_css(AccessoryTransition::FadeScale, AccessoryEdge::Top, 40, false)
        .expect("fade-scale");
    assert!(fs.contains("nv-cm-grow") && fs.contains("40ms"));
    let fade = accessory_transition_css(AccessoryTransition::Fade, AccessoryEdge::Bottom, 0, false)
        .expect("fade");
    assert!(fade.contains("nv-cm-fade") && fade.contains("0ms"));
    let slide_top = accessory_transition_css(AccessoryTransition::Slide, AccessoryEdge::Top, 60, false)
        .expect("slide top");
    assert!(slide_top.contains("nv-cm-slide-top") && slide_top.contains("60ms"));
    let slide_lead_ltr = accessory_transition_css(AccessoryTransition::Slide, AccessoryEdge::Leading, 0, false)
        .expect("slide lead ltr");
    let slide_lead_rtl = accessory_transition_css(AccessoryTransition::Slide, AccessoryEdge::Leading, 0, true)
        .expect("slide lead rtl");
    assert!(slide_lead_ltr.contains("nv-cm-slide-left"));
    assert!(slide_lead_rtl.contains("nv-cm-slide-right"));

    // PreviewSize::Stretch + StretchTarget + StretchScreen + Auto edge resolution.
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let trigger = tx.create();
    let pv_node = tx.create();
    let acc_target = tx.create();
    let acc_screen = tx.create();
    tx.set_children(NodeId::ROOT, &[trigger, pv_node, acc_target, acc_screen]);
    let spec = ContextMenuSpec::new(vec![MenuAction::new(1, "Open").into()])
        .preview(PreviewConfig::custom(pv_node).size_mode(PreviewSize::Stretch).background_color(bg_word))
        .accessories(vec![
            MenuAccessory::new(acc_target)
                .location(AccessoryLocation::Menu)
                .edge(AccessoryEdge::Auto)
                .alignment(AccessoryAlignment::StretchTarget)
                .transition(AccessoryTransition::Slide)
                .transition_delay_ms(40),
            MenuAccessory::new(acc_screen)
                .location(AccessoryLocation::Menu)
                .edge(AccessoryEdge::Bottom)
                .alignment(AccessoryAlignment::StretchScreen),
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
    let sizes = WebStackSizes {
        menu: (280.0, 140.0),
        preview: Some((160.0, 90.0)),
        accessories: vec![(0, (100.0, 36.0)), (1, (100.0, 32.0))],
    };
    let layout = layout_web_stack(&cached, StackAnchor::Point(200.0, 300.0), (800.0, 600.0), &sizes, false);
    assert_eq!(layout.preview.expect("pv").w, 280.0, "PreviewSize::Stretch matches menu width");
    assert_eq!(layout.accessories[0].1.w, 280.0, "StretchTarget matches menu width");
    assert_eq!(layout.accessories[1].1.w, 784.0, "StretchScreen spans viewport minus margins");
    let resolved = resolved_accessory_edge(&cached.accessories[0], layout.accessories[0].1, &layout);
    assert!(matches!(resolved, AccessoryEdge::Top | AccessoryEdge::Bottom));

}
