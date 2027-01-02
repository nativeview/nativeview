//! Global-allocator verification proving `0` steady-state heap allocations for reused
//! `ByteWriter` + `ByteReader` + `#[derive(NvCodec)]` encode/decode round-trips, thread-local
//! allocator isolation under background allocation noise, and bounded zero-byte DoS budgets.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_codec::{
    call_sync_decode, decode_opt_raw_str, encode_f32_stack, encode_opt_raw_str,
    encode_opt_raw_str_into, for_each_padded_le_word, read_flat_op_str_bytes,
    read_flat_op_str_words_into, try_with_stack_writer, validate_flat_op_str_words,
    with_stack_writer, write_flat_op_str_bytes, write_flat_op_str_words, ByteReader,
    ByteTransport, ByteWriter, CodecError, NvCodec, NvDecode, NvEncode, TransportError,
    DEFAULT_MAX_ITEMS,
};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvCodec)]
enum Kind {
    Ping = 1,
    Pong = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, NvCodec)]
struct Header {
    kind: Kind,
    seq: u64,
    active: bool,
    scale: f32,
}

#[test]
fn steady_state_reused_codec_allocates_zero_bytes_under_background_alloc_noise() {
    // Spawn a noisy background thread that continuously allocates heap memory to prove our
    // thread-local CountingAlloc never races with parallel test threads.
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let bg = std::thread::spawn(move || {
        let mut total = 0usize;
        while !stop_bg.load(Ordering::Relaxed) {
            let v: Vec<u8> = Vec::with_capacity(64);
            total = total.wrapping_add(v.capacity());
            std::hint::black_box(v);
        }
        total
    });

    let mut writer = ByteWriter::with_capacity(256);
    let hdr = Header {
        kind: Kind::Pong,
        seq: 42,
        active: true,
        scale: 2.0,
    };

    // Warm buffer once.
    writer.clear();
    hdr.encode(&mut writer).unwrap();
    writer.write_str("nv-steady-state").unwrap();

    let (decoded, allocs) = count_allocs(|| {
        let mut last = hdr;
        for i in 0..128u64 {
            writer.clear();
            let cur = Header { seq: i, ..hdr };
            cur.encode(&mut writer).unwrap();
            writer.write_str("nv-steady-state").unwrap();

            let mut r = ByteReader::new(writer.as_slice());
            last = Header::decode(&mut r).unwrap();
            let label = r.read_str(64).unwrap();
            assert_eq!(label, "nv-steady-state");
            r.finish().unwrap();
        }
        last
    });

    stop.store(true, Ordering::Relaxed);
    let _ = bg.join().unwrap();

    assert_eq!(decoded.seq, 127);
    assert_eq!(
        allocs, 0,
        "steady-state ByteWriter/ByteReader roundtrip must allocate 0 bytes"
    );
}

#[test]
fn adversarial_lying_lengths_allocate_zero_bytes_and_bound_zst_amplification() {
    // 1. Lying length with MIN_ENCODED_BYTES > 0 (Vec<u32>): 0 heap allocations on rejection.
    let lying_u32 = 65_536u32.to_le_bytes();
    let (res_u32, allocs_u32) = count_allocs(|| Vec::<u32>::decode_exact(&lying_u32));
    assert!(matches!(res_u32, Err(CodecError::Truncated { .. })));
    assert_eq!(allocs_u32, 0, "lying Vec<u32> length must allocate 0 bytes");

    // 2. Lying length when caller passes min_elem_bytes == 0: 0 heap allocations on rejection.
    let (res_zero_min, allocs_zero_min) = count_allocs(|| {
        let mut r = ByteReader::new(&lying_u32);
        r.read_vec(DEFAULT_MAX_ITEMS, 0, ByteReader::read_u32)
    });
    assert!(matches!(res_zero_min, Err(CodecError::Truncated { .. })));
    assert_eq!(allocs_zero_min, 0, "lying read_vec(min=0) must allocate 0 bytes");

    // 3. Lying Vec<()> claiming 65_536 ZST elements in 4 bytes: rejected in O(1) with 0 allocs.
    let (res_zst, allocs_zst) = count_allocs(|| Vec::<()>::decode_exact(&lying_u32));
    assert!(matches!(res_zst, Err(CodecError::LenOverflow { .. })));
    assert_eq!(allocs_zst, 0, "lying Vec<()> must allocate 0 bytes");

    // 4. Running-total zero_byte_budget test: 1024 inner Vec<()> each claiming 4000 items.
    // Input is 4100 bytes (budget = 4164), so inner #0 (4000 <= 4164) drains budget to 164 and
    // inner #1 (4000 > 164) MUST trigger `LenOverflow`, exercising `self.zero_byte_budget -= 1`.
    let mut amp = ByteWriter::with_capacity(4 + 1024 * 4);
    amp.write_u32(1024);
    for _ in 0..1024 {
        amp.write_u32(4_000);
    }
    let res_amp = Vec::<Vec<()>>::decode_exact(amp.as_slice());
    assert!(matches!(res_amp, Err(CodecError::LenOverflow { .. })));

    // 5. Direct read_vec(..., 0, ...) counting invocations across multiple inner vectors:
    // total zero-byte invocations must never exceed input_len + 64.
    let input = amp.as_slice();
    let mut r = ByteReader::new(input);
    let outer = r.read_u32().unwrap();
    let mut invocations = 0usize;
    let mut hit_overflow = false;
    for _ in 0..outer {
        match r.read_vec(DEFAULT_MAX_ITEMS, 0, |_| {
            invocations += 1;
            Ok(())
        }) {
            Ok(_) => {}
            Err(CodecError::LenOverflow { .. }) => {
                hit_overflow = true;
                break;
            }
            Err(other) => panic!("unexpected error: {other:?}"),
        }
    }
    assert!(hit_overflow, "running zero_byte_budget must stop multi-vec ZST amplification");
    assert!(
        invocations <= input.len() + 64 + 1,
        "zero-byte callback invocations ({invocations}) exceeded input_len + 64 ({})",
        input.len() + 64
    );
}

#[test]
fn counting_alloc_positive_probe_and_stack_writer_byte_transport_zero_alloc() {
    // Positive control probe: prove CountingAlloc catches real heap allocations.
    let (_, probe_allocs) = count_allocs(|| {
        let v = std::hint::black_box(vec![1u8; 64]);
        v.len()
    });
    assert!(
        probe_allocs >= 1,
        "positive control probe must observe >= 1 heap allocation"
    );

    struct InlineEcho;
    impl ByteTransport for InlineEcho {
        fn call_sync(
            &self,
            _service_id: u32,
            _method_id: u32,
            req: &[u8],
            on_reply: &mut dyn FnMut(&[u8]),
        ) -> Result<(), TransportError> {
            on_reply(req);
            Ok(())
        }

        fn call_async(
            &self,
            _service_id: u32,
            _method_id: u32,
            req: &[u8],
            on_done: nativeview_codec::TransportDoneFn,
        ) {
            on_done(Ok(req));
        }
    }

    let transport = InlineEcho;

    let (sum, fast_allocs) = count_allocs(|| {
        let mut acc = 0u64;
        for i in 0..128u32 {
            let decoded: u64 = try_with_stack_writer::<512, _, TransportError>(
                |w| {
                    w.write_u32(i)?;
                    w.write_str("clipboard.read")?;
                    w.write_bytes(b"zero-alloc-payload")?;
                    w.write_bool(true)
                },
                |req| {
                    call_sync_decode(&transport, 1, 1, req, |reply| {
                        let mut r = ByteReader::new(reply);
                        let seq = r.read_u32()?;
                        let name = r.read_str(64)?;
                        let body = r.read_bytes(64)?;
                        let flag = r.read_bool()?;
                        r.finish()?;
                        assert_eq!(name, "clipboard.read");
                        assert_eq!(body, b"zero-alloc-payload");
                        assert!(flag);
                        Ok(u64::from(seq))
                    })
                },
            )
            .unwrap();
            acc += decoded;

            // Single primitive + canonical float stack round-trip.
            let pod_req = encode_f32_stack(i as f32);
            let pod_out = call_sync_decode(&transport, 1, 1, &pod_req, |reply| {
                let mut r = ByteReader::new(reply);
                let v = r.read_f32()?;
                r.finish()?;
                Ok(v)
            })
            .unwrap();
            assert_eq!(pod_out, i as f32);
        }
        acc
    });
    assert_eq!(sum, (0..128u64).sum::<u64>());
    assert_eq!(
        fast_allocs, 0,
        "with_stack_writer::<512> + ByteTransport::call_sync fast path must allocate 0 bytes"
    );

    // Overflow spills cleanly to Vec<u8> (verified by observing >= 1 allocation).
    let (spilled_len, spill_allocs) = count_allocs(|| {
        with_stack_writer::<16, _>(
            |w| {
                w.write_str("this-payload-exceeds-sixteen-bytes-and-spills-to-heap")
            },
            |bytes| bytes.len(),
        )
        .unwrap()
    });
    assert!(spilled_len > 16);
    assert!(
        spill_allocs >= 1,
        "overflowing StackWriter must spill to heap Vec<u8>"
    );
}

#[test]
fn flat_op_str_helpers_allocate_zero_bytes_in_steady_state() {
    let sample = format!("{}日本語🚀", "a".repeat(254));
    let mut words = Vec::with_capacity(128);
    let mut bytes = Vec::with_capacity(512);
    let mut scratch = String::with_capacity(512);

    assert!(write_flat_op_str_words(&mut words, &sample, 1024));
    assert!(write_flat_op_str_bytes(&mut bytes, &sample, 1024));

    let ((), allocs) = count_allocs(|| {
        for _ in 0..64 {
            words.clear();
            bytes.clear();
            assert!(write_flat_op_str_words(&mut words, &sample, 1024));
            assert!(write_flat_op_str_bytes(&mut bytes, &sample, 1024));

            let mut wp = 0;
            validate_flat_op_str_words(&words, &mut wp, 1024).unwrap();
            assert_eq!(wp, words.len());

            let mut wp2 = 0;
            read_flat_op_str_words_into(&words, &mut wp2, 1024, &mut scratch).unwrap();
            assert_eq!(scratch, sample);
            assert_eq!(wp2, words.len());

            let mut bp = 0;
            let borrowed = read_flat_op_str_bytes(&bytes, &mut bp, 1024).unwrap();
            assert_eq!(borrowed, sample);
            assert_eq!(bp, bytes.len());
        }
    });
    assert_eq!(
        allocs, 0,
        "steady-state flat_op_str encode/validate/decode must allocate 0 bytes"
    );
}

#[test]
fn word_helpers_allocate_zero_bytes_when_warm_and_on_lying_counts() {
    let bytes: Vec<u8> = (0..=255u8).cycle().take(1027).collect();
    let mut words = Vec::with_capacity(256);
    let ((), allocs) = count_allocs(|| {
        for _ in 0..64 {
            words.clear();
            let mut r = ByteReader::new(&bytes);
            r.skip(3).unwrap();
            r.read_u32_words_into(256, &mut words).unwrap();
            r.finish().unwrap();
            let mut hash = 0u32;
            for_each_padded_le_word(&bytes, |w| hash = hash.rotate_left(5) ^ w);
            std::hint::black_box(hash);
        }
    });
    assert_eq!(words.len(), 256);
    assert_eq!(allocs, 0, "warm skip/read_u32_words_into/for_each_padded_le_word must not allocate");

    // A lying word count fails its bounds check before reserving anything.
    let mut cold = Vec::new();
    let (res, lying_allocs) =
        count_allocs(|| ByteReader::new(&bytes).read_u32_words_into(1 << 28, &mut cold));
    assert!(matches!(res, Err(CodecError::Truncated { .. })));
    assert_eq!(lying_allocs, 0);
}

#[test]
fn json_scanning_skipping_and_borrowed_pulls_allocate_zero_bytes() {
    use nativeview_codec::json::{JsonLimits, JsonScanner};

    let doc = r#"{"name":"demo app","version":42,"ratio":-1.5e-3,"ok":true,"none":null,
        "escaped":"tab\tquote\"\u00e9\ud83c\udf0d","nested":{"a":[1,[2,[3,{"b":"c"}]]],"e":{}},
        "tags":["x","y","z"]}"#;
    let mut reused = String::with_capacity(64);
    let ((), allocs) = count_allocs(|| {
        for _ in 0..64 {
            // Full strict validation via skip_value.
            let mut s = JsonScanner::with_limits(doc, JsonLimits::DEFAULT).unwrap();
            s.skip_value().unwrap();
            s.finish().unwrap();

            // Typed pull: borrowed keys/strings, numbers, literals, reused escaped-string buffer.
            let mut s = JsonScanner::new(doc).unwrap();
            s.begin_object().unwrap();
            while let Some(key) = s.next_key().unwrap() {
                match &*key {
                    "name" => assert_eq!(s.parse_str().unwrap(), "demo app"),
                    "version" => assert_eq!(s.parse_u64().unwrap(), 42),
                    "ratio" => assert!(s.parse_f64().unwrap() < 0.0),
                    "ok" => assert!(s.parse_bool().unwrap()),
                    "none" => s.parse_null().unwrap(),
                    "escaped" => s.parse_string_into(&mut reused).unwrap(),
                    _ => s.skip_value().unwrap(),
                }
            }
            s.finish().unwrap();
        }
    });
    assert_eq!(reused, "tab\tquote\"é🌍");
    assert_eq!(allocs, 0, "JSON scanning must not allocate");
}

#[test]
fn opt_raw_str_none_and_reused_into_allocate_zero_bytes() {
    let mut reuse = Vec::with_capacity(64);
    let ((), allocs) = count_allocs(|| {
        for _ in 0..64 {
            let none = encode_opt_raw_str(std::hint::black_box(None));
            assert_eq!(none.as_ref(), &[0u8]);
            assert_eq!(decode_opt_raw_str(&none).unwrap(), None);

            encode_opt_raw_str_into(None, &mut reuse);
            assert_eq!(reuse.as_slice(), &[0u8]);
            assert_eq!(decode_opt_raw_str(&reuse).unwrap(), None);

            encode_opt_raw_str_into(Some("hello-zero-alloc"), &mut reuse);
            assert_eq!(reuse[0], 1u8);
            assert_eq!(&reuse[1..], b"hello-zero-alloc");
        }
    });
    assert_eq!(
        allocs, 0,
        "encode_opt_raw_str(None) and warm encode_opt_raw_str_into must perform 0 heap allocs (got {allocs})"
    );

    // Some(...) via encode_opt_raw_str performs strictly 1 heap allocation.
    let (some, some_allocs) = count_allocs(|| encode_opt_raw_str(Some("hello")));
    assert_eq!(some.as_ref(), b"\x01hello");
    assert_eq!(decode_opt_raw_str(&some).unwrap().as_deref(), Some("hello"));
    assert_eq!(
        some_allocs, 1,
        "encode_opt_raw_str(Some) must perform strictly 1 heap allocation (got {some_allocs})"
    );
}

#[test]
fn crc32_and_warm_base64_encode_allocate_zero_bytes() {
    let payload: Vec<u8> = (0..=255u8).cycle().take(512).collect();
    let large_chunk: Vec<u8> = (0..65_536usize).map(|i| (i.wrapping_mul(17) & 0xFF) as u8).collect();
    let mut expected_concat = Vec::with_capacity(4 + large_chunk.len());
    expected_concat.extend_from_slice(b"IDAT");
    expected_concat.extend_from_slice(&large_chunk);
    let expected_png_crc = nativeview_codec::crc32_ieee(&expected_concat);
    let mut b64 = String::with_capacity(nativeview_codec::base64::encoded_len(payload.len()));

    let ((crc, png_crc), allocs) = count_allocs(|| {
        let mut last = 0u32;
        let mut last_png = 0u32;
        for _ in 0..32 {
            b64.clear();
            nativeview_codec::base64::encode_into(std::hint::black_box(&payload), &mut b64);
            last ^= nativeview_codec::crc32_ieee(std::hint::black_box(&payload));
            let streamed = nativeview_codec::crc32_ieee_update(
                nativeview_codec::crc32_ieee_update(0, std::hint::black_box(&payload[..113])),
                std::hint::black_box(&payload[113..]),
            );
            last ^= streamed;
            last_png = nativeview_codec::raster::crc32_png_chunk(
                std::hint::black_box(b"IDAT"),
                std::hint::black_box(&large_chunk),
            );
        }
        (last, last_png)
    });
    assert_eq!(crc, 0);
    assert_eq!(png_crc, expected_png_crc);
    assert_eq!(b64.len(), nativeview_codec::base64::encoded_len(payload.len()));
    assert_eq!(
        allocs, 0,
        "crc32_ieee, crc32_ieee_update, crc32_png_chunk, and warm base64::encode_into must allocate 0 bytes (got {allocs})"
    );
}

#[test]
fn percent_decode_fast_paths_and_stack_buffer_allocate_zero_bytes() {
    use core::ops::ControlFlow;
    use std::borrow::Cow;
    use nativeview_codec::percent::{
        decode_bytes_lossy, decode_form_utf8, decode_form_utf8_lossy, decode_utf8,
        decode_utf8_into, decode_utf8_lossy, decode_utf8_no_nul, visit_strict_bytes,
        PercentDecodeError, PercentDecodeOptions,
    };

    let mut scratch = [0u8; 64];
    let ((), allocs) = count_allocs(|| {
        for _ in 0..64 {
            assert!(matches!(
                decode_utf8(std::hint::black_box("plain+value/123")),
                Ok(Cow::Borrowed("plain+value/123"))
            ));
            assert!(matches!(
                decode_utf8_no_nul(std::hint::black_box("icons/logo.png")),
                Ok(Cow::Borrowed("icons/logo.png"))
            ));
            assert_eq!(
                decode_utf8_no_nul(std::hint::black_box("bad\0path")),
                Err(PercentDecodeError::NulByte { offset: 3, escaped: false })
            );
            assert!(matches!(
                decode_form_utf8(std::hint::black_box("plain_key")),
                Ok(Cow::Borrowed("plain_key"))
            ));
            assert!(matches!(
                decode_utf8_lossy(std::hint::black_box("100%ZZ")),
                Cow::Borrowed("100%ZZ")
            ));
            assert!(matches!(
                decode_form_utf8_lossy(std::hint::black_box("100%ZZ")),
                Cow::Borrowed("100%ZZ")
            ));
            assert!(matches!(
                decode_bytes_lossy(std::hint::black_box("plain/seg")),
                Cow::Borrowed(b"plain/seg")
            ));
            assert_eq!(
                decode_utf8_into(
                    std::hint::black_box("caf%C3%A9%20100%25"),
                    PercentDecodeOptions::NO_NUL,
                    &mut scratch,
                ),
                Ok(Some("caf\u{e9} 100%"))
            );
            let mut count = 0usize;
            let res = visit_strict_bytes(
                std::hint::black_box("a%20b%2Fc"),
                PercentDecodeOptions::NO_NUL,
                |_, _, _| {
                    count += 1;
                    ControlFlow::<()>::Continue(())
                },
            );
            assert_eq!(res, Ok(ControlFlow::Continue(())));
            assert_eq!(count, 5);
        }
    });
    assert_eq!(
        allocs, 0,
        "percent decode borrow paths, decode_utf8_into, and visit_strict_bytes must perform 0 heap allocs (got {allocs})"
    );
}
