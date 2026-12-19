// Driver of the realistic spec's generated direct bindings, compiled by real `rustc -D warnings` and run.
use crypto_hybrid::*;
use nativeview_abi::codec::{NvDecode, NvEncode};
use nativeview_abi::hybrid::{decode_bin_arg, encode_to_vec};
use nativeview_abi::{
    EventBatchBuf, NodeId, NvMapEntry, NvMapRef, NvValue, SurfaceId, TimestampUs,
};

#[derive(Default)]
struct MyCrypto;

impl CryptoHybrid for MyCrypto {
    fn version(&mut self) -> String { "1.2.3".to_string() }
    fn add(&mut self, a: i64, b: i64) -> i64 { a + b }
    fn blake3(&mut self, data: &[u8]) -> Vec<u8> { data.iter().rev().copied().collect() }
    fn hash_with(&mut self, algo: HashAlgorithm, data: &[u8]) -> DigestHeader {
        DigestHeader {
            algorithm: algo,
            byte_len: data.len() as u32,
            verified: true,
            anchor: FramePoint { x: 3.5, y: -2.0 },
        }
    }
    fn verify_payload(&mut self, payload: SignedPayload) -> Result<bool, String> {
        if payload.label.is_empty() {
            return Err("empty label".to_string());
        }
        Ok(payload.header.verified && payload.nonce == Some(77))
    }
    fn find_nonce(&mut self, _label: &str, hint: Option<u64>) -> Option<u64> {
        hint.map(|h| h + 1)
    }
    fn lookup_payload(&mut self, id: u32) -> Option<SignedPayload> {
        (id != 0).then(|| SignedPayload {
            label: format!("item-{id}"),
            nonce: Some(99),
            ..Default::default()
        })
    }
    fn batch_sign(
        &mut self,
        inputs: Vec<String>,
        algo: HashAlgorithm,
    ) -> Result<Vec<SignedPayload>, String> {
        if inputs.is_empty() {
            return Err("empty batch".to_string());
        }
        Ok(inputs
            .into_iter()
            .map(|label| SignedPayload {
                header: DigestHeader {
                    algorithm: algo,
                    ..Default::default()
                },
                label,
                ..Default::default()
            })
            .collect())
    }
    fn inspect_dynamic(&mut self, meta: NvHybridValue) -> NvHybridValue { meta }
    fn transpose(&mut self, cursor: Cursor) -> Cursor {
        let cols = cursor.grid.first().map_or(0, Vec::len);
        let grid = (0..cols)
            .map(|c| cursor.grid.iter().map(|row| row[c]).collect())
            .collect();
        Cursor {
            mark: cursor.mark + 1,
            w: cursor.w.iter().rev().copied().collect(),
            r: cursor.r.map(|s| s.to_uppercase()),
            count: cursor.count * 2,
            tag: cursor.tag.map(|v| -v),
            grid,
        }
    }
    fn reset_cache(&mut self) -> Result<(), String> { Ok(()) }
}

crypto_hybrid::export_crypto_direct!(MyCrypto);

fn main() {
    let mut crypto = MyCrypto;
    assert_eq!(crypto.add(19, 23), 42);
    assert_eq!(crypto.version(), "1.2.3");
    assert_eq!(crypto.blake3(&[1, 2]), vec![2, 1]);

    // `DigestHeader` holds an enum and a `bool`, so it round-trips through its raw carrier.
    let hdr = crypto.hash_with(HashAlgorithm::Sha512, &[1, 2, 3, 4]);
    let raw_hdr = NvHybridRawDigestHeader::from(hdr);
    assert_eq!((raw_hdr.algorithm, raw_hdr.verified), (2, 1));
    let decoded_hdr = raw_hdr.decode().unwrap();
    assert_eq!(
        (decoded_hdr.algorithm, decoded_hdr.byte_len, decoded_hdr.verified, decoded_hdr.anchor.x),
        (HashAlgorithm::Sha512, 4, true, 3.5)
    );
    let bad_raw = NvHybridRawDigestHeader { algorithm: 7, ..raw_hdr };
    assert!(bad_raw.decode().is_err());

    // Direct wire codec round-trip for structs and `NvHybridValue`.
    let payload = SignedPayload {
        header: decoded_hdr,
        label: "hello".to_string(),
        digest: vec![9, 8],
        tags: vec!["a".to_string()],
        nonce: Some(77),
    };
    let mut w = nativeview_abi::codec::ByteWriter::new();
    payload.encode(&mut w).unwrap();
    let mut r = nativeview_abi::codec::ByteReader::new(w.as_slice());
    assert_eq!(SignedPayload::decode(&mut r).unwrap(), payload);
    assert_eq!(crypto.verify_payload(payload), Ok(true));
    assert_eq!(crypto.verify_payload(SignedPayload::default()), Err("empty label".to_string()));

    let fields = [
        NvMapEntry::new("fps", NvValue::f64(59.94)),
        NvMapEntry::new("tags", NvValue::from_bytes(&[1, 2])),
    ];
    let meta = NvValue::map(&fields);
    let dyn_val = NvHybridValue::from_ffi_ref(unsafe { meta.as_ref() }).unwrap();
    assert_eq!(crypto.inspect_dynamic(dyn_val.clone()), dyn_val);

    // View props, including a `Value` prop that must not be double-wrapped into `Bytes`.
    let meta_items = [NvValue::i64(1), NvValue::from_str("two")];
    let chapters = encode_to_vec(&vec![10i32, 20]).unwrap();
    let entries = [
        NvMapEntry::new("source_url", NvValue::from_str("https://nv.dev/v.mp4")),
        NvMapEntry::new("muted", NvValue::bool(true)),
        NvMapEntry::new("quality", NvValue::i64(VideoQuality::Uhd4k.as_u32() as i64)),
        NvMapEntry::new("drm_key", NvValue::from_bytes(&[5, 6])),
        NvMapEntry::new("chapters", NvValue::from_bytes(&chapters)),
        NvMapEntry::new("metadata", NvValue::array(&meta_items)),
    ];
    let decoded = VideoSurfaceProps::decode_props(unsafe { NvMapRef::from_slice(&entries) }).unwrap();
    assert_eq!(decoded.source_url, "https://nv.dev/v.mp4");
    assert!(decoded.muted);
    assert_eq!(decoded.playback_rate, 1.0);
    assert_eq!(decoded.quality, VideoQuality::Uhd4k);
    assert_eq!(decoded.poster_url, None);
    assert_eq!(decoded.drm_key, vec![5, 6]);
    assert_eq!(decoded.chapters, vec![10, 20]);
    let meta_arr = NvValue::array(&meta_items);
    assert_eq!(
        decoded.metadata.as_bytes(),
        nativeview_abi::encode_bin_value_to_vec(unsafe { meta_arr.as_ref() }).unwrap()
    );

    let mut batch = EventBatchBuf::new();
    let (surf, node, ts) = (SurfaceId::new(1, 1), NodeId::new(2, 1), TimestampUs(333));
    emit_video_surface_on_progress(surf, node, ts, 1200, u64::MAX, &mut batch).unwrap();
    let validated = batch.as_validated();
    assert_eq!(validated.len(), 1);
    let ev = validated.get(0).unwrap();
    assert!(ev.is_custom());
    assert_eq!((ev.surface(), ev.node(), ev.timestamp()), (surf, node, ts));
    assert_eq!(ev.custom_name(), "on_progress");
    let decoded_ev = decode_bin_arg::<VideoSurfaceOnProgressEvent>(ev.custom_data()).unwrap();
    assert_eq!((decoded_ev.position_ms, decoded_ev.duration_ms), (1200, u64::MAX));
    println!("realistic hybrid e2e ok");
}
