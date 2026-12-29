//! Zero-allocation steady-state wire dispatch & async round-trip verification for `nativeview-vault`.

use std::sync::mpsc;

use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode, SliceWriter};
use nativeview_test_support::count_allocs;
use nativeview_vault::direct::DirectVaultEngine;
use nativeview_vault::spec::wire::{dispatch_vault_wire, dispatch_vault_wire_async};
use nativeview_vault::spec::{
    KdfParams, KdfPreset, MasterKeyHandle, NV_MOD_VAULT_METHOD_DESTROY_KEY,
    NV_MOD_VAULT_METHOD_EXPORT_RECOVERY_KEY, NV_MOD_VAULT_METHOD_GENERATE_KEY,
    NV_MOD_VAULT_METHOD_IMPORT_RECOVERY_KEY, NV_MOD_VAULT_METHOD_KDF_PARAMS,
    NV_MOD_VAULT_METHOD_OPEN_PORTABLE, NV_MOD_VAULT_METHOD_OPEN_WITH_KEY,
    NV_MOD_VAULT_METHOD_SEAL_PORTABLE, NV_MOD_VAULT_METHOD_SEAL_WITH_KEY,
};

nativeview_test_support::install_counting_allocator!();

#[test]
fn vault_wire_dispatch_roundtrips_sync_and_async_and_guards_zero_alloc() {
    let mut engine = DirectVaultEngine::new();

    // Positive control: CountingAlloc must observe heap allocations.
    let (_, probe) = count_allocs(|| {
        let v = vec![1u8; 64];
        std::hint::black_box(&v);
    });
    assert!(probe > 0, "CountingAlloc positive control must observe allocations");

    // 1. Steady-state zero-alloc sync wire path (`kdf_params` x32 on stack buffer).
    let mut stack_req = [0u8; 16];
    let req_len = {
        let mut w = SliceWriter::new(&mut stack_req);
        KdfPreset::Standard.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut got_params = KdfParams {
        mem_kib: 0,
        iterations: 0,
        parallelism: 0,
    };
    let (_, allocs) = count_allocs(|| {
        for _ in 0..32 {
            dispatch_vault_wire(
                &mut engine,
                NV_MOD_VAULT_METHOD_KDF_PARAMS,
                &stack_req[..req_len],
                |reply| {
                    let mut r = ByteReader::new(reply);
                    got_params = KdfParams::decode(&mut r).unwrap();
                    r.finish().unwrap();
                },
            )
            .unwrap();
        }
    });
    assert_eq!(allocs, 0, "kdf_params wire dispatch must allocate 0 bytes");
    assert_eq!(got_params.mem_kib, 64 * 1024);
    assert_eq!(got_params.iterations, 3);
    assert_eq!(got_params.parallelism, 1);

    // 2. Generate key handle, export recovery key, import into a second handle, seal & open across handles.
    let mut h1 = MasterKeyHandle(0);
    dispatch_vault_wire(&mut engine, NV_MOD_VAULT_METHOD_GENERATE_KEY, &[], |reply| {
        let mut r = ByteReader::new(reply);
        h1 = MasterKeyHandle::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    assert_ne!(h1.raw(), 0);
    assert_eq!(engine.live_key_count(), 1);

    let mut req = ByteWriter::new();
    h1.encode(&mut req).unwrap();
    let mut recovery = String::new();
    dispatch_vault_wire(
        &mut engine,
        NV_MOD_VAULT_METHOD_EXPORT_RECOVERY_KEY,
        req.as_slice(),
        |reply| {
            recovery = std::str::from_utf8(reply).unwrap().to_owned();
        },
    )
    .unwrap();
    assert!(recovery.starts_with("NVVK-"));

    let mut h2 = MasterKeyHandle(0);
    dispatch_vault_wire(
        &mut engine,
        NV_MOD_VAULT_METHOD_IMPORT_RECOVERY_KEY,
        recovery.as_bytes(),
        |reply| {
            let mut r = ByteReader::new(reply);
            h2 = MasterKeyHandle::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    assert_eq!(engine.live_key_count(), 2);

    req.clear();
    h1.encode(&mut req).unwrap();
    req.put_str("notes").unwrap();
    req.put_bytes(b"aad-v1").unwrap();
    req.put_bytes(b"classified-payload").unwrap();
    let mut envelope = Vec::new();
    dispatch_vault_wire(
        &mut engine,
        NV_MOD_VAULT_METHOD_SEAL_WITH_KEY,
        req.as_slice(),
        |reply| envelope.extend_from_slice(reply),
    )
    .unwrap();
    assert!(envelope.starts_with(b"NVVT"));

    req.clear();
    h2.encode(&mut req).unwrap();
    req.put_str("notes").unwrap();
    req.put_bytes(b"aad-v1").unwrap();
    req.put_bytes(&envelope).unwrap();
    let mut opened = Vec::new();
    dispatch_vault_wire(
        &mut engine,
        NV_MOD_VAULT_METHOD_OPEN_WITH_KEY,
        req.as_slice(),
        |reply| opened.extend_from_slice(reply),
    )
    .unwrap();
    assert_eq!(opened, b"classified-payload");

    // Wrong domain fails authentication (PermissionDenied).
    req.clear();
    h2.encode(&mut req).unwrap();
    req.put_str("wrong-domain").unwrap();
    req.put_bytes(b"aad-v1").unwrap();
    req.put_bytes(&envelope).unwrap();
    assert!(dispatch_vault_wire(
        &mut engine,
        NV_MOD_VAULT_METHOD_OPEN_WITH_KEY,
        req.as_slice(),
        |_| unreachable!()
    )
    .is_err());

    // 3. EXT-2 async off-UI Argon2id portable seal + open.
    req.clear();
    req.put_str("strong-passphrase").unwrap();
    KdfPreset::FastForTests.encode(&mut req).unwrap();
    req.put_bytes(b"transfer-v1").unwrap();
    req.put_bytes(b"portable-secret").unwrap();
    let (tx, rx) = mpsc::channel();
    dispatch_vault_wire_async(
        &mut engine,
        101,
        NV_MOD_VAULT_METHOD_SEAL_PORTABLE,
        req.as_slice(),
        Box::new(move |res| {
            let _ = tx.send(res.map(|b| b.to_vec()));
        }),
    );
    let bundle = rx.recv().unwrap().expect("seal_portable ok");
    assert!(bundle.starts_with(b"NVVT"));

    req.clear();
    req.put_str("strong-passphrase").unwrap();
    req.put_bytes(b"transfer-v1").unwrap();
    req.put_bytes(&bundle).unwrap();
    let (tx2, rx2) = mpsc::channel();
    dispatch_vault_wire_async(
        &mut engine,
        102,
        NV_MOD_VAULT_METHOD_OPEN_PORTABLE,
        req.as_slice(),
        Box::new(move |res| {
            let _ = tx2.send(res.map(|b| b.to_vec()));
        }),
    );
    let decrypted = rx2.recv().unwrap().expect("open_portable ok");
    assert_eq!(decrypted, b"portable-secret");

    // 4. Destroy key handles and confirm valid + invalid HandleTable lookups/removals do 0 allocs.
    let mut handle_buf = [0u8; 16];
    let h1_len = {
        let mut w = SliceWriter::new(&mut handle_buf);
        h1.encode(&mut w).unwrap();
        w.written().len()
    };
    let (_, destroy_allocs) = count_allocs(|| {
        // Valid handle removal via HandleTable::remove.
        dispatch_vault_wire(
            &mut engine,
            NV_MOD_VAULT_METHOD_DESTROY_KEY,
            &handle_buf[..h1_len],
            |_| {},
        )
        .unwrap();
        // Double-destroy (NullHandle) and invalid lookup (NullHandle) also do 0 allocs.
        assert!(dispatch_vault_wire(
            &mut engine,
            NV_MOD_VAULT_METHOD_DESTROY_KEY,
            &handle_buf[..h1_len],
            |_| {},
        )
        .is_err());
        assert!(dispatch_vault_wire(
            &mut engine,
            NV_MOD_VAULT_METHOD_EXPORT_RECOVERY_KEY,
            &handle_buf[..h1_len],
            |_| {},
        )
        .is_err());
        std::hint::black_box(engine.live_key_count() + engine.live_vault_count())
    });
    assert_eq!(
        destroy_allocs, 0,
        "HandleTable lookup/removal and NullHandle errors must allocate 0 bytes (saw {destroy_allocs})"
    );

    req.clear();
    h2.encode(&mut req).unwrap();
    dispatch_vault_wire(&mut engine, NV_MOD_VAULT_METHOD_DESTROY_KEY, req.as_slice(), |_| {})
        .unwrap();
    assert!(dispatch_vault_wire(
        &mut engine,
        NV_MOD_VAULT_METHOD_DESTROY_KEY,
        req.as_slice(),
        |_| {}
    )
    .is_err());
    assert_eq!(engine.live_key_count(), 0);
}
