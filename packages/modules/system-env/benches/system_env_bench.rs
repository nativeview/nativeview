//! Criterion micro-benchmark comparing cached/lookup `ServiceSlots`, Direct C-ABI
//! (`DirectSystemEnvClient`), and fenced Zero-Waste Wire (`WireSystemEnvClient` +
//! `dispatch_system_env_wire`) for `nativeview-system-env`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
    use nativeview_abi::{NvModStatus, SurfaceToken};
    use nativeview_host_services::{ServiceError, ServiceSlotsBuilder};
    use nativeview_system_env::spec::wire::{dispatch_system_env_wire, WireSystemEnvClient};
    use nativeview_system_env::spec::SystemEnvBackend as GeneratedSystemEnvBackend;
    use nativeview_system_env::{
        box_system_env_backend_host_ops, ColorScheme, ContrastLevel, DirectSystemEnvClient,
        LocaleSnapshot, RawThemeSnapshot, SystemEnvBackend, ThemeSnapshot,
    };

    struct BenchSystemEnv {
        theme: ThemeSnapshot,
        locale: LocaleSnapshot,
    }

    impl Default for BenchSystemEnv {
        fn default() -> Self {
            Self {
                theme: ThemeSnapshot {
                    color_scheme: Some(ColorScheme::Dark),
                    contrast: ContrastLevel::High,
                    reduced_motion: true,
                    reduced_transparency: false,
                    accent_rgba: 0x10B9_81FF,
                    font_scale_x1000: 1125,
                    scale_factor_x100: 200,
                },
                locale: LocaleSnapshot::default(),
            }
        }
    }

    impl SystemEnvBackend for BenchSystemEnv {
        #[inline(never)]
        fn get_theme(&self) -> Result<ThemeSnapshot, ServiceError> {
            Ok(black_box(self.theme))
        }

        #[inline(never)]
        fn get_locale(&self) -> Result<LocaleSnapshot, ServiceError> {
            Ok(self.locale.clone())
        }
    }

    struct GenAdapter(Arc<BenchSystemEnv>);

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

    struct FencedWireTransport(GenAdapter);

    impl ByteTransport for FencedWireTransport {
        #[inline(never)]
        fn call_sync(
            &self,
            service_id: u32,
            method_id: u32,
            req: &[u8],
            on_reply: &mut dyn FnMut(&[u8]),
        ) -> Result<(), TransportError> {
            let _ = black_box(service_id);
            dispatch_system_env_wire(&self.0, black_box(method_id), black_box(req), |reply| {
                on_reply(black_box(reply));
            })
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

    fn bench_system_env(c: &mut Criterion) {
        let backend = Arc::new(BenchSystemEnv::default());
        let slots = ServiceSlotsBuilder::new()
            .set::<dyn SystemEnvBackend>(backend.clone())
            .build();
        let cached = slots.get::<dyn SystemEnvBackend>().expect("slot");
        let owned_ops = box_system_env_backend_host_ops(backend.clone());
        let direct = DirectSystemEnvClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
            .expect("valid host ops");
        let wire = WireSystemEnvClient::new(FencedWireTransport(GenAdapter(backend)));

        let mut g = c.benchmark_group("system_env_get_theme_12b_pod");
        g.bench_function("service_slots_cached", |b| {
            b.iter(|| black_box(cached.get_theme().expect("get_theme")));
        });
        g.bench_function("service_slots_lookup", |b| {
            b.iter(|| {
                let svc = slots.get::<dyn SystemEnvBackend>().expect("slot");
                black_box(svc.get_theme().expect("get_theme"))
            });
        });
        g.bench_function("direct_c_abi", |b| {
            b.iter(|| black_box(ThemeSnapshot::from(direct.get_theme().expect("get_theme"))));
        });
        g.bench_function("zero_waste_wire", |b| {
            b.iter(|| black_box(ThemeSnapshot::from(wire.get_theme().expect("get_theme"))));
        });
        g.finish();

        let mut g2 = c.benchmark_group("system_env_get_locale");
        g2.bench_function("service_slots_cached", |b| {
            b.iter(|| black_box(cached.get_locale().expect("get_locale")));
        });
        g2.bench_function("service_slots_lookup", |b| {
            b.iter(|| {
                let svc = slots.get::<dyn SystemEnvBackend>().expect("slot");
                black_box(svc.get_locale().expect("get_locale"))
            });
        });
        g2.bench_function("direct_c_abi", |b| {
            b.iter(|| black_box(direct.get_locale().expect("get_locale")));
        });
        g2.bench_function("zero_waste_wire", |b| {
            b.iter(|| black_box(wire.get_locale().expect("get_locale")));
        });
        g2.finish();
    }

    criterion_group!(benches, bench_system_env);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
