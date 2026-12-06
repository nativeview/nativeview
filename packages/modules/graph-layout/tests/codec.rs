//! Binary layout cache codec round-trip, XXH64 checksum integrity, and error-handling tests.

use nativeview_graph_layout::{
    CodecError, EdgeKind, Forest, Graph, OverviewLayout, OverviewParams, Pt, decode, encode,
    layout_digest, overview,
};
use nativeview_hash::xxh64;

#[test]
fn roundtrip_and_integrity_checks() {
    let mut g = Graph::new();
    let r0 = g.add_node(None);
    let r1 = g.add_node(None);
    for _ in 0..6 {
        let a = g.add_node(Some(r0));
        let b = g.add_node(Some(r1));
        g.add_edge(a, b, EdgeKind::DEFAULT);
    }
    let f = Forest::new(&g);
    let l = overview(&g, &f, &OverviewParams::default());

    let bytes = encode("cache-key-1", &l);
    let (key, back) = decode(&bytes).expect("valid encoded layout must decode");
    assert_eq!(key, "cache-key-1");
    assert_eq!(back, l);

    // Trailing checksum is canonical XXH64
    let (payload, tag) = bytes.split_at(bytes.len() - 8);
    assert_eq!(
        u64::from_le_bytes([
            tag[0], tag[1], tag[2], tag[3], tag[4], tag[5], tag[6], tag[7]
        ]),
        xxh64(payload, 0)
    );

    // Truncated / empty / trailing byte
    assert_eq!(decode(b""), Err(CodecError::Truncated));
    assert_eq!(
        decode(&bytes[..bytes.len() - 1]),
        Err(CodecError::ChecksumMismatch)
    );
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(decode(&longer), Err(CodecError::ChecksumMismatch));

    // Bit-flip in payload caught by XXH64 checksum
    let mut flipped = bytes.clone();
    flipped[bytes.len() - 12] ^= 1;
    assert_eq!(decode(&flipped), Err(CodecError::ChecksumMismatch));

    // Bad format with valid XXH64 checksum
    let mut wrong_fmt = b"other-format/1 k\n\0\0\0\0".to_vec();
    let tag = xxh64(&wrong_fmt, 0);
    wrong_fmt.extend_from_slice(&tag.to_le_bytes());
    assert_eq!(decode(&wrong_fmt), Err(CodecError::InvalidFormatHeader));

    // Non-finite coordinates or non-positive radius rejected even with valid checksum
    let bad_nan = OverviewLayout {
        pos: vec![Pt::new(f32::NAN, 0.0)],
        radius: vec![1.0],
    };
    assert_eq!(
        decode(&encode("k1", &bad_nan)),
        Err(CodecError::InvalidNodeGeometry { index: 0 })
    );
    let zero_r = OverviewLayout {
        pos: vec![Pt::ZERO],
        radius: vec![0.0],
    };
    assert_eq!(
        decode(&encode("k1", &zero_r)),
        Err(CodecError::InvalidNodeGeometry { index: 0 })
    );

    // Newline / CR in key sanitized so header remains single-line
    let (sanitized, _) = decode(&encode("a\nb\rc", &l)).expect("sanitized key decodes");
    assert_eq!(sanitized, "a_b_c");

    // Layout digest matches across equal layouts and handles -0.0 canonically
    let pos_zero = OverviewLayout {
        pos: vec![Pt::new(0.0, 1.0)],
        radius: vec![1.0],
    };
    let neg_zero = OverviewLayout {
        pos: vec![Pt::new(-0.0, 1.0)],
        radius: vec![1.0],
    };
    assert_eq!(layout_digest(&pos_zero), layout_digest(&neg_zero));
}
