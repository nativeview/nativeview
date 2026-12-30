//! Publication tools validate artifacts even when this target cannot run guests.
#![cfg(not(any(
    feature = "engine-wasmi",
    feature = "engine-wasmtime",
    all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos"))
)))]

#[path = "e2e_fixture/synthetic.rs"]
mod synthetic;

use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_guest_wasm::{
    DEFAULT_MAX_TABLE_ELEMENTS, GuestEngineKind, GuestExecutionMode, GuestLoadError,
    PermissionStore, WasmGuestApp, WasmGuestConfig, validate_guest_artifact,
};
use synthetic::SyntheticGuestSpec;

#[test]
fn publication_still_enforces_limits_without_an_engine() {
    let cap = u32::try_from(DEFAULT_MAX_TABLE_ELEMENTS).expect("table limit fits wasm32");
    let mut guest = SyntheticGuestSpec { table_initial: Some(cap), ..Default::default() };
    validate_guest_artifact(&guest.build()).expect("table at cap");
    guest.table_initial = Some(cap + 1);
    assert!(matches!(
        validate_guest_artifact(&guest.build()),
        Err(GuestLoadError::Instantiate(message)) if message.contains("table initial elements")
    ));
}

#[test]
fn loading_without_a_compiled_engine_reports_the_missing_feature() {
    let wasm = SyntheticGuestSpec::default().build();
    let permissions = Arc::new(PermissionStore::in_memory());
    for (engine, feature) in [
        (GuestEngineKind::Auto, "no guest WASM engine enabled"),
        (GuestEngineKind::Wasmi, "engine-wasmi"),
        (GuestEngineKind::Jsc, "engine-jsc"),
        (GuestEngineKind::Wasmtime, "engine-wasmtime"),
    ] {
        for mode in [GuestExecutionMode::Inline, GuestExecutionMode::DedicatedThread] {
            let mut cfg = WasmGuestConfig::for_ota(SurfaceId::ROOT, Arc::clone(&permissions));
            cfg.engine = engine;
            cfg.execution_mode = mode;
            let error = WasmGuestApp::load(&wasm, cfg).err().expect("no available engine");
            assert!(
                matches!(&error, GuestLoadError::InvalidConfig(message) if message.contains(feature)),
                "{engine:?} in {mode:?} mode returned {error}"
            );
        }
    }
}
