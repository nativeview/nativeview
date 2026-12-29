use crate::*;

#[test]
fn leb128_varint_u32_and_u64_roundtrip_and_reject_overflow_or_truncation() {
    let u32_cases = [
        0u32,
        1,
        127,
        128,
        255,
        16_383,
        16_384,
        1 << 21,
        1 << 28,
        u32::MAX,
    ];
    let mut w = ByteWriter::new();
    for &v in &u32_cases {
        w.write_var_u32(v);
    }
    let u64_cases = [
        0u64,
        1,
        127,
        128,
        16_384,
        u32::MAX as u64,
        (u32::MAX as u64) + 1,
        1u64 << 63,
        u64::MAX,
    ];
    for &v in &u64_cases {
        w.write_var_u64(v);
    }

    let mut r = ByteReader::new(w.as_slice());
    for &expected in &u32_cases {
        assert_eq!(r.read_var_u32().unwrap(), expected);
    }
    for &expected in &u64_cases {
        assert_eq!(r.read_var_u64().unwrap(), expected);
    }
    r.finish().unwrap();

    // ByteSink parity
    let mut sink_buf = [0u8; 16];
    let mut sw = SliceWriter::new(&mut sink_buf);
    sw.put_var_u32(300).unwrap();
    sw.put_var_u64(u64::MAX).unwrap();
    let written = sw.written();
    let mut sr = ByteReader::new(written);
    assert_eq!(sr.read_var_u32().unwrap(), 300);
    assert_eq!(sr.read_var_u64().unwrap(), u64::MAX);
    sr.finish().unwrap();

    // Truncated continuation byte
    let mut trunc = ByteReader::new(&[0x80]);
    assert!(matches!(
        trunc.read_var_u32(),
        Err(CodecError::Truncated { .. })
    ));

    // Overflowing u32 (5th byte >= 0x10)
    let mut ov32 = ByteReader::new(&[0x80, 0x80, 0x80, 0x80, 0x10]);
    assert!(matches!(
        ov32.read_var_u32(),
        Err(CodecError::LenOverflow { .. })
    ));

    // Overflowing u64 (10th byte >= 0x02)
    let mut ov64 = ByteReader::new(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02]);
    assert!(matches!(
        ov64.read_var_u64(),
        Err(CodecError::LenOverflow { .. })
    ));
}

#[test]
fn crc32_ieee_matches_standard_vectors_and_bitwise_oracle() {
    fn bitwise_crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    assert_eq!(crc32_ieee(b""), 0x0000_0000);
    assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
    let all_bytes: Vec<u8> = (0..=255u8).collect();
    assert_eq!(crc32_ieee(&all_bytes), 0x2905_8C73);
    for len in 0..=all_bytes.len() {
        assert_eq!(crc32_ieee(&all_bytes[..len]), bitwise_crc32(&all_bytes[..len]));
    }
}

#[test]
fn crc32_ieee_update_matches_one_shot_across_empty_single_multi_and_large_chunks() {
    // Empty inputs and identity under empty continuation slices.
    assert_eq!(crc32_ieee_update(0, b""), crc32_ieee(b""));
    let seed = crc32_ieee(b"123456789");
    assert_eq!(crc32_ieee_update(seed, b""), seed);

    // Byte-by-byte streaming over standard vector.
    let byte_by_byte = b"123456789"
        .iter()
        .fold(0u32, |acc, &b| crc32_ieee_update(acc, &[b]));
    assert_eq!(byte_by_byte, 0xCBF4_3926);

    // Every single-byte value individually.
    for b in 0..=255u8 {
        assert_eq!(crc32_ieee_update(0, &[b]), crc32_ieee(&[b]));
    }

    // All 2-way splits of the 256-byte alphabet.
    let all_bytes: Vec<u8> = (0..=255u8).collect();
    let expected_all = crc32_ieee(&all_bytes);
    for split in 0..=all_bytes.len() {
        let partial = crc32_ieee_update(0, &all_bytes[..split]);
        let combined = crc32_ieee_update(partial, &all_bytes[split..]);
        assert_eq!(combined, expected_all, "split at {split}");
    }

    // Large payload (131_077 bytes, prime-sized non-power-of-two) split across irregular chunks.
    let large: Vec<u8> = (0..131_077usize)
        .map(|i| ((i.wrapping_mul(31) ^ (i >> 7)) & 0xFF) as u8)
        .collect();
    let expected_large = crc32_ieee(&large);
    let mut streaming = 0u32;
    let mut pos = 0usize;
    let chunk_sizes = [0, 1, 2, 3, 7, 13, 64, 255, 1024, 4093, 16_384];
    let mut step = 0usize;
    while pos < large.len() {
        let take = chunk_sizes[step % chunk_sizes.len()].min(large.len() - pos);
        streaming = crc32_ieee_update(streaming, &large[pos..pos + take]);
        pos += take;
        step += 1;
    }
    assert_eq!(streaming, expected_large);

    // PNG chunk CRC helper matches concatenated type + payload for empty and large payloads,
    // and encode_png -> decode_png round-trips while rejecting corrupted chunk CRCs.
    for payload in [&[][..], b"x", &all_bytes, &large[..8192]] {
        let mut concat = Vec::with_capacity(4 + payload.len());
        concat.extend_from_slice(b"IDAT");
        concat.extend_from_slice(payload);
        assert_eq!(
            raster::crc32_png_chunk(b"IDAT", payload),
            crc32_ieee(&concat)
        );
    }

    let frame = raster::RgbaFrame {
        width: 4,
        height: 3,
        rgba: (0..48u8).collect(),
    };
    let mut encoded = raster::encode_png(&frame).expect("encode_png");
    let decoded = raster::decode_png(&encoded, raster::ImageDecodeLimits::default())
        .expect("decode_png");
    assert_eq!(decoded, frame);

    let last = encoded.len() - 1;
    encoded[last] ^= 0x01;
    assert!(
        raster::decode_png(&encoded, raster::ImageDecodeLimits::default()).is_err(),
        "corrupted PNG chunk CRC must be rejected"
    );
}
