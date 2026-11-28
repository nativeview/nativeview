//! Per-thread `CountingAlloc` zero-allocation guard for `nve-system-env` across
//! `ServiceSlots`, Direct C-ABI (`DirectSystemEnvClient`), Zero-Waste Wire dispatch, and
//! 12-byte POD `ThemeSnapshot` byte conversion.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::Arc;

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{NveModStatus, SurfaceToken};
use nve_host_services::{
    HandlerReply, HostEvent, HostServiceProvider, InvokeResult, ServiceError, ServiceSlotsBuilder,
};
use nve_system_env::generated::wire::{dispatch_system_env_wire, WireSystemEnvClient};
use nve_system_env::generated::SystemEnvBackend as GeneratedSystemEnvBackend;
use nve_system_env::{
    box_system_env_backend_host_ops, dispatch_host_service, ColorScheme, ContrastLevel,
    DirectSystemEnvClient, LocaleSnapshot, RawThemeSnapshot, SystemEnvBackend, SystemEnvClient,
    ThemeSnapshot, METHOD_GET_THEME, SERVICE_SYSTEM_ENV,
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

struct NoAllocSystemEnv {
    theme: ThemeSnapshot,
}

impl SystemEnvBackend for NoAllocSystemEnv {
    fn get_theme(&self) -> Result<ThemeSnapshot, ServiceError> {
        Ok(self.theme)
    }

    fn get_locale(&self) -> Result<LocaleSnapshot, ServiceError> {
        Err(ServiceError::Unsupported)
    }
}

struct GenAdapter(Arc<NoAllocSystemEnv>);

impl GeneratedSystemEnvBackend for GenAdapter {
    fn get_theme(&self) -> Result<RawThemeSnapshot, NveModStatus> {
        self.0
            .get_theme()
            .map(RawThemeSnapshot::from)
            .map_err(NveModStatus::from)
    }

    fn get_locale(&self) -> Result<LocaleSnapshot, NveModStatus> {
        self.0.get_locale().map_err(NveModStatus::from)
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
        dispatch_system_env_wire(&self.0, method_id, req, on_reply)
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

struct WireOnlyProvider(Arc<NoAllocSystemEnv>);

impl HostServiceProvider for WireOnlyProvider {
    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        _request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        if service_id != SERVICE_SYSTEM_ENV {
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
fn system_env_theme_service_slots_direct_c_abi_and_wire_are_zero_alloc() {
    let (_, probe) = count_thread_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let expected = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Dark),
        contrast: ContrastLevel::High,
        reduced_motion: true,
        reduced_transparency: false,
        accent_rgba: 0x10B9_81FF,
        font_scale_x1000: 1125,
        scale_factor_x100: 200,
    };
    let backend = Arc::new(NoAllocSystemEnv { theme: expected });
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn SystemEnvBackend>(backend.clone())
        .build();
    let owned_ops = box_system_env_backend_host_ops(backend.clone());
    let direct = DirectSystemEnvClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireSystemEnvClient::new(InlineWireTransport(GenAdapter(backend.clone())));
    let wire_provider = WireOnlyProvider(backend.clone());
    let client = SystemEnvClient::new(&wire_provider);

    let (_, allocs) = count_thread_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<dyn SystemEnvBackend>().unwrap();
            assert_eq!(black_box(svc.get_theme().unwrap()), expected);

            let from_direct = ThemeSnapshot::from(direct.get_theme().unwrap());
            assert_eq!(black_box(from_direct), expected);

            let from_wire = ThemeSnapshot::from(wire.get_theme().unwrap());
            assert_eq!(black_box(from_wire), expected);

            let from_client = client.get_theme().unwrap();
            assert_eq!(black_box(from_client), expected);

            let bytes = expected.to_repr_c_bytes();
            assert_eq!(ThemeSnapshot::from_repr_c_bytes(black_box(&bytes)).unwrap(), expected);

            let HandlerReply::Ready(buf) =
                dispatch_host_service(backend.as_ref(), METHOD_GET_THEME, &[]).unwrap()
            else {
                panic!("expected Ready");
            };
            assert!(buf.is_inline());
            assert_eq!(ThemeSnapshot::from_repr_c_bytes(&buf).unwrap(), expected);
        }
    });
    assert_eq!(
        allocs, 0,
        "system-env get_theme ServiceSlots/Direct/Wire/HostServiceByteTransport/POD dispatch must do 0 heap allocations"
    );
}
