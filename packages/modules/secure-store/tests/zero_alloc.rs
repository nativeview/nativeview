//! Per-thread `CountingAlloc` zero-allocation guard for `nve-secure-store` across
//! `ServiceSlots`, Direct C-ABI (`DirectSecureStoreClient`), and Zero-Waste Wire dispatch.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::Arc;

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{NveModStatus, SurfaceToken};
use nve_host_services::{
    HandlerReply, HostEvent, HostServiceProvider, InvokeResult, ServiceError, ServiceSlotsBuilder,
};
use nve_secure_store::generated::wire::{dispatch_secure_store_wire, WireSecureStoreClient};
use nve_secure_store::generated::SecureStoreBackend as GeneratedSecureStoreBackend;
use nve_secure_store::{
    box_secure_store_backend_host_ops, dispatch_host_service, validate_key,
    DirectSecureStoreClient, SecureStoreBackend, SecureStoreClient, METHOD_DELETE, METHOD_GET,
    METHOD_SET, SERVICE_SECURE_STORE,
};

struct CountingAlloc;

thread_local! {
    static TRACK_THREAD: Cell<bool> = const { Cell::new(false) };
    static THREAD_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: Delegates directly to `System` while counting heap allocations on the tracked thread.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = TRACK_THREAD.try_with(|flag| {
            if flag.get() {
                let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get() + 1));
            }
        });
        // SAFETY: Forwarded unchanged to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` and `layout` came from `System::alloc`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn count_thread_allocs<F: FnOnce() -> R, R>(f: F) -> (R, usize) {
    THREAD_ALLOCS.with(|c| c.set(0));
    TRACK_THREAD.with(|flag| flag.set(true));
    let out = f();
    TRACK_THREAD.with(|flag| flag.set(false));
    (out, THREAD_ALLOCS.with(|c| c.get()))
}

struct NoAllocSecureStore;

impl SecureStoreBackend for NoAllocSecureStore {
    fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, ServiceError> {
        validate_key(service, account)?;
        Ok(None)
    }

    fn set(&self, service: &str, account: &str, _secret: &[u8]) -> Result<(), ServiceError> {
        validate_key(service, account)?;
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> Result<bool, ServiceError> {
        validate_key(service, account)?;
        Ok(true)
    }
}

struct GenAdapter(Arc<NoAllocSecureStore>);

impl GeneratedSecureStoreBackend for GenAdapter {
    fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, NveModStatus> {
        self.0.get(service, account).map_err(NveModStatus::from)
    }
    fn set(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), NveModStatus> {
        self.0
            .set(service, account, secret)
            .map_err(NveModStatus::from)
    }
    fn delete(&self, service: &str, account: &str) -> Result<bool, NveModStatus> {
        self.0.delete(service, account).map_err(NveModStatus::from)
    }
}

struct InlineWireTransport(GenAdapter);

impl ByteTransport for InlineWireTransport {
    fn call_sync(
        &self,
        _service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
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

struct WireOnlyProvider(Arc<NoAllocSecureStore>);

impl HostServiceProvider for WireOnlyProvider {
    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        _request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        if service_id != SERVICE_SECURE_STORE {
            return Err(ServiceError::Unsupported);
        }
        match dispatch_host_service(self.0.as_ref(), method_id, request)? {
            HandlerReply::Ready(buf) => Ok(InvokeResult::Ready(buf)),
            HandlerReply::Pending => Err(ServiceError::Unsupported),
        }
    }

    fn channel_publish(&self, _: u32, _: bool, _: &[u8]) -> Result<(), ServiceError> {
        Ok(())
    }

    fn poll_host_events(&self) -> Vec<HostEvent> {
        Vec::new()
    }
}

#[test]
fn secure_store_service_slots_direct_c_abi_and_wire_are_zero_alloc() {
    let (_, probe) = count_thread_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let backend = Arc::new(NoAllocSecureStore);
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn SecureStoreBackend>(backend.clone())
        .build();
    let owned_ops = box_secure_store_backend_host_ops(backend.clone());
    let direct = DirectSecureStoreClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireSecureStoreClient::new(InlineWireTransport(GenAdapter(backend.clone())));
    let wire_provider = WireOnlyProvider(backend.clone());
    let client = SecureStoreClient::new(&wire_provider);

    let key_req = nve_abi::codec::with_stack_writer::<64, _>(
        |w| {
            nve_abi::codec::ByteSink::put_str(w, "app.nve")?;
            nve_abi::codec::ByteSink::put_str(w, "tok")
        },
        |b| b.to_vec(),
    )
    .unwrap();
    let set_req = nve_abi::codec::with_stack_writer::<64, _>(
        |w| {
            nve_abi::codec::ByteSink::put_str(w, "app.nve")?;
            nve_abi::codec::ByteSink::put_str(w, "tok")?;
            nve_abi::codec::ByteSink::put_bytes(w, b"secret")
        },
        |b| b.to_vec(),
    )
    .unwrap();

    let (_, allocs) = count_thread_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<dyn SecureStoreBackend>().unwrap();
            assert_eq!(svc.get(black_box("app.nve"), black_box("tok")).unwrap(), None);
            svc.set(black_box("app.nve"), black_box("tok"), black_box(b"secret"))
                .unwrap();
            assert!(svc.delete(black_box("app.nve"), black_box("tok")).unwrap());

            assert_eq!(direct.get(black_box("app.nve"), black_box("tok")).unwrap(), None);
            direct
                .set(black_box("app.nve"), black_box("tok"), black_box(b"secret"))
                .unwrap();
            assert!(direct.delete(black_box("app.nve"), black_box("tok")).unwrap());

            assert_eq!(wire.get(black_box("app.nve"), black_box("tok")).unwrap(), None);
            wire.set(black_box("app.nve"), black_box("tok"), black_box(b"secret"))
                .unwrap();
            assert!(wire.delete(black_box("app.nve"), black_box("tok")).unwrap());

            assert_eq!(
                client.get(black_box("app.nve"), black_box("tok")).unwrap(),
                None
            );
            client
                .set(black_box("app.nve"), black_box("tok"), black_box(b"secret"))
                .unwrap();
            assert!(client.delete(black_box("app.nve"), black_box("tok")).unwrap());

            let HandlerReply::Ready(get_buf) =
                dispatch_host_service(backend.as_ref(), METHOD_GET, black_box(&key_req)).unwrap()
            else {
                panic!("expected Ready");
            };
            assert!(get_buf.is_inline());
            assert_eq!(get_buf.as_slice(), &[0u8]);
            assert_eq!(
                dispatch_host_service(backend.as_ref(), METHOD_SET, black_box(&set_req)).unwrap(),
                HandlerReply::empty()
            );
            let HandlerReply::Ready(del_buf) =
                dispatch_host_service(backend.as_ref(), METHOD_DELETE, black_box(&key_req))
                    .unwrap()
            else {
                panic!("expected Ready");
            };
            assert!(del_buf.is_inline());
            assert_eq!(del_buf.as_slice(), &[1u8]);
        }
    });
    assert_eq!(
        allocs, 0,
        "secure-store steady-state ServiceSlots/Direct/Wire/HostServiceByteTransport dispatch must do 0 heap allocations"
    );
}
