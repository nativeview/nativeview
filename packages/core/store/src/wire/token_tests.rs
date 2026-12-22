//! Tests for `NV02` `Op::SyncTokens` (`TokenTable` + `suppress_transitions` wire replication).

use nativeview_abi::ColorRgba;

use crate::tokens::{
    SemanticColorBindings, SemanticColorSlot, TokenPaletteId, SEMANTIC_COLOR_COUNT,
};
use crate::wire::{
    Op, WireDecoder, WireEncoder, WireError, HEADER_WORDS, MAGIC, MAX_WIRE_PALETTE_ID,
    TOKEN_SUB_BINDINGS, TOKEN_SUB_NODE_SCOPES, TOKEN_SUB_PALETTES, TOKEN_SUB_SUPPRESS_TRANSITIONS,
    VERSION,
};
use crate::{ChangeSet, NodeId, NodeStore};

const SLOT_PRIMARY: SemanticColorSlot = SemanticColorSlot::role(0);
const SLOT_ACCENT: SemanticColorSlot = SemanticColorSlot::role(1);

fn make_palette(primary: ColorRgba, accent: ColorRgba) -> [ColorRgba; SEMANTIC_COLOR_COUNT] {
    let mut colors = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    colors[0] = primary;
    colors[1] = accent;
    colors
}

fn build_frame(frame: u64, ops: &[(u8, u8, u32, &[u8])]) -> Vec<u8> {
    let mut out = vec![0u8; HEADER_WORDS * 4];
    for &(opcode, table, count, body) in ops {
        assert_eq!(body.len() % 4, 0);
        let inline = if count < 0xFFFF { count } else { 0xFFFF };
        let head = (opcode as u32) | ((table as u32) << 8) | (inline << 16);
        let extra = usize::from(count >= 0xFFFF);
        let payload_words = (body.len() / 4 + extra) as u32;
        out.extend_from_slice(&head.to_le_bytes());
        out.extend_from_slice(&payload_words.to_le_bytes());
        if count >= 0xFFFF {
            out.extend_from_slice(&count.to_le_bytes());
        }
        out.extend_from_slice(body);
    }
    let total_words = (out.len() / 4) as u32;
    let header = [
        MAGIC,
        VERSION as u32,
        frame as u32,
        (frame >> 32) as u32,
        ops.len() as u32,
        total_words,
    ];
    for (i, w) in header.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}

#[test]
fn nv02_sync_tokens_mirrors_palettes_scopes_bindings_and_suppress_transitions() {
    let mut src = NodeStore::new();
    let mut dst = NodeStore::replica();
    let mut enc = WireEncoder::default();
    let mut dec = WireDecoder::default();
    let mut buf = Vec::new();
    let mut src_c = ChangeSet::default();
    let mut dst_c = ChangeSet::default();

    let root_primary = ColorRgba::rgb(37, 99, 235);
    let root_accent = ColorRgba::rgb(241, 245, 249);
    let scoped_primary = ColorRgba::rgb(6, 182, 212);
    let scoped_accent = ColorRgba::rgb(30, 41, 59);

    // Frame 1: set root palette, create scoped palette + scope anchor + bound child, suppress transitions.
    let (scope_anchor, child, scoped_pid) = {
        let mut tx = src.tx();
        let anchor = tx.create();
        let child = tx.create();
        tx.set_children(NodeId::ROOT, &[anchor]);
        tx.set_children(anchor, &[child]);
        tx.set_root_token_palette(make_palette(root_primary, root_accent));
        let pid = tx.alloc_scoped_token_palette(
            Some(TokenPaletteId::ROOT),
            Some("dark-cyan"),
            make_palette(scoped_primary, scoped_accent),
        );
        tx.bind_node_token_palette(anchor, pid);
        tx.set_semantic_colors(
            child,
            SemanticColorBindings {
                background: SLOT_PRIMARY,
                text_color: SemanticColorSlot::NONE,
                border_color: SLOT_ACCENT,
                outline_color: SemanticColorSlot::NONE,
            },
        );
        tx.suppress_transitions();
        tx.commit_into(&mut src_c);
        (anchor, child, pid)
    };

    buf.clear();
    enc.encode(&src, &src_c, &mut buf);
    {
        let mut tx = dst.tx();
        dec.apply(&mut tx, &buf).expect("apply frame 1");
        tx.commit_into(&mut dst_c);
    }

    assert!(dst_c.suppress_transitions, "suppress_transitions must replicate for that frame");
    assert_eq!(
        SLOT_PRIMARY.resolve(&dst.resolve_node_palette(NodeId::ROOT).unwrap().colors),
        Some(root_primary)
    );
    let resolved_child = dst.resolve_node_palette(child).expect("child inherits scoped palette");
    assert_eq!(resolved_child.id, scoped_pid);
    assert_eq!(resolved_child.attr_id, "dark-cyan");
    assert_eq!(SLOT_PRIMARY.resolve(&resolved_child.colors), Some(scoped_primary));
    assert_eq!(
        dst.tokens().bindings(child),
        Some(SemanticColorBindings {
            background: SLOT_PRIMARY,
            text_color: SemanticColorSlot::NONE,
            border_color: SLOT_ACCENT,
            outline_color: SemanticColorSlot::NONE,
        })
    );

    // Frame 2: steady-state commit with no token changes emits zero `Op::SyncTokens` ops (0 ops total).
    {
        let tx = src.tx();
        tx.commit_into(&mut src_c);
    }
    buf.clear();
    enc.encode(&src, &src_c, &mut buf);
    assert_eq!(
        u32::from_le_bytes(buf[16..20].try_into().unwrap()),
        0,
        "steady-state frame with unchanged tokens must emit 0 ops"
    );
    {
        let mut tx = dst.tx();
        dec.apply(&mut tx, &buf).expect("apply frame 2");
        tx.commit_into(&mut dst_c);
    }
    assert!(!dst_c.suppress_transitions, "suppress_transitions is single-frame");

    // Frame 3: update root palette in-place + clear child bindings + unbind anchor + remove scoped palette.
    let updated_root_primary = ColorRgba::rgb(16, 185, 129);
    {
        let mut tx = src.tx();
        tx.update_token_palette(
            TokenPaletteId::ROOT,
            make_palette(updated_root_primary, root_accent),
        );
        tx.set_semantic_colors(child, SemanticColorBindings::EMPTY);
        tx.unbind_node_token_palette(scope_anchor);
        tx.remove_token_palette(scoped_pid);
        tx.commit_into(&mut src_c);
    }
    buf.clear();
    enc.encode(&src, &src_c, &mut buf);
    {
        let mut tx = dst.tx();
        dec.apply(&mut tx, &buf).expect("apply frame 3");
        tx.commit_into(&mut dst_c);
    }
    assert_eq!(
        SLOT_PRIMARY.resolve(&dst.resolve_node_palette(child).unwrap().colors),
        Some(updated_root_primary),
        "child must fall back to updated root palette after scope unbind + removal"
    );
    assert_eq!(dst.tokens().bindings(child), None);
    assert!(!dst.tokens().scoped_palettes_raw()[scoped_pid.raw() as usize - 1].live);
}

#[test]
fn nv02_encode_full_keyframe_replicates_all_token_state() {
    let mut src = NodeStore::new();
    let primary = ColorRgba::rgb(239, 68, 68);
    let accent = ColorRgba::rgb(59, 130, 246);
    let scoped_primary = ColorRgba::rgb(245, 158, 11);

    let (anchor, child) = {
        let mut tx = src.tx();
        let anchor = tx.create();
        let child = tx.create();
        tx.set_children(NodeId::ROOT, &[anchor]);
        tx.set_children(anchor, &[child]);
        tx.set_root_token_palette(make_palette(primary, accent));
        let pid = tx.alloc_scoped_token_palette(
            Some(TokenPaletteId::ROOT),
            Some("editorial-dark"),
            make_palette(scoped_primary, accent),
        );
        tx.bind_node_token_palette(anchor, pid);
        tx.set_semantic_colors(
            child,
            SemanticColorBindings {
                background: SLOT_PRIMARY,
                text_color: SLOT_ACCENT,
                border_color: SemanticColorSlot::NONE,
                outline_color: SemanticColorSlot::NONE,
            },
        );
        let mut c = ChangeSet::default();
        tx.commit_into(&mut c);
        (anchor, child)
    };

    let mut enc = WireEncoder::default();
    let mut keyframe = Vec::new();
    enc.encode_full(&src, &mut keyframe);

    let mut dst = NodeStore::replica();
    let mut dec = WireDecoder::default();
    let mut dst_c = ChangeSet::default();
    {
        let mut tx = dst.tx();
        dec.apply(&mut tx, &keyframe).expect("apply keyframe");
        tx.commit_into(&mut dst_c);
    }

    assert_eq!(
        SLOT_PRIMARY.resolve(&dst.resolve_node_palette(NodeId::ROOT).unwrap().colors),
        Some(primary)
    );
    assert_eq!(
        SLOT_PRIMARY.resolve(&dst.resolve_node_palette(anchor).unwrap().colors),
        Some(scoped_primary)
    );
    assert_eq!(
        SLOT_PRIMARY.resolve(&dst.resolve_node_palette(child).unwrap().colors),
        Some(scoped_primary)
    );
    assert_eq!(dst.tokens().bindings(child).unwrap().background, SLOT_PRIMARY);
    assert_eq!(dst.tokens().bindings(child).unwrap().text_color, SLOT_ACCENT);
}

#[test]
fn nv02_sync_tokens_rejects_malformed_and_hostile_payloads() {
    let apply = |bytes: &[u8]| -> Result<u64, WireError> {
        let mut dst = NodeStore::replica();
        let mut dec = WireDecoder::default();
        let mut tx = dst.tx();
        dec.apply(&mut tx, bytes)
    };

    // 1. Unknown sub-op.
    let bad_sub = build_frame(0, &[(Op::SyncTokens as u8, 99, 0, &[])]);
    assert_eq!(apply(&bad_sub), Err(WireError::InvalidTokens));

    // 2. Palette ID exceeding MAX_WIRE_PALETTE_ID (DoS guard).
    let mut huge_pid = Vec::new();
    huge_pid.extend_from_slice(&(MAX_WIRE_PALETTE_ID + 1).to_le_bytes());
    huge_pid.extend_from_slice(&0u32.to_le_bytes()); // dead, attr_len=0
    huge_pid.extend_from_slice(&0u32.to_le_bytes());
    let huge_pid_frame = build_frame(0, &[(Op::SyncTokens as u8, TOKEN_SUB_PALETTES, 1, &huge_pid)]);
    assert_eq!(apply(&huge_pid_frame), Err(WireError::InvalidTokens));

    // 3. Truncated live palette body (missing color words).
    let mut trunc_pal = Vec::new();
    trunc_pal.extend_from_slice(&0u32.to_le_bytes());
    trunc_pal.extend_from_slice(&1u32.to_le_bytes()); // PALETTE_FLAG_LIVE
    trunc_pal.extend_from_slice(&0u32.to_le_bytes());
    let trunc_pal_frame =
        build_frame(0, &[(Op::SyncTokens as u8, TOKEN_SUB_PALETTES, 1, &trunc_pal)]);
    assert_eq!(apply(&trunc_pal_frame), Err(WireError::Truncated));

    // 4. Non-zero count on TOKEN_SUB_SUPPRESS_TRANSITIONS.
    let bad_suppress =
        build_frame(0, &[(Op::SyncTokens as u8, TOKEN_SUB_SUPPRESS_TRANSITIONS, 1, &[])]);
    assert_eq!(apply(&bad_suppress), Err(WireError::InvalidTokens));

    // 5. Invalid SemanticColorSlot raw value in TOKEN_SUB_BINDINGS targeting a live node.
    let create_root = NodeId::ROOT.raw().to_le_bytes();
    let mut bad_slot = Vec::new();
    bad_slot.extend_from_slice(&NodeId::ROOT.raw().to_le_bytes());
    bad_slot.extend_from_slice(&0xFFFFu32.to_le_bytes()); // invalid SemanticColorSlot
    bad_slot.extend_from_slice(&0u32.to_le_bytes());
    let bad_slot_frame = build_frame(
        0,
        &[
            (Op::CreateNodes as u8, 0, 1, &create_root),
            (Op::SyncTokens as u8, TOKEN_SUB_BINDINGS, 1, &bad_slot),
        ],
    );
    assert_eq!(apply(&bad_slot_frame), Err(WireError::InvalidTokens));

    // 6. Dead node ID in TOKEN_SUB_NODE_SCOPES.
    let mut dead_scope = Vec::new();
    dead_scope.extend_from_slice(&NodeId::new(42, 0).raw().to_le_bytes());
    dead_scope.extend_from_slice(&1u32.to_le_bytes());
    let dead_scope_frame =
        build_frame(0, &[(Op::SyncTokens as u8, TOKEN_SUB_NODE_SCOPES, 1, &dead_scope)]);
    assert_eq!(apply(&dead_scope_frame), Err(WireError::DeadNode(NodeId::new(42, 0).raw())));
}
