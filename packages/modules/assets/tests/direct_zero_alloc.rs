//! Zero-allocation steady-state wire dispatch & async round-trip verification for `nativeview-assets`.

use std::sync::mpsc;
use std::time::Duration;

use nativeview_assets::direct::DirectAssetsEngine;
use nativeview_assets::spec::wire::{dispatch_assets_wire, dispatch_assets_wire_async};
use nativeview_assets::spec::{
    AssetPayload, AssetSourceConfig, AssetSourceHandle, AssetsHybrid,
    NV_MOD_ASSETS_METHOD_CLOSE_SOURCE, NV_MOD_ASSETS_METHOD_LOAD, NV_MOD_ASSETS_METHOD_LOAD_ASYNC,
    NV_MOD_ASSETS_METHOD_OPEN_SOURCE, NV_MOD_ASSETS_METHOD_VALIDATE_REL_PATH,
};
use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn assets_wire_dispatch_roundtrips_sync_and_async_and_guards_zero_alloc() {
    let dir = std::env::temp_dir().join(format!("nv_assets_direct_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("icons")).unwrap();
    std::fs::write(dir.join("icons/logo.txt"), b"nativeview-direct").unwrap();

    let mut engine = DirectAssetsEngine::new();

    // Positive control: CountingAlloc must observe heap allocations.
    let (_, probe) = count_allocs(|| {
        let v = vec![1u8; 64];
        std::hint::black_box(&v);
    });
    assert!(probe > 0, "CountingAlloc positive control must observe allocations");

    // 1. Steady-state zero-alloc sync wire path (`validate_rel_path` x32).
    let valid_path = b"icons/logo.png";
    let (_, allocs) = count_allocs(|| {
        for _ in 0..32 {
            engine.validate_rel_path("icons/logo.png").unwrap();
            let mut reply_len = 0usize;
            dispatch_assets_wire(
                &mut engine,
                NV_MOD_ASSETS_METHOD_VALIDATE_REL_PATH,
                valid_path,
                |reply| reply_len += reply.len(),
            )
            .unwrap();
            assert_eq!(reply_len, 0);
        }
    });
    assert_eq!(allocs, 0, "validate_rel_path wire dispatch must allocate 0 bytes");

    // 2. Open source via sync wire dispatch.
    let mut req = ByteWriter::new();
    AssetSourceConfig {
        root_dir: Some(dir.to_string_lossy().into_owned()),
        cache_dir: None,
        cache_max_bytes: 0,
        max_asset_bytes: 0,
        allow_loopback: false,
    }
    .encode(&mut req)
    .unwrap();

    let mut source = AssetSourceHandle(0);
    dispatch_assets_wire(
        &mut engine,
        NV_MOD_ASSETS_METHOD_OPEN_SOURCE,
        req.as_slice(),
        |reply| {
            let mut r = ByteReader::new(reply);
            source = AssetSourceHandle::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    assert_ne!(source.raw(), 0);
    assert_eq!(engine.live_source_count(), 1);

    // 3. Load synchronously via wire dispatch.
    req.clear();
    source.encode(&mut req).unwrap();
    req.put_str("asset://icons/logo.txt").unwrap();
    req.put_u32(0).unwrap();

    let mut payload = AssetPayload {
        bytes: Vec::new(),
        mime_hint: String::new(),
    };
    dispatch_assets_wire(&mut engine, NV_MOD_ASSETS_METHOD_LOAD, req.as_slice(), |reply| {
        let mut r = ByteReader::new(reply);
        payload = AssetPayload::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    assert_eq!(payload.bytes, b"nativeview-direct");
    assert_eq!(payload.mime_hint, "text/plain");

    // 4. Load asynchronously via EXT-2 async wire dispatch.
    let (tx, rx) = mpsc::channel();
    dispatch_assets_wire_async(
        &mut engine,
        42,
        NV_MOD_ASSETS_METHOD_LOAD_ASYNC,
        req.as_slice(),
        Box::new(move |res| {
            let _ = tx.send(res.map(|b| b.to_vec()));
        }),
    );
    let async_reply = rx
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .expect("load_async ok");
    let mut r = ByteReader::new(&async_reply);
    let async_payload = AssetPayload::decode(&mut r).unwrap();
    r.finish().unwrap();
    assert_eq!(async_payload.bytes, b"nativeview-direct");
    assert_eq!(async_payload.mime_hint, "text/plain");

    // 5. Close source via wire dispatch and confirm double-close fails.
    req.clear();
    source.encode(&mut req).unwrap();
    dispatch_assets_wire(
        &mut engine,
        NV_MOD_ASSETS_METHOD_CLOSE_SOURCE,
        req.as_slice(),
        |_| {},
    )
    .unwrap();
    assert!(dispatch_assets_wire(
        &mut engine,
        NV_MOD_ASSETS_METHOD_CLOSE_SOURCE,
        req.as_slice(),
        |_| {},
    )
    .is_err());
    assert_eq!(engine.live_source_count(), 0);

    let _ = std::fs::remove_dir_all(&dir);
}
