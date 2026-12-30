//! Phase 3 sandboxing tests for Apple `JavaScriptCore.framework`:
//! pre-instantiation Memory/Table limit validation & clamping, deterministic WASM fuel metering,
//! and first-party `jsc_fuel_instrumentation: false` opt-out.

use nativeview_abi::FrameId;
use nativeview_engine::{AppFrame, RuntimeApp};
use wasmparser::{Parser, Payload};

use crate::error::{GuestLoadError, GuestTrapKind};
use crate::runner::{WasmGuestApp, WasmGuestLimits};

use super::rewrite::prepare_wasm_for_jsc;
use super::tests::{jsc_config, leb_i64, GuestWasmBuilder};

/// Builds a `snapshot_body` that executes `memory.grow(pages)`, stores the returned i32 at
/// offset 512, and returns packed `(4 << 32) | 512`.
fn grow_memory_snapshot_body(pages: i64) -> Vec<u8> {
    let mut body = vec![0x00]; // 0 locals
    body.push(0x41);
    leb_i64(512, &mut body);
    body.push(0x41);
    leb_i64(pages, &mut body);
    body.extend_from_slice(&[0x40, 0x00]); // memory.grow 0
    body.extend_from_slice(&[0x36, 0x02, 0x00]); // i32.store [512]
    body.push(0x42);
    leb_i64(((4u64 << 32) | 512u64) as i64, &mut body);
    body.push(0x0B);
    body
}

#[test]
fn jsc_memory_cap_clamps_unbounded_grow_and_rejects_oversized_initial() {
    // 1. Unbounded `(memory 1)` trying `memory.grow(2000)` under a 1 MiB (16-page) cap must
    // fail to grow (`memory.grow` returns -1) and never exceed 1 MiB.
    let wasm = GuestWasmBuilder {
        memory_initial: 1,
        memory_max: None,
        snapshot_body: grow_memory_snapshot_body(2000),
        ..GuestWasmBuilder::default()
    }
    .build();

    let mut cfg = jsc_config(false);
    cfg.limits.max_memory_bytes = 1024 * 1024; // 16 pages
    let mut app = WasmGuestApp::load(&wasm, cfg).expect("load unbounded memory guest");
    let snap = app.snapshot_state().expect("snapshot after rejected grow");
    assert_eq!(snap.len(), 4);
    let grow_ret = i32::from_le_bytes(snap.try_into().expect("4 bytes"));
    assert_eq!(grow_ret, -1, "memory.grow(2000) must fail under 16-page cap");
    assert_eq!(app.memory_bytes(), 65_536);

    // 2. Growing up to the exact 16-page cap (+15 pages) succeeds, and +1 more fails.
    let wasm_exact = GuestWasmBuilder {
        memory_initial: 1,
        memory_max: None,
        snapshot_body: grow_memory_snapshot_body(15),
        ..GuestWasmBuilder::default()
    }
    .build();
    let mut cfg2 = jsc_config(false);
    cfg2.limits.max_memory_bytes = 1024 * 1024;
    let mut app2 = WasmGuestApp::load(&wasm_exact, cfg2).expect("load exact grow guest");
    let snap1 = app2.snapshot_state().expect("first grow(+15)");
    assert_eq!(i32::from_le_bytes(snap1.try_into().expect("4 bytes")), 1);
    assert_eq!(app2.memory_bytes(), 1024 * 1024);
    let snap2 = app2.snapshot_state().expect("second grow(+15) past cap");
    assert_eq!(i32::from_le_bytes(snap2.try_into().expect("4 bytes")), -1);
    assert_eq!(app2.memory_bytes(), 1024 * 1024);

    // 3. `(memory 100)` under a 1 MiB (16-page) cap must be rejected at load.
    let wasm_oversized = GuestWasmBuilder {
        memory_initial: 100,
        memory_max: None,
        ..GuestWasmBuilder::default()
    }
    .build();
    let mut cfg3 = jsc_config(false);
    cfg3.limits.max_memory_bytes = 1024 * 1024;
    let err = match WasmGuestApp::load(&wasm_oversized, cfg3) {
        Ok(_) => panic!("expected Instantiate error for memory initial > cap"),
        Err(e) => e,
    };
    assert!(
        matches!(err, GuestLoadError::Instantiate(_)),
        "expected Instantiate error, got {err:?}"
    );
}

#[test]
fn jsc_table_cap_rejects_oversized_initial_and_clamps_max() {
    // 1. Table with initial > max_table_elements is rejected at load.
    let wasm_oversized = GuestWasmBuilder {
        table_limits: Some((500, None)),
        ..GuestWasmBuilder::default()
    }
    .build();
    let mut cfg = jsc_config(false);
    cfg.limits.max_table_elements = 64;
    let err = match WasmGuestApp::load(&wasm_oversized, cfg) {
        Ok(_) => panic!("expected Instantiate error for table initial > cap"),
        Err(e) => e,
    };
    assert!(
        matches!(err, GuestLoadError::Instantiate(_)),
        "expected Instantiate error, got {err:?}"
    );

    // 2. Unbounded table and oversized-max table are clamped to `max_table_elements`.
    for raw_limits in [(4, None), (4, Some(10_000))] {
        let wasm = GuestWasmBuilder {
            table_limits: Some(raw_limits),
            ..GuestWasmBuilder::default()
        }
        .build();
        let limits = WasmGuestLimits {
            max_table_elements: 32,
            ..WasmGuestLimits::default()
        };
        let prepared = prepare_wasm_for_jsc(&wasm, limits).expect("prepare table module");
        let mut found_max = None;
        for payload in Parser::new(0).parse_all(&prepared.bytes) {
            if let Payload::TableSection(reader) = payload.expect("valid rewritten wasm") {
                for tbl in reader {
                    let tbl = tbl.expect("valid table");
                    found_max = tbl.ty.maximum;
                }
            }
        }
        assert_eq!(found_max, Some(32), "table maximum must be clamped to 32");

        // Confirm the clamped module instantiates cleanly in JSC.
        let mut cfg_ok = jsc_config(false);
        cfg_ok.limits = limits;
        let app = WasmGuestApp::load(&wasm, cfg_ok).expect("load clamped table guest");
        assert!(!app.is_trapped());
    }
}

#[test]
fn jsc_preserves_tighter_limits_and_rejects_inverted_bounds_before_rewrite() {
    let limits = WasmGuestLimits {
        jsc_fuel_instrumentation: false,
        ..WasmGuestLimits::default()
    };
    for maximum in [2, 3] {
        let wasm = GuestWasmBuilder {
            memory_initial: 2,
            memory_max: Some(maximum),
            table_limits: Some((2, Some(maximum))),
            ..GuestWasmBuilder::default()
        }
        .build();
        crate::validate_guest_artifact(&wasm).expect("valid bounded guest");
        let prepared = prepare_wasm_for_jsc(&wasm, limits).expect("bounded guest");
        assert!(matches!(prepared.bytes, std::borrow::Cow::Borrowed(_)));
    }

    for (resource, guest) in [
        ("memory", GuestWasmBuilder { memory_initial: 2, memory_max: Some(1), ..Default::default() }),
        ("table", GuestWasmBuilder { table_limits: Some((2, Some(1))), ..Default::default() }),
    ] {
        let wasm = guest.build();
        let expected = format!("{resource} maximum (1) is smaller than initial (2)");
        assert!(matches!(crate::validate_guest_artifact(&wasm), Err(GuestLoadError::Compile(e)) if e == expected));
        assert!(matches!(prepare_wasm_for_jsc(&wasm, limits), Err(GuestLoadError::Compile(e)) if e == expected));
    }
}

#[test]
fn jsc_fuel_exhaustion_traps_infinite_loop_and_distinguishes_unreachable() {
    // 1. Infinite `loop { br 0 }` in `nv_guest_render` must trap with `FuelExhausted` and 0 fuel.
    let loop_wasm = GuestWasmBuilder {
        render_body: vec![
            0x00, // 0 locals
            0x03, 0x40, // loop (empty)
            0x0C, 0x00, // br 0
            0x0B, // end loop
            0x42, 0x00, // i64.const 0
            0x0B, // end func
        ],
        ..GuestWasmBuilder::default()
    }
    .build();

    let mut cfg = jsc_config(false);
    cfg.limits.call_fuel = 10_000;
    let mut app = WasmGuestApp::load(&loop_wasm, cfg).expect("load infinite-loop guest");
    assert!(matches!(app.render_frame(FrameId(1)), AppFrame::Clean));
    assert!(app.is_trapped());

    let trap = app.trap_state().expect("trap_state must be populated");
    assert_eq!(trap.kind, GuestTrapKind::FuelExhausted);
    assert_eq!(trap.operation, "nv_guest_render");
    assert_eq!(app.fuel_remaining(), 0);

    // 2. Normal `unreachable` with fuel remaining must classify as `WasmTrap` with fuel > 0.
    let unreachable_wasm = GuestWasmBuilder {
        render_body: vec![0x00, 0x00, 0x0B], // unreachable
        ..GuestWasmBuilder::default()
    }
    .build();
    let mut cfg2 = jsc_config(false);
    cfg2.limits.create_fuel = 10_000;
    cfg2.limits.call_fuel = 10_000;
    let mut app2 = WasmGuestApp::load(&unreachable_wasm, cfg2).expect("load unreachable guest");
    assert!(matches!(app2.render_frame(FrameId(1)), AppFrame::Clean));
    assert!(app2.is_trapped());

    let trap2 = app2.trap_state().expect("trap_state must be populated");
    assert_eq!(trap2.kind, GuestTrapKind::WasmTrap);
    assert!(
        app2.fuel_remaining() > 0 && app2.fuel_remaining() < 10_000,
        "unreachable trap should preserve remaining fuel (got {})",
        app2.fuel_remaining()
    );
}

#[test]
fn jsc_fuel_opt_out_skips_instrumentation_while_enforcing_caps() {
    let wasm = GuestWasmBuilder {
        memory_initial: 1,
        memory_max: None,
        table_limits: Some((4, None)),
        snapshot_body: grow_memory_snapshot_body(2000),
        ..GuestWasmBuilder::default()
    }
    .build();

    let limits = WasmGuestLimits {
        max_memory_bytes: 1024 * 1024,
        max_table_elements: 16,
        jsc_fuel_instrumentation: false,
        ..WasmGuestLimits::default()
    };
    let prepared = prepare_wasm_for_jsc(&wasm, limits).expect("prepare opt-out module");
    assert!(!prepared.fuel_instrumented);

    // Verify no `__nv_set_fuel` / `__nv_get_fuel` exports were injected, while table max was clamped.
    let mut saw_fuel_export = false;
    let mut table_max = None;
    for payload in Parser::new(0).parse_all(&prepared.bytes) {
        match payload.expect("valid wasm") {
            Payload::ExportSection(reader) => {
                for exp in reader {
                    let name = exp.expect("valid export").name;
                    if name == "__nv_set_fuel" || name == "__nv_get_fuel" {
                        saw_fuel_export = true;
                    }
                }
            }
            Payload::TableSection(reader) => {
                for tbl in reader {
                    table_max = tbl.expect("valid table").ty.maximum;
                }
            }
            _ => {}
        }
    }
    assert!(!saw_fuel_export, "opt-out must not inject fuel exports");
    assert_eq!(table_max, Some(16), "opt-out must still clamp table max");

    // Verify memory cap is still enforced at runtime in JSC.
    let mut cfg = jsc_config(false);
    cfg.limits = limits;
    let mut app = WasmGuestApp::load(&wasm, cfg).expect("load opt-out guest");
    let snap = app.snapshot_state().expect("snapshot opt-out guest");
    let grow_ret = i32::from_le_bytes(snap.try_into().expect("4 bytes"));
    assert_eq!(grow_ret, -1, "memory cap must remain enforced when fuel is opted out");
    assert_eq!(app.memory_bytes(), 65_536);
}
