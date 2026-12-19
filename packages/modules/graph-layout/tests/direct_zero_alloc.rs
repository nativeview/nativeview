//! Zero-allocation steady-state wire dispatch & full round-trip verification for
//! `nativeview-graph-layout`.

use nativeview_codec::{ByteReader, ByteWriter, NvDecode, NvEncode, SliceWriter};
use nativeview_graph_layout::direct::DirectGraphLayoutEngine;
use nativeview_graph_layout::spec::wire::dispatch_graph_layout_wire;
use nativeview_graph_layout::spec::{
    DecodedOverview, EdgeBundle, FocusLayout, FocusParams, GraphHandle, GraphInput, GraphStats,
    NV_MOD_GRAPH_LAYOUT_METHOD_COMPUTE_BUNDLES, NV_MOD_GRAPH_LAYOUT_METHOD_COMPUTE_FOCUS,
    NV_MOD_GRAPH_LAYOUT_METHOD_COMPUTE_OVERVIEW, NV_MOD_GRAPH_LAYOUT_METHOD_CREATE_GRAPH,
    NV_MOD_GRAPH_LAYOUT_METHOD_DECODE_LAYOUT, NV_MOD_GRAPH_LAYOUT_METHOD_DEFAULT_FOCUS_PARAMS,
    NV_MOD_GRAPH_LAYOUT_METHOD_DEFAULT_OVERVIEW_PARAMS, NV_MOD_GRAPH_LAYOUT_METHOD_DESTROY_GRAPH,
    NV_MOD_GRAPH_LAYOUT_METHOD_ENCODE_LAYOUT, NV_MOD_GRAPH_LAYOUT_METHOD_GRAPH_STATS,
    NV_MOD_GRAPH_LAYOUT_METHOD_LAYOUT_DIGEST, NV_MOD_GRAPH_LAYOUT_METHOD_LIVE_GRAPH_COUNT,
    NV_MOD_GRAPH_LAYOUT_METHOD_NEIGHBOURHOOD, NV_MOD_GRAPH_LAYOUT_METHOD_SHORTEST_PATH,
    Neighbourhood, OverviewLayout, OverviewParams, PathStep,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn encode_req(f: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
    let mut w = ByteWriter::new();
    f(&mut w);
    w.into_bytes()
}

#[test]
fn graph_layout_wire_dispatch_zero_alloc_steady_state_and_full_roundtrip() {
    let mut engine = DirectGraphLayoutEngine::new();

    // Positive control: prove CountingAlloc observes real allocations.
    let (_, probe_allocs) = count_allocs(|| {
        let v = vec![1u8; 64];
        std::hint::black_box(&v);
    });
    assert!(probe_allocs > 0, "CountingAlloc positive control must observe allocations");

    // 1. Create a 2-cluster hierarchical graph:
    //    0: root cluster A, 1: root cluster B
    //    2, 3: leaves in A; 4: leaf in B
    //    edges: 2->3 (kind 1), 3->4 (kind 2), 2->4 (kind 1)
    let input = GraphInput {
        parents: vec![u32::MAX, u32::MAX, 0, 0, 1],
        orders: vec![0, 1, 10, 20, 0],
        edge_from: vec![2, 3, 2],
        edge_to: vec![3, 4, 4],
        edge_kind: vec![1, 2, 1],
    };
    let create_req = encode_req(|w| input.encode(w).unwrap());
    let mut handle = GraphHandle(0);
    dispatch_graph_layout_wire(&mut engine, NV_MOD_GRAPH_LAYOUT_METHOD_CREATE_GRAPH, &create_req, |reply| {
        let mut r = ByteReader::new(reply);
        handle = GraphHandle::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    assert_ne!(handle.raw(), 0);

    // 2. Steady-state zero-alloc POD wire dispatches x64 (graph_stats, live_graph_count,
    //    default_overview_params, default_focus_params).
    let mut handle_buf = [0u8; 16];
    let handle_len = {
        let mut w = SliceWriter::new(&mut handle_buf);
        handle.encode(&mut w).unwrap();
        w.written().len()
    };

    let mut stats = GraphStats {
        node_count: 0,
        edge_count: 0,
        root_count: 0,
    };
    let (_, stats_allocs) = count_allocs(|| {
        for _ in 0..64 {
            dispatch_graph_layout_wire(
                &mut engine,
                NV_MOD_GRAPH_LAYOUT_METHOD_GRAPH_STATS,
                &handle_buf[..handle_len],
                |reply| {
                    let mut r = ByteReader::new(reply);
                    stats = GraphStats::decode(&mut r).unwrap();
                    r.finish().unwrap();
                },
            )
            .unwrap();
        }
    });
    assert_eq!(stats_allocs, 0, "graph_stats steady-state wire dispatch must allocate 0 bytes");
    assert_eq!((stats.node_count, stats.edge_count, stats.root_count), (5, 3, 2));

    let mut live_count = 0u32;
    let (_, live_allocs) = count_allocs(|| {
        for _ in 0..64 {
            dispatch_graph_layout_wire(
                &mut engine,
                NV_MOD_GRAPH_LAYOUT_METHOD_LIVE_GRAPH_COUNT,
                &[],
                |reply| {
                    let mut r = ByteReader::new(reply);
                    live_count = u32::decode(&mut r).unwrap();
                    r.finish().unwrap();
                },
            )
            .unwrap();
        }
    });
    assert_eq!(live_allocs, 0, "live_graph_count wire dispatch must allocate 0 bytes");
    assert_eq!(live_count, 1);

    let mut ov_params: Option<OverviewParams> = None;
    let (_, ovp_allocs) = count_allocs(|| {
        dispatch_graph_layout_wire(
            &mut engine,
            NV_MOD_GRAPH_LAYOUT_METHOD_DEFAULT_OVERVIEW_PARAMS,
            &[],
            |reply| {
                let mut r = ByteReader::new(reply);
                ov_params = Some(OverviewParams::decode(&mut r).unwrap());
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(ovp_allocs, 0, "default_overview_params wire dispatch must allocate 0 bytes");
    let ov_params = ov_params.unwrap();

    let mut foc_params: Option<FocusParams> = None;
    let (_, focp_allocs) = count_allocs(|| {
        dispatch_graph_layout_wire(
            &mut engine,
            NV_MOD_GRAPH_LAYOUT_METHOD_DEFAULT_FOCUS_PARAMS,
            &[],
            |reply| {
                let mut r = ByteReader::new(reply);
                foc_params = Some(FocusParams::decode(&mut r).unwrap());
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(focp_allocs, 0, "default_focus_params wire dispatch must allocate 0 bytes");
    let foc_params = foc_params.unwrap();

    // 3. compute_overview + encode_layout + decode_layout + layout_digest
    let ov_req = encode_req(|w| {
        handle.encode(w).unwrap();
        ov_params.encode(w).unwrap();
    });
    let mut layout = OverviewLayout {
        pos: Vec::new(),
        radius: Vec::new(),
    };
    dispatch_graph_layout_wire(
        &mut engine,
        NV_MOD_GRAPH_LAYOUT_METHOD_COMPUTE_OVERVIEW,
        &ov_req,
        |reply| {
            let mut r = ByteReader::new(reply);
            layout = OverviewLayout::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    assert_eq!(layout.pos.len(), 5);
    assert!(layout.radius[0] > layout.radius[2]);

    let enc_req = encode_req(|w| {
        "demo".encode(w).unwrap();
        layout.encode(w).unwrap();
    });
    let mut encoded = Vec::new();
    dispatch_graph_layout_wire(
        &mut engine,
        NV_MOD_GRAPH_LAYOUT_METHOD_ENCODE_LAYOUT,
        &enc_req,
        |reply| {
            encoded = reply.to_vec();
        },
    )
    .unwrap();
    assert!(!encoded.is_empty());

    let mut decoded: Option<DecodedOverview> = None;
    dispatch_graph_layout_wire(
        &mut engine,
        NV_MOD_GRAPH_LAYOUT_METHOD_DECODE_LAYOUT,
        &encoded,
        |reply| {
            let mut r = ByteReader::new(reply);
            decoded = Some(DecodedOverview::decode(&mut r).unwrap());
            r.finish().unwrap();
        },
    )
    .unwrap();
    let decoded = decoded.unwrap();
    assert_eq!(decoded.key, "demo");
    assert_eq!(decoded.layout, layout);

    // Corrupted cache rejected with Codec error.
    let mut corrupt = encoded.clone();
    corrupt[0] ^= 0xFF;
    assert!(
        dispatch_graph_layout_wire(
            &mut engine,
            NV_MOD_GRAPH_LAYOUT_METHOD_DECODE_LAYOUT,
            &corrupt,
            |_| unreachable!(),
        )
        .is_err()
    );

    let dig_req = encode_req(|w| layout.encode(w).unwrap());
    let mut digest = 0u64;
    dispatch_graph_layout_wire(
        &mut engine,
        NV_MOD_GRAPH_LAYOUT_METHOD_LAYOUT_DIGEST,
        &dig_req,
        |reply| {
            let mut r = ByteReader::new(reply);
            digest = u64::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    assert_ne!(digest, 0);

    // 4. compute_focus + neighbourhood + shortest_path with EXT-6 allowed_edge_kinds filter
    let foc_req = encode_req(|w| {
        handle.encode(w).unwrap();
        2u32.encode(w).unwrap();
        foc_params.encode(w).unwrap();
        vec![1u32].encode(w).unwrap();
    });
    let mut foc: Option<FocusLayout> = None;
    dispatch_graph_layout_wire(
        &mut engine,
        NV_MOD_GRAPH_LAYOUT_METHOD_COMPUTE_FOCUS,
        &foc_req,
        |reply| {
            let mut r = ByteReader::new(reply);
            foc = Some(FocusLayout::decode(&mut r).unwrap());
            r.finish().unwrap();
        },
    )
    .unwrap();
    let foc = foc.unwrap();
    assert_eq!(foc.focus, 2);
    assert!(foc.edges.iter().all(|e| e.kind == 1));
    assert_eq!(foc.edges.len(), 2);

    let nb_req = encode_req(|w| {
        handle.encode(w).unwrap();
        2u32.encode(w).unwrap();
        1u32.encode(w).unwrap();
        10u32.encode(w).unwrap();
        vec![2u32].encode(w).unwrap();
    });
    let mut nb: Option<Neighbourhood> = None;
    dispatch_graph_layout_wire(
        &mut engine,
        NV_MOD_GRAPH_LAYOUT_METHOD_NEIGHBOURHOOD,
        &nb_req,
        |reply| {
            let mut r = ByteReader::new(reply);
            nb = Some(Neighbourhood::decode(&mut r).unwrap());
            r.finish().unwrap();
        },
    )
    .unwrap();
    // Node 2 has no incident kind-2 edges, so only node 2 itself is visited.
    assert_eq!(nb.unwrap().nodes, vec![2]);

    let sp_req = encode_req(|w| {
        handle.encode(w).unwrap();
        2u32.encode(w).unwrap();
        4u32.encode(w).unwrap();
        true.encode(w).unwrap();
        Vec::<u32>::new().encode(w).unwrap();
    });
    let mut path: Option<Vec<PathStep>> = None;
    dispatch_graph_layout_wire(
        &mut engine,
        NV_MOD_GRAPH_LAYOUT_METHOD_SHORTEST_PATH,
        &sp_req,
        |reply| {
            let mut r = ByteReader::new(reply);
            path = Option::<Vec<PathStep>>::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    let path = path.expect("direct edge 2->4");
    assert_eq!(path.len(), 2);
    assert_eq!(path[0].node, 2);
    assert_eq!(path[0].edge, None);
    assert_eq!(path[1].node, 4);
    assert_eq!(path[1].edge, Some(2));

    // 5. compute_bundles (2 inter-cluster edges from 0->1: kind 1 and kind 2)
    let mut bundles: Vec<EdgeBundle> = Vec::new();
    dispatch_graph_layout_wire(
        &mut engine,
        NV_MOD_GRAPH_LAYOUT_METHOD_COMPUTE_BUNDLES,
        &handle_buf[..handle_len],
        |reply| {
            let mut r = ByteReader::new(reply);
            bundles = Vec::<EdgeBundle>::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    assert_eq!(bundles.len(), 2);
    assert_eq!(bundles[0].from_cluster, 0);
    assert_eq!(bundles[0].to_cluster, 1);

    // 6. Destroy handle + double-close / use-after-close / handle-0 rejection
    dispatch_graph_layout_wire(
        &mut engine,
        NV_MOD_GRAPH_LAYOUT_METHOD_DESTROY_GRAPH,
        &handle_buf[..handle_len],
        |_| {},
    )
    .unwrap();
    assert!(
        dispatch_graph_layout_wire(
            &mut engine,
            NV_MOD_GRAPH_LAYOUT_METHOD_DESTROY_GRAPH,
            &handle_buf[..handle_len],
            |_| unreachable!(),
        )
        .is_err()
    );
    assert!(
        dispatch_graph_layout_wire(
            &mut engine,
            NV_MOD_GRAPH_LAYOUT_METHOD_GRAPH_STATS,
            &handle_buf[..handle_len],
            |_| unreachable!(),
        )
        .is_err()
    );
    let zero_buf = [0u8; 8];
    assert!(
        dispatch_graph_layout_wire(
            &mut engine,
            NV_MOD_GRAPH_LAYOUT_METHOD_GRAPH_STATS,
            &zero_buf,
            |_| unreachable!(),
        )
        .is_err()
    );
    assert!(
        dispatch_graph_layout_wire(&mut engine, 9999, &[], |_| unreachable!()).is_err()
    );
}
