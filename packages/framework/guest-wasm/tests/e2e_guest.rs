//! Real end-to-end test compiling a real `wasm32-unknown-unknown` `export_nv_wasm_app!` guest
//! crate and running it inside `WasmGuestApp` on `SurfaceRuntime`:
//! - `nv_guest_abi_info` handshake + `IncompatibleAbi` rejection
//! - `NV02` render into `SurfaceRuntime`
//! - `NV0V` event dispatch, close-request, and `nv_guest_drain_captures`
//! - `set_props`, `set_color_scheme`, `snapshot_state` / `restore_state`
//! - `NVHB` v1 `SERVICE_WINDOW` (`SafeAreaInsets` / `KeyboardInsets`) delivery
//! - `AppTickHook` publish overrides (`nv_guest_collect_overrides` via `GuestOverridesTickHook`)
//! - Direct-FFI call (`storage` `0x0018`) via `WasmHostTransport` + `nv_host_log` + `nv_host_clock_ms`
//! - Infinite-loop fuel-exhaustion trap recovery (`GuestTrapKind::FuelExhausted`)

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};

use nativeview_abi::{
    ColorScheme, EventBatchBuf, EventFlags, KeyEventInput, NodeId, NvHostEventBatchBuilder,
    NvMapEntry, NvPropsRef, NvStrSlice, NvValue, SurfaceId, TimestampUs,
    NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_GUEST_ABI_VERSION,
    SERVICE_WINDOW,
};
use nativeview_engine::{RuntimeApp, Viewport};
use nativeview_guest_wasm::{
    GuestLoadError, GuestTrapKind, PermissionStore, WasmGuestApp, WasmGuestConfig, WasmGuestLimits,
};
use nativeview_tables::tables::core_tables_schema_hash;
use nv_runtime::SurfaceRuntime;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn compile_real_guest_wasm() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        let root = workspace_root();
        let fixture_dir = root.join("target/guest-wasm-e2e-fixture");
        let target_dir = root.join("target/guest-wasm-e2e-target");
        let src_dir = fixture_dir.join("src");
        std::fs::create_dir_all(&src_dir).expect("mkdir fixture src");

        let abi_path = root.join("packages/core/abi");
        let codec_path = root.join("packages/core/codec");
        let engine_path = root.join("packages/core/engine");
        let store_path = root.join("packages/core/store");
        let tables_path = root.join("packages/core/tables");

        let cargo_toml = format!(
            r#"[workspace]

[package]
name = "nv-e2e-guest-fixture"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
nativeview-abi = {{ path = "{}", features = ["wire"] }}
nativeview-codec = {{ path = "{}" }}
nativeview-engine = {{ path = "{}", default-features = false }}
nativeview-store = {{ path = "{}" }}
nativeview-tables = {{ path = "{}" }}
"#,
            abi_path.display(),
            codec_path.display(),
            engine_path.display(),
            store_path.display(),
            tables_path.display(),
        );

        let lib_rs = r#"use std::sync::{Arc, Mutex};

use nativeview_abi::codec::ByteTransport;
use nativeview_abi::{
    ColorScheme, FrameId, HostServiceId, NodeId, NvHostEventBatchRef, NvHostEventKind, NvPropsRef,
    SurfaceId, ValidatedEvents, WasmHostTransport, NV_EVENT_WINDOW_KEYBOARD_INSETS,
    NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_HOST_CLOCK_MONOTONIC, NV_HOST_LOG_INFO, SERVICE_WINDOW,
};
use nativeview_codec::{ByteReader, ByteSink, ByteWriter, DEFAULT_MAX_BYTES};
use nativeview_engine::ext::frame::{NodePublishOverride, TickDemand, TickPriority, OVERRIDE_OPACITY};
use nativeview_engine::tracker::{PointerCaptureRequest, PointerKey, PointerType};
use nativeview_engine::{export_nv_wasm_app, AppTickHook, NvApp, PublishOverrideSink, TickHookRegistrar};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{Layout, TextContent, Visual};

struct PulseState {
    active: bool,
    target: NodeId,
}

struct GuestPulseHook {
    state: Arc<Mutex<PulseState>>,
}

impl AppTickHook for GuestPulseHook {
    const PRIORITY: TickPriority = TickPriority::MOTION;

    fn demand(&self) -> TickDemand {
        if self.state.lock().unwrap().active {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }

    fn tick(&mut self, _dt_s: f32, _now_ms: u64) -> TickDemand {
        self.demand()
    }

    fn has_publish_overrides(&self) -> bool {
        self.state.lock().unwrap().active
    }

    fn collect_publish_overrides(&mut self, out: &mut PublishOverrideSink<'_>) {
        let st = self.state.lock().unwrap();
        if st.active && !st.target.is_null() {
            let mut ov = NodePublishOverride::new(st.target);
            ov.mask = OVERRIDE_OPACITY;
            ov.opacity = 0.42;
            out.emit(&ov);
        }
    }
}

pub struct E2eGuestApp {
    store: NodeStore,
    encoder: WireEncoder,
    wire_buf: Vec<u8>,
    root: NodeId,
    route: String,
    scheme: &'static str,
    clicks: u32,
    safe_top: i32,
    kb_bottom: i32,
    storage_val: String,
    dirty: bool,
    has_rendered_keyframe: bool,
    close_request: bool,
    pending_captures: Vec<PointerCaptureRequest>,
    snapshot_buf: Vec<u8>,
    pulse: Arc<Mutex<PulseState>>,
}

impl E2eGuestApp {
    fn summary_text(&self) -> String {
        format!(
            "route={}|scheme={}|clicks={}|insets={},{}|storage={}",
            self.route, self.scheme, self.clicks, self.safe_top, self.kb_bottom, self.storage_val
        )
    }
}

impl NvApp for E2eGuestApp {
    fn create(_surface_id: SurfaceId) -> Self {
        let host = WasmHostTransport::global();
        let _now = host.clock_ms(NV_HOST_CLOCK_MONOTONIC);
        host.log(NV_HOST_LOG_INFO, "guest_created");
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let root = {
            let mut tx = store.tx();
            let root = tx.create();
            tx.set_children(NodeId::ROOT, &[root]);
            tx.edit::<Layout>(root).width(Length::points(200.0)).height(Length::points(40.0));
            tx.edit::<Visual>(root).opacity(1.0);
            tx.edit::<TextContent>(root).text("route=/|scheme=light|clicks=0|insets=0,0|storage=");
            tx.commit_into(&mut changes);
            root
        };
        Self {
            store,
            encoder: WireEncoder::default(),
            wire_buf: Vec::new(),
            root,
            route: "/".into(),
            scheme: "light",
            clicks: 0,
            safe_top: 0,
            kb_bottom: 0,
            storage_val: String::new(),
            dirty: true,
            has_rendered_keyframe: false,
            close_request: false,
            pending_captures: Vec::new(),
            snapshot_buf: Vec::new(),
            pulse: Arc::new(Mutex::new(PulseState {
                active: false,
                target: root,
            })),
        }
    }

    fn install_tick_hooks(&mut self, hooks: &mut TickHookRegistrar<'_>) {
        let _ = hooks.add(Box::new(GuestPulseHook {
            state: Arc::clone(&self.pulse),
        }));
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        if !self.dirty {
            self.wire_buf.clear();
            return &[];
        }
        self.dirty = false;
        let text = self.summary_text();
        self.wire_buf.clear();
        let mut changes = ChangeSet::default();
        {
            let mut tx = self.store.tx();
            tx.edit::<TextContent>(self.root).text(&text);
            tx.commit_into(&mut changes);
        }
        if !self.has_rendered_keyframe {
            self.has_rendered_keyframe = true;
            self.encoder.encode_full(&self.store, &mut self.wire_buf);
        } else {
            self.encoder.encode(&self.store, &changes, &mut self.wire_buf);
        }
        &self.wire_buf
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut changed = false;
        for ev in events.iter() {
            if ev.key() == "Escape" {
                self.close_request = true;
            } else if ev.interaction() == Some(nativeview_abi::InteractionEvent::Press) {
                self.clicks += 1;
                self.pending_captures.push(PointerCaptureRequest {
                    key: PointerKey::new(PointerType::Mouse, 7),
                    node: self.root,
                    capture: true,
                });
                changed = true;
            }
        }
        if changed {
            self.dirty = true;
        }
        changed
    }

    fn take_close_request(&mut self) -> bool {
        core::mem::take(&mut self.close_request)
    }

    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        for req in self.pending_captures.drain(..) {
            sink(req);
        }
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> bool {
        let mut changed = false;
        if let Some(s) = props.get("route").and_then(|v| v.as_str()) {
            self.route = s.to_owned();
            WasmHostTransport::global().log(NV_HOST_LOG_INFO, &format!("route:{s}"));
            changed = true;
        }
        if let Some(b) = props.get("pulse").and_then(|v| v.as_bool()) {
            self.pulse.lock().unwrap().active = b;
            changed = true;
        }
        if let Some(val) = props.get("storage_test").and_then(|v| v.as_str()) {
            let transport = WasmHostTransport::global();
            // Direct-FFI storage (0x0018): method 2 = put(ns, key, value)
            let mut put_w = ByteWriter::new();
            let _ = put_w.put_str("e2e");
            let _ = put_w.put_bytes(b"k");
            let _ = put_w.put_bytes(val.as_bytes());
            let _ = transport.call_sync(0x0018, 2, put_w.as_slice(), &mut |_| {});

            // method 1 = get(ns, key) -> Option<Vec<u8>>
            let mut get_w = ByteWriter::new();
            let _ = get_w.put_str("e2e");
            let _ = get_w.put_bytes(b"k");
            let mut got = String::new();
            let _ = transport.call_sync(0x0018, 1, get_w.as_slice(), &mut |reply| {
                let mut r = ByteReader::new(reply);
                if r.read_bool().unwrap_or(false)
                    && let Ok(b) = r.read_bytes(DEFAULT_MAX_BYTES)
                {
                    got = String::from_utf8_lossy(b).into_owned();
                }
            });
            self.storage_val = got;
            changed = true;
        }
        if props.get("spin").and_then(|v| v.as_bool()) == Some(true) {
            let mut acc = 0u64;
            loop {
                acc = acc.wrapping_add(1);
                core::hint::black_box(acc);
            }
        }
        if changed {
            self.dirty = true;
        }
        changed
    }

    fn set_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        self.scheme = match scheme {
            ColorScheme::Light => "light",
            ColorScheme::Dark => "dark",
        };
        self.dirty = true;
        true
    }

    fn snapshot_state(&mut self) -> &[u8] {
        self.snapshot_buf.clear();
        self.snapshot_buf.extend_from_slice(&self.clicks.to_le_bytes());
        self.snapshot_buf.extend_from_slice(self.route.as_bytes());
        &self.snapshot_buf
    }

    fn restore_state(&mut self, state: &[u8]) {
        if state.len() >= 4 {
            self.clicks = u32::from_le_bytes([state[0], state[1], state[2], state[3]]);
            if let Ok(r) = core::str::from_utf8(&state[4..]) {
                self.route = r.to_owned();
            }
            self.dirty = true;
        }
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        let Ok(parsed) = NvHostEventBatchRef::parse(batch) else {
            return false;
        };
        let mut changed = false;
        for ev in parsed.iter() {
            if ev.kind == NvHostEventKind::Push && ev.service_id == HostServiceId(SERVICE_WINDOW) {
                if ev.method_or_event_or_channel == NV_EVENT_WINDOW_SAFE_AREA_INSETS
                    && ev.payload.len() >= 16
                {
                    let top = f32::from_le_bytes([
                        ev.payload[0],
                        ev.payload[1],
                        ev.payload[2],
                        ev.payload[3],
                    ]);
                    self.safe_top = top as i32;
                    changed = true;
                } else if ev.method_or_event_or_channel == NV_EVENT_WINDOW_KEYBOARD_INSETS
                    && ev.payload.len() >= 4
                {
                    let kb = f32::from_le_bytes([
                        ev.payload[0],
                        ev.payload[1],
                        ev.payload[2],
                        ev.payload[3],
                    ]);
                    self.kb_bottom = kb as i32;
                    changed = true;
                }
            }
        }
        if changed {
            self.dirty = true;
        }
        changed
    }
}

export_nv_wasm_app!(E2eGuestApp);
"#;

        std::fs::write(fixture_dir.join("Cargo.toml"), cargo_toml).expect("write fixture Cargo.toml");
        std::fs::write(src_dir.join("lib.rs"), lib_rs).expect("write fixture src/lib.rs");

        let status = Command::new("cargo")
            .args([
                "build",
                "--target",
                "wasm32-unknown-unknown",
                "--manifest-path",
            ])
            .arg(fixture_dir.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target_dir)
            .status()
            .expect("invoke cargo build for wasm32 guest");
        assert!(status.success(), "wasm32 guest fixture build failed");

        let wasm_path = target_dir.join("wasm32-unknown-unknown/debug/nv_e2e_guest_fixture.wasm");
        std::fs::read(&wasm_path).expect("read compiled wasm fixture")
    })
}

fn read_root_text(rt: &SurfaceRuntime) -> String {
    let guard = rt.acquire_scene().expect("acquire_scene");
    let view = guard.view();
    assert!(view.node_capacity > 1, "expected rendered nodes in NvSceneView");
    // SAFETY: `guard` holds the scene reader lock; text_slab is valid UTF-8.
    let strings = unsafe { core::slice::from_raw_parts(view.text_slab, view.text_slab_len as usize) };
    String::from_utf8_lossy(strings).into_owned()
}

fn read_root_opacity(rt: &SurfaceRuntime) -> f32 {
    let guard = rt.acquire_scene().expect("acquire_scene");
    let view = guard.view();
    let vis_key = nativeview_abi::Key64::of("nv.visual").0;
    // SAFETY: `guard` holds the scene reader lock for the table descriptors & word slab.
    let tables = unsafe { core::slice::from_raw_parts(view.tables, view.table_count as usize) };
    for t in tables {
        let key = (t.key_lo as u64) | ((t.key_hi as u64) << 32);
        if key == vis_key && t.row_count > 0 {
            // SAFETY: `guard` holds the scene reader lock; `rows` has `row_count * words` valid words.
            let words = unsafe {
                core::slice::from_raw_parts(t.rows, (t.row_count * t.words) as usize)
            };
            let target_bits = 0.42f32.to_bits();
            if words.contains(&target_bits) {
                return 0.42;
            }
            return f32::from_bits(words[0]);
        }
    }
    1.0
}

#[test]
fn incompatible_abi_is_rejected_before_guest_create() {
    fn leb_u32(mut v: u32, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 { b |= 0x80; }
            out.push(b);
            if v == 0 { break; }
        }
    }
    fn leb_i64(mut v: i64, out: &mut Vec<u8>) {
        loop {
            let byte = (v & 0x7F) as u8;
            v >>= 7;
            let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
            out.push(if done { byte } else { byte | 0x80 });
            if done { break; }
        }
    }
    fn sec(id: u8, body: &[u8], out: &mut Vec<u8>) {
        out.push(id);
        leb_u32(body.len() as u32, out);
        out.extend_from_slice(body);
    }
    let mut wasm = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];
    let types: &[(&[u8], &[u8])] = &[
        (&[0x7F], &[0x7F]), (&[0x7F, 0x7F], &[]), (&[0x7F, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[]), (&[0x7F, 0x7E], &[0x7E]), (&[0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[0x7E]), (&[0x7F, 0x7E, 0x7F], &[0x7E]), (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F, 0x7F, 0x7E, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
    ];
    let mut ts = Vec::new();
    leb_u32(types.len() as u32, &mut ts);
    for (p, r) in types {
        ts.push(0x60);
        leb_u32(p.len() as u32, &mut ts); ts.extend_from_slice(p);
        leb_u32(r.len() as u32, &mut ts); ts.extend_from_slice(r);
    }
    sec(1, &ts, &mut wasm);
    let fs = [13u8, 0, 0, 1, 2, 3, 4, 5, 6, 7, 4, 8, 6, 9];
    sec(3, &fs, &mut wasm);
    sec(5, &[0x01, 0x00, 0x01], &mut wasm);
    let exports: &[(&str, u8, u32)] = &[
        ("memory", 2, 0), ("nv_guest_abi_info", 0, 0), ("nv_hybrid_alloc", 0, 1),
        ("nv_hybrid_free", 0, 2), ("nv_guest_create", 0, 3), ("nv_guest_destroy", 0, 4),
        ("nv_guest_render", 0, 5), ("nv_guest_dispatch", 0, 6), ("nv_guest_drain_captures", 0, 7),
        ("nv_guest_tick", 0, 8), ("nv_guest_collect_overrides", 0, 9),
        ("nv_guest_set_props", 0, 10), ("nv_guest_snapshot", 0, 11), ("nv_guest_direct_msg", 0, 12),
    ];
    let mut es = Vec::new();
    leb_u32(exports.len() as u32, &mut es);
    for &(name, kind, idx) in exports {
        leb_u32(name.len() as u32, &mut es); es.extend_from_slice(name.as_bytes());
        es.push(kind); leb_u32(idx, &mut es);
    }
    sec(7, &es, &mut wasm);
    let mut b0 = vec![0x00, 0x20, 0x00, 0x41];
    leb_i64(999, &mut b0);
    b0.extend_from_slice(&[0x36, 0x00, 0x00, 0x20, 0x00, 0x41, 0x00, 0x36, 0x00, 0x04, 0x20, 0x00, 0x42]);
    leb_i64(0xDEAD_BEEFu64 as i64, &mut b0);
    b0.extend_from_slice(&[0x37, 0x00, 0x08, 0x41, 0x10, 0x0B]);
    let mut b1 = vec![0x00, 0x41];
    leb_i64(1024, &mut b1);
    b1.push(0x0B);
    // nv_guest_create executes `unreachable` so if handshake didn't reject first, we'd get a trap.
    let bodies = vec![
        b0, b1, vec![0, 0x0B], vec![0, 0x00, 0x0B], vec![0, 0x0B], vec![0, 0x42, 0, 0x0B],
        vec![0, 0x41, 0, 0x0B], vec![0, 0x42, 0, 0x0B], vec![0, 0x42, 0, 0x0B],
        vec![0, 0x42, 0, 0x0B], vec![0, 0x41, 0, 0x0B], vec![0, 0x42, 0, 0x0B],
        vec![0, 0x41, 0, 0x0B],
    ];
    let mut cs = Vec::new();
    leb_u32(bodies.len() as u32, &mut cs);
    for b in bodies { leb_u32(b.len() as u32, &mut cs); cs.extend_from_slice(&b); }
    sec(10, &cs, &mut wasm);
    let _ = fs.len();

    let perms = Arc::new(PermissionStore::in_memory());
    let cfg = WasmGuestConfig::new(SurfaceId::new(1, 0), "https://nativeview.org", perms);
    let err = match WasmGuestApp::load(&wasm, cfg) {
        Err(e) => e,
        Ok(_) => panic!("incompatible ABI must be rejected"),
    };
    assert_eq!(
        err,
        GuestLoadError::IncompatibleAbi {
            expected_version: NV_GUEST_ABI_VERSION,
            actual_version: 999,
            expected_schema_hash: core_tables_schema_hash(),
            actual_schema_hash: 0xDEAD_BEEF,
        }
    );
}

#[test]
fn real_export_nv_wasm_app_end_to_end_on_surface_runtime_and_fuel_trap_recovery() {
    let wasm = compile_real_guest_wasm();
    let perms = Arc::new(PermissionStore::in_memory());
    let cfg = WasmGuestConfig::new(SurfaceId::new(1, 0), "https://nativeview.org", Arc::clone(&perms));
    let mut trap_cfg = cfg.clone();
    // Modest call fuel so the infinite-loop trap trips quickly.
    trap_cfg.limits = WasmGuestLimits {
        call_fuel: 2_000_000,
        ..WasmGuestLimits::default()
    };

    let mut app = WasmGuestApp::load(wasm, cfg.clone()).expect("load real wasm32 guest");
    assert!(
        app.log_records().iter().any(|r| r.message == "guest_created"),
        "expected guest_created in nv_host_log ring buffer"
    );

    // 1. Direct RuntimeApp test: NV0V dispatch + pointer capture + close request + snapshot/restore.
    let mut ev_buf = EventBatchBuf::new();
    ev_buf.push_press(SurfaceId::new(1, 0), NodeId::NULL, TimestampUs(10_000), 10.0, 10.0);
    ev_buf.push_key_down(KeyEventInput {
        surface: SurfaceId::new(1, 0),
        node: NodeId::NULL,
        timestamp: TimestampUs(12_000),
        key: "Escape",
        code: "Escape",
        flags: EventFlags::EMPTY,
        key_code: 27,
    });
    assert!(app.dispatch_events(ev_buf.as_validated()));
    assert!(app.take_close_request());
    let mut captures = Vec::new();
    app.drain_pointer_capture_requests(&mut |c| captures.push(c));
    assert_eq!(captures.len(), 1);
    assert_eq!(captures[0].key.id, 7);

    // 2. Color scheme + snapshot/restore + Direct-FFI storage round-trip + NVHB insets.
    assert!(app.set_color_scheme(ColorScheme::Dark));

    let route_entry = [NvMapEntry {
        key: NvStrSlice::from_str("route"),
        value: NvValue::from_str("/docs/modules/camera"),
    }];
    // SAFETY: entries hold valid UTF-8 string slices live for this call.
    assert!(app.set_props(unsafe { NvPropsRef::from_slice(&route_entry) }).expect("set route"));
    assert!(app.log_records().iter().any(|r| r.message == "route:/docs/modules/camera"));

    let storage_entry = [NvMapEntry {
        key: NvStrSlice::from_str("storage_test"),
        value: NvValue::from_str("isolated-kv-ok"),
    }];
    // SAFETY: entries hold valid UTF-8 string slices live for this call.
    assert!(app.set_props(unsafe { NvPropsRef::from_slice(&storage_entry) }).expect("storage Direct-FFI"));

    let mut hb = NvHostEventBatchBuilder::new();
    let mut safe_payload = [0u8; 16];
    safe_payload[0..4].copy_from_slice(&44.0f32.to_le_bytes());
    hb.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &safe_payload)
        .expect("push safe area");
    let mut kb_payload = [0u8; 8];
    kb_payload[0..4].copy_from_slice(&300.0f32.to_le_bytes());
    hb.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &kb_payload)
        .expect("push keyboard");
    assert!(app.dispatch_host_events(hb.as_bytes()));

    let snap = app.snapshot_state().expect("snapshot").to_vec();
    assert!(!snap.is_empty());

    // 3. Arm guest AppTickHook publish overrides (`pulse = true`).
    let pulse_entry = [NvMapEntry {
        key: NvStrSlice::from_str("pulse"),
        value: NvValue::bool(true),
    }];
    // SAFETY: entries hold valid UTF-8 string slices live for this call.
    assert!(app.set_props(unsafe { NvPropsRef::from_slice(&pulse_entry) }).expect("arm pulse"));

    assert!(app.trap_state().is_none(), "trap before attach: {:?}", app.trap_state());

    // 4. Attach to a real SurfaceRuntime and verify NV02 scene + GuestOverridesTickHook!
    let mut rt = SurfaceRuntime::new(
        SurfaceId::new(1, 0),
        Viewport {
            width: 400.0,
            height: 800.0,
            scale_factor: 2.0,
        },
    );
    rt.attach_app(Box::new(app)).expect("attach real WasmGuestApp");
    let out = rt.tick_ex(1.0 / 60.0, 16).expect("first SurfaceRuntime tick");
    assert!(out.changed);

    let scene_text = read_root_text(&rt);
    assert!(
        scene_text.contains("route=/docs/modules/camera|scheme=dark|clicks=1|insets=44,300|storage=isolated-kv-ok"),
        "unexpected rendered guest scene text: `{scene_text}`"
    );

    let _ = rt.tick_ex(1.0 / 60.0, 32).expect("override tick");
    assert!(
        (read_root_opacity(&rt) - 0.42).abs() < 1e-3,
        "expected GuestOverridesTickHook to apply 0.42 publish-time opacity override"
    );

    // 5. Fuel-exhaustion trap recovery: load a fresh instance, trigger infinite loop, verify trap!
    let mut trap_app = WasmGuestApp::load(wasm, trap_cfg).expect("load trap guest");
    trap_app.restore_state(&snap).expect("restore snapshot");
    let spin_entry = [NvMapEntry {
        key: NvStrSlice::from_str("spin"),
        value: NvValue::bool(true),
    }];
    let dirty = trap_app
        // SAFETY: entries hold valid UTF-8 string slices live for this call.
        .set_props(unsafe { NvPropsRef::from_slice(&spin_entry) })
        .expect("spin call returns cleanly after trapping");
    assert!(!dirty);
    assert!(trap_app.is_trapped());
    let trap = trap_app.trap_state().expect("structured GuestTrapState");
    assert_eq!(trap.kind, GuestTrapKind::FuelExhausted);
    assert_eq!(trap.operation, "nv_guest_set_props");

    // Host recovers cleanly by attaching a brand-new guest instance onto the same SurfaceRuntime.
    let recovered = WasmGuestApp::load(wasm, cfg).expect("reload recovered guest");
    rt.attach_app(Box::new(recovered)).expect("attach recovered guest");
    let rec_out = rt.tick_ex(1.0 / 60.0, 64).expect("tick recovered guest");
    assert!(rec_out.changed);
    assert!(read_root_text(&rt).contains("route=/|scheme=light|clicks=0"));
}
