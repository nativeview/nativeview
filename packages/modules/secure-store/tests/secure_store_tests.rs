use std::sync::Arc;

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{NveModStatus, SurfaceToken};
use nve_host_services::{ServiceError, ServiceSlotsBuilder};
use nve_secure_store::generated::wire::{dispatch_secure_store_wire, WireSecureStoreClient};
use nve_secure_store::generated::SecureStoreBackend as GeneratedSecureStoreBackend;
use nve_secure_store::{
    box_secure_store_backend_host_ops, validate_key, DirectSecureStoreClient, MemorySecureStore,
    NativeSecureStore, SecureStoreBackend, METHOD_DELETE, METHOD_GET, METHOD_SET,
    NVE_MOD_SECURE_STORE_SERVICE_ID,
};

struct GenAdapter<B: SecureStoreBackend + ?Sized>(Arc<B>);

impl<B: SecureStoreBackend + ?Sized> GeneratedSecureStoreBackend for GenAdapter<B> {
    fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, NveModStatus> {
        validate_key(service, account).map_err(NveModStatus::from)?;
        match self.0.get(service, account) {
            Ok(v) => Ok(v),
            Err(ServiceError::NotFound) => Ok(None),
            Err(e) => Err(NveModStatus::from(e)),
        }
    }
    fn set(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), NveModStatus> {
        validate_key(service, account).map_err(NveModStatus::from)?;
        self.0
            .set(service, account, secret)
            .map_err(NveModStatus::from)
    }
    fn delete(&self, service: &str, account: &str) -> Result<bool, NveModStatus> {
        validate_key(service, account).map_err(NveModStatus::from)?;
        match self.0.delete(service, account) {
            Ok(v) => Ok(v),
            Err(ServiceError::NotFound) => Ok(false),
            Err(e) => Err(NveModStatus::from(e)),
        }
    }
}

struct DirectWireLoopback<B: SecureStoreBackend + ?Sized>(GenAdapter<B>);

impl<B: SecureStoreBackend + ?Sized> ByteTransport for DirectWireLoopback<B> {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id != NVE_MOD_SECURE_STORE_SERVICE_ID.0 {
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
        .set::<dyn SecureStoreBackend>(store.clone())
        .build();
    let handle = slots
        .get::<dyn SecureStoreBackend>()
        .expect("secure_store slot");
    assert_eq!(handle.get("app.nve", "token").unwrap(), None);
    handle
        .set("app.nve", "raw", &[0x00, 0xFF, 0x10, 0x20])
        .unwrap();
    assert_eq!(
        handle.get("app.nve", "raw").unwrap(),
        Some(vec![0x00, 0xFF, 0x10, 0x20])
    );
    assert!(matches!(
        handle.get("", "token"),
        Err(ServiceError::InvalidArg(_))
    ));
    assert!(matches!(
        handle.get("app.nve", ""),
        Err(ServiceError::InvalidArg(_))
    ));

    // Direct C-ABI host ops.
    let owned_ops = box_secure_store_backend_host_ops(store.clone());
    let direct = DirectSecureStoreClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    direct.set("slot.svc", "acct", b"val").unwrap();
    assert_eq!(
        direct.get("slot.svc", "acct").unwrap(),
        Some(b"val".to_vec())
    );
    assert_eq!(direct.get("", "acct"), Err(NveModStatus::InvalidArg));
    assert!(direct.delete("slot.svc", "acct").unwrap());
    assert!(!direct.delete("slot.svc", "acct").unwrap());

    // Wire ByteTransport loopback.
    let wire = WireSecureStoreClient::new(DirectWireLoopback(GenAdapter(store.clone())));
    wire.set("svc.wire", "user", b"tok-123").unwrap();
    assert_eq!(
        wire.get("svc.wire", "user").unwrap(),
        Some(b"tok-123".to_vec())
    );
    assert!(wire.delete("svc.wire", "user").unwrap());
    assert!(!wire.delete("svc.wire", "user").unwrap());

    // Adversarial wire fuzz never panics.
    let adapter = GenAdapter(store);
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
            let _ = dispatch_secure_store_wire(&adapter, method, &buf, |_| {});
        }
    }
}

#[test]
fn native_secure_store_validates_keys_and_adapters_normalize_not_found() {
    let native = Arc::new(NativeSecureStore::new());
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn SecureStoreBackend>(native.clone())
        .build();
    let handle = slots
        .get::<dyn SecureStoreBackend>()
        .expect("secure_store slot");
    let owned_ops = box_secure_store_backend_host_ops(native);
    let direct = DirectSecureStoreClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");

    for (svc, acct) in [("", "acct"), ("svc", ""), ("", "")] {
        assert!(matches!(
            handle.get(svc, acct),
            Err(ServiceError::InvalidArg(_))
        ));
        assert!(matches!(
            handle.set(svc, acct, b"v"),
            Err(ServiceError::InvalidArg(_))
        ));
        assert!(matches!(
            handle.delete(svc, acct),
            Err(ServiceError::InvalidArg(_))
        ));
        assert_eq!(direct.get(svc, acct), Err(NveModStatus::InvalidArg));
        assert_eq!(direct.set(svc, acct, b"v"), Err(NveModStatus::InvalidArg));
        assert_eq!(direct.delete(svc, acct), Err(NveModStatus::InvalidArg));
    }

    struct AlwaysNotFoundBackend;
    impl SecureStoreBackend for AlwaysNotFoundBackend {
        fn get(&self, _: &str, _: &str) -> Result<Option<Vec<u8>>, ServiceError> {
            Err(ServiceError::NotFound)
        }
        fn set(&self, _: &str, _: &str, _: &[u8]) -> Result<(), ServiceError> {
            Ok(())
        }
        fn delete(&self, _: &str, _: &str) -> Result<bool, ServiceError> {
            Err(ServiceError::NotFound)
        }
    }

    let nf = Arc::new(AlwaysNotFoundBackend);
    let nf_ops = box_secure_store_backend_host_ops(nf.clone());
    let nf_direct = DirectSecureStoreClient::from_owned_ops(&nf_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    assert_eq!(nf_direct.get("app.nve", "missing").unwrap(), None);
    assert!(!nf_direct.delete("app.nve", "missing").unwrap());

    let nf_wire = WireSecureStoreClient::new(DirectWireLoopback(GenAdapter(nf)));
    assert_eq!(nf_wire.get("app.nve", "missing").unwrap(), None);
    assert!(!nf_wire.delete("app.nve", "missing").unwrap());
}
