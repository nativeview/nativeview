// Driver of the edge spec's generated direct bindings, compiled by real `rustc -D warnings` and run.
use edge_hybrid::*;
use nativeview_abi::codec::{NvDecode, NvEncode};
use nativeview_abi::hybrid::{decode_bin_arg, encode_to_vec};
use nativeview_abi::{
    EventBatchBuf, NodeId, NvMapEntry, NvMapRef, NvStrSlice, NvValue, NvValueTag, SurfaceId,
    TimestampUs, encode_bin_value_to_vec,
};

#[derive(Default)]
struct Shadow;

impl ShadowHybrid for Shadow {
    fn shadow(
        &mut self,
        handle: i64,
        out_err: &str,
        out_ok: &[u8],
        instance: Node,
        entries: u32,
    ) -> Result<Node, String> {
        if handle < 0 {
            return Err(format!("negative handle {handle} 😀"));
        }
        let mut node = instance;
        node.name = format!("{}|{out_err}", node.name);
        node.depth += entries as u16;
        node.blobs.push(out_ok.to_vec());
        node.children.push(Some(vec![handle as i32]));
        Ok(node)
    }
    fn pick(&mut self, tone: Option<Tone>, color: Option<Rgba>) -> Option<Tone> {
        color.map(|c| c.tone).or(tone)
    }
    fn echo_value(&mut self, value: NvHybridValue) -> Result<NvHybridValue, String> {
        Ok(value)
    }
    fn tones(&mut self, tones: Vec<Tone>) -> Vec<Tone> {
        tones.into_iter().rev().collect()
    }
    fn strict(&mut self, tone: Tone) -> u32 {
        tone.as_u32() + 1
    }
    fn fail_always(&mut self, nodes: Vec<Node>) -> Result<(), String> {
        Err(format!("{} nodes", nodes.len()))
    }
    fn default(&mut self) -> u32 {
        7
    }
    fn check(&mut self, status: Pulse, maybe: Option<Pulse>) -> Result<Option<Pulse>, String> {
        Ok(maybe.map(|m| Pulse {
            level: status.level + m.level,
            ..m
        }))
    }
    fn advance(&mut self, frame: Frame) -> Frame {
        let mut next = frame;
        next.history = [frame.status.phase, Phase::Paused];
        next.flags = frame.flags.map(|f| !f);
        next.pad[39] = frame.pad[0];
        next.status.live = !frame.status.live;
        next.grid[1][32] = !frame.grid[0][0];
        next
    }
    fn toggle(&mut self, on: bool) -> Result<bool, String> {
        Ok(!on)
    }
}

edge_hybrid::export_shadow_direct!(Shadow);

fn sample_extra() -> NvHybridValue {
    let blob = [7u8, 0, 255];
    let items = [NvValue::i64(-3), NvValue::from_bytes(&blob), NvValue::null()];
    let entries = [
        NvMapEntry::new("k", NvValue::array(&items)),
        NvMapEntry::new("s", NvValue::from_str("ü")),
    ];
    let root = NvValue::map(&entries);
    NvHybridValue::from_ffi_ref(unsafe { root.as_ref() }).unwrap()
}

fn sample_node() -> Node {
    let mut digest = [0u8; 64];
    digest[63] = 0xAB;
    Node {
        name: "root".to_owned(),
        depth: u16::MAX - 10,
        small: u8::MAX,
        size: usize::MAX >> 1,
        weight: -1.25e300,
        color: Rgba {
            channels: [0.0, 0.5, 1.0, -0.0],
            tone: Tone::High,
        },
        accent: Some(Rgba {
            channels: [1.0; 4],
            tone: Tone::Low,
        }),
        children: vec![None, Some(vec![]), Some(vec![i32::MIN, i32::MAX])],
        blobs: vec![vec![], vec![1, 2, 3]],
        extra: sample_extra(),
        m: Some(u64::MAX),
        fields: vec![Tone::High, Tone::Low],
        pair: ["left".to_owned(), "ríght".to_owned()],
        digest,
    }
}

fn raw_carriers() {
    let status = NvHybridRawPulse { phase: 1, live: 1, level: 3 };
    assert_eq!(status.decode(), Ok(Pulse { phase: Phase::Active, live: true, level: 3 }));
    let zeroed = NvHybridRawPulse { phase: 0, live: 0, level: 0 };
    assert!(zeroed.decode().is_err(), "phase 0 is not a valid Phase");
    assert!(NvHybridRawPulse { phase: 99, ..status }.decode().is_err());
    assert!(NvHybridRawPulse { live: 2, ..status }.decode().is_err());

    let mut pad = [0u8; 40];
    pad[0] = 5;
    let frame = NvHybridRawFrame {
        status,
        history: [1, 1],
        flags: [1, 0, 1],
        pad,
        grid: [[1; 33]; 2],
    };
    let decoded = frame.decode().unwrap();
    assert_eq!(decoded.history, [Phase::Active, Phase::Active]);
    assert_eq!(decoded.flags, [true, false, true]);
    assert_eq!(decoded.pad[0], 5);
    assert!(NvHybridRawFrame { history: [1, 3], ..frame }.decode().is_err());
    let mut bad_grid = frame;
    bad_grid.grid[1][20] = 2;
    assert!(bad_grid.decode().is_err(), "non-0/1 bool deep in nested array is rejected");

    let defaults = NvHybridRawFrame::from(Frame::default());
    assert_eq!((defaults.pad, defaults.grid), ([0; 40], [[0; 33]; 2]));

    let mut shadow = Shadow;
    let next = shadow.advance(decoded);
    assert_eq!(next.history, [Phase::Active, Phase::Paused]);
    assert_eq!(next.flags, [false, true, false]);
    assert_eq!((next.pad[39], next.status.live), (5, false));
    assert_eq!((next.grid[0][0], next.grid[1][32]), (true, false));
    assert_eq!(shadow.default(), 7);
    assert_eq!(shadow.toggle(false), Ok(true));
}

fn canvas_view(node: &Node) {
    let node_value = NvHybridValue::encode(node).unwrap();
    let node_tree = node_value.to_tree();
    let layers_bin = encode_to_vec(&vec![Node::default(), node.clone()]).unwrap();
    let extra = sample_extra();
    let extra_tree = extra.to_tree();
    let seed_items = [NvValue::i64(3); 48];
    let entries = [
        NvMapEntry::new("node", *node_tree.root()),
        NvMapEntry::new("label", NvValue::from_str("hi")),
        NvMapEntry::new("layers", NvValue::from_bytes(&layers_bin)),
        NvMapEntry::new("extra", *extra_tree.root()),
        NvMapEntry::new("seed", NvValue::array(&seed_items)),
        NvMapEntry::new("unknown", NvValue::bool(true)),
    ];
    let props = CanvasProps::decode_props(unsafe { NvMapRef::from_slice(&entries) }).unwrap();
    assert_eq!(&props.node, node);
    assert_eq!(props.label.as_deref(), Some("hi"));
    assert_eq!(props.layers, vec![Node::default(), node.clone()]);
    assert_eq!(props.extra, extra);
    assert_eq!(props.extra.as_view().tag(), NvValueTag::Map);
    assert_eq!(props.seed, [3; 48]);
    assert_eq!(
        props.extra.as_bytes(),
        encode_bin_value_to_vec(extra_tree.as_value_ref()).unwrap()
    );

    let defaults = CanvasProps::default();
    assert_eq!(defaults.extra.as_bytes(), &[NvValueTag::Null as u8]);
    assert_eq!((defaults.label, defaults.seed), (None, [0; 48]));

    let wrong = [NvMapEntry::new("node", NvValue::i64(1))];
    assert!(CanvasProps::decode_props(unsafe { NvMapRef::from_slice(&wrong) }).is_err());
    let bad_key = [0xFFu8];
    let corrupt = [NvMapEntry {
        key: NvStrSlice { ptr: bad_key.as_ptr(), len: 1 },
        value: NvValue::null(),
    }];
    assert!(CanvasProps::decode_props(unsafe { NvMapRef::from_slice(&corrupt) }).is_err());
}

fn direct_events(node: &Node) {
    let mut batch = EventBatchBuf::new();
    let values = vec![Some("a".to_owned()), None];
    let (surf, nid, ts) = (SurfaceId::new(1, 1), NodeId::new(2, 1), TimestampUs(3));
    emit_canvas_on_change(
        surf,
        nid,
        ts,
        44,
        node.clone(),
        values.clone(),
        sample_extra(),
        None,
        Tone::High,
        &mut batch,
    )
    .unwrap();
    CanvasOnPingEvent {}
        .push_to(SurfaceId::NULL, NodeId::NULL, TimestampUs(0), &mut batch)
        .unwrap();
    emit_canvas_on_blob(SurfaceId::NULL, NodeId::NULL, TimestampUs(0), [1; 33], 12, &mut batch)
        .unwrap();
    assert_eq!(CanvasOnBlobEvent::default().digest, [0; 33]);
    if let Ok(too_big) = usize::try_from(u64::MAX) {
        let result = emit_canvas_on_blob(
            SurfaceId::NULL,
            NodeId::NULL,
            TimestampUs(0),
            [0; 33],
            too_big,
            &mut batch,
        );
        assert_eq!(result, Err(nativeview_abi::DecodeError::OutOfRange("usize")));
    }
    emit_blank_on_tap(SurfaceId::NULL, NodeId::NULL, TimestampUs(0), 1.5, &mut batch).unwrap();

    let validated = batch.as_validated();
    assert_eq!(validated.len(), 4);

    let e0 = validated.get(0).unwrap();
    assert!(e0.is_custom());
    assert_eq!((e0.surface(), e0.node(), e0.timestamp()), (surf, nid, ts));
    assert_eq!(e0.custom_name(), "on_change");
    let c0 = decode_bin_arg::<CanvasOnChangeEvent>(e0.custom_data()).unwrap();
    assert_eq!(c0.surface_id, 44);
    assert_eq!(&c0.sink, node);
    assert_eq!(c0.values, values);
    assert_eq!(c0.extra, sample_extra());
    assert_eq!(c0.maybe, None);
    assert_eq!(c0.tone, Tone::High);

    let e1 = validated.get(1).unwrap();
    assert_eq!(e1.custom_name(), "on_ping");
    assert_eq!(decode_bin_arg::<CanvasOnPingEvent>(e1.custom_data()), Ok(CanvasOnPingEvent {}));

    let e2 = validated.get(2).unwrap();
    assert_eq!(e2.custom_name(), "on_blob");
    let c2 = decode_bin_arg::<CanvasOnBlobEvent>(e2.custom_data()).unwrap();
    assert_eq!((c2.digest, c2.size), ([1; 33], 12));

    let e3 = validated.get(3).unwrap();
    assert_eq!(e3.custom_name(), "on_tap");
    let c3 = decode_bin_arg::<BlankOnTapEvent>(e3.custom_data()).unwrap();
    assert_eq!(c3.x, 1.5);
}

fn main() {
    let node = sample_node();
    let node_bin = encode_to_vec(&node).unwrap();
    assert_eq!(decode_bin_arg::<Node>(&node_bin), Ok(node.clone()));
    let mut w = nativeview_abi::codec::ByteWriter::new();
    node.encode(&mut w).unwrap();
    let mut r = nativeview_abi::codec::ByteReader::new(w.as_slice());
    assert_eq!(Node::decode(&mut r).unwrap(), node);

    raw_carriers();
    canvas_view(&node);
    direct_events(&node);
    println!("edge hybrid e2e ok");
}
