use crate::*;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvCodec)]
#[nativeview_codec(crate_path = "crate")]
pub(super) enum Mode {
    Fast = 1,
    Accurate = 4,
}

#[derive(Debug, PartialEq, NvCodec)]
#[nativeview_codec(crate_path = "crate")]
pub(super) struct Wrapper(pub(super) u32, pub(super) Mode);

#[derive(Debug, PartialEq, NvCodec)]
#[nativeview_codec(crate_path = "crate")]
enum Packet {
    #[nativeview_codec(tag = 1)]
    Empty,
    #[nativeview_codec(tag = 2)]
    Scalar(i32, f32),
    #[nativeview_codec(tag = 3)]
    Named {
        flag: bool,
        label: String,
        opt: Option<Wrapper>,
        items: Vec<u16>,
    },
}

#[test]
fn read_u24_is_little_endian_and_bounds_checked() {
    let mut r = ByteReader::new(&[0x01, 0x02, 0x03, 0xFF, 0xFF, 0xFF, 0x00]);
    assert_eq!(r.read_u24().unwrap(), 0x0003_0201);
    assert_eq!(r.read_u24().unwrap(), 0x00FF_FFFF);
    assert!(r.read_u24().is_err(), "1 byte left must not read a u24");
}

#[test]
fn derive_roundtrip_and_strict_validation() {
    let cases = [
        Packet::Empty,
        Packet::Scalar(-42, -0.0),
        Packet::Named {
            flag: true,
            label: "hello-東京".into(),
            opt: Some(Wrapper(99, Mode::Accurate)),
            items: vec![1, 2, 300],
        },
    ];
    for p in &cases {
        let bytes = p.encode_to_vec().unwrap();
        let decoded = Packet::decode_exact(&bytes).unwrap();
        assert_eq!(&decoded, p);
        for cut in 0..bytes.len() {
            assert!(matches!(
                Packet::decode_exact(&bytes[..cut]),
                Err(CodecError::Truncated { .. })
            ));
        }
        let mut extra = bytes.clone();
        extra.push(0xAA);
        assert_eq!(
            Packet::decode_exact(&extra),
            Err(CodecError::TrailingBytes(1))
        );
    }

    // Canonical -0.0 -> +0.0 and NaN -> canonical quiet NaN.
    let mut w = ByteWriter::new();
    w.write_f32(-0.0);
    w.write_f32(f32::from_bits(0x7FC1_2345));
    w.write_f64(-0.0);
    w.write_f64(f64::from_bits(0x7FF9_1234_5678_9ABC));
    let mut r = ByteReader::new(w.as_slice());
    assert_eq!(r.read_f32().unwrap().to_bits(), 0);
    assert_eq!(r.read_f32().unwrap().to_bits(), CANONICAL_F32_NAN_BITS);
    assert_eq!(r.read_f64().unwrap().to_bits(), 0);
    assert_eq!(r.read_f64().unwrap().to_bits(), CANONICAL_F64_NAN_BITS);
    r.finish().unwrap();

    // Strict bool, bad enum, bad magic, non-zero reserved, bad UTF-8, len overflow.
    assert_eq!(bool::decode_exact(&[2]), Err(CodecError::BadBool(2)));
    assert_eq!(
        Mode::decode_exact(&[9]),
        Err(CodecError::BadEnum { ty: "Mode", raw: 9 })
    );
    assert_eq!(
        Packet::decode_exact(&[99]),
        Err(CodecError::BadEnum {
            ty: "Packet",
            raw: 99
        })
    );
    assert_eq!(
        ByteReader::new(b"NOPE").expect_magic(b"GOOD"),
        Err(CodecError::BadMagic)
    );
    assert_eq!(
        ByteReader::new(&[0, 1]).expect_zero(2),
        Err(CodecError::NonZeroReserved(1))
    );
    assert_eq!(
        ByteReader::new(&[2, 0, 0, 0, 0xFF, 0xFE]).read_str(16),
        Err(CodecError::InvalidUtf8)
    );
    assert_eq!(
        ByteReader::new(&[100, 0, 0, 0]).read_bytes(16),
        Err(CodecError::LenOverflow { len: 100, max: 16 })
    );
}

#[derive(Debug, PartialEq, Eq, NvCodec)]
#[nativeview_codec(crate_path = "crate")]
struct UnitStruct;

#[derive(Debug, PartialEq, Eq, NvCodec)]
#[nativeview_codec(crate_path = "crate")]
struct EmptyBraced {}

#[derive(Debug, PartialEq, Eq, NvCodec)]
#[nativeview_codec(crate_path = "crate")]
struct EmptyTuple();

#[derive(Debug, PartialEq, Eq, NvCodec)]
#[nativeview_codec(crate_path = "crate")]
struct RectWithShadowedNames {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    r: u32,
}

#[derive(Debug, PartialEq, Eq, NvCodec)]
#[nativeview_codec(crate_path = "crate")]
enum EnumWithShadowedFields {
    #[nativeview_codec(tag = 1)]
    Box { w: u32, r: u16 },
    #[nativeview_codec(tag = 2)]
    Empty,
}

#[repr(u16)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvCodec)]
#[nativeview_codec(crate_path = "crate")]
enum WideU16 {
    Low = 0,
    High = 0xFFFF,
}

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvCodec)]
#[nativeview_codec(crate_path = "crate")]
enum WideU32 {
    Zero = 0,
    Max = 0xFFFF_FFFFu32,
}

#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvCodec)]
#[nativeview_codec(crate_path = "crate")]
pub(super) enum SignedI32 {
    Min = -2147483648i32,
    NegOne = -1i32,
    Zero = 0,
    Max = 2147483647i32,
}

#[test]
fn derive_handles_empty_structs_shadowed_fields_and_wide_reprs() {
    assert_eq!(
        UnitStruct::decode_exact(&UnitStruct.encode_to_vec().unwrap()).unwrap(),
        UnitStruct
    );
    assert_eq!(
        EmptyBraced::decode_exact(&EmptyBraced {}.encode_to_vec().unwrap()).unwrap(),
        EmptyBraced {}
    );
    assert_eq!(
        EmptyTuple::decode_exact(&EmptyTuple().encode_to_vec().unwrap()).unwrap(),
        EmptyTuple()
    );

    let rect = RectWithShadowedNames {
        x: 1,
        y: 2,
        w: 300,
        h: 200,
        r: 12,
    };
    assert_eq!(
        RectWithShadowedNames::decode_exact(&rect.encode_to_vec().unwrap()).unwrap(),
        rect
    );

    let ev = EnumWithShadowedFields::Box { w: 42, r: 99 };
    assert_eq!(
        EnumWithShadowedFields::decode_exact(&ev.encode_to_vec().unwrap()).unwrap(),
        ev
    );

    for v in [WideU16::Low, WideU16::High] {
        let b = v.encode_to_vec().unwrap();
        assert_eq!(b.len(), 2);
        assert_eq!(WideU16::decode_exact(&b).unwrap(), v);
    }
    for v in [WideU32::Zero, WideU32::Max] {
        let b = v.encode_to_vec().unwrap();
        assert_eq!(b.len(), 4);
        assert_eq!(WideU32::decode_exact(&b).unwrap(), v);
    }
    for v in [
        SignedI32::Min,
        SignedI32::NegOne,
        SignedI32::Zero,
        SignedI32::Max,
    ] {
        let b = v.encode_to_vec().unwrap();
        assert_eq!(b.len(), 4);
        assert_eq!(SignedI32::decode_exact(&b).unwrap(), v);
    }
}

#[derive(Debug, PartialEq, Eq, NvCodec)]
#[nativeview_codec(crate_path = "crate")]
struct NestedTree(Vec<NestedTree>);

#[test]
fn recursion_depth_limit_and_encode_caps_prevent_dos_and_divergence() {
    // 1. Recursive NestedTree 256 levels deep must fail with DepthExceeded instead of stack overflow.
    let mut deep = Vec::with_capacity(257 * 4);
    for _ in 0..256 {
        deep.extend_from_slice(&1u32.to_le_bytes());
    }
    deep.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(
        NestedTree::decode_exact(&deep),
        Err(CodecError::DepthExceeded {
            max: DEFAULT_MAX_DEPTH
        })
    );

    // Valid depth within DEFAULT_MAX_DEPTH round-trips cleanly.
    let mut shallow = NestedTree(Vec::new());
    for _ in 0..16 {
        shallow = NestedTree(vec![shallow]);
    }
    let encoded_tree = shallow.encode_to_vec().unwrap();
    assert_eq!(NestedTree::decode_exact(&encoded_tree).unwrap(), shallow);

    // 2. read_opt recursion also enforces depth limit.
    let opt_chain = [1u8; 80];
    fn parse_opt_chain(r: &mut ByteReader<'_>) -> Result<usize, CodecError> {
        match r.read_opt(parse_opt_chain)? {
            Some(n) => Ok(n + 1),
            None => Ok(0),
        }
    }
    let mut r_opt = ByteReader::new(&opt_chain).with_max_depth(8);
    assert_eq!(
        parse_opt_chain(&mut r_opt),
        Err(CodecError::DepthExceeded { max: 8 })
    );

    // 3. Encoder enforces decoder caps (DEFAULT_MAX_ITEMS + 1 for generic Vec<T> and
    //    DEFAULT_MAX_BYTES + 1 for bulk byte payloads Vec<u8> / &[u8] / [u8] / ByteBuf).
    let too_many_items = vec![0u16; DEFAULT_MAX_ITEMS + 1];
    assert_eq!(
        too_many_items.encode_to_vec(),
        Err(CodecError::LenOverflow {
            len: DEFAULT_MAX_ITEMS + 1,
            max: DEFAULT_MAX_ITEMS,
        })
    );
    let big_vec_u8 = vec![0x5Au8; DEFAULT_MAX_ITEMS + 64];
    let big_vec_encoded = big_vec_u8.encode_to_vec().unwrap();
    assert_eq!(
        Vec::<u8>::decode_exact(&big_vec_encoded).unwrap(),
        big_vec_u8
    );

    let big_bytes = ByteBuf(vec![0x5Au8; DEFAULT_MAX_BYTES]);
    let big_encoded = big_bytes.encode_to_vec().unwrap();
    let big_decoded = ByteBuf::decode_exact(&big_encoded).unwrap();
    assert_eq!(big_decoded.len(), DEFAULT_MAX_BYTES);

    let too_many_bytes = ByteBuf(vec![0u8; DEFAULT_MAX_BYTES + 1]);
    assert_eq!(
        too_many_bytes.encode_to_vec(),
        Err(CodecError::LenOverflow {
            len: DEFAULT_MAX_BYTES + 1,
            max: DEFAULT_MAX_BYTES,
        })
    );
    let oversized_slice: &[u8] = &too_many_bytes;
    assert_eq!(
        <&[u8] as NvEncode>::encode_to_vec(&oversized_slice),
        Err(CodecError::LenOverflow {
            len: DEFAULT_MAX_BYTES + 1,
            max: DEFAULT_MAX_BYTES,
        })
    );
    assert_eq!(
        oversized_slice.encode_to_vec(),
        Err(CodecError::LenOverflow {
            len: DEFAULT_MAX_BYTES + 1,
            max: DEFAULT_MAX_BYTES,
        })
    );
    assert_eq!(
        too_many_bytes.0.encode_to_vec(),
        Err(CodecError::LenOverflow {
            len: DEFAULT_MAX_BYTES + 1,
            max: DEFAULT_MAX_BYTES,
        })
    );
    let oversized_str = "a".repeat(DEFAULT_MAX_BYTES + 1);
    assert_eq!(
        oversized_str.encode_to_vec(),
        Err(CodecError::LenOverflow {
            len: DEFAULT_MAX_BYTES + 1,
            max: DEFAULT_MAX_BYTES,
        })
    );
}

#[test]
fn deterministic_fuzz_nested_derived_packets_never_panic() {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next_u64 = || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_F491_4F6C_DD1D)
    };

    let seed_bytes = Packet::Named {
        flag: true,
        label: "fuzz-seed".into(),
        opt: Some(Wrapper(7, Mode::Fast)),
        items: vec![10, 20, 30],
    }
    .encode_to_vec()
    .unwrap();

    let mut buf = Vec::with_capacity(128);
    for round in 0..4096u32 {
        buf.clear();
        if round % 3 == 0 {
            buf.extend_from_slice(&seed_bytes);
            let idx = (next_u64() as usize) % buf.len();
            buf[idx] ^= (next_u64() as u8) | 1;
        } else {
            let len = (next_u64() as usize) % 96;
            for _ in 0..len {
                buf.push(next_u64() as u8);
            }
        }
        if let Ok(decoded) = Packet::decode_exact(&buf) {
            let reencoded = decoded.encode_to_vec().unwrap();
            assert_eq!(Packet::decode_exact(&reencoded).unwrap(), decoded);
        }
    }
}

#[test]
fn signed_repr_enum_with_nv_codec_and_array_error_boundaries() {
    #[repr(i32)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, nativeview_abi_macros::ReprEnum, NvCodec)]
    #[nativeview_codec(crate_path = "crate")]
    enum SignedStatus {
        Ok = 0,
        Failed = -7,
        Min = -2147483648,
    }

    for v in [SignedStatus::Ok, SignedStatus::Failed, SignedStatus::Min] {
        assert_eq!(SignedStatus::try_from_i32(v.as_i32()), Some(v));
        let mut buf = [0u8; 4];
        let mut sw = SliceWriter::new(&mut buf);
        v.encode(&mut sw).unwrap();
        sw.finish().unwrap();
        assert_eq!(SignedStatus::decode_exact(&buf).unwrap(), v);

        let via_stack = with_stack_writer::<16, _>(|w| v.encode(w), |b| b.to_vec()).unwrap();
        assert_eq!(via_stack.as_slice(), &buf);
    }

    // SliceWriter overflow on signed enum.
    let mut short = [0u8; 3];
    let mut sw_short = SliceWriter::new(&mut short);
    assert!(matches!(
        SignedStatus::Failed.encode(&mut sw_short),
        Err(CodecError::Truncated {
            needed: 4,
            remaining: 3
        })
    ));

    // StackWriter LenOverflow propagates cleanly without spilling.
    let too_many_u16 = vec![0u16; DEFAULT_MAX_ITEMS + 1];
    let overflow = with_stack_writer::<16, _>(|w| too_many_u16.encode(w), |b| b.len());
    assert!(matches!(
        overflow,
        Err(CodecError::LenOverflow {
            max: DEFAULT_MAX_ITEMS,
            ..
        })
    ));

    // Mid-array semantic UTF-8 failure on [String; 3] stops before reading element 2.
    let mut w = ByteWriter::new();
    w.write_str("good").unwrap();
    w.write_bytes(&[0xFF, 0xFE]).unwrap(); // invalid UTF-8 at element 1
    w.write_str("never-read").unwrap();
    let bytes = w.into_bytes();
    let mut r = ByteReader::new(&bytes);
    assert_eq!(<[String; 3]>::decode(&mut r), Err(CodecError::InvalidUtf8));
    // Element 2 ("never-read") remains unread.
    assert!(r.remaining() >= 4 + "never-read".len());
}
