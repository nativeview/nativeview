//! Criterion benchmarks for `nve-desktop-menu`:
//! - 50-item and 500-item DAG ingress validation (`validate_menu_items`)
//! - `set_app_menu` across `ServiceSlots` and Direct C-ABI (`DirectDesktopMenuClient`)
//! - O(1) incremental `update_item`
//! - 4-byte POD `capabilities()` latency and `Accelerator::matches_str`

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nve_abi::SurfaceToken;
    use nve_desktop_menu::generated::DesktopMenuBackend as _;
    use nve_desktop_menu::{
        box_desktop_menu_backend_host_ops, validate_menu_items, Accelerator, AcceleratorPlatform,
        DesktopMenuBackend, DirectDesktopMenuClient, MemoryDesktopMenu, MenuItemKind,
        MenuItemPatch, MenuItemSpec, PredefinedMenuRole,
    };
    use nve_host_services::ServiceSlotsBuilder;

    fn build_flat_menu(total_items: u32) -> Vec<MenuItemSpec> {
        let mut out = Vec::with_capacity(total_items as usize);
        let group_count = (total_items / 10).max(1);
        for g in 1..=group_count {
            out.push(MenuItemSpec {
                id: g,
                parent_id: 0,
                kind: MenuItemKind::Submenu,
                role: PredefinedMenuRole::None,
                label: format!("Menu {g}"),
                accelerator: String::new(),
                enabled: true,
                checked: false,
                radio_group: 0,
            });
        }
        for id in (group_count + 1)..=total_items {
            let parent_id = ((id - 1) % group_count) + 1;
            out.push(MenuItemSpec {
                id,
                parent_id,
                kind: MenuItemKind::Action,
                role: PredefinedMenuRole::None,
                label: format!("Action {id}"),
                accelerator: if id % 4 == 0 {
                    "CmdOrCtrl+Shift+P".to_owned()
                } else {
                    String::new()
                },
                enabled: true,
                checked: false,
                radio_group: 0,
            });
        }
        out
    }

    fn bench_desktop_menu(c: &mut Criterion) {
        let menu_50 = build_flat_menu(50);
        let menu_500 = build_flat_menu(500);

        let mut g_val = c.benchmark_group("desktop_menu_validate_dag");
        g_val.bench_function("50_items", |b| {
            b.iter(|| {
                let res = validate_menu_items(black_box(&menu_50));
                assert!(black_box(res.is_ok()));
            });
        });
        g_val.bench_function("500_items", |b| {
            b.iter(|| {
                let res = validate_menu_items(black_box(&menu_500));
                assert!(black_box(res.is_ok()));
            });
        });
        g_val.finish();

        let mem = Arc::new(MemoryDesktopMenu::new());
        let slots = ServiceSlotsBuilder::new()
            .set::<dyn DesktopMenuBackend>(mem.clone())
            .build();
        let cached = slots.get::<dyn DesktopMenuBackend>().expect("slot");
        let owned_ops = box_desktop_menu_backend_host_ops(mem);
        let direct = DirectDesktopMenuClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
            .expect("valid host ops");

        let mut g_caps = c.benchmark_group("desktop_menu_capabilities_4b_pod");
        g_caps.bench_function("service_slots_cached", |b| {
            b.iter(|| black_box(cached.capabilities().expect("caps")));
        });
        g_caps.bench_function("direct_c_abi", |b| {
            b.iter(|| black_box(direct.capabilities().expect("caps")));
        });
        g_caps.finish();

        let mut g_set = c.benchmark_group("desktop_menu_set_app_menu");
        g_set.bench_function("direct_c_abi_50_items", |b| {
            b.iter(|| {
                direct
                    .set_app_menu(black_box(menu_50.clone()))
                    .expect("set 50")
            });
        });
        g_set.bench_function("direct_c_abi_500_items", |b| {
            b.iter(|| {
                direct
                    .set_app_menu(black_box(menu_500.clone()))
                    .expect("set 500")
            });
        });
        g_set.finish();

        direct.set_app_menu(menu_500).expect("seed 500 items");
        let mut g_patch = c.benchmark_group("desktop_menu_update_item_o1");
        g_patch.bench_function("direct_c_abi_toggle_enabled_checked", |b| {
            let mut flag = false;
            b.iter(|| {
                flag = !flag;
                direct
                    .update_item(MenuItemPatch {
                        item_id: 250,
                        label: None,
                        enabled: Some(flag),
                        checked: Some(!flag),
                    })
                    .expect("update 250")
            });
        });
        g_patch.finish();

        let mut g_acc = c.benchmark_group("desktop_menu_accelerator_match");
        g_acc.bench_function("parse_and_match_str_zero_alloc", |b| {
            b.iter(|| {
                black_box(Accelerator::matches_str(
                    black_box("CmdOrCtrl+Shift+P"),
                    black_box("p"),
                    false,
                    true,
                    false,
                    true,
                    AcceleratorPlatform::MacOs,
                ))
            });
        });
        g_acc.finish();
    }

    criterion_group!(benches, bench_desktop_menu);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
