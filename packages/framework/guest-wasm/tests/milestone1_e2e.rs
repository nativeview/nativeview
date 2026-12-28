//! Milestone 1 end-to-end verification (`docs/design/companion-shell.md` §5.2 & §8 Phase 1.3):
//!
//! Compiles real workspace guest `.wasm` artifacts for `examples/kitchen-sink`
//! (`nativeview-example-kitchen-sink`) and `examples/nativeview-docs-site`
//! (`nativeview-docs-site-cdylib`) with `--no-default-features --features wasm-guest`, audits
//! their binary imports/exports, serves them + `/.well-known/nativeview.json` over a local
//! loopback HTTP server via [`ManifestLoader`], and runs both inside [`WasmGuestApp`] attached
//! to a real [`SurfaceRuntime`].

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::thread;

use flate2::write::GzEncoder;
use flate2::Compression;
use nativeview_abi::{
    encode_host_environment, EventBatchBuf, EventFlags, HostServiceId, Key64, KeyEventInput,
    NodeId, NvLayoutRect, NvMapEntry, NvPropsRef, NvStrSlice, NvValue, SurfaceId, TimestampUs,
    NV_EVENT_WINDOW_HOST_ENVIRONMENT, NV_HOST_TOOLKIT_APPKIT, NV_HOST_TOOLKIT_SKIA,
    NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_GUEST_ABI_VERSION,
    SERVICE_WINDOW,
};
use nativeview_engine::Viewport;
use nativeview_guest_wasm::manifest::{
    sha256_hex, ManifestLoader, ManifestLoaderConfig, TrustTier,
};
use nativeview_guest_wasm::{GuestExecutionMode, PermissionStore, WasmGuestApp, WasmGuestConfig};
use nativeview_engine::RuntimeApp;
use nativeview_tables::tables::core_tables_schema_hash;
use nv_runtime::SurfaceRuntime;

const REQUIRED_EXPORTS: &[&str] = &[
    "memory",
    "nv_guest_abi_info",
    "nv_hybrid_alloc",
    "nv_hybrid_free",
    "nv_guest_create",
    "nv_guest_destroy",
    "nv_guest_render",
    "nv_guest_dispatch",
    "nv_guest_drain_captures",
    "nv_guest_tick",
    "nv_guest_collect_overrides",
    "nv_guest_set_props",
    "nv_guest_snapshot",
    "nv_guest_direct_msg",
    "nv_guest_drain_emitted",
];

struct CompiledGuests {
    kitchen_sink: Vec<u8>,
    docs_site: Vec<u8>,
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn compiled_guests() -> &'static CompiledGuests {
    static GUESTS: OnceLock<CompiledGuests> = OnceLock::new();
    GUESTS.get_or_init(|| {
        if let (Ok(ks_path), Ok(docs_path)) = (
            std::env::var("NV_M1_KITCHEN_SINK_WASM"),
            std::env::var("NV_M1_DOCS_SITE_WASM"),
        ) {
            return CompiledGuests {
                kitchen_sink: std::fs::read(&ks_path).expect("read NV_M1_KITCHEN_SINK_WASM"),
                docs_site: std::fs::read(&docs_path).expect("read NV_M1_DOCS_SITE_WASM"),
            };
        }

        let root = workspace_root();
        let target_dir = root.join("target/guest-wasm-m1-e2e");
        let status = Command::new("cargo")
            .current_dir(&root)
            .args([
                "build",
                "--locked",
                // Optimized and stripped like a shipped guest: a dev build is over 150 MB, far above
                // the loader's size limit.
                "--profile",
                "docs-build",
                "--config",
                "profile.docs-build.opt-level=\"z\"",
                "--config",
                "profile.docs-build.lto=\"thin\"",
                "--config",
                "profile.docs-build.codegen-units=1",
                "--config",
                "profile.docs-build.strip=true",
                "--target",
                "wasm32-unknown-unknown",
                "--no-default-features",
                "--features",
                "wasm-guest",
                "-p",
                "nativeview-example-kitchen-sink",
                "-p",
                "nativeview-docs-site-cdylib",
                "--target-dir",
            ])
            .arg(&target_dir)
            .status()
            .expect("invoke cargo build for workspace wasm-guest crates");
        assert!(status.success(), "workspace wasm-guest build failed");

        let out_dir = target_dir.join("wasm32-unknown-unknown/docs-build");
        let kitchen_sink = std::fs::read(out_dir.join("nativeview_example_kitchen_sink.wasm"))
            .expect("read compiled kitchen-sink guest wasm");
        let docs_site = std::fs::read(out_dir.join("nativeview_docs_site_cdylib.wasm"))
            .expect("read compiled docs-site guest wasm");
        CompiledGuests {
            kitchen_sink,
            docs_site,
        }
    })
}

fn audit_guest_wasm_binary(label: &str, wasm_bytes: &[u8]) {
    let engine = wasmi::Engine::default();
    let module = wasmi::Module::new(&engine, wasm_bytes).expect("parse compiled guest wasm module");

    for imp in module.imports() {
        assert_eq!(
            imp.module(),
            "nv_host",
            "{label}: forbidden non-nv_host WASM import `{}.{}` (zero wasm-bindgen/web-sys/js-sys allowed)",
            imp.module(),
            imp.name()
        );
    }

    let exports: BTreeSet<&str> = module.exports().map(|e| e.name()).collect();
    for &req in REQUIRED_EXPORTS {
        assert!(
            exports.contains(req),
            "{label}: missing required nv_guest v1 export `{req}` (found: {exports:?})"
        );
    }
}

fn gzip_bytes(raw: &[u8]) -> Vec<u8> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(raw).expect("gzip write");
    enc.finish().expect("gzip finish")
}

struct LoopbackGuestServer {
    addr: String,
    _handle: thread::JoinHandle<()>,
}

impl LoopbackGuestServer {
    fn start(kitchen_sink: &[u8], docs_site: &[u8], max_requests: usize) -> Self {
        let ks_sha = sha256_hex(kitchen_sink);
        let docs_sha = sha256_hex(docs_site);
        let schema_hash = format!("0x{:016x}", core_tables_schema_hash());
        let manifest_json = format!(
            r#"{{
                "schema_version": 1,
                "app_id": "org.nativeview.docs",
                "name": "Native View Docs & Kitchen Sink",
                "guest_abi_version": {NV_GUEST_ABI_VERSION},
                "table_schema_hash": "{schema_hash}",
                "routes": [
                    {{
                        "prefix": "/examples/kitchen-sink",
                        "wasm": {{
                            "url": "/companion/kitchen_sink.wasm",
                            "sha256": "{ks_sha}",
                            "size_bytes": {}
                        }}
                    }},
                    {{
                        "prefix": "/",
                        "wasm": {{
                            "url": "/companion/docs_site.wasm",
                            "sha256": "{docs_sha}",
                            "size_bytes": {}
                        }}
                    }}
                ],
                "required_modules": ["haptics", "motion", "camera"],
                "optional_modules": ["clipboard", "desktop-menu"]
            }}"#,
            kitchen_sink.len(),
            docs_site.len(),
        );
        let ks_gz = gzip_bytes(kitchen_sink);
        let docs_gz = gzip_bytes(docs_site);

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback server");
        let port = listener.local_addr().expect("local_addr").port();
        let handle = thread::spawn(move || {
            for _ in 0..max_requests {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let Ok(n) = stream.read(&mut buf) else {
                    continue;
                };
                if n == 0 {
                    continue;
                }
                let req_text = String::from_utf8_lossy(&buf[..n]);
                let path = req_text
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (status, ctype, encoding, body): (u16, &str, Option<&str>, &[u8]) = match path {
                    "/.well-known/nativeview.json" => {
                        (200, "application/json", None, manifest_json.as_bytes())
                    }
                    "/companion/kitchen_sink.wasm" => {
                        (200, "application/wasm", Some("gzip"), &ks_gz)
                    }
                    "/companion/docs_site.wasm" => {
                        (200, "application/wasm", Some("gzip"), &docs_gz)
                    }
                    _ => (404, "text/plain", None, b"not found"),
                };
                let reason = if status == 200 { "OK" } else { "Not Found" };
                let mut hdr = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                if let Some(enc) = encoding {
                    hdr.push_str(&format!("Content-Encoding: {enc}\r\n"));
                }
                hdr.push_str("\r\n");
                let _ = stream.write_all(hdr.as_bytes());
                let _ = stream.write_all(body);
                let _ = stream.flush();
            }
        });

        Self {
            addr: format!("http://127.0.0.1:{port}"),
            _handle: handle,
        }
    }
}

struct SceneSummary {
    node_capacity: u32,
    laid_out_nodes: usize,
    text: String,
}

fn read_scene_summary(rt: &SurfaceRuntime) -> SceneSummary {
    let guard = rt.acquire_scene().expect("acquire_scene");
    let view = guard.view();
    let rects = if view.node_capacity > 0 && !view.rects.is_null() {
        // SAFETY: `guard` holds the scene read lock for `node_capacity` rects.
        unsafe { core::slice::from_raw_parts(view.rects, view.node_capacity as usize) }
    } else {
        &[]
    };
    let laid_out_nodes = rects
        .iter()
        .skip(1)
        .filter(|r| r.width > 0.0 && r.height > 0.0)
        .count();
    let text = if view.text_slab_len > 0 && !view.text_slab.is_null() {
        // SAFETY: `guard` holds the scene read lock; `text_slab` is valid UTF-8.
        let bytes = unsafe { core::slice::from_raw_parts(view.text_slab, view.text_slab_len as usize) };
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        String::new()
    };
    SceneSummary {
        node_capacity: view.node_capacity,
        laid_out_nodes,
        text,
    }
}

fn find_node_by_test_id(rt: &SurfaceRuntime, target: &str) -> Option<(NodeId, NvLayoutRect)> {
    let guard = rt.acquire_scene().expect("acquire_scene");
    let view = guard.view();
    if view.table_count == 0 || view.tables.is_null() || view.text_slab.is_null() {
        return None;
    }
    let debug_key = Key64::of("nv.debug_id").0;
    // SAFETY: `guard` holds the scene read lock for `tables`, `text_slab`, and `rects`.
    let tables = unsafe { core::slice::from_raw_parts(view.tables, view.table_count as usize) };
    // SAFETY: `guard` holds the scene read lock for `text_slab_len` bytes.
    let text_slab =
        unsafe { core::slice::from_raw_parts(view.text_slab, view.text_slab_len as usize) };
    // SAFETY: `guard` holds the scene read lock for `node_capacity` rects.
    let rects = unsafe { core::slice::from_raw_parts(view.rects, view.node_capacity as usize) };

    for t in tables {
        let key = (t.key_lo as u64) | ((t.key_hi as u64) << 32);
        if key != debug_key || t.row_count == 0 || t.words < 2 || t.rows.is_null() || t.owners.is_null() {
            continue;
        }
        let row_count = t.row_count as usize;
        let words = t.words as usize;
        // SAFETY: `t.rows` has `row_count * words` valid `u32` words.
        let rows = unsafe { core::slice::from_raw_parts(t.rows, row_count * words) };
        // SAFETY: `t.owners` has `row_count` valid `NodeId` entries.
        let owners = unsafe { core::slice::from_raw_parts(t.owners, row_count) };
        for i in 0..row_count {
            let off = rows[i * words] as usize;
            let len = rows[i * words + 1] as usize;
            if let Some(slice) = off.checked_add(len).and_then(|end| text_slab.get(off..end))
                && slice == target.as_bytes()
            {
                let node = owners[i];
                let idx = node.index() as usize;
                let rect = rects.get(idx).copied().unwrap_or_default();
                return Some((node, rect));
            }
        }
    }
    None
}

fn push_window_insets(rt: &SurfaceRuntime, safe_top: f32, safe_bottom: f32, keyboard_height: f32) {
    let mut safe_payload = [0u8; 16];
    safe_payload[0..4].copy_from_slice(&safe_top.to_le_bytes());
    safe_payload[8..12].copy_from_slice(&safe_bottom.to_le_bytes());
    rt.push_host_event(
        HostServiceId(SERVICE_WINDOW),
        NV_EVENT_WINDOW_SAFE_AREA_INSETS,
        &safe_payload,
    )
    .expect("push NVHB safe-area insets");

    let mut kb_payload = [0u8; 8];
    kb_payload[0..4].copy_from_slice(&keyboard_height.to_le_bytes());
    rt.push_host_event(
        HostServiceId(SERVICE_WINDOW),
        NV_EVENT_WINDOW_KEYBOARD_INSETS,
        &kb_payload,
    )
    .expect("push NVHB keyboard insets");
}

fn settle_to_idle(label: &str, rt: &mut SurfaceRuntime, mut now_ms: u64) -> u64 {
    let mut last_demand = None;
    let mut last_changed = false;
    let mut settled = false;
    for _ in 0..180 {
        now_ms += 16;
        let out = rt.tick_ex(1.0 / 60.0, now_ms).expect("settle tick_ex");
        last_demand = Some(out.demand);
        last_changed = out.changed;
        if out.demand.is_idle() && !out.changed {
            settled = true;
            break;
        }
    }
    assert!(
        settled,
        "{label}: SurfaceRuntime did not settle to TickDemand::Idle within 180 frames (last_demand={last_demand:?}, last_changed={last_changed})"
    );
    now_ms
}

#[test]
fn milestone1_kitchen_sink_and_docs_site_wasm_guests_end_to_end() {
    let guests = compiled_guests();
    audit_guest_wasm_binary("kitchen-sink", &guests.kitchen_sink);
    audit_guest_wasm_binary("nativeview-docs-site", &guests.docs_site);

    let srv = LoopbackGuestServer::start(&guests.kitchen_sink, &guests.docs_site, 12);
    let cache_dir = tempfile::tempdir().expect("temp cache dir");
    let loader = ManifestLoader::new(ManifestLoaderConfig {
        allow_local_dev: true,
        cache_dir: Some(cache_dir.path().to_path_buf()),
        ..ManifestLoaderConfig::default()
    });

    // 1. Fetch both guest bundles via `ManifestLoader` + `/.well-known/nativeview.json`.
    let docs_bundle = loader
        .load_for_url(&format!("{}/docs/modules/camera", srv.addr))
        .expect("ManifestLoader load docs-site");
    assert_eq!(docs_bundle.route_prefix, "/");
    assert_eq!(docs_bundle.route_path, "/docs/modules/camera");
    assert_eq!(docs_bundle.trust_tier, TrustTier::LocalDev);
    assert!(!docs_bundle.cache_hit);

    let ks_bundle = loader
        .load_for_url(&format!("{}/examples/kitchen-sink", srv.addr))
        .expect("ManifestLoader load kitchen-sink");
    assert_eq!(ks_bundle.route_prefix, "/examples/kitchen-sink");
    assert_eq!(ks_bundle.trust_tier, TrustTier::LocalDev);
    assert!(!ks_bundle.cache_hit);

    let ks_cached = loader
        .load_for_url(&format!("{}/examples/kitchen-sink", srv.addr))
        .expect("ManifestLoader cached kitchen-sink");
    assert!(ks_cached.cache_hit);

    // 2. Run `nativeview-docs-site` inside `WasmGuestApp` on a real `SurfaceRuntime`.
    let perms = Arc::new(PermissionStore::in_memory());
    let docs_surface = SurfaceId::new(1, 0);
    let mut docs_cfg =
        WasmGuestConfig::new(docs_surface, &docs_bundle.canonical_origin, Arc::clone(&perms));
    docs_cfg.sanitizer.allow_local_dev = true;
    let docs_guest = WasmGuestApp::load(&docs_bundle.wasm_bytes, docs_cfg)
        .expect("WasmGuestApp::load docs-site");

    let mut docs_rt = SurfaceRuntime::new(
        docs_surface,
        Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 2.0,
        },
    );
    docs_rt
        .attach_app(Box::new(docs_guest))
        .expect("attach docs-site WasmGuestApp");

    let first_docs = docs_rt.tick_ex(1.0 / 60.0, 16).expect("docs initial tick");
    assert!(first_docs.changed, "docs-site initial NV02 frame must dirty scene");
    let docs_home = read_scene_summary(&docs_rt);
    assert!(
        docs_home.node_capacity > 20 && docs_home.laid_out_nodes > 10,
        "docs-site must produce a non-empty laid-out scene (cap={}, laid_out={})",
        docs_home.node_capacity,
        docs_home.laid_out_nodes
    );
    assert!(
        docs_home.text.contains("Native View"),
        "expected landing page text in docs-site scene"
    );

    // Navigate via `set_props("route", "/docs/modules/camera")`.
    let route_prop = [NvMapEntry {
        key: NvStrSlice::from_str("route"),
        value: NvValue::from_str(&docs_bundle.route_path),
    }];
    // SAFETY: `route_prop` string slices live for this synchronous call.
    let route_dirty = docs_rt
        .set_props(unsafe { NvPropsRef::from_slice(&route_prop) })
        .expect("docs-site set_props(route)");
    assert!(route_dirty, "set_props(route) must mark docs-site dirty");
    let _ = docs_rt.tick_ex(1.0 / 60.0, 32).expect("docs route tick");
    let docs_cam = read_scene_summary(&docs_rt);
    assert!(
        docs_cam.text.contains("Camera") && docs_cam.text.contains("nativeview-camera"),
        "expected /docs/modules/camera content after set_props(route)"
    );
    assert_eq!(
        docs_rt.snapshot_state().expect("docs snapshot_state"),
        b"NVDS/docs/modules/camera"
    );

    // Deliver NVHB v1 SERVICE_WINDOW insets + interactive NV0V key/pointer events.
    push_window_insets(&docs_rt, 44.0, 34.0, 300.0);
    let _ = docs_rt.tick_ex(1.0 / 60.0, 48).expect("docs insets tick");

    let mut docs_ev = EventBatchBuf::new();
    docs_ev.push_key_down(KeyEventInput {
        surface: docs_surface,
        node: NodeId::NULL,
        timestamp: TimestampUs(64_000),
        key: "Tab",
        code: "Tab",
        flags: EventFlags::EMPTY,
        key_code: 9,
    });
    let _ = docs_rt
        .dispatch_events(docs_ev.as_validated())
        .expect("docs dispatch NV0V key");
    let _ = settle_to_idle("docs-site /docs/modules/camera", &mut docs_rt, 64);

    // 3. Run `examples/kitchen-sink` inside `WasmGuestApp` on a real `SurfaceRuntime`.
    let ks_surface = SurfaceId::new(2, 0);
    let mut ks_cfg = WasmGuestConfig::new(ks_surface, &ks_bundle.canonical_origin, perms);
    ks_cfg.sanitizer.allow_local_dev = true;
    let ks_guest = WasmGuestApp::load(&ks_bundle.wasm_bytes, ks_cfg)
        .expect("WasmGuestApp::load kitchen-sink");

    let mut ks_rt = SurfaceRuntime::new(
        ks_surface,
        Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 2.0,
        },
    );
    ks_rt
        .attach_app(Box::new(ks_guest))
        .expect("attach kitchen-sink WasmGuestApp");

    let first_ks = ks_rt.tick_ex(1.0 / 60.0, 16).expect("kitchen-sink initial tick");
    assert!(first_ks.changed, "kitchen-sink initial NV02 frame must dirty scene");
    let ks_initial = read_scene_summary(&ks_rt);
    assert!(
        ks_initial.node_capacity > 20 && ks_initial.laid_out_nodes > 10,
        "kitchen-sink must produce a non-empty laid-out scene (cap={}, laid_out={})",
        ks_initial.node_capacity,
        ks_initial.laid_out_nodes
    );
    assert!(
        ks_initial.text.contains("Count: 0"),
        "expected initial counter text in kitchen-sink scene"
    );

    // Interactive NV0V pointer press on the real laid-out `ks-counter-inc` button.
    let (inc_node, inc_rect) =
        find_node_by_test_id(&ks_rt, "ks-counter-inc").expect("find ks-counter-inc button");
    let mut press_ev = EventBatchBuf::new();
    press_ev.push_press(
        ks_surface,
        inc_node,
        TimestampUs(32_000),
        inc_rect.x + inc_rect.width * 0.5,
        inc_rect.y + inc_rect.height * 0.5,
    );
    let pressed = ks_rt
        .dispatch_events(press_ev.as_validated())
        .expect("dispatch NV0V press on ks-counter-inc");
    assert!(pressed, "pressing ks-counter-inc must dirty kitchen-sink");
    let _ = ks_rt.tick_ex(1.0 / 60.0, 32).expect("kitchen-sink post-press tick");
    assert!(
        read_scene_summary(&ks_rt).text.contains("Count: 1"),
        "expected Count: 1 after interactive NV0V press"
    );

    // Settle Overview cleanly to Idle first.
    let ks_now = settle_to_idle("kitchen-sink Overview", &mut ks_rt, 32);

    // Switch to Motion section (contains live declarative `animate-spin`/`pulse` keyframes) &
    // light theme via `set_props`, verify active motion ticking, then switch to Forms and settle
    // cleanly back to Idle.
    let ks_motion_props = [
        NvMapEntry {
            key: NvStrSlice::from_str("demo"),
            value: NvValue::from_str("motion"),
        },
        NvMapEntry {
            key: NvStrSlice::from_str("theme"),
            value: NvValue::from_str("light"),
        },
    ];
    // SAFETY: `ks_motion_props` string slices live for this synchronous call.
    let motion_props_ref = unsafe { NvPropsRef::from_slice(&ks_motion_props) };
    assert!(
        ks_rt
            .set_props(motion_props_ref)
            .expect("kitchen-sink set_props(demo=motion)")
    );
    let motion_tick = ks_rt
        .tick_ex(1.0 / 60.0, ks_now + 16)
        .expect("kitchen-sink motion section tick");
    assert!(
        read_scene_summary(&ks_rt).text.contains("Motion, Graphics"),
        "expected Motion section content after set_props(demo=motion)"
    );
    assert!(
        !motion_tick.demand.is_idle(),
        "Motion section declarative keyframes should actively demand frames"
    );
    let _ = ks_rt
        .tick_ex(1.0 / 60.0, ks_now + 32)
        .expect("kitchen-sink active motion frame tick");

    let ks_vector_props = [NvMapEntry {
        key: NvStrSlice::from_str("demo"),
        value: NvValue::from_str("vector"),
    }];
    // SAFETY: `ks_vector_props` string slices live for this synchronous call.
    let vector_props_ref = unsafe { NvPropsRef::from_slice(&ks_vector_props) };
    assert!(
        ks_rt
            .set_props(vector_props_ref)
            .expect("kitchen-sink set_props(demo=vector)")
    );
    let _ = ks_rt
        .tick_ex(1.0 / 60.0, ks_now + 48)
        .expect("kitchen-sink vector section tick");
    assert!(
        read_scene_summary(&ks_rt).text.contains("Vector Graphics"),
        "expected Vector section content after set_props(demo=vector)"
    );
    assert!(
        !ks_rt.snapshot_state().expect("kitchen-sink snapshot").is_empty(),
        "expected non-empty kitchen-sink state snapshot"
    );

    push_window_insets(&ks_rt, 44.0, 34.0, 300.0);
    let _ = ks_rt
        .tick_ex(1.0 / 60.0, ks_now + 64)
        .expect("kitchen-sink insets tick");
    let _ = settle_to_idle("kitchen-sink Vector", &mut ks_rt, ks_now + 64);
}

/// Rows of table `name` in `rt`'s published scene.
fn published_rows(rt: &SurfaceRuntime, table: &str) -> u32 {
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

/// The Companion's path (`prepare_guest`): the guest is loaded and its first frame primed off the
/// UI thread before it attaches, so the host's environment must reach it first. The docs site's
/// language menu is then the host's native select under a native toolkit that declares
/// `nv.select`, and stays drawn under Skia.
#[test]
fn primed_docs_guest_follows_the_host_environment() {
    let guests = compiled_guests();
    for (toolkit, native) in [(NV_HOST_TOOLKIT_APPKIT, true), (NV_HOST_TOOLKIT_SKIA, false)] {
        let surface = SurfaceId::new(3, 0);
        let mut rt = SurfaceRuntime::new(
            surface,
            Viewport { width: 1280.0, height: 800.0, scale_factor: 2.0 },
        );
        let keys = [Key64::of("nv.select").0, Key64::of("nv.segmented_control").0, Key64::of("nv.toggle").0];
        let mut payload = Vec::new();
        encode_host_environment(toolkit, &keys, &mut payload);
        rt.push_host_event(HostServiceId(SERVICE_WINDOW), NV_EVENT_WINDOW_HOST_ENVIRONMENT, &payload)
            .expect("push host environment");

        let perms = Arc::new(PermissionStore::in_memory());
        let mut cfg = WasmGuestConfig::new(surface, "http://127.0.0.1:8787", perms);
        cfg.sanitizer.allow_local_dev = true;
        cfg.execution_mode = GuestExecutionMode::DedicatedThread;
        let mut guest = WasmGuestApp::load(&guests.docs_site, cfg).expect("load docs-site");
        let state = rt.weak_ref().window_state_events().expect("window state");
        assert!(!state.is_empty(), "the latched environment is offered to the unattached guest");
        let _ = guest.dispatch_host_events(&state);
        let route = [NvMapEntry { key: NvStrSlice::from_str("route"), value: NvValue::from_str("/docs") }];
        // SAFETY: `route` string slices live for this synchronous call.
        guest.prime_initial_frame(Some(unsafe { NvPropsRef::from_slice(&route) }));
        rt.attach_app(Box::new(guest)).expect("attach docs guest");
        let _ = settle_to_idle("docs-site /docs", &mut rt, 16);
        let rows = published_rows(&rt, "nv.select");
        assert_eq!(rows >= 1, native, "toolkit {toolkit}: nv.select rows {rows}");
    }
}
