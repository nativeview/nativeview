//! The docs app's controls follow what the host reports through the runtime: the language menu is
//! the host's native select only when the host's toolkit is native and it realizes `nv.select`,
//! whether the host reports before or after the app attaches and across re-attaches.
#![cfg(test)]

use nativeview_abi::{
    encode_host_environment, HostServiceId, Key64, SurfaceId, NV_EVENT_WINDOW_HOST_ENVIRONMENT,
    NV_HOST_TOOLKIT_APPKIT, NV_HOST_TOOLKIT_FLUTTER, NV_HOST_TOOLKIT_SKIA, SERVICE_WINDOW,
};
use nativeview_docs_site::DocsSiteModule;
use nativeview_engine::Viewport;
use nv_runtime::{NvAppAdapter, SurfaceRuntime};

const SURFACE: SurfaceId = SurfaceId::ROOT;

fn runtime() -> SurfaceRuntime {
    SurfaceRuntime::new(SURFACE, Viewport { width: 1280.0, height: 800.0, scale_factor: 2.0 })
}

fn attach_docs(rt: &mut SurfaceRuntime) {
    rt.attach_app(Box::new(NvAppAdapter::<DocsSiteModule>::create(SURFACE)))
        .expect("attach docs app");
}

fn push_environment(rt: &SurfaceRuntime, toolkit: u32, tables: &[&str]) {
    let keys: Vec<u64> = tables.iter().map(|t| Key64::of(t).0).collect();
    let mut payload = Vec::new();
    encode_host_environment(toolkit, &keys, &mut payload);
    rt.push_host_event(HostServiceId(SERVICE_WINDOW), NV_EVENT_WINDOW_HOST_ENVIRONMENT, &payload)
        .expect("push host environment");
}

/// Rows of table `name` in the published scene after a few frames.
fn published_rows(rt: &mut SurfaceRuntime, table: &str) -> u32 {
    for t in 1..=4u64 {
        rt.tick_ex(1.0 / 60.0, t * 16).expect("tick");
    }
    let guard = rt.acquire_scene().expect("acquire_scene");
    let view = guard.view();
    if view.table_count == 0 || view.tables.is_null() {
        return 0;
    }
    // SAFETY: `guard` holds the scene read lock for `table_count` table views.
    let tables = unsafe { core::slice::from_raw_parts(view.tables, view.table_count as usize) };
    let key = Key64::of(table).0;
    tables
        .iter()
        .find(|t| (u64::from(t.key_lo) | (u64::from(t.key_hi) << 32)) == key)
        .map_or(0, |t| t.row_count)
}

const NATIVE_LEAVES: &[&str] = &["nv.select", "nv.segmented_control", "nv.toggle"];

#[test]
fn language_menu_is_native_when_the_host_reports_it_before_attach() {
    let mut rt = runtime();
    push_environment(&rt, NV_HOST_TOOLKIT_APPKIT, NATIVE_LEAVES);
    attach_docs(&mut rt);
    assert!(published_rows(&mut rt, "nv.select") >= 1, "AppKit with nv.select: native language menu");

    // The runtime replays the latched environment to the next app it attaches.
    attach_docs(&mut rt);
    assert!(published_rows(&mut rt, "nv.select") >= 1, "re-attached app keeps the native menu");
}

#[test]
fn language_menu_is_native_when_the_host_reports_after_attach_before_the_first_frame() {
    let mut rt = runtime();
    attach_docs(&mut rt);
    push_environment(&rt, NV_HOST_TOOLKIT_APPKIT, NATIVE_LEAVES);
    assert!(published_rows(&mut rt, "nv.select") >= 1);
}

#[test]
fn language_menu_stays_drawn_on_skia_without_the_leaf_or_without_a_report() {
    let mut rt = runtime();
    push_environment(&rt, NV_HOST_TOOLKIT_SKIA, NATIVE_LEAVES);
    attach_docs(&mut rt);
    assert_eq!(published_rows(&mut rt, "nv.select"), 0, "Skia draws its own controls");

    let mut rt = runtime();
    push_environment(&rt, NV_HOST_TOOLKIT_APPKIT, &["nv.segmented_control", "nv.toggle"]);
    attach_docs(&mut rt);
    assert_eq!(published_rows(&mut rt, "nv.select"), 0, "a host without nv.select gets the drawn menu");

    let mut rt = runtime();
    attach_docs(&mut rt);
    assert_eq!(published_rows(&mut rt, "nv.select"), 0, "no report: fail closed");
}

#[test]
fn language_menu_is_the_flutter_leaf_when_flutter_reports_nv_select() {
    let mut rt = runtime();
    push_environment(&rt, NV_HOST_TOOLKIT_FLUTTER, NATIVE_LEAVES);
    attach_docs(&mut rt);
    assert!(published_rows(&mut rt, "nv.select") >= 1, "Flutter with nv.select: the Flutter select leaf");
}
