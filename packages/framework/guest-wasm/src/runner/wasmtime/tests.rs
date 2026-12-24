//! Unit tests for Wasmtime Cranelift JIT/AOT, epoch preemption, `StoreLimits`, and `.cwasm`
//! private disk caching.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::{FrameId, SurfaceId, NV_GUEST_ABI_VERSION};
use nativeview_engine::{AppFrame, RuntimeApp};
use nativeview_tables::tables::core_tables_schema_hash;
use sha2::{Digest, Sha256};

use crate::error::{GuestLoadError, GuestTrapKind};
use crate::policy::PermissionStore;
use crate::runner::{GuestEngineKind, WasmGuestApp, WasmGuestConfig};

use wasmtime::Engine;

use super::cache::{
    clear_module_cache_for_test, compile_or_cached_module, cwasm_artifact_path,
    flush_background_aot_for_test,
};
use super::{fast_cold_engine, optimized_engine};

fn leb_u32(mut v: u32, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn leb_i64(mut v: i64, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
}

fn section(id: u8, body: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    leb_u32(body.len() as u32, out);
    out.extend_from_slice(body);
}

fn push_name(name: &str, out: &mut Vec<u8>) {
    leb_u32(name.len() as u32, out);
    out.extend_from_slice(name.as_bytes());
}

struct SyntheticWasm {
    render_body: Vec<u8>,
    snapshot_body: Vec<u8>,
    memory_initial: u32,
    memory_max: Option<u32>,
    table_limits: Option<(u32, Option<u32>)>,
    extra_import: Option<(&'static str, &'static str)>,
}

impl Default for SyntheticWasm {
    fn default() -> Self {
        Self {
            render_body: vec![0x00, 0x42, 0x00, 0x0B],
            snapshot_body: vec![0x00, 0x42, 0x00, 0x0B],
            memory_initial: 1,
            memory_max: None,
            table_limits: None,
            extra_import: None,
        }
    }
}

impl SyntheticWasm {
    fn build(&self) -> Vec<u8> {
        let mut out = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];
        let types: &[(&[u8], &[u8])] = &[
            (&[0x7F], &[0x7F]),
            (&[0x7F, 0x7F], &[]),
            (&[0x7F, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
            (&[0x7F], &[]),
            (&[0x7F, 0x7E], &[0x7E]),
            (&[0x7F, 0x7F, 0x7F], &[0x7F]),
            (&[0x7F], &[0x7E]),
            (&[0x7F, 0x7E, 0x7F], &[0x7E]),
            (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
            (&[0x7F, 0x7F, 0x7E, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        ];
        let mut ts = Vec::new();
        leb_u32(types.len() as u32, &mut ts);
        for (p, r) in types {
            ts.push(0x60);
            leb_u32(p.len() as u32, &mut ts);
            ts.extend_from_slice(p);
            leb_u32(r.len() as u32, &mut ts);
            ts.extend_from_slice(r);
        }
        section(1, &ts, &mut out);

        let import_count = u32::from(self.extra_import.is_some());
        if let Some((module, name)) = self.extra_import {
            let mut isec = Vec::new();
            leb_u32(1, &mut isec);
            push_name(module, &mut isec);
            push_name(name, &mut isec);
            isec.push(0x00);
            leb_u32(3, &mut isec); // (i32) -> ()
            section(2, &isec, &mut out);
        }

        let fn_types: &[u32] = &[0, 0, 1, 2, 3, 4, 5, 6, 7, 4, 8, 6, 9];
        let mut fs = Vec::new();
        leb_u32(fn_types.len() as u32, &mut fs);
        for &t in fn_types {
            leb_u32(t, &mut fs);
        }
        section(3, &fs, &mut out);

        if let Some((init, max)) = self.table_limits {
            let mut tab = Vec::new();
            leb_u32(1, &mut tab);
            tab.push(0x70); // funcref
            if let Some(m) = max {
                tab.push(0x01);
                leb_u32(init, &mut tab);
                leb_u32(m, &mut tab);
            } else {
                tab.push(0x00);
                leb_u32(init, &mut tab);
            }
            section(4, &tab, &mut out);
        }

        let mut mem = Vec::new();
        leb_u32(1, &mut mem);
        if let Some(max) = self.memory_max {
            mem.push(0x01);
            leb_u32(self.memory_initial, &mut mem);
            leb_u32(max, &mut mem);
        } else {
            mem.push(0x00);
            leb_u32(self.memory_initial, &mut mem);
        }
        section(5, &mem, &mut out);

        let exports: &[(&str, u8, u32)] = &[
            ("memory", 0x02, 0),
            ("nv_guest_abi_info", 0x00, import_count),
            ("nv_hybrid_alloc", 0x00, import_count + 1),
            ("nv_hybrid_free", 0x00, import_count + 2),
            ("nv_guest_create", 0x00, import_count + 3),
            ("nv_guest_destroy", 0x00, import_count + 4),
            ("nv_guest_render", 0x00, import_count + 5),
            ("nv_guest_dispatch", 0x00, import_count + 6),
            ("nv_guest_drain_captures", 0x00, import_count + 7),
            ("nv_guest_tick", 0x00, import_count + 8),
            ("nv_guest_collect_overrides", 0x00, import_count + 9),
            ("nv_guest_set_props", 0x00, import_count + 10),
            ("nv_guest_snapshot", 0x00, import_count + 11),
            ("nv_guest_direct_msg", 0x00, import_count + 12),
        ];
        let mut es = Vec::new();
        leb_u32(exports.len() as u32, &mut es);
        for &(name, kind, idx) in exports {
            push_name(name, &mut es);
            es.push(kind);
            leb_u32(idx, &mut es);
        }
        section(7, &es, &mut out);

        let mut b_abi = vec![0x00, 0x20, 0x00, 0x41];
        leb_i64(NV_GUEST_ABI_VERSION as i64, &mut b_abi);
        b_abi.extend_from_slice(&[
            0x36, 0x02, 0x00, 0x20, 0x00, 0x41, 0x00, 0x36, 0x02, 0x04, 0x20, 0x00, 0x42,
        ]);
        leb_i64(core_tables_schema_hash() as i64, &mut b_abi);
        b_abi.extend_from_slice(&[0x37, 0x03, 0x08, 0x41, 0x10, 0x0B]);

        let mut b_alloc = vec![0x00, 0x41];
        leb_i64(1024, &mut b_alloc);
        b_alloc.push(0x0B);

        let bodies = [
            b_abi,
            b_alloc,
            vec![0x00, 0x0B],
            vec![0x00, 0x41, 0x01, 0x0B],
            vec![0x00, 0x0B],
            self.render_body.clone(),
            vec![0x00, 0x41, 0x00, 0x0B],
            vec![0x00, 0x42, 0x00, 0x0B],
            vec![0x00, 0x42, 0x00, 0x0B],
            vec![0x00, 0x42, 0x00, 0x0B],
            vec![0x00, 0x41, 0x00, 0x0B],
            self.snapshot_body.clone(),
            vec![0x00, 0x41, 0x00, 0x0B],
        ];
        let mut cs = Vec::new();
        leb_u32(bodies.len() as u32, &mut cs);
        for b in &bodies {
            leb_u32(b.len() as u32, &mut cs);
            cs.extend_from_slice(b);
        }
        section(10, &cs, &mut out);
        out
    }
}

fn wasmtime_config(cache_dir: Option<PathBuf>) -> WasmGuestConfig {
    let mut cfg = WasmGuestConfig::new(
        SurfaceId::new(1, 0),
        "https://nativeview.org",
        Arc::new(PermissionStore::in_memory()),
    );
    cfg.engine = GuestEngineKind::Wasmtime;
    cfg.cache_dir = cache_dir;
    cfg
}

#[test]
fn wasmtime_epoch_watchdog_traps_infinite_loop_quickly_and_distinguishes_unreachable() {
    let loop_wasm = SyntheticWasm {
        render_body: vec![0x00, 0x03, 0x40, 0x0C, 0x00, 0x0B, 0x42, 0x00, 0x0B],
        ..SyntheticWasm::default()
    }
    .build();

    let mut cfg = wasmtime_config(None);
    cfg.limits.epoch_create_ms = 30;
    cfg.limits.epoch_call_ms = 30;
    let mut app = WasmGuestApp::load(&loop_wasm, cfg).expect("load infinite-loop guest");
    let start = Instant::now();
    assert!(matches!(app.render_frame(FrameId(1)), AppFrame::Clean));
    let elapsed = start.elapsed();
    assert!(app.is_trapped());
    assert!(
        elapsed < Duration::from_millis(500),
        "epoch watchdog took too long to trap infinite loop: {elapsed:?}"
    );
    let trap = app.trap_state().expect("trap state");
    assert_eq!(trap.kind, GuestTrapKind::FuelExhausted);
    assert_eq!(trap.operation, "nv_guest_render");
    assert_eq!(app.fuel_remaining(), 0);

    let unreachable_wasm = SyntheticWasm {
        render_body: vec![0x00, 0x00, 0x0B],
        ..SyntheticWasm::default()
    }
    .build();
    let mut app2 =
        WasmGuestApp::load(&unreachable_wasm, wasmtime_config(None)).expect("load unreachable");
    assert!(matches!(app2.render_frame(FrameId(1)), AppFrame::Clean));
    assert!(app2.is_trapped());
    assert_eq!(app2.trap_state().unwrap().kind, GuestTrapKind::WasmTrap);
}

#[test]
fn wasmtime_enforces_memory_and_table_caps_and_rejects_wasi_imports() {
    // 1. Unbounded memory.grow(2000) under 1 MiB cap must fail and keep memory at 64 KiB.
    let mut snap_body = vec![0x00, 0x41];
    leb_i64(512, &mut snap_body);
    snap_body.push(0x41);
    leb_i64(2000, &mut snap_body);
    snap_body.extend_from_slice(&[0x40, 0x00, 0x36, 0x02, 0x00, 0x42]);
    leb_i64(((4u64 << 32) | 512u64) as i64, &mut snap_body);
    snap_body.push(0x0B);

    let wasm = SyntheticWasm {
        snapshot_body: snap_body,
        ..SyntheticWasm::default()
    }
    .build();
    let mut cfg = wasmtime_config(None);
    cfg.limits.max_memory_bytes = 1024 * 1024;
    let mut app = WasmGuestApp::load(&wasm, cfg).expect("load memory-cap guest");
    let snap = app.snapshot_state().expect("snapshot");
    assert_eq!(i32::from_le_bytes(snap.try_into().unwrap()), -1);
    assert_eq!(app.memory_bytes(), 65_536);

    // 2. Oversized initial memory and oversized initial table must fail at load.
    let big_mem = SyntheticWasm {
        memory_initial: 100,
        ..SyntheticWasm::default()
    }
    .build();
    let mut cfg_mem = wasmtime_config(None);
    cfg_mem.limits.max_memory_bytes = 1024 * 1024;
    assert!(matches!(
        WasmGuestApp::load(&big_mem, cfg_mem),
        Err(GuestLoadError::Instantiate(_))
    ));

    let big_tab = SyntheticWasm {
        table_limits: Some((500, None)),
        ..SyntheticWasm::default()
    }
    .build();
    let mut cfg_tab = wasmtime_config(None);
    cfg_tab.limits.max_table_elements = 64;
    assert!(matches!(
        WasmGuestApp::load(&big_tab, cfg_tab),
        Err(GuestLoadError::Instantiate(_))
    ));

    // 3. WASI / non-nv_host imports must be rejected.
    let wasi = SyntheticWasm {
        extra_import: Some(("wasi_snapshot_preview1", "proc_exit")),
        ..SyntheticWasm::default()
    }
    .build();
    assert!(matches!(
        WasmGuestApp::load(&wasi, wasmtime_config(None)),
        Err(GuestLoadError::Instantiate(_))
    ));
}

fn cache_test_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn wasmtime_cwasm_disk_cache_roundtrips_and_recovers_from_corruption() {
    let _guard = cache_test_guard();
    let wasm = SyntheticWasm::default().build();
    let tmp = tempfile::tempdir().expect("tempdir");
    let cache_dir = tmp.path().to_path_buf();
    let sha: [u8; 32] = Sha256::digest(&wasm).into();
    let cwasm_path = cwasm_artifact_path(&cache_dir, optimized_engine(), &sha);

    clear_module_cache_for_test();
    // Cold miss compiles immediately on Tier-1 (`OptLevel::None`) and enqueues background Tier-2.
    let m1 = compile_or_cached_module(&wasm, Some(&cache_dir)).expect("cold Tier-1 compile");
    assert!(Engine::same(m1.engine(), fast_cold_engine()));

    let cfg1 = wasmtime_config(Some(cache_dir.clone()));
    let app1 = WasmGuestApp::load(&wasm, cfg1).expect("cold load succeeds");
    assert!(!app1.is_trapped());

    // Wait deterministically for background Tier-2 AOT compile + `.cwasm` write + LRU promotion.
    flush_background_aot_for_test();
    assert!(
        cwasm_path.is_file(),
        "expected .cwasm at {}",
        cwasm_path.display()
    );

    // Tier-2 in-memory LRU now serves the promoted `OptLevel::Speed` module immediately.
    let m_promoted =
        compile_or_cached_module(&wasm, Some(&cache_dir)).expect("promoted Tier-2 LRU hit");
    assert!(Engine::same(m_promoted.engine(), optimized_engine()));

    // Clear in-memory LRUs so the next load exercises disk `.cwasm` deserialization on Tier-2.
    clear_module_cache_for_test();
    let m_disk = compile_or_cached_module(&wasm, Some(&cache_dir)).expect("warm .cwasm disk hit");
    assert!(Engine::same(m_disk.engine(), optimized_engine()));
    let cfg_hit = wasmtime_config(Some(cache_dir.clone()));
    let app_hit = WasmGuestApp::load(&wasm, cfg_hit).expect("warm .cwasm disk cache hit");
    assert!(!app_hit.is_trapped());

    // Corrupt the cached .cwasm and verify automatic deletion + clean Tier-1 recovery + async repair.
    // As a new file: `m_disk` still runs from a mapping of the old one, and truncating that in place
    // is a bus error on Linux.
    clear_module_cache_for_test();
    fs::remove_file(&cwasm_path).expect("remove cwasm");
    fs::write(&cwasm_path, b"corrupt-cwasm-payload").expect("write corrupt cwasm");
    let cfg2 = wasmtime_config(Some(cache_dir));
    let app2 = WasmGuestApp::load(&wasm, cfg2)
        .expect("corrupt .cwasm must be evicted and recompiled");
    assert!(!app2.is_trapped());
    flush_background_aot_for_test();
    let repaired = fs::read(&cwasm_path).expect("read repaired cwasm");
    assert_ne!(repaired.as_slice(), b"corrupt-cwasm-payload");
}

#[test]
fn wasmtime_epoch_watchdog_preempts_both_tier1_and_tier2_engines() {
    let _guard = cache_test_guard();
    let loop_wasm = SyntheticWasm {
        render_body: vec![0x00, 0x03, 0x40, 0x0C, 0x00, 0x0B, 0x42, 0x00, 0x0B],
        ..SyntheticWasm::default()
    }
    .build();
    let tmp = tempfile::tempdir().expect("tempdir");
    let cache_dir = tmp.path().to_path_buf();

    clear_module_cache_for_test();
    // Cold Tier-1 load + background Tier-2 AOT.
    let mut cfg1 = wasmtime_config(Some(cache_dir.clone()));
    cfg1.limits.epoch_create_ms = 30;
    cfg1.limits.epoch_call_ms = 30;
    let mut app_t1 = WasmGuestApp::load(&loop_wasm, cfg1).expect("load Tier-1 loop");
    assert!(matches!(app_t1.render_frame(FrameId(1)), AppFrame::Clean));
    assert_eq!(app_t1.trap_state().unwrap().kind, GuestTrapKind::FuelExhausted);

    // Flush background Tier-2 AOT and verify warm Tier-2 engine is also preempted by the same watchdog.
    flush_background_aot_for_test();
    clear_module_cache_for_test();
    let mut cfg2 = wasmtime_config(Some(cache_dir));
    cfg2.limits.epoch_create_ms = 30;
    cfg2.limits.epoch_call_ms = 30;
    let mut app_t2 = WasmGuestApp::load(&loop_wasm, cfg2).expect("load Tier-2 loop");
    let start = Instant::now();
    assert!(matches!(app_t2.render_frame(FrameId(1)), AppFrame::Clean));
    assert!(start.elapsed() < Duration::from_millis(500));
    assert_eq!(app_t2.trap_state().unwrap().kind, GuestTrapKind::FuelExhausted);
}

#[test]
fn wasmtime_none_cache_dir_skips_cwasm_and_stays_on_tier1() {
    let _guard = cache_test_guard();
    let wasm = SyntheticWasm {
        memory_initial: 2,
        ..SyntheticWasm::default()
    }
    .build();
    clear_module_cache_for_test();
    let m1 = compile_or_cached_module(&wasm, None).expect("Tier-1 compile without cache_dir");
    assert!(Engine::same(m1.engine(), fast_cold_engine()));
    flush_background_aot_for_test();
    let m2 = compile_or_cached_module(&wasm, None).expect("Tier-1 LRU hit without cache_dir");
    assert!(Engine::same(m2.engine(), fast_cold_engine()));
}

#[test]
#[ignore = "headless --release benchmark; set NV_BENCH_DOCS_WASM=/path/to/docs_site.wasm"]
fn bench_docs_site_jsc_vs_wasmtime() {
    use nativeview_abi::{NvMapEntry, NvPropsRef, NvStrSlice, NvValue};
    use std::time::Instant;

    let Ok(wasm_path) = std::env::var("NV_BENCH_DOCS_WASM") else {
        eprintln!("skipping: NV_BENCH_DOCS_WASM not set");
        return;
    };
    let wasm = fs::read(&wasm_path).expect("read NV_BENCH_DOCS_WASM");
    let tmp = tempfile::tempdir().expect("tempdir");
    let cache_dir = tmp.path().to_path_buf();

    let run_case = |label: &str,
                    engine: GuestEngineKind,
                    jsc_fuel: bool,
                    cache: Option<PathBuf>,
                    clear_lru: bool| {
        if clear_lru {
            super::cache::clear_module_cache_for_test();
        }
        let mut cfg = WasmGuestConfig::new(
            SurfaceId::new(1, 0),
            "https://docs.nativeview.dev",
            Arc::new(PermissionStore::in_memory()),
        );
        cfg.engine = engine;
        cfg.cache_dir = cache;
        cfg.limits.jsc_fuel_instrumentation = jsc_fuel;
        cfg.limits.max_memory_bytes = 128 * 1024 * 1024;
        cfg.limits.create_fuel = 200_000_000;
        cfg.limits.call_fuel = 100_000_000;
        cfg.limits.epoch_create_ms = 5_000;
        cfg.limits.epoch_call_ms = 5_000;

        let t0 = Instant::now();
        let mut app = WasmGuestApp::load(&wasm, cfg).expect("load docs_site.wasm");
        let load_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let _ = app.render_frame(FrameId(1));
        let f1_ms = t1.elapsed().as_secs_f64() * 1000.0;

        let nav = |app: &mut WasmGuestApp, route: &str, fid: u64| -> f64 {
            let entry = [NvMapEntry {
                key: NvStrSlice::from_str("route"),
                value: NvValue::str(NvStrSlice::from_str(route)),
            }];
            let t = Instant::now();
            // SAFETY: `entry` contains valid UTF-8 slices for the duration of `set_props`.
            let _ = app.set_props(unsafe { NvPropsRef::from_slice(&entry) });
            let _ = app.render_frame(FrameId(fid));
            t.elapsed().as_secs_f64() * 1000.0
        };

        let nav_docs = nav(&mut app, "/docs", 2);
        let nav_qs = nav(&mut app, "/docs/getting-started/quickstart", 3);
        let nav_back = nav(&mut app, "/docs", 4);
        let trapped = app.is_trapped();

        eprintln!(
            "{label:<28} | load={load_ms:7.2}ms | f1={f1_ms:6.2}ms | /docs={nav_docs:6.2}ms | /quickstart={nav_qs:6.2}ms | back-/docs={nav_back:6.2}ms | trapped={trapped}"
        );
    };

    eprintln!(
        "\n=== docs_site.wasm ({:.2} MiB) headless --release benchmark ===",
        wasm.len() as f64 / (1024.0 * 1024.0)
    );
    #[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
    {
        run_case("JSC (fuel ON)", GuestEngineKind::Jsc, true, None, false);
        run_case("JSC (fuel OFF / LocalDev)", GuestEngineKind::Jsc, false, None, false);
    }
    run_case(
        "Wasmtime (cold Tier-1 None)",
        GuestEngineKind::Wasmtime,
        false,
        Some(cache_dir.clone()),
        true,
    );
    let t_bg = Instant::now();
    flush_background_aot_for_test();
    eprintln!(
        "Wasmtime (bg Tier-2 AOT)     | completed in {:.2}ms (non-blocking)",
        t_bg.elapsed().as_secs_f64() * 1000.0
    );
    run_case(
        "Wasmtime (warm .cwasm Speed)",
        GuestEngineKind::Wasmtime,
        false,
        Some(cache_dir.clone()),
        true,
    );
    run_case(
        "Wasmtime (in-mem LRU Speed)",
        GuestEngineKind::Wasmtime,
        false,
        Some(cache_dir),
        false,
    );
}
