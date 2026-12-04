//! Criterion micro-benchmark for `nativeview-desktop-menu-web` (`capabilities` POD + shortcut matching).

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::SurfaceToken;
    use nativeview_desktop_menu::spec::DesktopMenuBackend as _;
    use nativeview_desktop_menu::{
        box_desktop_menu_backend_host_ops, DesktopMenuBackend, DirectDesktopMenuClient,
    };
    use nativeview_desktop_menu_web::WebDesktopMenu;

    fn bench_desktop_menu_web(c: &mut Criterion) {
        let web = Arc::new(WebDesktopMenu::new());
        let owned_ops = box_desktop_menu_backend_host_ops(web.clone());
        let direct = DirectDesktopMenuClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
            .expect("valid host ops");

        let mut g = c.benchmark_group("desktop_menu_web");
        g.bench_function("capabilities_in_process", |b| {
            b.iter(|| black_box(web.capabilities().expect("caps")));
        });
        g.bench_function("capabilities_direct_c_abi", |b| {
            b.iter(|| black_box(direct.capabilities().expect("caps")));
        });
        g.bench_function("matches_shortcut_zero_alloc", |b| {
            b.iter(|| {
                black_box(WebDesktopMenu::matches_shortcut(
                    black_box("CmdOrCtrl+Shift+P"),
                    black_box("p"),
                    false,
                    true,
                    false,
                    true,
                    true,
                ))
            });
        });
        g.finish();
    }

    criterion_group!(benches, bench_desktop_menu_web);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
