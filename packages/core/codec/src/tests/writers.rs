use super::derive::{Mode, SignedI32, Wrapper};
use crate::*;

#[test]
fn slice_writer_patch_u32_and_write_zeroes_bounds_are_checked() {
    let mut buf = [0u8; 16];
    let mut sw = SliceWriter::new(&mut buf);
    sw.write_u8(1).unwrap();
    sw.write_u16(0x0203).unwrap();
    sw.write_u32(0x0405_0607).unwrap();
    sw.write_zeroes(1).unwrap();
    sw.write_u64(0x0809_0A0B_0C0D_0E0F).unwrap();
    sw.finish().unwrap();

    let mut r = ByteReader::new(&buf);
    assert_eq!(r.read_u8().unwrap(), 1);
    assert_eq!(r.read_u16().unwrap(), 0x0203);
    assert_eq!(r.read_u32().unwrap(), 0x0405_0607);
    r.expect_zero(1).unwrap();
    assert_eq!(r.read_u64().unwrap(), 0x0809_0A0B_0C0D_0E0F);
    r.finish().unwrap();

    let mut small = [0u8; 3];
    let mut sw2 = SliceWriter::new(&mut small);
    assert_eq!(
        sw2.write_u32(1),
        Err(CodecError::Truncated {
            needed: 4,
            remaining: 3
        })
    );
    sw2.write_u16(1).unwrap();
    assert_eq!(sw2.finish(), Err(CodecError::TrailingBytes(1)));

    let mut bw = ByteWriter::new();
    bw.write_u32(0);
    assert!(bw.patch_u32(0, 0xDEAD_BEEF).is_ok());
    assert_eq!(bw.as_slice(), &0xDEAD_BEEFu32.to_le_bytes());
    assert_eq!(
        bw.patch_u32(2, 1),
        Err(CodecError::Truncated {
            needed: 4,
            remaining: 2
        })
    );
    assert!(matches!(
        bw.patch_u32(usize::MAX, 1),
        Err(CodecError::LenOverflow { .. })
    ));
    assert!(matches!(
        bw.write_zeroes(usize::MAX),
        Err(CodecError::LenOverflow { .. })
    ));

    // Neon #1: empty writer + usize::MAX / isize::MAX + 1 and non-empty + isize::MAX must return Err, never panic.
    assert!(matches!(
        ByteWriter::new().write_zeroes(usize::MAX),
        Err(CodecError::LenOverflow { .. })
    ));
    assert!(matches!(
        ByteWriter::new().write_zeroes((isize::MAX as usize) + 1),
        Err(CodecError::LenOverflow { .. })
    ));
    assert!(matches!(
        bw.write_zeroes(isize::MAX as usize),
        Err(CodecError::LenOverflow { .. })
    ));

    // write_fixed + ByteSink shared encoding path.
    let fixed = write_fixed::<12>(|w| {
        ByteSink::put_u32(w, 0x1122_3344)?;
        ByteSink::put_u16(w, 0x5566)?;
        ByteSink::put_zeroes(w, 2)?;
        ByteSink::put_i32(w, -7)
    });
    let mut r = ByteReader::new(&fixed);
    assert_eq!(r.read_u32().unwrap(), 0x1122_3344);
    assert_eq!(r.read_u16().unwrap(), 0x5566);
    r.expect_zero(2).unwrap();
    assert_eq!(r.read_i32().unwrap(), -7);
    r.finish().unwrap();

    // Negative unknown i32 discriminant preserves signed i64 value in BadEnum.
    let neg_bad = (-42i32).to_le_bytes();
    assert_eq!(
        SignedI32::decode_exact(&neg_bad),
        Err(CodecError::BadEnum {
            ty: "SignedI32",
            raw: -42
        })
    );
}

#[test]
fn stack_writer_fits_on_stack_spills_on_overflow_and_pod_helpers_roundtrip() {
    // 1. Exact fit inside stack buffer stays unspilled.
    let mut exact = [0u8; 16];
    let mut w = StackWriter::new(&mut exact);
    w.write_u32(0x1122_3344).unwrap();
    w.write_bytes(b"hello").unwrap(); // 4 + 5 = 9 bytes (total 13)
    w.write_zeroes(3).unwrap(); // total 16
    assert!(!w.is_spilled());
    assert_eq!(w.len(), 16);

    let mut r = ByteReader::new(w.as_slice());
    assert_eq!(r.read_u32().unwrap(), 0x1122_3344);
    assert_eq!(r.read_bytes(16).unwrap(), b"hello");
    r.expect_zero(3).unwrap();
    r.finish().unwrap();

    // 2. Overflow by 1 byte spills cleanly into Vec<u8> preserving prior bytes.
    let mut tiny = [0u8; 8];
    let mut sw = StackWriter::new(&mut tiny);
    sw.write_u32(42).unwrap();
    assert!(!sw.is_spilled());
    sw.write_str("overflow-string-payload").unwrap();
    assert!(sw.is_spilled());
    sw.write_opt(Some(99u16), |s, v| s.write_u16(v)).unwrap();
    sw.write_opt(None::<u16>, |s, v| s.write_u16(v)).unwrap();
    let spilled = sw.into_vec();

    let mut r = ByteReader::new(&spilled);
    assert_eq!(r.read_u32().unwrap(), 42);
    assert_eq!(r.read_str(64).unwrap(), "overflow-string-payload");
    assert_eq!(r.read_opt(ByteReader::read_u16).unwrap(), Some(99));
    assert_eq!(r.read_opt(ByteReader::read_u16).unwrap(), None);
    r.finish().unwrap();

    // 3. LenOverflow fails without spilling.
    let mut no_spill = [0u8; 16];
    let mut w_err = StackWriter::new(&mut no_spill);
    assert!(matches!(
        w_err.write_bytes_max(&[1u8; 10], 4),
        Err(CodecError::LenOverflow { len: 10, max: 4 })
    ));
    assert!(!w_err.is_spilled());
    assert!(w_err.is_empty());

    // 4. write_zeroes spill + post-spill multi-writes + overflow guards.
    let mut zbuf = [0u8; 4];
    let mut wz = StackWriter::new(&mut zbuf);
    wz.write_u16(0xBEEF).unwrap();
    assert!(!wz.is_spilled());
    wz.write_zeroes(10).unwrap();
    assert!(wz.is_spilled());
    wz.write_zeroes(4).unwrap();
    wz.write_u32(0x1234_5678).unwrap();
    wz.write_str("post-spill").unwrap();
    let zvec = wz.into_vec();
    assert!(
        zvec.capacity() >= 64,
        "spill must pre-reserve amortized >= 64B capacity"
    );
    let mut r = ByteReader::new(&zvec);
    assert_eq!(r.read_u16().unwrap(), 0xBEEF);
    r.expect_zero(14).unwrap();
    assert_eq!(r.read_u32().unwrap(), 0x1234_5678);
    assert_eq!(r.read_str(32).unwrap(), "post-spill");
    r.finish().unwrap();

    let mut tiny2 = [0u8; 4];
    let mut w_zero = StackWriter::new(&mut tiny2);
    assert!(matches!(
        w_zero.write_zeroes(usize::MAX),
        Err(CodecError::LenOverflow { .. })
    ));
    assert!(!w_zero.is_spilled());

    // write_{bytes,str}_{u8,u16} overflow rejects without spilling.
    let mut u_buf = [0u8; 16];
    let mut wu = StackWriter::new(&mut u_buf);
    let big_u8 = vec![0x41u8; usize::from(u8::MAX) + 1];
    let big_u8_str = "a".repeat(usize::from(u8::MAX) + 1);
    let big_u16 = vec![0x42u8; usize::from(u16::MAX) + 1];
    let big_u16_str = "b".repeat(usize::from(u16::MAX) + 1);
    assert_eq!(
        wu.write_bytes_u8(&big_u8),
        Err(CodecError::LenOverflow {
            len: 256,
            max: 255
        })
    );
    assert_eq!(
        wu.write_str_u8(&big_u8_str),
        Err(CodecError::LenOverflow {
            len: 256,
            max: 255
        })
    );
    assert_eq!(
        wu.write_bytes_u16(&big_u16),
        Err(CodecError::LenOverflow {
            len: 65_536,
            max: 65_535
        })
    );
    assert_eq!(
        wu.write_str_u16(&big_u16_str),
        Err(CodecError::LenOverflow {
            len: 65_536,
            max: 65_535
        })
    );
    assert!(!wu.is_spilled());
    assert!(wu.is_empty());

    // 5. with_stack_writer + try_with_stack_writer (including encode error and use_bytes error).
    let out = with_stack_writer::<32, _>(
        |w| {
            w.write_str("nv")?;
            w.write_u64(12345)
        },
        |bytes| bytes.to_vec(),
    )
    .unwrap();
    let mut r = ByteReader::new(&out);
    assert_eq!(r.read_str(16).unwrap(), "nv");
    assert_eq!(r.read_u64().unwrap(), 12345);
    r.finish().unwrap();

    let res: Result<usize, TransportError> = try_with_stack_writer::<8, _, TransportError>(
        |w| w.write_str("spills-past-8-bytes"),
        |bytes| Ok(bytes.len()),
    );
    assert_eq!(res.unwrap(), 4 + "spills-past-8-bytes".len());

    let enc_err: Result<(), TransportError> = try_with_stack_writer::<8, _, TransportError>(
        |w| w.write_bytes_max(&[0u8; 10], 4),
        |_| unreachable!("use_bytes must not run after encode error"),
    );
    assert!(matches!(
        enc_err,
        Err(TransportError::Codec(CodecError::LenOverflow {
            len: 10,
            max: 4
        }))
    ));

    let use_err: Result<(), TransportError> = try_with_stack_writer::<16, _, TransportError>(
        |w| w.write_u32(7),
        |_| Err(TransportError::NotFound),
    );
    assert_eq!(use_err, Err(TransportError::NotFound));

    // 6. Canonical float stack helpers + try_write_fixed.
    assert_eq!(encode_f32_stack(-0.0), 0u32.to_le_bytes());
    assert_eq!(
        encode_f32_stack(f32::NAN),
        CANONICAL_F32_NAN_BITS.to_le_bytes()
    );
    assert_eq!(encode_f64_stack(-0.0), 0u64.to_le_bytes());
    assert_eq!(
        encode_f64_stack(f64::NAN),
        CANONICAL_F64_NAN_BITS.to_le_bytes()
    );

    let pod = try_write_fixed::<6>(|w| {
        w.write_u16(0xABCD)?;
        w.write_u32(0x0102_0304)
    })
    .unwrap();
    assert_eq!(pod, [0xCD, 0xAB, 0x04, 0x03, 0x02, 0x01]);
    assert_eq!(
        try_write_fixed::<6>(|w| w.write_u16(1)),
        Err(CodecError::TrailingBytes(4))
    );
}

#[test]
fn slice_writer_and_stack_writer_patch_u32_and_reset() {
    // 1. SliceWriter patch_u32 and reset
    let mut backing = [0xAAu8; 16];
    let mut sw = SliceWriter::new(&mut backing);
    assert!(matches!(
        sw.patch_u32(0, 1),
        Err(CodecError::Truncated {
            needed: 4,
            remaining: 0
        })
    ));
    sw.write_u32(0x1111_1111).unwrap();
    sw.write_u32(0x2222_2222).unwrap();
    assert!(matches!(
        sw.patch_u32(5, 0),
        Err(CodecError::Truncated {
            needed: 4,
            remaining: 3
        })
    ));
    assert!(matches!(
        sw.patch_u32(usize::MAX - 1, 0),
        Err(CodecError::LenOverflow { .. })
    ));
    sw.patch_u32(4, 0xDEAD_BEEF).unwrap();
    assert_eq!(
        sw.written(),
        &[0x11, 0x11, 0x11, 0x11, 0xEF, 0xBE, 0xAD, 0xDE]
    );
    sw.reset();
    assert_eq!(sw.pos(), 0);
    assert!(sw.written().is_empty());
    assert!(matches!(
        sw.patch_u32(0, 7),
        Err(CodecError::Truncated {
            needed: 4,
            remaining: 0
        })
    ));
    sw.write_u32(0x0102_0304).unwrap();
    assert_eq!(sw.written(), &[0x04, 0x03, 0x02, 0x01]);

    // 2. StackWriter patch_u32 and reset on stack AND after spilling to heap
    let mut stack = [0u8; 16];
    let mut st = StackWriter::new(&mut stack);
    st.write_u32(0).unwrap();
    st.write_u32(0).unwrap();
    st.patch_u32(4, 42).unwrap();
    assert!(!st.is_spilled());
    assert_eq!(&st.as_slice()[4..8], &42u32.to_le_bytes());

    // Spill past 16 B, patch_u32 on heap, reset (keeps heap variant), rewrite & patch again.
    st.write_raw(&[0x55u8; 24]).unwrap();
    assert!(st.is_spilled());
    st.patch_u32(4, 999).unwrap();
    assert_eq!(&st.as_slice()[4..8], &999u32.to_le_bytes());
    assert!(matches!(
        st.patch_u32(st.len() - 2, 1),
        Err(CodecError::Truncated {
            needed: 4,
            remaining: 2
        })
    ));
    st.reset();
    assert!(st.is_empty());
    assert!(st.is_spilled());
    st.write_u32(0xAAAA_BBBB).unwrap();
    st.write_u32(0).unwrap();
    st.patch_u32(4, 0xCAFE_BABE).unwrap();
    assert_eq!(&st.as_slice()[0..4], &0xAAAA_BBBBu32.to_le_bytes());
    assert_eq!(&st.as_slice()[4..8], &0xCAFE_BABEu32.to_le_bytes());
}

#[test]
fn nv_encode_targets_any_byte_sink_plus_generic_arrays_and_usize() {
    #[derive(Debug, PartialEq, NvCodec)]
    #[nativeview_codec(crate_path = "crate")]
    struct ComplexFixed {
        bounds: [f32; 4],
        labels: [String; 2],
        digest: [u8; 33],
        count: usize,
        raw: Vec<u8>,
    }

    let sample = ComplexFixed {
        bounds: [1.0, -0.0, 3.5, 4.25],
        labels: ["alpha".into(), "beta".into()],
        digest: [0xAB; 33],
        count: 123_456,
        raw: vec![1, 2, 3, 4, 5],
    };

    // ByteWriter, StackWriter (stack & spilled), and SliceWriter must produce byte-identical output.
    let via_bw = sample.encode_to_vec().unwrap();
    let via_stack = with_stack_writer::<256, _>(|w| sample.encode(w), |b| b.to_vec()).unwrap();
    let via_spill = with_stack_writer::<8, _>(|w| sample.encode(w), |b| b.to_vec()).unwrap();
    assert_eq!(via_bw, via_stack);
    assert_eq!(via_bw, via_spill);

    let mut exact = vec![0u8; via_bw.len()];
    let mut sw = SliceWriter::new(&mut exact);
    sample.encode(&mut sw).unwrap();
    sw.finish().unwrap();
    assert_eq!(exact, via_bw);

    // SliceWriter truncation propagates cleanly from NvEncode.
    let mut short = vec![0u8; via_bw.len() - 1];
    let mut sw_short = SliceWriter::new(&mut short);
    assert!(matches!(
        sample.encode(&mut sw_short),
        Err(CodecError::Truncated { .. })
    ));

    // Exact roundtrip + every strict prefix fails without leaking or panicking.
    let expected = ComplexFixed {
        bounds: [1.0, 0.0, 3.5, 4.25],
        ..sample
    };
    assert_eq!(ComplexFixed::decode_exact(&via_bw).unwrap(), expected);
    for cut in 0..via_bw.len() {
        assert!(ComplexFixed::decode_exact(&via_bw[..cut]).is_err());
    }

    // try_write_fixed works directly with NvEncode on fixed-layout derived types.
    let w_val = Wrapper(0x0102_0304, Mode::Accurate);
    let fixed = try_write_fixed::<5>(|w| w_val.encode(w)).unwrap();
    assert_eq!(fixed, [0x04, 0x03, 0x02, 0x01, 4]);
    assert_eq!(Wrapper::decode_exact(&fixed).unwrap(), w_val);
}
