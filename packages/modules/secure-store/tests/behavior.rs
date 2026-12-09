use std::sync::Arc;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_host_services::ServiceSlotsBuilder;
use nativeview_secure_store::spec::wire::{dispatch_secure_store_wire, WireSecureStoreClient};
use nativeview_secure_store::spec::SecureStoreChecked;
use nativeview_secure_store::{
    box_secure_store_host_ops, DirectSecureStoreClient, MemorySecureStore, NativeSecureStore,
    SecureStoreBackend, SecureStoreService, METHOD_DELETE, METHOD_GET, METHOD_SET,
    NV_MOD_SECURE_STORE_SERVICE_ID,
};

struct DirectWireLoopback<B: SecureStoreBackend + ?Sized>(SecureStoreChecked<Arc<B>>);

impl<B: SecureStoreBackend + ?Sized> ByteTransport for DirectWireLoopback<B> {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id != NV_MOD_SECURE_STORE_SERVICE_ID.0 {
            return Err(TransportError::Unsupported);
        }
        dispatch_secure_store_wire(&self.0, method_id, req, on_reply)
    }

    fn call_async(
        &self,
        _service_id: u32,
        _method_id: u32,
        _req: &[u8],
        on_done: TransportDoneFn,
    ) {
        on_done(Err(TransportError::Unsupported));
    }
}

#[test]
fn secure_store_memory_direct_c_abi_wire_and_fuzz() {
    let store = Arc::new(MemorySecureStore::new());

    // ServiceSlots single-binary dispatch.
    let slots = ServiceSlotsBuilder::new()
        .set::<SecureStoreService>(Arc::new(SecureStoreService::new(store.clone())))
        .build();
    let handle = slots
        .get::<SecureStoreService>()
        .expect("secure_store slot");
    assert_eq!(handle.get("app.nv", "token").unwrap(), None);
    handle
        .set("app.nv", "raw", &[0x00, 0xFF, 0x10, 0x20])
        .unwrap();
    assert_eq!(
        handle.get("app.nv", "raw").unwrap(),
        Some(vec![0x00, 0xFF, 0x10, 0x20])
    );
    assert_eq!(handle.get("", "token"), Err(NvModStatus::InvalidArg));
    assert_eq!(handle.get("app.nv", ""), Err(NvModStatus::InvalidArg));

    // Direct C-ABI host ops.
    let owned_ops = box_secure_store_host_ops(store.clone());
    let direct = DirectSecureStoreClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    direct.set("slot.svc", "acct", b"val").unwrap();
    assert_eq!(
        direct.get("slot.svc", "acct").unwrap(),
        Some(b"val".to_vec())
    );
    assert_eq!(direct.get("", "acct"), Err(NvModStatus::InvalidArg));
    assert!(direct.delete("slot.svc", "acct").unwrap());
    assert!(!direct.delete("slot.svc", "acct").unwrap());

    // Wire ByteTransport loopback.
    let wire = WireSecureStoreClient::new(DirectWireLoopback(SecureStoreChecked(store.clone())));
    wire.set("svc.wire", "user", b"tok-123").unwrap();
    assert_eq!(
        wire.get("svc.wire", "user").unwrap(),
        Some(b"tok-123".to_vec())
    );
    assert!(wire.delete("svc.wire", "user").unwrap());
    assert!(!wire.delete("svc.wire", "user").unwrap());

    // Adversarial wire fuzz never panics.
    let checked = SecureStoreChecked(store);
    let mut seed: u64 = 0x5EC0_4E57_5EED_0003;
    let mut next_u8 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed & 0xFF) as u8
    };
    for i in 0..512 {
        let len = i % 64;
        let buf: Vec<u8> = (0..len).map(|_| next_u8()).collect();
        for method in [METHOD_GET, METHOD_SET, METHOD_DELETE, 99] {
            let _ = dispatch_secure_store_wire(&checked, method, &buf, |_| {});
        }
    }
}

#[test]
fn native_secure_store_validates_keys_and_adapters_normalize_not_found() {
    let native = Arc::new(NativeSecureStore::new());
    let slots = ServiceSlotsBuilder::new()
        .set::<SecureStoreService>(Arc::new(SecureStoreService::new(native.clone())))
        .build();
    let handle = slots
        .get::<SecureStoreService>()
        .expect("secure_store slot");
    let owned_ops = box_secure_store_host_ops(native);
    let direct = DirectSecureStoreClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");

    for (svc, acct) in [("", "acct"), ("svc", ""), ("", "")] {
        assert_eq!(handle.get(svc, acct), Err(NvModStatus::InvalidArg));
        assert_eq!(handle.set(svc, acct, b"v"), Err(NvModStatus::InvalidArg));
        assert_eq!(handle.delete(svc, acct), Err(NvModStatus::InvalidArg));
        assert_eq!(direct.get(svc, acct), Err(NvModStatus::InvalidArg));
        assert_eq!(direct.set(svc, acct, b"v"), Err(NvModStatus::InvalidArg));
        assert_eq!(direct.delete(svc, acct), Err(NvModStatus::InvalidArg));
    }

    struct AlwaysNotFoundBackend;
    impl SecureStoreBackend for AlwaysNotFoundBackend {
        fn get(&self, _: &str, _: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
            Err(NvModStatus::NotFound)
        }
        fn set(&self, _: &str, _: &str, _: &[u8]) -> Result<(), NvModStatus> {
            Ok(())
        }
        fn delete(&self, _: &str, _: &str) -> Result<bool, NvModStatus> {
            Err(NvModStatus::NotFound)
        }
    }

    let nf = Arc::new(AlwaysNotFoundBackend);
    let nf_ops = box_secure_store_host_ops(nf.clone());
    let nf_direct = DirectSecureStoreClient::from_owned_ops(&nf_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    assert_eq!(nf_direct.get("app.nv", "missing").unwrap(), None);
    assert!(!nf_direct.delete("app.nv", "missing").unwrap());

    let nf_wire = WireSecureStoreClient::new(DirectWireLoopback(SecureStoreChecked(nf)));
    assert_eq!(nf_wire.get("app.nv", "missing").unwrap(), None);
    assert!(!nf_wire.delete("app.nv", "missing").unwrap());
}

#[cfg(all(feature = "native", target_os = "macos"))]
#[test]
fn native_macos_keychain_is_nonblocking_and_roundtrips_owned_item() {
    let store = NativeSecureStore::new();
    let svc = format!("dev.nativeview.secure-store.test.{}", std::process::id());
    let acct = "nonblocking-roundtrip";

    // Ensure clean slate, then verify Data Protection Keychain probe + non-interactive legacy
    // fallback round-trips (missing, insert, overwrite, empty payload, binary payload, delete,
    // idempotent second delete) without blocking on SecurityAgent.
    let _ = store.delete(&svc, acct);
    assert_eq!(store.delete(&svc, acct), Ok(false));
    assert_eq!(store.get(&svc, acct), Ok(None));

    match store.set(&svc, acct, b"secret-v1") {
        Ok(()) => {
            assert_eq!(store.get(&svc, acct), Ok(Some(b"secret-v1".to_vec())));
            store.set(&svc, acct, b"secret-v2").expect("overwrite");
            assert_eq!(store.get(&svc, acct), Ok(Some(b"secret-v2".to_vec())));
            store.set(&svc, acct, b"").expect("empty secret");
            assert_eq!(store.get(&svc, acct), Ok(Some(Vec::new())));
            store
                .set(&svc, acct, &[0x00, 0xFF, 0x01, 0x42])
                .expect("binary secret");
            assert_eq!(
                store.get(&svc, acct),
                Ok(Some(vec![0x00, 0xFF, 0x01, 0x42]))
            );
            assert_eq!(store.delete(&svc, acct), Ok(true));
            assert_eq!(store.delete(&svc, acct), Ok(false));
            assert_eq!(store.get(&svc, acct), Ok(None));
        }
        // In a locked/headless CI keychain, non-blocking PermissionDenied is also valid (never hangs).
        Err(NvModStatus::PermissionDenied) => {}
        Err(other) => panic!("unexpected macOS keychain error: {other:?}"),
    }
}
