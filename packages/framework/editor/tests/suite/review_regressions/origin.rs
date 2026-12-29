use super::*;

// --- P0-1: all 3 origin-policy bypasses in `names_its_origin` ---

#[test]
fn names_its_origin_blocks_all_three_bypasses_and_accepts_valid_chains() {
    let peer = PeerId::new(2);
    let other = PeerId::new(1);
    let ns = 0u16;
    let text_id = 42u64;

    // Bypass (a): Fugue tree-order reorder — insert seq 3..4 at START (before seq 1..2), while
    // mark spans Before(seq 1)..After(seq 6).
    let reorder_unit = vec![
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 1),
                parent: Some(OpId::new(other, 1)),
                side: TextSide::Right,
                body: TextBody::Text("AB".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 3),
                parent: None,
                side: TextSide::Left,
                body: TextBody::Text("CD".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 5),
                parent: Some(OpId::new(other, 2)),
                side: TextSide::Right,
                body: TextBody::Text("EF".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 7),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 6)),
            },
        },
    ];
    assert!(
        !names_its_origin(&reorder_unit, ORIGIN_KIND),
        "Fugue out-of-order insert must not pass origin mark check"
    );

    // Bypass (b): Same-unit clearing mark `value: None`.
    let clear_mark_unit = vec![
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 1),
                parent: None,
                side: TextSide::Right,
                body: TextBody::Text("secret".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 7),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 6)),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 8),
                timestamp: HlcTimestamp::new(2, 0, peer.0),
                kind: ORIGIN_KIND,
                value: None,
                start: TextAnchor::START,
                end: TextAnchor::END,
            },
        },
    ];
    assert!(
        !names_its_origin(&clear_mark_unit, ORIGIN_KIND),
        "same-unit clearing mark must be rejected"
    );

    // Bypass (c): Same-unit `Say(false)` deactivating the origin mark.
    let say_off_unit = vec![
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 1),
                parent: None,
                side: TextSide::Right,
                body: TextBody::Text("secret".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 7),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 6)),
            },
        },
        CrdtRecord::Say(Say {
            op: OpId::new(peer, 8),
            on: false,
            about: vec![About {
                slot: Slot {
                    namespace: ns,
                    entity: text_id,
                },
                ops: vec![IdSpan::new(OpId::new(peer, 7), 1)],
                chars: Vec::new(),
            }],
            answers: Vec::new(),
        }),
    ];
    assert!(
        !names_its_origin(&say_off_unit, ORIGIN_KIND),
        "same-unit Say(false) on origin mark must be rejected"
    );

    // Valid right-appended chunked insert chain with single spanning mark must pass.
    let valid_chunked = vec![
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 1),
                parent: None,
                side: TextSide::Right,
                body: TextBody::Text("AB".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 3),
                parent: Some(OpId::new(peer, 2)),
                side: TextSide::Right,
                body: TextBody::Text("CD".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 5),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 4)),
            },
        },
    ];
    assert!(names_its_origin(&valid_chunked, ORIGIN_KIND));
}

#[test]
fn pass2_p0_1_names_its_origin_blocks_gap_anchors_fill_chain_and_u64_max() {
    let peer = PeerId::new(2);
    let ns = 0u16;
    let text_id = 77u64;

    // (a) Same-unit non-character op at gap seq (2,7) between chained inserts (2,1..=2) and
    // (2,9..=10) used as Mark.end anchor must be rejected.
    let gap_non_char_anchor = vec![
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 1),
                parent: None,
                side: TextSide::Right,
                body: TextBody::Text("AB".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Delete {
                op: OpId::new(peer, 7),
                steps: nativeview_crdt::text::DeleteSteps::Once,
                spans: vec![IdSpan::new(OpId::new(PeerId::new(1), 1), 1)],
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 9),
                parent: Some(OpId::new(peer, 2)),
                side: TextSide::Right,
                body: TextBody::Text("CD".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 11),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 7)),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 12),
                timestamp: HlcTimestamp::new(2, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 9)),
                end: TextAnchor::after(OpId::new(peer, 10)),
            },
        },
    ];
    assert!(
        !names_its_origin(&gap_non_char_anchor, ORIGIN_KIND),
        "non-character gap seq anchor must be rejected"
    );

    // (b) Earlier out-of-order character at gap seq (2,7) (not in this unit's runs) used as
    // Mark.end anchor must be rejected.
    let gap_earlier_char_anchor = vec![
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 1),
                parent: None,
                side: TextSide::Right,
                body: TextBody::Text("AB".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 9),
                parent: Some(OpId::new(peer, 2)),
                side: TextSide::Right,
                body: TextBody::Text("CD".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 11),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 7)),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 12),
                timestamp: HlcTimestamp::new(2, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 9)),
                end: TextAnchor::after(OpId::new(peer, 10)),
            },
        },
    ];
    assert!(
        !names_its_origin(&gap_earlier_char_anchor, ORIGIN_KIND),
        "out-of-chain gap seq anchor must be rejected"
    );

    // (c) Fill chain must never be extended by a subsequent Insert.
    let fill_plus_insert = vec![
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Fill {
                op: OpId::new(peer, 5),
                parts: vec![nativeview_crdt::text::TextFill {
                    span: IdSpan::new(OpId::new(peer, 1), 2),
                    text: "AB".into(),
                }],
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Insert {
                id: OpId::new(peer, 6),
                parent: Some(OpId::new(peer, 2)),
                side: TextSide::Right,
                body: TextBody::Text("CD".into()),
            },
        },
        CrdtRecord::Text {
            namespace: ns,
            text_id,
            op: TextOp::Mark {
                op: OpId::new(peer, 9),
                timestamp: HlcTimestamp::new(1, 0, peer.0),
                kind: ORIGIN_KIND,
                value: Some(CrdtValue::U32(1)),
                start: TextAnchor::before(OpId::new(peer, 1)),
                end: TextAnchor::after(OpId::new(peer, 7)),
            },
        },
    ];
    assert!(
        !names_its_origin(&fill_plus_insert, ORIGIN_KIND),
        "Insert must not extend a Fill chain"
    );

    // (d) Near-u64::MAX insert seq must return false cleanly with zero overflow panic.
    let overflow_insert = vec![CrdtRecord::Text {
        namespace: ns,
        text_id,
        op: TextOp::Insert {
            id: OpId::new(peer, u64::MAX - 1),
            parent: None,
            side: TextSide::Right,
            body: TextBody::Text("ABC".into()),
        },
    }];
    assert!(!names_its_origin(&overflow_insert, ORIGIN_KIND));
}
