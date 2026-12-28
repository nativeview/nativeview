use super::*;
use nativeview_store::{ChangeSet, FlatResource, NodeStore, Rgba};

#[test]
fn context_menu_roundtrip_submenus_preview_accessories_deferred_and_events() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let preview_node = tx.create();
    let target_child = tx.create();
    let acc_top = tx.create();
    let acc_menu_bottom = tx.create();
    let target = tx.create();
    tx.set_children(
        NodeId::ROOT,
        &[target, preview_node, target_child, acc_top, acc_menu_bottom],
    );

    let accent = Rgba::rgb(0x25, 0x63, 0xEB).to_word();
    let platter_bg = Rgba::new(0x0F, 0x17, 0x2A, 0xE0).to_word();
    let transparent_bg = Rgba::TRANSPARENT.to_word();

    let spec = ContextMenuSpec::new(vec![
        MenuAction::new(10, "Open")
            .subtitle("Open in new tab")
            .icon("arrow.up.right.square")
            .icon_color(accent)
            .icon_rendering(MenuIconRenderingMode::Hierarchical)
            .state(MenuItemState::On)
            .keeps_menu_presented()
            .into(),
        MenuSubmenu::new(
            20,
            "Quick Actions",
            vec![
                MenuAction::new(21, "Pin")
                    .icon("pin")
                    .icon_color(transparent_bg)
                    .icon_rendering(MenuIconRenderingMode::Monochrome)
                    .state(MenuItemState::Mixed)
                    .into(),
                MenuAction::new(22, "Share")
                    .icon("square.and.arrow.up")
                    .icon_rendering(MenuIconRenderingMode::Multicolor)
                    .disabled()
                    .into(),
            ],
        )
        .icon("sparkles")
        .icon_color(accent)
        .icon_rendering(MenuIconRenderingMode::Hierarchical)
        .preferred_element_size(MenuElementSize::Small)
        .display_inline()
        .single_selection()
        .into(),
        ContextMenuItem::Separator,
        ContextMenuItem::Deferred { deferred_id: 77 },
        MenuAction::new(30, "Delete")
            .icon("trash")
            .destructive()
            .into(),
    ])
    .title("Message Actions")
    .preferred_element_size(MenuElementSize::Medium)
    .preview(
        PreviewConfig::custom(preview_node)
            .target_node(target_child)
            .size(280.0, 200.0)
            .border_radius(16.0)
            .background_color(platter_bg)
            .commit_style(PreviewCommitStyle::Pop)
            .size_mode(PreviewSize::Stretch),
    )
    .accessory(
        MenuAccessory::new(acc_top)
            .location(AccessoryLocation::Preview)
            .edge(AccessoryEdge::Auto)
            .alignment(AccessoryAlignment::StretchTarget)
            .offset(0.0, -12.0)
            .interactive(true)
            .transition(AccessoryTransition::Slide)
            .transition_delay_ms(120),
    )
    .accessory(
        MenuAccessory::new(acc_menu_bottom)
            .location(AccessoryLocation::Menu)
            .edge(AccessoryEdge::Bottom)
            .alignment(AccessoryAlignment::StretchScreen)
            .offset(-4.0, 8.0)
            .interactive(false)
            .transition(AccessoryTransition::Fade)
            .transition_delay_ms(1000),
    );

    let deferred = ContextMenuDeferred::single(
        2,
        77,
        vec![
            MenuAction::new(78, "Translate")
                .icon("globe")
                .icon_color(accent)
                .icon_rendering(MenuIconRenderingMode::Multicolor)
                .into(),
            MenuAction::new(79, "Forward").hidden().into(),
        ],
    );

    ContextMenuValue {
        spec: Some(spec),
        deferred_resolution: Some(deferred),
        disabled: false,
        label: "Message menu".to_owned(),
        dismiss_revision: 3,
    }
    .write(&mut tx, target);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<ContextMenu>(target).expect("context menu row");
    assert!(!row.disabled());
    assert_eq!(row.label(), "Message menu");
    assert_eq!(row.dismiss_revision(), 3);

    let spec_view = read_context_menu_spec(&store, row.spec()).expect("spec view");
    assert_eq!(spec_view.title(), "Message Actions");
    assert_eq!(spec_view.preferred_element_size(), MenuElementSize::Medium);
    let pv = spec_view.preview().expect("preview config");
    assert_eq!(pv.custom_node_id, Some(preview_node));
    assert_eq!(pv.target_node_id, Some(target_child));
    assert_eq!(pv.width, 280.0);
    assert_eq!(pv.height, 200.0);
    assert_eq!(pv.border_radius, 16.0);
    assert_eq!(pv.background_color, Some(platter_bg));
    assert_eq!(pv.commit_style, PreviewCommitStyle::Pop);
    assert_eq!(pv.size_mode, PreviewSize::Stretch);

    let accessories = spec_view.accessories();
    assert_eq!(accessories.len(), 2);
    let a0 = accessories.get(0).expect("acc 0");
    assert_eq!(a0.node_id, acc_top);
    assert_eq!(a0.location, AccessoryLocation::Preview);
    assert_eq!(a0.edge, AccessoryEdge::Auto);
    assert_eq!(a0.alignment, AccessoryAlignment::StretchTarget);
    assert_eq!(a0.offset_x, 0.0);
    assert_eq!(a0.offset_y, -12.0);
    assert!(a0.interactive);
    assert_eq!(a0.transition, AccessoryTransition::Slide);
    assert_eq!(a0.transition_delay_ms.raw(), 120);

    let a1 = accessories.get(1).expect("acc 1");
    assert_eq!(a1.node_id, acc_menu_bottom);
    assert_eq!(a1.location, AccessoryLocation::Menu);
    assert_eq!(a1.edge, AccessoryEdge::Bottom);
    assert_eq!(a1.alignment, AccessoryAlignment::StretchScreen);
    assert_eq!(a1.offset_x, -4.0);
    assert_eq!(a1.offset_y, 8.0);
    assert!(!a1.interactive);
    assert_eq!(a1.transition, AccessoryTransition::Fade);
    assert_eq!(a1.transition_delay_ms.raw(), 1000);
    assert_eq!(accessories.iter().count(), 2);

    let top: Vec<_> = spec_view.items().iter().collect();
    assert_eq!(top.len(), 5);
    match top[0] {
        ContextMenuElementRef::Action {
            id,
            title,
            subtitle,
            icon,
            icon_color,
            icon_rendering,
            attributes,
            state,
        } => {
            assert_eq!(id, 10);
            assert_eq!(title, "Open");
            assert_eq!(subtitle, Some("Open in new tab"));
            assert_eq!(icon, Some("arrow.up.right.square"));
            assert_eq!(icon_color, Some(accent));
            assert_eq!(icon_rendering, MenuIconRenderingMode::Hierarchical);
            assert!(attributes.keeps_menu_presented());
            assert_eq!(state, MenuItemState::On);
        }
        other => unreachable!("expected action, got {other:?}"),
    }
    match top[1] {
        ContextMenuElementRef::Submenu {
            id,
            title,
            icon,
            icon_color,
            icon_rendering,
            options,
            preferred_element_size,
            children,
            ..
        } => {
            assert_eq!(id, 20);
            assert_eq!(title, "Quick Actions");
            assert_eq!(icon, Some("sparkles"));
            assert_eq!(icon_color, Some(accent));
            assert_eq!(icon_rendering, MenuIconRenderingMode::Hierarchical);
            assert_eq!(preferred_element_size, MenuElementSize::Small);
            assert!(options.is_display_inline());
            assert!(options.is_single_selection());
            assert_eq!(children.len(), 2);
            match children.iter().next().expect("child 0") {
                ContextMenuElementRef::Action {
                    icon_color,
                    icon_rendering,
                    ..
                } => {
                    assert_eq!(icon_color, Some(0));
                    assert_eq!(icon_rendering, MenuIconRenderingMode::Monochrome);
                }
                other => unreachable!("expected child action, got {other:?}"),
            }
        }
        other => unreachable!("expected submenu, got {other:?}"),
    }
    assert_eq!(top[2], ContextMenuElementRef::Separator);
    assert_eq!(top[3], ContextMenuElementRef::Deferred { deferred_id: 77 });

    let def_view = read_context_menu_deferred(&store, row.deferred_resolution())
        .expect("deferred view");
    assert_eq!(def_view.revision(), 2);
    assert_eq!(def_view.entry_count(), 1);
    let resolved = def_view.find(77).expect("deferred 77");
    assert_eq!(resolved.len(), 2);
    assert!(def_view.find(999).is_none());

    let mut events = EventBatchBuf::new();
    events.push_context_menu_will_open(SurfaceId::ROOT, target, TimestampUs(1));
    events.push_context_menu_did_open(SurfaceId::ROOT, target, TimestampUs(2));
    events.push_context_menu_deferred_request(SurfaceId::ROOT, target, TimestampUs(3), 77);
    events.push_context_menu_action(SurfaceId::ROOT, target, TimestampUs(4), 10);
    events.push_context_menu_preview_commit(SurfaceId::ROOT, target, TimestampUs(5));
    events.push_context_menu_will_close(SurfaceId::ROOT, target, TimestampUs(6));
    events.push_context_menu_did_close(SurfaceId::ROOT, target, TimestampUs(7));
    let validated = events.as_validated();
    assert_eq!(
        decode_context_menu_event(&validated.get(0).expect("e0")),
        Some(ContextMenuEventData::WillOpen)
    );
    assert_eq!(
        decode_context_menu_event(&validated.get(1).expect("e1")),
        Some(ContextMenuEventData::DidOpen)
    );
    assert_eq!(
        decode_context_menu_event(&validated.get(2).expect("e2")),
        Some(ContextMenuEventData::DeferredRequest { deferred_id: 77 })
    );
    assert_eq!(
        decode_context_menu_event(&validated.get(3).expect("e3")),
        Some(ContextMenuEventData::Action { item_id: 10 })
    );
    assert_eq!(
        decode_context_menu_event(&validated.get(4).expect("e4")),
        Some(ContextMenuEventData::PreviewCommit)
    );
    assert_eq!(
        decode_context_menu_event(&validated.get(5).expect("e5")),
        Some(ContextMenuEventData::WillClose)
    );
    assert_eq!(
        decode_context_menu_event(&validated.get(6).expect("e6")),
        Some(ContextMenuEventData::DidClose)
    );
}

#[test]
fn context_menu_validation_rejects_malformed_buffers_and_v3_bounds() {
    assert!(!ContextMenuSpec::validate(&[]));
    assert!(!ContextMenuDeferred::validate(&[]));

    let acc_id = NodeId::from_raw(5).unwrap();
    let sample = ContextMenuSpec::new(vec![MenuAction::new(1, "Copy").into()])
        .preview(
            PreviewConfig::default()
                .background_color(0xFF11_2233)
                .size_mode(PreviewSize::Stretch),
        )
        .accessory(
            MenuAccessory::new(acc_id)
                .offset(4.0, -12.0)
                .transition(AccessoryTransition::Slide)
                .transition_delay_ms(150),
        );
    let mut words = Vec::new();
    assert!(sample.write_words(&mut words));
    assert!(ContextMenuSpec::validate(&words));

    // Bad version (including wire v2).
    let mut bad_ver = words.clone();
    bad_ver[0] = 2;
    assert!(!ContextMenuSpec::validate(&bad_ver));

    // Bad flags.
    let mut bad_flags = words.clone();
    bad_flags[1] = 0x80;
    assert!(!ContextMenuSpec::validate(&bad_flags));

    // HAS_PREVIEW_BG_COLOR without HAS_PREVIEW rejected.
    let mut bad_bg_flag = words.clone();
    bad_bg_flag[1] =
        CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW_BG_COLOR | CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES;
    assert!(!ContextMenuSpec::validate(&bad_bg_flag));

    // Invalid preferred_element_size rejected.
    let mut bad_size = words.clone();
    bad_size[3] = 4;
    assert!(!ContextMenuSpec::validate(&bad_size));

    // HAS_ACCESSORIES set with count == 0 rejected.
    let mut bad_count_zero = words.clone();
    bad_count_zero[2] = 0;
    assert!(!ContextMenuSpec::validate(&bad_count_zero));

    // HAS_ACCESSORIES clear with count > 0 rejected.
    let mut bad_flag_clear = words.clone();
    bad_flag_clear[1] &= !CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES;
    assert!(!ContextMenuSpec::validate(&bad_flag_clear));

    // NaN preview width, invalid commit_style, invalid size_mode, reserved preview meta bits.
    let mut bad_nan = words.clone();
    bad_nan[6] = f32::NAN.to_bits();
    assert!(!ContextMenuSpec::validate(&bad_nan));

    let mut bad_commit = words.clone();
    bad_commit[10] = 5;
    assert!(!ContextMenuSpec::validate(&bad_commit));

    let mut bad_pv_size = words.clone();
    bad_pv_size[10] = 2 << 8;
    assert!(!ContextMenuSpec::validate(&bad_pv_size));

    let mut bad_pv_reserved = words.clone();
    bad_pv_reserved[10] |= 1 << 16;
    assert!(!ContextMenuSpec::validate(&bad_pv_reserved));

    // Accessory validation: zero node_id, bad location/edge/align/interactive/transition/reserved/delay.
    let mut bad_acc_node = words.clone();
    bad_acc_node[CONTEXT_MENU_SPEC_HEADER_WORDS] = 0;
    assert!(!ContextMenuSpec::validate(&bad_acc_node));

    let mut bad_acc_edge = words.clone();
    bad_acc_edge[CONTEXT_MENU_SPEC_HEADER_WORDS + 1] = 5 << 8;
    assert!(!ContextMenuSpec::validate(&bad_acc_edge));

    let mut bad_acc_align = words.clone();
    bad_acc_align[CONTEXT_MENU_SPEC_HEADER_WORDS + 1] = 5 << 16;
    assert!(!ContextMenuSpec::validate(&bad_acc_align));

    let mut bad_acc_reserved = words.clone();
    bad_acc_reserved[CONTEXT_MENU_SPEC_HEADER_WORDS + 1] |= 1 << 25;
    assert!(!ContextMenuSpec::validate(&bad_acc_reserved));

    let mut bad_acc_tr = words.clone();
    bad_acc_tr[CONTEXT_MENU_SPEC_HEADER_WORDS + 4] = 4;
    assert!(!ContextMenuSpec::validate(&bad_acc_tr));

    let mut bad_acc_tr_res = words.clone();
    bad_acc_tr_res[CONTEXT_MENU_SPEC_HEADER_WORDS + 4] |= 1 << 8;
    assert!(!ContextMenuSpec::validate(&bad_acc_tr_res));

    let mut bad_acc_delay = words.clone();
    bad_acc_delay[CONTEXT_MENU_SPEC_HEADER_WORDS + 4] =
        (CONTEXT_MENU_MAX_TRANSITION_DELAY_MS + 1) << 16;
    assert!(!ContextMenuSpec::validate(&bad_acc_delay));

    // transition_delay_ms > 1000 rejected cleanly on write without leaving partial words.
    let bad_delay_spec = ContextMenuSpec::new(vec![])
        .accessory(MenuAccessory::new(acc_id).transition_delay_ms(1001));
    let mut scratch_delay = vec![13u32];
    assert!(!bad_delay_spec.write_words(&mut scratch_delay));
    assert_eq!(scratch_delay, vec![13u32]);

    // Non-finite accessory offset rejected on write.
    let bad_spec_nan = ContextMenuSpec::new(vec![])
        .accessory(MenuAccessory::new(acc_id).offset(f32::INFINITY, 0.0));
    let mut scratch_nan = vec![7u32];
    assert!(!bad_spec_nan.write_words(&mut scratch_nan));
    assert_eq!(scratch_nan, vec![7u32]);

    // Trailing garbage & truncation.
    let mut extra = words.clone();
    extra.push(0);
    assert!(!ContextMenuSpec::validate(&extra));
    assert!(!ContextMenuSpec::validate(&words[..words.len() - 1]));

    // Excessive nesting depth rejected cleanly on write.
    let mut deep = ContextMenuItem::Action(MenuAction::new(1, "Leaf"));
    for i in 0..=CONTEXT_MENU_MAX_DEPTH {
        deep = ContextMenuItem::Submenu(MenuSubmenu::new(100 + i as u32, "Sub", vec![deep]));
    }
    let too_deep = ContextMenuSpec::new(vec![deep]);
    let mut scratch = vec![42u32];
    assert!(!too_deep.write_words(&mut scratch));
    assert_eq!(scratch, vec![42u32]);

    // Nested Deferred inside ContextMenuDeferred rejected on both write and validate.
    let cyclic = ContextMenuDeferred::single(1, 77, vec![ContextMenuItem::Deferred { deferred_id: 77 }]);
    let mut def_scratch = vec![9u32];
    assert!(!cyclic.write_words(&mut def_scratch));
    assert_eq!(def_scratch, vec![9u32]);
    let raw_cyclic_words = [
        CONTEXT_MENU_WIRE_VERSION,
        1,
        1,
        77,
        1,
        CONTEXT_MENU_ELEMENT_DEFERRED,
        77,
    ];
    assert!(!ContextMenuDeferred::validate(&raw_cyclic_words));
}

#[test]
fn compute_menu_stack_handles_auto_edge_and_stretch_alignments() {
    fn overlaps(a: StackRect, b: StackRect) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    // Near top of viewport -> AccessoryEdge::Auto flips to Bottom; StretchTarget matches width.
    let auto_near_top = [AccessoryPlacementInput {
        key: 1,
        location: AccessoryLocation::Preview,
        edge: AccessoryEdge::Auto,
        alignment: AccessoryAlignment::StretchTarget,
        offset_x: 0.0,
        offset_y: 8.0,
        size: (100.0, 36.0),
    }];
    let top_out = compute_menu_stack(&MenuStackInput {
        trigger_rect: Some(StackRect::new(100.0, 20.0, 240.0, 60.0)),
        viewport: Some((500.0, 700.0)),
        viewport_margin: 8.0,
        menu_size: (220.0, 180.0),
        preview_size: Some((240.0, 100.0)),
        accessories: &auto_near_top,
        ..Default::default()
    });
    let pv = top_out.preview.expect("preview");
    let a0 = top_out.accessories[0].1;
    assert!(a0.y >= pv.bottom(), "Auto near top should flip to Bottom: {a0:?} vs {pv:?}");
    assert!((a0.w - pv.w).abs() < 0.01, "StretchTarget should match preview width: {a0:?}");
    assert!((a0.x - pv.x).abs() < 0.01);
    assert!(!overlaps(a0, pv));
    assert!(!overlaps(a0, top_out.menu));

    // Near bottom of viewport -> AccessoryEdge::Auto chooses Top; StretchScreen spans viewport - 2*margin.
    let auto_near_bottom = [AccessoryPlacementInput {
        key: 2,
        location: AccessoryLocation::Menu,
        edge: AccessoryEdge::Auto,
        alignment: AccessoryAlignment::StretchScreen,
        offset_x: 0.0,
        offset_y: -8.0,
        size: (100.0, 40.0),
    }];
    let bot_out = compute_menu_stack(&MenuStackInput {
        anchor_point: Some((360.0, 480.0)),
        viewport: Some((500.0, 700.0)),
        viewport_margin: 12.0,
        menu_size: (220.0, 180.0),
        accessories: &auto_near_bottom,
        ..Default::default()
    });
    let a1 = bot_out.accessories[0].1;
    assert!(a1.bottom() <= bot_out.menu.y, "Auto near bottom should choose Top: {a1:?} vs {:?}", bot_out.menu);
    assert!((a1.x - 12.0).abs() < 0.01, "StretchScreen starts at margin: {a1:?}");
    assert!((a1.w - (500.0 - 24.0)).abs() < 0.01, "StretchScreen spans safe width: {a1:?}");
    assert!(
        bot_out.menu.right() <= 500.0 - 12.0 + 0.01,
        "Menu still clamps inside viewport independently of StretchScreen: {:?}",
        bot_out.menu
    );

    // Vertical edge (Trailing) with StretchTarget matches target height.
    let side_stretch = [AccessoryPlacementInput {
        key: 3,
        location: AccessoryLocation::Menu,
        edge: AccessoryEdge::Trailing,
        alignment: AccessoryAlignment::StretchTarget,
        offset_x: 10.0,
        offset_y: 0.0,
        size: (60.0, 32.0),
    }];
    let side_out = compute_menu_stack(&MenuStackInput {
        anchor_point: Some((100.0, 150.0)),
        viewport: Some((600.0, 600.0)),
        menu_size: (200.0, 160.0),
        accessories: &side_stretch,
        ..Default::default()
    });
    let a2 = side_out.accessories[0].1;
    assert!((a2.y - side_out.menu.y).abs() < 0.01);
    assert!((a2.h - side_out.menu.h).abs() < 0.01);
    assert!((a2.w - 60.0).abs() < 0.01);
}

#[test]
fn compute_menu_stack_accounts_for_second_sibling_offset_y_and_negates_rtl_leading_trailing_offset_x() {
    fn overlaps(a: StackRect, b: StackRect) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    let between_accs = [
        AccessoryPlacementInput {
            key: 1,
            location: AccessoryLocation::Preview,
            edge: AccessoryEdge::Bottom,
            alignment: AccessoryAlignment::Start,
            offset_x: 0.0,
            offset_y: 4.0,
            size: (140.0, 28.0),
        },
        AccessoryPlacementInput {
            key: 2,
            location: AccessoryLocation::Preview,
            edge: AccessoryEdge::Bottom,
            alignment: AccessoryAlignment::Start,
            offset_x: 0.0,
            offset_y: 36.0,
            size: (140.0, 28.0),
        },
        AccessoryPlacementInput {
            key: 3,
            location: AccessoryLocation::Menu,
            edge: AccessoryEdge::Top,
            alignment: AccessoryAlignment::End,
            offset_x: 0.0,
            offset_y: -4.0,
            size: (140.0, 28.0),
        },
        AccessoryPlacementInput {
            key: 4,
            location: AccessoryLocation::Menu,
            edge: AccessoryEdge::Top,
            alignment: AccessoryAlignment::End,
            offset_x: 0.0,
            offset_y: -36.0,
            size: (140.0, 28.0),
        },
    ];
    let out = compute_menu_stack(&MenuStackInput {
        anchor_point: Some((400.0, 480.0)),
        viewport: Some((1200.0, 900.0)),
        menu_size: (220.0, 180.0),
        preview_size: Some((260.0, 110.0)),
        accessories: &between_accs,
        is_rtl: false,
        ..Default::default()
    });
    let pv = out.preview.expect("preview rect");
    let pb0 = out.accessories[0].1;
    let pb1 = out.accessories[1].1;
    let mt0 = out.accessories[2].1;
    let mt1 = out.accessories[3].1;
    assert!(!overlaps(pb0, out.menu));
    assert!(!overlaps(pb1, out.menu));
    assert!(!overlaps(mt0, pv));
    assert!(!overlaps(mt1, pv));
    assert!(pb1.bottom() + DEFAULT_STACK_GAP <= mt1.y + 0.01);

    let edge_accs = [
        AccessoryPlacementInput {
            key: 10,
            location: AccessoryLocation::Menu,
            edge: AccessoryEdge::Leading,
            alignment: AccessoryAlignment::Center,
            offset_x: -8.0,
            offset_y: 0.0,
            size: (60.0, 32.0),
        },
        AccessoryPlacementInput {
            key: 11,
            location: AccessoryLocation::Menu,
            edge: AccessoryEdge::Trailing,
            alignment: AccessoryAlignment::Center,
            offset_x: 10.0,
            offset_y: 0.0,
            size: (60.0, 32.0),
        },
    ];
    let ltr = compute_menu_stack(&MenuStackInput {
        anchor_point: Some((400.0, 200.0)),
        viewport: Some((1200.0, 900.0)),
        menu_size: (200.0, 160.0),
        accessories: &edge_accs,
        is_rtl: false,
        ..Default::default()
    });
    assert!((ltr.accessories[0].1.right() - (ltr.menu.x - 8.0)).abs() < 0.01);
    assert!((ltr.accessories[1].1.x - (ltr.menu.right() + 10.0)).abs() < 0.01);

    let rtl = compute_menu_stack(&MenuStackInput {
        anchor_point: Some((400.0, 200.0)),
        viewport: Some((1200.0, 900.0)),
        menu_size: (200.0, 160.0),
        accessories: &edge_accs,
        is_rtl: true,
        ..Default::default()
    });
    assert!((rtl.accessories[0].1.x - (rtl.menu.right() + 8.0)).abs() < 0.01);
    assert!((rtl.accessories[1].1.right() - (rtl.menu.x - 10.0)).abs() < 0.01);
    assert!(!overlaps(rtl.accessories[0].1, rtl.menu));
    assert!(!overlaps(rtl.accessories[1].1, rtl.menu));
}
