use super::*;
use nativeview_store::{ChangeSet, FlatResource, NodeStore};

#[test]
fn context_menu_roundtrip_submenus_preview_accessories_deferred_and_events() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let preview_node = tx.create();
    let acc_top = tx.create();
    let acc_menu_bottom = tx.create();
    let target = tx.create();
    tx.set_children(NodeId::ROOT, &[target, preview_node, acc_top, acc_menu_bottom]);

    let spec = ContextMenuSpec::new(vec![
        MenuAction::new(10, "Open")
            .subtitle("Open in new tab")
            .icon("arrow.up.right.square")
            .state(MenuItemState::On)
            .keeps_menu_presented()
            .into(),
        MenuSubmenu::new(
            20,
            "Sort By",
            vec![
                MenuAction::new(21, "Name").state(MenuItemState::Mixed).into(),
                MenuAction::new(22, "Date").disabled().into(),
            ],
        )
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
    .preview(
        PreviewConfig::custom(preview_node)
            .size(280.0, 200.0)
            .border_radius(16.0)
            .commit_style(PreviewCommitStyle::Pop),
    )
    .accessory(
        MenuAccessory::new(acc_top)
            .location(AccessoryLocation::Preview)
            .edge(AccessoryEdge::Top)
            .alignment(AccessoryAlignment::Center)
            .offset(0.0, -12.0)
            .interactive(true),
    )
    .accessory(
        MenuAccessory::new(acc_menu_bottom)
            .location(AccessoryLocation::Menu)
            .edge(AccessoryEdge::Bottom)
            .alignment(AccessoryAlignment::End)
            .offset(-4.0, 8.0)
            .interactive(false),
    );

    let deferred = ContextMenuDeferred::single(
        2,
        77,
        vec![
            MenuAction::new(78, "Translate").icon("globe").into(),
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
    let pv = spec_view.preview().expect("preview config");
    assert_eq!(pv.custom_node_id, Some(preview_node));
    assert_eq!(pv.width, 280.0);
    assert_eq!(pv.height, 200.0);
    assert_eq!(pv.border_radius, 16.0);
    assert_eq!(pv.commit_style, PreviewCommitStyle::Pop);

    let accessories = spec_view.accessories();
    assert_eq!(accessories.len(), 2);
    let a0 = accessories.get(0).expect("acc 0");
    assert_eq!(a0.node_id, acc_top);
    assert_eq!(a0.location, AccessoryLocation::Preview);
    assert_eq!(a0.edge, AccessoryEdge::Top);
    assert_eq!(a0.alignment, AccessoryAlignment::Center);
    assert_eq!(a0.offset_x, 0.0);
    assert_eq!(a0.offset_y, -12.0);
    assert!(a0.interactive);

    let a1 = accessories.get(1).expect("acc 1");
    assert_eq!(a1.node_id, acc_menu_bottom);
    assert_eq!(a1.location, AccessoryLocation::Menu);
    assert_eq!(a1.edge, AccessoryEdge::Bottom);
    assert_eq!(a1.alignment, AccessoryAlignment::End);
    assert_eq!(a1.offset_x, -4.0);
    assert_eq!(a1.offset_y, 8.0);
    assert!(!a1.interactive);
    assert_eq!(accessories.iter().count(), 2);

    let top: Vec<_> = spec_view.items().iter().collect();
    assert_eq!(top.len(), 5);
    match top[0] {
        ContextMenuElementRef::Action {
            id,
            title,
            subtitle,
            icon,
            attributes,
            state,
        } => {
            assert_eq!(id, 10);
            assert_eq!(title, "Open");
            assert_eq!(subtitle, Some("Open in new tab"));
            assert_eq!(icon, Some("arrow.up.right.square"));
            assert!(attributes.keeps_menu_presented());
            assert_eq!(state, MenuItemState::On);
        }
        other => unreachable!("expected action, got {other:?}"),
    }
    match top[1] {
        ContextMenuElementRef::Submenu {
            id,
            title,
            options,
            children,
            ..
        } => {
            assert_eq!(id, 20);
            assert_eq!(title, "Sort By");
            assert!(options.is_display_inline());
            assert!(options.is_single_selection());
            assert_eq!(children.len(), 2);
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
fn context_menu_validation_rejects_malformed_buffers_and_accessories() {
    assert!(!ContextMenuSpec::validate(&[]));
    assert!(!ContextMenuDeferred::validate(&[]));

    let acc_id = NodeId::from_raw(5).unwrap();
    let sample = ContextMenuSpec::new(vec![MenuAction::new(1, "Copy").into()])
        .accessory(MenuAccessory::new(acc_id).offset(4.0, -12.0));
    let mut words = Vec::new();
    assert!(sample.write_words(&mut words));
    assert!(ContextMenuSpec::validate(&words));

    // Bad version (including wire v1).
    let mut bad_ver = words.clone();
    bad_ver[0] = 1;
    assert!(!ContextMenuSpec::validate(&bad_ver));

    // Bad flags.
    let mut bad_flags = words.clone();
    bad_flags[1] = 0x80;
    assert!(!ContextMenuSpec::validate(&bad_flags));

    // HAS_ACCESSORIES set with count == 0 rejected.
    let mut bad_count_zero = words.clone();
    bad_count_zero[2] = 0;
    assert!(!ContextMenuSpec::validate(&bad_count_zero));

    // HAS_ACCESSORIES clear with count > 0 rejected.
    let mut bad_flag_clear = words.clone();
    bad_flag_clear[1] &= !CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES;
    assert!(!ContextMenuSpec::validate(&bad_flag_clear));

    // Zero accessory node_id rejected.
    let mut bad_acc_node = words.clone();
    bad_acc_node[CONTEXT_MENU_SPEC_HEADER_WORDS] = 0;
    assert!(!ContextMenuSpec::validate(&bad_acc_node));

    // Invalid location discriminant rejected.
    let mut bad_acc_loc = words.clone();
    bad_acc_loc[CONTEXT_MENU_SPEC_HEADER_WORDS + 1] = 9;
    assert!(!ContextMenuSpec::validate(&bad_acc_loc));

    // Invalid edge discriminant rejected.
    let mut bad_acc_edge = words.clone();
    bad_acc_edge[CONTEXT_MENU_SPEC_HEADER_WORDS + 1] = 9 << 8;
    assert!(!ContextMenuSpec::validate(&bad_acc_edge));

    // Invalid alignment discriminant rejected.
    let mut bad_acc_align = words.clone();
    bad_acc_align[CONTEXT_MENU_SPEC_HEADER_WORDS + 1] = 9 << 16;
    assert!(!ContextMenuSpec::validate(&bad_acc_align));

    // Reserved upper bit in packed accessory meta rejected.
    let mut bad_acc_reserved = words.clone();
    bad_acc_reserved[CONTEXT_MENU_SPEC_HEADER_WORDS + 1] |= 1 << 25;
    assert!(!ContextMenuSpec::validate(&bad_acc_reserved));

    // Non-finite accessory offset rejected on both validate and write.
    let mut bad_acc_nan = words.clone();
    bad_acc_nan[CONTEXT_MENU_SPEC_HEADER_WORDS + 2] = f32::NAN.to_bits();
    assert!(!ContextMenuSpec::validate(&bad_acc_nan));

    let bad_spec_nan = ContextMenuSpec::new(vec![]).accessory(MenuAccessory::new(acc_id).offset(f32::INFINITY, 0.0));
    let mut scratch_nan = vec![7u32];
    assert!(!bad_spec_nan.write_words(&mut scratch_nan));
    assert_eq!(scratch_nan, vec![7u32]);

    // More than CONTEXT_MENU_MAX_ACCESSORIES rejected on write.
    let too_many = ContextMenuSpec::new(vec![]).accessories(
        (0..=CONTEXT_MENU_MAX_ACCESSORIES)
            .map(|_| MenuAccessory::new(acc_id))
            .collect(),
    );
    let mut scratch_many = vec![11u32];
    assert!(!too_many.write_words(&mut scratch_many));
    assert_eq!(scratch_many, vec![11u32]);

    // NaN preview width.
    let mut bad_nan = words.clone();
    bad_nan[4] = f32::NAN.to_bits();
    assert!(!ContextMenuSpec::validate(&bad_nan));

    // Invalid commit style.
    let mut bad_commit = words.clone();
    bad_commit[7] = 5;
    assert!(!ContextMenuSpec::validate(&bad_commit));

    // Trailing garbage word.
    let mut extra = words.clone();
    extra.push(0);
    assert!(!ContextMenuSpec::validate(&extra));

    // Truncated buffer.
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
        1, // revision
        1, // entry_count
        77, // deferred_id
        1, // item_count
        CONTEXT_MENU_ELEMENT_DEFERRED,
        77, // nested deferred_id
    ];
    assert!(!ContextMenuDeferred::validate(&raw_cyclic_words));
}

#[test]
fn compute_menu_stack_accounts_for_second_sibling_offset_y_and_negates_rtl_leading_trailing_offset_x() {
    fn overlaps(a: StackRect, b: StackRect) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    // Two (Preview, Bottom) siblings where the 2nd has a larger positive offset_y, and two
    // (Menu, Top) siblings where the 2nd has a larger negative offset_y: none may overlap
    // Preview or Menu.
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
    assert!(!overlaps(pb0, out.menu), "pb0 overlaps menu: {pb0:?} vs {:?}", out.menu);
    assert!(!overlaps(pb1, out.menu), "pb1 overlaps menu: {pb1:?} vs {:?}", out.menu);
    assert!(!overlaps(mt0, pv), "mt0 overlaps preview: {mt0:?} vs {pv:?}");
    assert!(!overlaps(mt1, pv), "mt1 overlaps preview: {mt1:?} vs {pv:?}");
    assert!(pb1.bottom() + DEFAULT_STACK_GAP <= mt1.y + 0.01, "pb1 must stay above mt1: {pb1:?} vs {mt1:?}");

    // RTL negation on Leading/Trailing keeps outward gaps outward (never overlapping target).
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
    // Leading (-8) flips to right side with +8 outward gap; Trailing (+10) flips to left side with -10 outward gap.
    assert!((rtl.accessories[0].1.x - (rtl.menu.right() + 8.0)).abs() < 0.01, "rtl leading: {:?}", rtl.accessories[0].1);
    assert!((rtl.accessories[1].1.right() - (rtl.menu.x - 10.0)).abs() < 0.01, "rtl trailing: {:?}", rtl.accessories[1].1);
    assert!(!overlaps(rtl.accessories[0].1, rtl.menu));
    assert!(!overlaps(rtl.accessories[1].1, rtl.menu));
}
