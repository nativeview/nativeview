//! Native headless verification of `SystemEnvShowcaseApp` driving real `ReactiveRuntimeApp` +
//! `DirectSystemEnvClient` and live `EVENT_THEME_CHANGED` / `EVENT_LOCALE_CHANGED` push events
//! over `SystemEnvDesktopBridge` (`MemorySystemEnv`), `DirectSurfaceBinding`, and `HeadlessBackend`.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

use nativeview_abi::{
    ColorScheme, ContrastLevel, EventBatchBuf, FrameId, SurfaceId, SurfaceToken, TimestampUs,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{AppFrame, RuntimeApp, StoreBackend, Viewport, WakeBridge};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_system_env::{
    parse_locale_tag, MemorySystemEnv, ThemeSnapshot, EVENT_THEME_CHANGED,
    NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nativeview_system_env_showcase::create_system_env_surface;
use nativeview_system_env_showcase::desktop::SystemEnvDesktopBridge;
use nativeview_system_env_showcase::state::MemorySystemEnvHandle;
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nv_runtime::direct::{next_global_reload_gen, DirectDrainScratch, DirectSurfaceBinding};

static HEADLESS_GLOBAL_OPS_LOCK: Mutex<()> = Mutex::new(());

struct SystemEnvHarness {
    app: ReactiveRuntimeApp,
    binding: Option<DirectSurfaceBinding>,
    bridge: Option<SystemEnvDesktopBridge>,
    memory: Arc<MemorySystemEnv>,
    headless: HeadlessBackend,
    drain_scratch: DirectDrainScratch,
    changes_scratch: ChangeSet,
    frame: FrameId,
}

impl SystemEnvHarness {
    fn new(bind_host: bool) -> Self {
        let memory = Arc::new(MemorySystemEnv::new());
        let mut app = ReactiveRuntimeApp::new(create_system_env_surface())
            .with_context(MemorySystemEnvHandle::new(Arc::clone(&memory)));
        let (bridge, binding) = if bind_host {
            let b = SystemEnvDesktopBridge::try_with_backend(Arc::clone(&memory))
                .expect("SystemEnvDesktopBridge must register global Direct-FFI ops cleanly");
            let surface_token = SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen());
            let (surf_binding, _) =
                DirectSurfaceBinding::new(surface_token, Arc::new(WakeBridge::new()));
            app.bind_direct_host(Some(surf_binding.env()));
            (Some(b), Some(surf_binding))
        } else {
            (None, None)
        };

        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 800.0,
                height: 700.0,
                scale_factor: 1.0,
            },
        );

        let mut harness = Self {
            app,
            binding,
            bridge,
            memory,
            headless,
            drain_scratch: DirectDrainScratch::default(),
            changes_scratch: ChangeSet::default(),
            frame: FrameId::ZERO,
        };
        harness.commit();
        harness
    }

    fn drain_push_events(&mut self) -> bool {
        let Some(binding) = self.binding.as_ref() else {
            return false;
        };
        let (drained, dirty) = binding.queue().drain_with(
            &mut self.drain_scratch,
            &mut self.app,
            |a, req_id, status, payload| a.dispatch_direct_completion(req_id, status, payload),
            |a, svc_id, ev_id, flags, payload| {
                a.dispatch_direct_event(svc_id, ev_id, flags, payload)
            },
        );
        if drained || dirty {
            self.commit();
        }
        drained || dirty
    }

    fn commit(&mut self) {
        self.frame = self.frame.next();
        let has_changes = match self.app.render_frame(self.frame) {
            AppFrame::Direct { changes } => {
                self.changes_scratch.copy_from(changes);
                true
            }
            _ => false,
        };
        if has_changes {
            let store = self.app.surface().store();
            self.headless
                .commit(store, &self.changes_scratch)
                .expect("headless commit succeeded");
        }
    }

    fn store(&self) -> &NodeStore {
        self.app.surface().store()
    }

    fn node(&self, test_id: &str) -> NodeId {
        self.store()
            .find_by_test_id(test_id)
            .expect("target test_id must exist")
    }

    fn text_of(&self, test_id: &str) -> String {
        let id = self.node(test_id);
        gather_node_text(self.store(), id)
    }

    fn press(&mut self, test_id: &str) {
        let node = self.node(test_id);
        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::ROOT,
            node,
            TimestampUs(self.frame.0 * 16_000),
            10.0,
            10.0,
        );
        self.app.dispatch_events(batch.as_validated());
        self.commit();
    }
}

fn gather_node_text(store: &NodeStore, id: NodeId) -> String {
    let mut out = String::new();
    if let Some(tc) = store.try_row::<TextContent>(id) {
        out.push_str(tc.text());
    }
    for &child in store.children(id) {
        out.push_str(&gather_node_text(store, child));
    }
    out
}

#[test]
fn theme_and_locale_mutations_roundtrip_through_direct_system_env_client() {
    let _guard = HEADLESS_GLOBAL_OPS_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut h = SystemEnvHarness::new(true);

    // 1. Initial hydrate reads default Light / en-US snapshots via DirectSystemEnvClient.
    assert_eq!(h.text_of("badge-scheme"), "Scheme: Light");
    assert_eq!(h.text_of("badge-direction"), "Dir: LTR");
    assert_eq!(h.text_of("env-theme-scheme"), "Theme: Light | Contrast: Standard");
    assert_eq!(
        h.text_of("env-locale-tag"),
        "Locale: tag=en-US | lang=en | region=US"
    );
    assert_eq!(h.text_of("env-locale-tz"), "Timezone: UTC");
    assert_eq!(h.text_of("env-status-readout"), "Status: OK");

    // 2. Dark Retina preset mutates MemorySystemEnv and re-queries via Direct-FFI.
    h.press("preset-theme-dark");
    assert_eq!(h.text_of("badge-scheme"), "Scheme: Dark");
    assert_eq!(h.text_of("env-theme-scheme"), "Theme: Dark | Contrast: Standard");
    assert_eq!(h.text_of("env-theme-accent"), "Accent RGBA: #5E5CE6FF");
    assert_eq!(
        h.text_of("env-theme-scale"),
        "Scale: font=1.25x (1250) | DPR=2.00x (200)"
    );

    // 3. High Contrast + Reduced Motion preset updates all accessibility flags.
    h.press("preset-theme-high-contrast");
    assert_eq!(h.text_of("env-theme-scheme"), "Theme: Dark | Contrast: High");
    assert_eq!(
        h.text_of("env-theme-a11y"),
        "Accessibility: reduced_motion=true | reduced_transparency=true"
    );
    assert_eq!(h.text_of("env-theme-accent"), "Accent RGBA: #FFB800FF");
    assert_eq!(
        h.text_of("env-theme-scale"),
        "Scale: font=1.50x (1500) | DPR=2.00x (200)"
    );

    // 4. RTL Arabic locale preset (`ar-EG`, Africa/Cairo, 24h).
    h.press("preset-locale-ar");
    assert_eq!(h.text_of("badge-direction"), "Dir: RTL");
    assert_eq!(
        h.text_of("env-locale-tag"),
        "Locale: tag=ar-EG | lang=ar | region=EG"
    );
    assert_eq!(
        h.text_of("env-locale-dir"),
        "Formatting: direction=RTL | clock=24h"
    );
    assert_eq!(h.text_of("env-locale-tz"), "Timezone: Africa/Cairo");

    // 5. External host mutation picked up via Refresh button (`DirectSystemEnvClient`).
    h.memory.set_theme(ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        contrast: ContrastLevel::Standard,
        reduced_motion: false,
        reduced_transparency: true,
        accent_rgba: 0x10B9_81FF,
        font_scale_x1000: 1100,
        scale_factor_x100: 300,
    });
    h.memory.set_locale(parse_locale_tag(
        "de_DE.UTF-8",
        Some("Europe/Berlin".to_owned()),
        true,
    ));
    h.press("action-refresh");
    assert_eq!(h.text_of("badge-last-op"), "Refreshed");
    assert_eq!(h.text_of("badge-scheme"), "Scheme: Light");
    assert_eq!(h.text_of("badge-direction"), "Dir: LTR");
    assert_eq!(h.text_of("env-theme-accent"), "Accent RGBA: #10B981FF");
    assert_eq!(
        h.text_of("env-theme-scale"),
        "Scale: font=1.10x (1100) | DPR=3.00x (300)"
    );
    assert_eq!(
        h.text_of("env-locale-tag"),
        "Locale: tag=de-DE | lang=de | region=DE"
    );
    assert_eq!(h.text_of("env-locale-tz"), "Timezone: Europe/Berlin");
}

#[test]
fn push_events_from_memory_system_env_update_ui_without_pressing_refresh() {
    let _guard = HEADLESS_GLOBAL_OPS_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut h = SystemEnvHarness::new(true);
    // Drain any retained events emitted before this test started.
    let _ = h.drain_push_events();
    let base_events_text = h.text_of("env-events-count");
    let base_count: u32 = base_events_text
        .strip_prefix("Push Events Received: ")
        .and_then(|s| s.parse().ok())
        .expect("numeric push event count");

    // 1. Mutate theme in MemorySystemEnv -> bridge listener pushes EVENT_THEME_CHANGED -> UI updates without Refresh.
    h.memory.set_theme(ThemeSnapshot {
        color_scheme: Some(ColorScheme::Dark),
        contrast: ContrastLevel::High,
        reduced_motion: true,
        reduced_transparency: false,
        accent_rgba: 0xFF33_66FF,
        font_scale_x1000: 1400,
        scale_factor_x100: 200,
    });
    assert!(
        h.drain_push_events(),
        "MemorySystemEnv::set_theme must push EVENT_THEME_CHANGED through SystemEnvDesktopBridge"
    );
    assert_eq!(h.text_of("badge-last-op"), "Theme Event");
    assert_eq!(h.text_of("badge-scheme"), "Scheme: Dark");
    assert_eq!(h.text_of("env-theme-scheme"), "Theme: Dark | Contrast: High");
    assert_eq!(h.text_of("env-theme-accent"), "Accent RGBA: #FF3366FF");
    assert_eq!(
        h.text_of("env-events-count"),
        format!("Push Events Received: {}", base_count + 1)
    );

    // 2. Mutate locale in MemorySystemEnv -> bridge listener pushes EVENT_LOCALE_CHANGED -> UI updates without Refresh.
    h.memory.set_locale(parse_locale_tag(
        "he_IL.UTF-8",
        Some("Asia/Jerusalem".to_owned()),
        true,
    ));
    assert!(
        h.drain_push_events(),
        "MemorySystemEnv::set_locale must push EVENT_LOCALE_CHANGED through SystemEnvDesktopBridge"
    );
    assert_eq!(h.text_of("badge-last-op"), "Locale Event");
    assert_eq!(h.text_of("badge-direction"), "Dir: RTL");
    assert_eq!(
        h.text_of("env-locale-tag"),
        "Locale: tag=he-IL | lang=he | region=IL"
    );
    assert_eq!(h.text_of("env-locale-tz"), "Timezone: Asia/Jerusalem");
    assert_eq!(
        h.text_of("env-events-count"),
        format!("Push Events Received: {}", base_count + 2)
    );

    // 3. Malformed push payload surfaces decode error rather than silently ignoring it.
    let _ = h.app.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        0,
        &[0xFF, 0x00],
    );
    h.commit();
    assert_eq!(h.text_of("badge-last-op"), "Theme Event Error");
    assert!(
        h.text_of("env-status-readout")
            .starts_with("Status: decode theme event failed"),
        "expected decode error status, got: {}",
        h.text_of("env-status-readout")
    );

    // 4. Dropping SystemEnvDesktopBridge clears its active gate so subsequent mutations emit zero stale events.
    drop(h.bridge.take());
    h.memory.set_theme(ThemeSnapshot::default());
    assert!(
        !h.drain_push_events(),
        "dropped SystemEnvDesktopBridge must not emit stale events"
    );
}

#[test]
fn unbound_host_reports_error_gracefully_without_panicking() {
    let _guard = HEADLESS_GLOBAL_OPS_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut h = SystemEnvHarness::new(false);
    h.press("action-refresh");
    assert_eq!(
        h.text_of("env-status-readout"),
        "Status: SystemEnv Direct-FFI host not bound"
    );
    assert_eq!(h.text_of("badge-scheme"), "Scheme: (none)");
}
