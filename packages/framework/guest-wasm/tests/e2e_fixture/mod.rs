//! Shared real `wasm32-unknown-unknown` guest fixture compiler and synthetic WASM module
//! builders used across `tests/e2e.rs` and `tests/e2e_security.rs`.

#![allow(dead_code)]

mod synthetic;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use nv_runtime::SurfaceRuntime;

#[allow(unused_imports)]
pub use synthetic::{leb_i64, SyntheticGuestSpec};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

pub fn compile_real_guest_wasm() -> &'static [u8] {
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

        // A TOML string takes `\\` for an escape; Cargo accepts `/` on Windows as well.
        let toml_path = |p: &std::path::Path| p.display().to_string().replace('\\', "/");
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
            toml_path(&abi_path),
            toml_path(&codec_path),
            toml_path(&engine_path),
            toml_path(&store_path),
            toml_path(&tables_path),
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
        let transport = WasmHostTransport::global();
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
                // Attempt gesture-gated clipboard write during Press activation.
                let mut cw = ByteWriter::new();
                let _ = cw.put_str("pressed");
                let res = transport.call_sync(
                    nativeview_abi::hybrid_module_interface_id("Clipboard").raw(),
                    2,
                    cw.as_slice(),
                    &mut |_| {},
                );
                transport.log(NV_HOST_LOG_INFO, &format!("clip_press:{res:?}"));
                changed = true;
            } else if matches!(
                ev.interaction(),
                Some(
                    nativeview_abi::InteractionEvent::PointerMove
                        | nativeview_abi::InteractionEvent::Focus
                )
            ) {
                // Attempt gesture-gated clipboard write during passive event (MUST be denied!).
                let mut cw = ByteWriter::new();
                let _ = cw.put_str("spoofed");
                let res = transport.call_sync(
                    nativeview_abi::hybrid_module_interface_id("Clipboard").raw(),
                    2,
                    cw.as_slice(),
                    &mut |_| {},
                );
                transport.log(NV_HOST_LOG_INFO, &format!("clip_passive:{res:?}"));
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
        let transport = WasmHostTransport::global();
        if let Some(s) = props.get("route").and_then(|v| v.as_str()) {
            self.route = s.to_owned();
            transport.log(NV_HOST_LOG_INFO, &format!("route:{s}"));
            changed = true;
        }
        if let Some(b) = props.get("pulse").and_then(|v| v.as_bool()) {
            self.pulse.lock().unwrap().active = b;
            changed = true;
        }
        if let Some(val) = props.get("storage_test").and_then(|v| v.as_str()) {
            let mut put_w = ByteWriter::new();
            let _ = put_w.put_str("e2e");
            let _ = put_w.put_bytes(b"k");
            let _ = put_w.put_bytes(val.as_bytes());
            let _ = transport.call_sync(
                nativeview_abi::hybrid_module_interface_id("Storage").raw(),
                2,
                put_w.as_slice(),
                &mut |_| {},
            );

            let mut get_w = ByteWriter::new();
            let _ = get_w.put_str("e2e");
            let _ = get_w.put_bytes(b"k");
            let mut got = String::new();
            let _ = transport.call_sync(
                nativeview_abi::hybrid_module_interface_id("Storage").raw(),
                1,
                get_w.as_slice(),
                &mut |reply| {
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
        if props.get("large_reply_test").and_then(|v| v.as_bool()) == Some(true) {
            // 8 KiB payload exceeds WASM_HOST_SCRATCH_BYTES (4 KiB), exercising
            // NV_GUEST_STATUS_BUFFER_TOO_SMALL + nv_host_take_reply!
            let big = vec![b'Z'; 8192];
            let mut put_w = ByteWriter::new();
            let _ = put_w.put_str("e2e");
            let _ = put_w.put_bytes(b"big");
            let _ = put_w.put_bytes(&big);
            let _ = transport.call_sync(
                nativeview_abi::hybrid_module_interface_id("Storage").raw(),
                2,
                put_w.as_slice(),
                &mut |_| {},
            );

            let mut get_w = ByteWriter::new();
            let _ = get_w.put_str("e2e");
            let _ = get_w.put_bytes(b"big");
            let mut got_len = 0usize;
            let mut all_z = false;
            let _ = transport.call_sync(
                nativeview_abi::hybrid_module_interface_id("Storage").raw(),
                1,
                get_w.as_slice(),
                &mut |reply| {
                let mut r = ByteReader::new(reply);
                if r.read_bool().unwrap_or(false)
                    && let Ok(b) = r.read_bytes(DEFAULT_MAX_BYTES)
                {
                    got_len = b.len();
                    all_z = b.iter().all(|&c| c == b'Z');
                }
            });
            transport.log(NV_HOST_LOG_INFO, &format!("big_reply:{got_len}:{all_z}"));
        }
        if props.get("direct_forward_test").and_then(|v| v.as_bool()) == Some(true) {
            // 1. secure-store::set (method 2) -> must NOT double-prefix service!
            let mut ss = ByteWriter::new();
            let _ = ss.put_str("e2e_svc");
            let _ = ss.put_str("alice");
            let _ = ss.put_bytes(b"tok123");
            let ss_res = transport.call_sync(
                nativeview_abi::hybrid_module_interface_id("SecureStore").raw(),
                2,
                ss.as_slice(),
                &mut |_| {},
            );
            transport.log(NV_HOST_LOG_INFO, &format!("ss_set:{ss_res:?}"));

            // 2. video::create_session (method 2) + close_session (method 3)
            let mut vc = ByteWriter::new();
            let _ = vc.put_str("https://nativeview.org/clip.mp4");
            let _ = vc.put_bool(false);
            let _ = vc.put_bool(false);
            let _ = vc.put_bool(false);
            let _ = vc.put_bool(false);
            let _ = vc.put_f32(1.0);
            let _ = vc.put_f32(1.0);
            let _ = vc.put_u32(250);
            let mut sid = 0u32;
            let create_res = transport.call_sync(
                nativeview_abi::hybrid_module_interface_id("Video").raw(),
                2,
                vc.as_slice(),
                &mut |reply| {
                    let mut r = ByteReader::new(reply);
                    sid = r.read_u32().unwrap_or(0);
                },
            );
            let mut close_w = ByteWriter::new();
            let _ = close_w.put_u32(sid);
            let close_res = transport.call_sync(
                nativeview_abi::hybrid_module_interface_id("Video").raw(),
                3,
                close_w.as_slice(),
                &mut |_| {},
            );
            transport.log(
                NV_HOST_LOG_INFO,
                &format!("video:{create_res:?}:{sid}:{close_res:?}"),
            );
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

pub fn read_root_text(rt: &SurfaceRuntime) -> String {
    let guard = rt.acquire_scene().expect("acquire_scene");
    let view = guard.view();
    assert!(view.node_capacity > 1, "expected rendered nodes in NvSceneView");
    // SAFETY: `guard` holds the scene reader lock; text_slab is valid UTF-8.
    let strings = unsafe { core::slice::from_raw_parts(view.text_slab, view.text_slab_len as usize) };
    String::from_utf8_lossy(strings).into_owned()
}

pub fn read_root_opacity(rt: &SurfaceRuntime) -> f32 {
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
