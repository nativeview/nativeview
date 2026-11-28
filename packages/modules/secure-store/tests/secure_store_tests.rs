use std::sync::Arc;

use nve_abi::{NveHostStatus, NveModStatus, SurfaceToken};
use nve_host_services::{
    FfiHostServices, HandlerReply, HostCallbackBridge, HostServiceRegistry, MemoryHostServices,
    ServiceError, ServiceSlotsBuilder,
};
use nve_secure_store::generated::SecureStoreBackend as GeneratedSecureStoreBackend;
use nve_secure_store::{
    box_secure_store_backend_host_ops, dispatch_host_service, DirectSecureStoreClient,
    MemorySecureStore, NativeSecureStore, SecureStoreBackend, SecureStoreClient, METHOD_DELETE,
    METHOD_GET, METHOD_SET, SERVICE_SECURE_STORE,
};

#[test]
fn secure_store_memory_c_abi_validation_direct_and_fuzz() {
    let store = Arc::new(MemorySecureStore::new());
    let mem = MemoryHostServices::new().with_handler_arc(store.clone());
    let client = SecureStoreClient::new(&mem);

    assert_eq!(client.get("app.nve", "token").unwrap(), None);
    client.set("app.nve", "raw", &[0x00, 0xFF, 0x10, 0x20]).unwrap();
    assert_eq!(
        client.get("app.nve", "raw").unwrap(),
        Some(vec![0x00, 0xFF, 0x10, 0x20])
    );
    client.set_string("app.nve", "token", "s3cr3t-jwt").unwrap();
    assert_eq!(
        client.get_string("app.nve", "token").unwrap().as_deref(),
        Some("s3cr3t-jwt")
    );
    assert!(client.delete("app.nve", "token").unwrap());
    assert!(!client.delete("app.nve", "token").unwrap());
    assert!(matches!(
        client.get("", "token"),
        Err(ServiceError::InvalidArg(_))
    ));
    assert!(matches!(
        client.get("app.nve", ""),
        Err(ServiceError::InvalidArg(_))
    ));

    mem.inject_status(
        SERVICE_SECURE_STORE,
        METHOD_GET,
        NveHostStatus::PermissionDenied,
    );
    assert_eq!(
        client.get("app.nve", "raw"),
        Err(ServiceError::PermissionDenied)
    );

    // NotFound normalization on wire path.
    mem.inject_status(SERVICE_SECURE_STORE, METHOD_GET, NveHostStatus::NotFound);
    assert_eq!(client.get("app.nve", "missing").unwrap(), None);
    mem.inject_status(SERVICE_SECURE_STORE, METHOD_DELETE, NveHostStatus::NotFound);
    assert!(!client.delete("app.nve", "missing").unwrap());

    let bridge = HostCallbackBridge::new(mem);
    let ffi = FfiHostServices::with_callbacks(bridge.callbacks());
    let ffi_client = SecureStoreClient::new(&ffi);
    ffi_client.set_string("svc.cabi", "user", "tok-123").unwrap();
    assert_eq!(
        ffi_client.get_string("svc.cabi", "user").unwrap().as_deref(),
        Some("tok-123")
    );
    assert!(ffi_client.delete("svc.cabi", "user").unwrap());
    assert!(!ffi_client.delete("svc.cabi", "user").unwrap());

    // ServiceSlots + Direct C-ABI host ops.
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn SecureStoreBackend>(store.clone())
        .build();
    let handle = slots
        .get::<dyn SecureStoreBackend>()
        .expect("secure_store slot");
    handle.set("slot.svc", "acct", b"val").unwrap();
    assert_eq!(handle.get("slot.svc", "acct").unwrap(), Some(b"val".to_vec()));

    let owned_ops = box_secure_store_backend_host_ops(store.clone());
    let direct = DirectSecureStoreClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    assert_eq!(
        direct.get("slot.svc", "acct").unwrap(),
        Some(b"val".to_vec())
    );
    assert_eq!(direct.get("", "acct"), Err(NveModStatus::InvalidArg));
    assert!(direct.delete("slot.svc", "acct").unwrap());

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
            let _ = dispatch_host_service(store.as_ref(), method, &buf);
        }
    }
}

#[test]
fn native_secure_store_validates_keys_and_adapters_normalize_not_found() {
    // 1. Direct ServiceSlots & Direct C-ABI callers on NativeSecureStore cannot bypass validate_key.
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

    // 2. WireAdapter & OwnedBackendAdapter normalize Err(ServiceError::NotFound) to Ok(None)/Ok(false).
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
    impl nve_host_services::HostServiceHandler for AlwaysNotFoundBackend {
        fn service_id(&self) -> u32 {
            SERVICE_SECURE_STORE
        }
        fn handle(
            &self,
            method_id: u32,
            _request_id: u64,
            request: &[u8],
            _done: &nve_host_services::CompletionSink,
        ) -> Result<HandlerReply, ServiceError> {
            dispatch_host_service(self, method_id, request)
        }
    }

    let nf = Arc::new(AlwaysNotFoundBackend);
    let nf_ops = box_secure_store_backend_host_ops(nf.clone());
    let nf_direct = DirectSecureStoreClient::from_owned_ops(&nf_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    assert_eq!(nf_direct.get("app.nve", "missing").unwrap(), None);
    assert!(!nf_direct.delete("app.nve", "missing").unwrap());

    let key_req = nve_abi::codec::with_stack_writer::<64, _>(
        |w| {
            nve_abi::codec::ByteSink::put_str(w, "app.nve")?;
            nve_abi::codec::ByteSink::put_str(w, "missing")
        },
        |b| b.to_vec(),
    )
    .unwrap();
    let HandlerReply::Ready(get_buf) =
        dispatch_host_service(nf.as_ref(), METHOD_GET, &key_req).unwrap()
    else {
        panic!("expected Ready");
    };
    assert_eq!(get_buf.as_slice(), &[0u8]);
    let HandlerReply::Ready(del_buf) =
        dispatch_host_service(nf.as_ref(), METHOD_DELETE, &key_req).unwrap()
    else {
        panic!("expected Ready");
    };
    assert_eq!(del_buf.as_slice(), &[0u8]);

    let reg = HostServiceRegistry::new().with_handler_arc(nf);
    let nf_client = SecureStoreClient::new(&reg);
    assert_eq!(nf_client.get("app.nve", "missing").unwrap(), None);
    assert!(!nf_client.delete("app.nve", "missing").unwrap());
}
