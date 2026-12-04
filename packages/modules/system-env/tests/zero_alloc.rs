//! Per-thread `CountingAlloc` zero-allocation guard for `nativeview-system-env` across
//! `ServiceSlots`, Direct C-ABI (`DirectSystemEnvClient`), Zero-Waste Wire dispatch, and
//! 12-byte POD `ThemeSnapshot` byte conversion.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_host_services::{ServiceError, ServiceSlotsBuilder};
use nativeview_system_env::spec::wire::{dispatch_system_env_wire, WireSystemEnvClient};
use nativeview_system_env::spec::SystemEnvBackend as GeneratedSystemEnvBackend;
use nativeview_system_env::{
    box_system_env_backend_host_ops, ColorScheme, ContrastLevel, DirectSystemEnvClient,
    LocaleSnapshot, RawThemeSnapshot, SystemEnvBackend, ThemeSnapshot,
};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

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
    fn get_theme(&self) -> Result<RawThemeSnapshot, NvModStatus> {
        self.0
            .get_theme()
            .map(RawThemeSnapshot::from)
            .map_err(NvModStatus::from)
    }

    fn get_locale(&self) -> Result<LocaleSnapshot, NvModStatus> {
        self.0.get_locale().map_err(NvModStatus::from)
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

#[test]
fn system_env_theme_service_slots_direct_c_abi_and_wire_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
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
    let wire = WireSystemEnvClient::new(InlineWireTransport(GenAdapter(backend)));

    let (_, allocs) = count_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<dyn SystemEnvBackend>().unwrap();
            assert_eq!(black_box(svc.get_theme().unwrap()), expected);

            let from_direct = ThemeSnapshot::from(direct.get_theme().unwrap());
            assert_eq!(black_box(from_direct), expected);

            let from_wire = ThemeSnapshot::from(wire.get_theme().unwrap());
            assert_eq!(black_box(from_wire), expected);

            let bytes = expected.to_repr_c_bytes();
            assert_eq!(
                ThemeSnapshot::from_repr_c_bytes(black_box(&bytes)).unwrap(),
                expected
            );
        }
    });
    assert_eq!(
        allocs, 0,
        "system-env get_theme ServiceSlots/Direct/Wire/POD dispatch must do 0 heap allocations"
    );
}
