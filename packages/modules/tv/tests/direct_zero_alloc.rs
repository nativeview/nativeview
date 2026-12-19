//! Zero-allocation steady-state verification for `nativeview-tv` Direct-FFI wire dispatch.

use nativeview_codec::{ByteReader, NvDecode, NvEncode, SliceWriter};
use nativeview_test_support::count_allocs;
use nativeview_tv::direct::DirectTvEngine;
use nativeview_tv::spec::wire::dispatch_tv_wire;
use nativeview_tv::spec::{
    FocusDirection, FocusOutcome, RemoteAction, RemoteInput, ScrollAdjustment, ScrollRegion,
    SpatialFocusNode, SpatialRect, TvOverscanInsets, WebTvPlatform,
    NV_MOD_TV_METHOD_COMPUTE_SCROLL_INTO_VIEW, NV_MOD_TV_METHOD_DETECT_WEB_TV_PLATFORM,
    NV_MOD_TV_METHOD_FOCUSED, NV_MOD_TV_METHOD_HANDLE_INPUT, NV_MOD_TV_METHOD_MOVE_FOCUS,
    NV_MOD_TV_METHOD_OVERSCAN_FOR_VIEWPORT, NV_MOD_TV_METHOD_OVERSCAN_SAFE_RECT,
    NV_MOD_TV_METHOD_REGISTER_NODES, NV_MOD_TV_METHOD_SET_FOCUS,
};

nativeview_test_support::install_counting_allocator!();

fn node(id: u32, x: f32, y: f32, group_id: u32) -> SpatialFocusNode {
    SpatialFocusNode {
        id,
        rect: SpatialRect {
            x,
            y,
            width: 200.0,
            height: 120.0,
        },
        group_id,
        disabled: false,
        traps_focus: false,
        next_up: 0,
        next_down: 0,
        next_left: 0,
        next_right: 0,
    }
}

#[test]
fn tv_steady_state_wire_dispatch_is_zero_alloc() {
    let mut engine = DirectTvEngine::new();
    let mut req_buf = [0u8; 512];

    let (_, probe_allocs) = count_allocs(|| {
        let v = vec![1u8; 64];
        std::hint::black_box(&v);
    });
    assert!(probe_allocs > 0, "CountingAlloc positive control must observe allocations");

    // Warm up arena + group memory with two nodes across two groups.
    let reg_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        vec![node(1, 0.0, 0.0, 10), node(2, 240.0, 0.0, 20)]
            .encode(&mut w)
            .unwrap();
        w.written().len()
    };
    dispatch_tv_wire(&mut engine, NV_MOD_TV_METHOD_REGISTER_NODES, &req_buf[..reg_len], |_| {})
        .unwrap();

    // Warm up group memory for both groups 10 and 20.
    for id in [1u32, 2u32, 1u32] {
        let len = {
            let mut w = SliceWriter::new(&mut req_buf);
            id.encode(&mut w).unwrap();
            w.written().len()
        };
        dispatch_tv_wire(&mut engine, NV_MOD_TV_METHOD_SET_FOCUS, &req_buf[..len], |_| {}).unwrap();
    }

    // 1. move_focus (Right -> 2, Left -> 1): zero allocations
    let move_r_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        FocusDirection::Right.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut moved_to = None;
    let (_, allocs_move) = count_allocs(|| {
        dispatch_tv_wire(&mut engine, NV_MOD_TV_METHOD_MOVE_FOCUS, &req_buf[..move_r_len], |reply| {
            let mut r = ByteReader::new(reply);
            moved_to = Option::<u32>::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(allocs_move, 0);
    assert_eq!(moved_to, Some(2));

    // 2. handle_input returning EXT-5 FocusOutcome::Moved / Throttled / Action: zero allocations
    let input_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        RemoteInput {
            action: RemoteAction::MoveLeft,
            timestamp_us: 1_000_000,
            repeat: false,
        }
        .encode(&mut w)
        .unwrap();
        w.written().len()
    };
    let mut outcome = FocusOutcome::Blocked;
    let (_, allocs_input) = count_allocs(|| {
        dispatch_tv_wire(&mut engine, NV_MOD_TV_METHOD_HANDLE_INPUT, &req_buf[..input_len], |reply| {
            let mut r = ByteReader::new(reply);
            outcome = FocusOutcome::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(allocs_input, 0);
    assert_eq!(outcome, FocusOutcome::Moved(1));

    // 3. focused(): zero allocations
    let mut cur = None;
    let (_, allocs_focused) = count_allocs(|| {
        dispatch_tv_wire(&mut engine, NV_MOD_TV_METHOD_FOCUSED, &[], |reply| {
            let mut r = ByteReader::new(reply);
            cur = Option::<u32>::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(allocs_focused, 0);
    assert_eq!(cur, Some(1));

    // 4. compute_scroll_into_view: zero allocations
    let scroll_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        2u32.encode(&mut w).unwrap();
        ScrollRegion {
            viewport_origin_x: 0.0,
            viewport_origin_y: 0.0,
            viewport_width: 300.0,
            viewport_height: 300.0,
            content_width: 1000.0,
            content_height: 300.0,
            margin_px: 20.0,
        }
        .encode(&mut w)
        .unwrap();
        w.written().len()
    };
    let mut adj = None;
    let (_, allocs_scroll) = count_allocs(|| {
        dispatch_tv_wire(
            &mut engine,
            NV_MOD_TV_METHOD_COMPUTE_SCROLL_INTO_VIEW,
            &req_buf[..scroll_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                adj = Option::<ScrollAdjustment>::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_scroll, 0);
    assert!(adj.is_some_and(|a| a.changed && a.target_offset_x > 0.0));

    // 5. overscan_for_viewport & overscan_safe_rect: zero allocations
    let ov_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        960.0f32.encode(&mut w).unwrap();
        540.0f32.encode(&mut w).unwrap();
        0.05f32.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut insets = TvOverscanInsets::default();
    let (_, allocs_ov) = count_allocs(|| {
        dispatch_tv_wire(&mut engine, NV_MOD_TV_METHOD_OVERSCAN_FOR_VIEWPORT, &req_buf[..ov_len], |reply| {
            let mut r = ByteReader::new(reply);
            insets = TvOverscanInsets::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(allocs_ov, 0);
    assert_eq!((insets.left, insets.top), (48.0, 27.0));

    let safe_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        insets.encode(&mut w).unwrap();
        960.0f32.encode(&mut w).unwrap();
        540.0f32.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut safe_rect = SpatialRect::default();
    let (_, allocs_safe) = count_allocs(|| {
        dispatch_tv_wire(&mut engine, NV_MOD_TV_METHOD_OVERSCAN_SAFE_RECT, &req_buf[..safe_len], |reply| {
            let mut r = ByteReader::new(reply);
            safe_rect = SpatialRect::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(allocs_safe, 0);
    assert_eq!((safe_rect.width, safe_rect.height), (864.0, 486.0));

    // 6. detect_web_tv_platform (raw UTF-8): zero allocations
    let mut plat = WebTvPlatform::Standard;
    let (_, allocs_plat) = count_allocs(|| {
        dispatch_tv_wire(
            &mut engine,
            NV_MOD_TV_METHOD_DETECT_WEB_TV_PLATFORM,
            b"Mozilla/5.0 (SMART-TV; Linux; Tizen 7.0)",
            |reply| {
                let mut r = ByteReader::new(reply);
                plat = WebTvPlatform::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_plat, 0);
    assert_eq!(plat, WebTvPlatform::Tizen);

    // 7. Malformed wire rejection
    assert!(
        dispatch_tv_wire(&mut engine, NV_MOD_TV_METHOD_HANDLE_INPUT, &[1, 2, 3], |_| unreachable!())
            .is_err()
    );
    assert!(dispatch_tv_wire(&mut engine, 9999, &[], |_| unreachable!()).is_err());
}
