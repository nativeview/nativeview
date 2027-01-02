//! The tree of a dock and its binary form.

use nativeview_codec::{ByteWriter, CodecError};

use super::*;

fn constraints(w: &mut ByteWriter) {
    for _ in 0..3 {
        w.write_f32(0.0);
    }
}

/// Id 1, the first tab, open, no constraints, and `count` panels to come.
fn group_head(w: &mut ByteWriter, count: u32) {
    w.write_u32(1);
    w.write_u32(0);
    w.write_bool(false);
    constraints(w);
    w.write_u32(count);
}

#[test]
fn split_merge_move_reorder_close_maximize_and_the_depth_cap() {
    assert_eq!(hit_test_drop_zone(10.0, 100.0, 200.0, 200.0), DockZone::Beside(Side::Left));
    assert_eq!(hit_test_drop_zone(190.0, 100.0, 200.0, 200.0), DockZone::Beside(Side::Right));
    assert_eq!(hit_test_drop_zone(100.0, 10.0, 200.0, 200.0), DockZone::Beside(Side::Top));
    assert_eq!(hit_test_drop_zone(100.0, 190.0, 200.0, 200.0), DockZone::Beside(Side::Bottom));
    assert_eq!(hit_test_drop_zone(100.0, 100.0, 200.0, 200.0), DockZone::Center);
    assert_eq!(hit_test_drop_zone(f32::NAN, 10.0, 200.0, 200.0), DockZone::Center);
    assert_eq!(hit_test_drop_zone(10.0, 10.0, 0.0, 200.0), DockZone::Center);

    let left = DockTreeState::single(vec![
        DockPanel::new("explorer".to_owned(), "Explorer").closable(false),
        DockPanel::new("explorer".to_owned(), "Duplicate Ignored"),
    ]);
    let right = DockTreeState::single(vec![
        DockPanel::new("editor".to_owned(), "Editor"),
        DockPanel::new("terminal".to_owned(), "Terminal"),
    ]);
    let mut tree = DockTreeState::split(Orientation::Horizontal, 0.3, left, right);
    assert_eq!(tree.group_count(), 2);
    assert_eq!(tree.panel_count(), 3);

    let (left_gid, _) = tree.find_panel(&"explorer".to_owned()).unwrap();
    let (right_gid, _) = tree.find_panel(&"editor".to_owned()).unwrap();
    assert_ne!(left_gid, right_gid);

    // empty first branch of split clears maximized_group consistently.
    let mut max_second = DockTreeState::single(vec![DockPanel::new("only".to_owned(), "Only")]);
    assert!(max_second.toggle_maximize(DockGroupId(1)));
    let composed = DockTreeState::split(
        Orientation::Horizontal,
        0.5,
        DockTreeState::empty(),
        max_second,
    );
    assert_eq!(composed.maximized_group(), None);

    assert!(tree
        .add_panel(right_gid, DockPanel::new("editor".to_owned(), "Dup"), DockZone::Center)
        .is_none());
    assert!(!tree.move_panel(&"explorer".to_owned(), left_gid, DockZone::Beside(Side::Bottom)));
    assert!(tree.move_panel(&"terminal".to_owned(), right_gid, DockZone::Beside(Side::Bottom)));
    assert_eq!(tree.group_count(), 3);
    let (term_gid, _) = tree.find_panel(&"terminal".to_owned()).unwrap();
    assert_ne!(term_gid, right_gid);

    assert!(tree.move_panel(&"terminal".to_owned(), left_gid, DockZone::Center));
    assert_eq!(tree.group_count(), 2);
    assert_eq!(tree.active_panel(left_gid), Some(&"terminal".to_owned()));

    assert!(tree.reorder_tab(left_gid, 1, 0));
    assert_eq!(tree.active_panel(left_gid), Some(&"terminal".to_owned()));

    assert!(!tree.close_panel(&"explorer".to_owned()));
    assert!(tree.close_panel(&"terminal".to_owned()));
    assert_eq!(tree.active_panel(left_gid), Some(&"explorer".to_owned()));

    assert!(tree.toggle_maximize(right_gid));
    assert_eq!(tree.maximized_group(), Some(right_gid));
    assert!(tree.close_panel(&"editor".to_owned()));
    assert_eq!(tree.group_count(), 1);
    assert_eq!(tree.maximized_group(), None);

    // MAX_DOCK_DEPTH enforced across add_panel, move_panel, and split.
    let mut deep = DockTreeState::single(vec![DockPanel::new("p0".to_owned(), "P0")]);
    let mut deepest_gid = DockGroupId(1);
    for i in 1..=MAX_DOCK_DEPTH {
        deepest_gid = deep
            .add_panel(
                deepest_gid,
                DockPanel::new(format!("p{i}"), format!("P{i}")),
                DockZone::Beside(Side::Right),
            )
            .expect("within MAX_DOCK_DEPTH");
    }
    assert_eq!(deep.depth(), MAX_DOCK_DEPTH);
    assert!(deep
        .add_panel(deepest_gid, DockPanel::new("overflow".to_owned(), "X"), DockZone::Beside(Side::Right))
        .is_none());
    // Center merge at MAX_DOCK_DEPTH still succeeds.
    assert_eq!(
        deep.add_panel(deepest_gid, DockPanel::new("merged".to_owned(), "M"), DockZone::Center),
        Some(deepest_gid)
    );
    // move_panel splitting at MAX_DOCK_DEPTH must reject WITHOUT losing panel.
    let count_before = deep.panel_count();
    assert!(!deep.move_panel(&"merged".to_owned(), deepest_gid, DockZone::Beside(Side::Bottom)));
    assert_eq!(deep.panel_count(), count_before);
    assert!(deep.find_panel(&"merged".to_owned()).is_some());
    // DockTreeState::split clamps child depth so encode_binary always succeeds.
    let extra = DockTreeState::single(vec![DockPanel::new("extra".to_owned(), "Extra")]);
    let clamped = DockTreeState::split(Orientation::Horizontal, 0.5, deep, extra);
    assert!(clamped.depth() <= MAX_DOCK_DEPTH);
    assert_eq!(clamped.panel_count(), count_before + 1);
    assert!(clamped.encode_binary().is_ok());
}

#[test]
fn the_binary_form_keeps_everything_and_rejects_what_is_broken() {
    let left = DockTreeState::single(vec![
        DockPanel::new("files".to_owned(), "Files").closable(false),
    ]);
    let top_right = DockTreeState::single(vec![
        DockPanel::new("main.rs".to_owned(), "main.rs"),
        DockPanel::new("lib.rs".to_owned(), "lib.rs"),
    ]);
    let bottom_right = DockTreeState::single(vec![
        DockPanel::new("output".to_owned(), "Output"),
    ]);
    let right = DockTreeState::split(Orientation::Vertical, 0.72, top_right, bottom_right);
    let mut tree = DockTreeState::split(Orientation::Horizontal, 0.25, left, right);
    let (ed_gid, _) = tree.find_panel(&"lib.rs".to_owned()).unwrap();
    assert!(tree.select_tab(ed_gid, 1));
    assert!(tree.toggle_maximize(ed_gid));
    // Everything that people and the app set: folded groups, minimums, thresholds, and the ratio to go back to.
    assert!(tree.collapse_group(DockGroupId(1)));
    assert!(tree.set_split_ratio(DockSplitId(2), 0.4));
    tree.set_group_constraints(
        DockGroupId(1),
        DockSizeConstraints::min_size(300.0, 120.0).with_collapse_threshold_px(80.0),
    );
    tree.add_panel(DockGroupId(3), panel("wide").min_width_px(210.0).min_height_px(90.0), DockZone::Center);
    assert!(tree.toggle_maximize(ed_gid));

    let bytes = tree.encode_binary().expect("encode binary");
    // raw 4-byte magic at bytes 0..4 and version at byte 4.
    assert_eq!(&bytes[0..4], b"NVDK");
    assert_eq!(bytes[4], 2);
    let decoded = DockTreeState::decode_binary(&bytes).expect("decode binary");
    assert_eq!(decoded, tree);

    // Exact CodecError variants for bad magic, bad version, trailing bytes.
    assert!(matches!(
        DockTreeState::decode_binary(b"BAD!"),
        Err(CodecError::BadMagic)
    ));
    // There is one version. What was written before it had other fields.
    for version in [0, 1, 3, 99] {
        let mut other = bytes.clone();
        other[4] = version;
        let decoded = DockTreeState::decode_binary(&other);
        assert!(matches!(decoded, Err(CodecError::BadVersion(v)) if v == u32::from(version)));
    }
    // Cut off anywhere, it is an error and never a panic.
    for end in 0..bytes.len() {
        assert!(DockTreeState::decode_binary(&bytes[..end]).is_err(), "{end} bytes");
    }
    let mut trailing = bytes.clone();
    trailing.push(0xFF);
    assert!(matches!(
        DockTreeState::decode_binary(&trailing),
        Err(CodecError::TrailingBytes { .. })
    ));

    // raw_id == 0 and raw_id == u32::MAX rejected (both group and split).
    for bad_id in [0u32, u32::MAX] {
        let mut w = ByteWriter::new();
        w.write_raw(b"NVDK");
        w.write_u8(2);
        w.write_u32(0);
        w.write_u8(1); // TAG_GROUP
        w.write_u32(bad_id);
        assert!(matches!(
            DockTreeState::decode_binary(w.as_slice()),
            Err(CodecError::BadEnum { ty: "DockGroupId", .. })
        ));

        let mut ws = ByteWriter::new();
        ws.write_raw(b"NVDK");
        ws.write_u8(2);
        ws.write_u32(0);
        ws.write_u8(2); // TAG_SPLIT
        ws.write_u32(bad_id);
        ws.write_u8(0);
        ws.write_f32(0.5);
        assert!(matches!(
            DockTreeState::decode_binary(ws.as_slice()),
            Err(CodecError::BadEnum { ty: "DockSplitId", .. })
        ));
    }

    // count == 0 rejected, and short payload claiming 4096 panels rejected pre-alloc.
    let mut zero_w = ByteWriter::new();
    zero_w.write_raw(b"NVDK");
    zero_w.write_u8(2);
    zero_w.write_u32(0);
    zero_w.write_u8(1);
    group_head(&mut zero_w, 0);
    assert!(matches!(
        DockTreeState::decode_binary(zero_w.as_slice()),
        Err(CodecError::BadEnum { ty: "DockGroupPanelCount", .. })
    ));

    let mut dos_w = ByteWriter::new();
    dos_w.write_raw(b"NVDK");
    dos_w.write_u8(2);
    dos_w.write_u32(0);
    dos_w.write_u8(1);
    group_head(&mut dos_w, 4_096);
    assert!(matches!(
        DockTreeState::decode_binary(dos_w.as_slice()),
        Err(CodecError::Truncated { .. })
    ));

    // Bad orientation rejected.
    let mut bad_o = ByteWriter::new();
    bad_o.write_raw(b"NVDK");
    bad_o.write_u8(2);
    bad_o.write_u32(0);
    bad_o.write_u8(2);
    bad_o.write_u32(1);
    bad_o.write_u8(7);
    assert!(matches!(
        DockTreeState::decode_binary(bad_o.as_slice()),
        Err(CodecError::BadEnum { ty: "Orientation", .. })
    ));

    // Depth overflow rejected on decode.
    let mut deep_w = ByteWriter::new();
    deep_w.write_raw(b"NVDK");
    deep_w.write_u8(2);
    deep_w.write_u32(0);
    for i in 1..=(MAX_DOCK_DEPTH + 2) as u32 {
        deep_w.write_u8(2);
        deep_w.write_u32(i);
        deep_w.write_u8(0);
        deep_w.write_f32(0.5);
        deep_w.write_f32(0.5);
    }
    assert!(matches!(
        DockTreeState::decode_binary(deep_w.as_slice()),
        Err(CodecError::DepthExceeded { .. })
    ));

    // Duplicate panel IDs rejected.
    let mut dup_w = ByteWriter::new();
    dup_w.write_raw(b"NVDK");
    dup_w.write_u8(2);
    dup_w.write_u32(0);
    dup_w.write_u8(1);
    group_head(&mut dup_w, 2);
    for title in ["A", "B"] {
        dup_w.write_str("dup").unwrap();
        dup_w.write_str(title).unwrap();
        dup_w.write_bool(true);
        constraints(&mut dup_w);
    }
    assert!(matches!(
        DockTreeState::decode_binary(dup_w.as_slice()),
        Err(CodecError::BadEnum { ty: "DockPanelDuplicateId", .. })
    ));
}

#[test]
fn what_people_add_or_move_can_be_seen() {
    let mut tree = two();
    assert!(tree.collapse_group(DockGroupId(1)));
    assert!(!tree.collapse_group(DockGroupId(1)));
    assert!(!tree.collapse_group(DockGroupId(9)));
    assert!(tree.move_panel(&id("c"), DockGroupId(1), DockZone::Center));
    assert!(!tree.is_group_collapsed(DockGroupId(1)));
    assert!(tree.toggle_maximize(DockGroupId(1)));
    let beside = tree.add_panel(DockGroupId(1), panel("e"), DockZone::Beside(Side::Bottom)).expect("a new group");
    assert_eq!(tree.maximized_group(), None);
    assert_eq!(tree.active_panel(beside), Some(&id("e")));
    assert!(tree.toggle_maximize(DockGroupId(1)));
    assert!(tree.add_panel(DockGroupId(1), panel("f"), DockZone::Center).is_some());
    assert_eq!(tree.maximized_group(), Some(DockGroupId(1)), "a tab in the maximized group is seen");
}

#[test]
fn constraints_are_numbers_that_make_sense() {
    let mut tree = two();
    let odd = DockSizeConstraints { min_width_px: f32::NAN, min_height_px: -4.0, collapse_threshold_px: f32::INFINITY };
    assert!(!tree.set_group_constraints(DockGroupId(1), odd), "they are none");
    assert_eq!(tree.group_constraints(DockGroupId(1)), DockSizeConstraints::NONE);
    assert!(!tree.set_group_constraints(DockGroupId(9), DockSizeConstraints::min_size(1.0, 1.0)));
}
