//! Host environment integration of the Studio module: the native entry point paints the OS
//! appearance from its first frame, and a bound `NVE_IFACE_HOST = 5` host drives clipboard and
//! theme/locale sync, repainting the mounted surface in place.

use std::sync::Arc;

mod common;

use common::register_studio_tables;
use nve_abi::{FrameId, SurfaceId};
use nve_backend_headless::HeadlessBackend;
use nve_clipboard::{ClipboardClient, MemoryClipboard};
use nve_engine::{NveApp, StoreBackend, StoreWireReplica, Viewport};
use nve_host_services::{HostCallbackBridge, MemoryHostServices};
use nve_interop::traits::{ColorScheme, HighContrast, ReducedMotion};
use nve_studio_workspace::StudioWorkspaceModule;
use nve_system_env::{
    ContrastLevel, LocaleSnapshot, MemorySystemEnv, NativeSystemEnv, SystemEnvBackend, SystemEnvEvent,
    TextDirection, ThemeSnapshot,
};

#[test]
fn native_entry_point_paints_the_os_appearance_before_a_host_binds() {
    let os = NativeSystemEnv::new();
    let (theme, locale) = (os.get_theme().expect("OS theme"), os.get_locale().expect("OS locale"));
    let mut module = StudioWorkspaceModule::create(SurfaceId::ROOT);
    let _ = module.render(FrameId(1));
    let env = module.state_snapshot().system_env;
    assert_eq!(env.theme, theme, "the first frame resolves the OS appearance, not the Studio default");
    assert_eq!(env.locale.tag, locale.tag);
}

#[test]
fn nve_iface_host_5_ffi_callbacks_clipboard_and_system_env_sync() {
    register_studio_tables();
    let mut module = common::headless_module(SurfaceId::ROOT);
    let first_frame = module.render(FrameId(1)).to_vec();
    assert!(!module.host_services().is_ffi_bound());

    // Prepare a simulated native host behind `HostCallbackBridge` (`NVE_IFACE_HOST = 5`).
    let host_mem = Arc::new(MemoryHostServices::new());
    host_mem.register(MemoryClipboard::new());
    host_mem.register(MemorySystemEnv::with_initial(
        ThemeSnapshot {
            color_scheme: Some(ColorScheme::Light),
            contrast: ContrastLevel::High,
            reduced_motion: true,
            reduced_transparency: false,
            accent_rgba: 0x38BD_F8FF,
            font_scale_x1000: 1250,
            scale_factor_x100: 200,
        },
        LocaleSnapshot {
            tag: "de-DE".into(),
            language: "de".into(),
            region: "DE".into(),
            text_direction: TextDirection::Ltr,
            uses_24h_clock: true,
            timezone: "Europe/Berlin".into(),
        },
    ));
    let bridge = HostCallbackBridge::new(Arc::clone(&host_mem));

    // Bind host callbacks across the `NVE_IFACE_HOST = 5` ABI contract.
    module.bind_host(Some(bridge.callbacks()));
    assert!(module.host_services().is_ffi_bound());

    // Binding automatically synced host theme & locale via `SystemEnvClient` into `TraitStore`!
    let snap = module.state_snapshot();
    assert_eq!(snap.color_scheme(), ColorScheme::Light);
    assert!(snap.trait_store().get::<HighContrast>());
    assert!(snap.trait_store().get::<ReducedMotion>());
    assert_eq!(snap.locale().as_str(), "de-DE");
    assert!(!snap.locale().is_rtl());

    // Render frame 2 (a delta on the still-mounted surface) and verify the live UI reflects the
    // synced Light + de-DE traits.
    let frame_bytes = module.render(FrameId(2)).to_vec();
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 1.0,
        },
    );
    let mut rep = StoreWireReplica::new(headless, nve_tables::tables::core_realization_order());
    rep.submit_nve2_frame(&first_frame).expect("frame 1");
    rep.submit_nve2_frame(&frame_bytes).expect("frame 2");
    let tree = rep.backend().render_ascii_tree(rep.store());
    assert!(
        tree.contains("Light | de-DE"),
        "Studio panel should render synced host ColorScheme + Locale:\n{tree}"
    );

    // Copying Markdown while FFI-bound routes through `NVE_IFACE_HOST = 5` into `host_mem`!
    let md = snap.active_doc_markdown();
    module
        .host_services()
        .copy_text(&md)
        .expect("FFI clipboard write");
    assert_eq!(
        ClipboardClient::new(&*host_mem)
            .read_text()
            .unwrap()
            .as_deref(),
        Some(md.as_str())
    );

    // Deliver live typed theme (Dark) and locale (ar-EG RTL) updates directly with zero serialization.
    let dark_theme = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Dark),
        contrast: ContrastLevel::Standard,
        reduced_motion: false,
        reduced_transparency: false,
        accent_rgba: 0xA78B_FAFF,
        font_scale_x1000: 1000,
        scale_factor_x100: 200,
    };
    let ar_locale = LocaleSnapshot {
        tag: "ar-EG".into(),
        language: "ar".into(),
        region: "EG".into(),
        text_direction: TextDirection::Rtl,
        uses_24h_clock: true,
        timezone: "Africa/Cairo".into(),
    };
    assert!(module.dispatch_system_env_events(&[
        SystemEnvEvent::ThemeChanged(dark_theme),
        SystemEnvEvent::LocaleChanged(ar_locale),
    ]));

    let updated = module.state_snapshot();
    assert_eq!(updated.color_scheme(), ColorScheme::Dark);
    assert_eq!(updated.locale().as_str(), "ar-EG");
    assert!(updated.locale().is_rtl());
    rep.submit_nve2_frame(module.render(FrameId(3))).expect("frame 3");
    let tree = rep.backend().render_ascii_tree(rep.store());
    assert!(
        tree.contains("Dark | ar-EG"),
        "live theme/locale events must repaint in place:\n{tree}"
    );

    // Canonical NveHostEventBatch Push(SERVICE_SYSTEM_ENV, EVENT_THEME_CHANGED) updates Studio,
    // while a raw non-batch 12-byte ThemeSnapshot slice is cleanly rejected (no repr-sniffing).
    let light_push = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        contrast: ContrastLevel::Standard,
        reduced_motion: false,
        reduced_transparency: false,
        accent_rgba: 0x38BD_F8FF,
        font_scale_x1000: 1000,
        scale_factor_x100: 200,
    };
    let raw_12 = light_push.to_repr_c_bytes();
    assert!(
        !module.dispatch_host_events(&raw_12),
        "raw 12-byte slice without NVHB magic must not be sniffed as ThemeSnapshot"
    );
    assert_eq!(module.state_snapshot().color_scheme(), ColorScheme::Dark);

    let mut stack_batch = [0u8; 56];
    let batch_slice = nve_abi::encode_single_push_into(
        &mut stack_batch,
        nve_abi::SERVICE_SYSTEM_ENV,
        nve_system_env::EVENT_THEME_CHANGED,
        &raw_12,
    )
    .expect("encode theme push batch");
    assert!(
        module.dispatch_host_events(batch_slice),
        "canonical NVHB theme Push batch must update Studio"
    );
    assert_eq!(module.state_snapshot().color_scheme(), ColorScheme::Light);

    // Unbinding restores clean fallback to `MemoryHostServices`.
    module.bind_host(None);
    assert!(!module.host_services().is_ffi_bound());
    module
        .host_services()
        .copy_text("fallback-memory-ok")
        .expect("fallback clipboard write");
    assert_eq!(
        module
            .host_services()
            .read_clipboard_text()
            .unwrap()
            .as_deref(),
        Some("fallback-memory-ok")
    );
}

#[test]
fn studio_host_services_delegates_invoke_with_transport_callback_without_leaking_pending() {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    use nve_abi::codec::{ByteTransport, TransportError};
    use nve_abi::{
        NveBufferSlice, NveHostCallbacks, NveHostEventBatchBuilder, NveHostStatus,
        SERVICE_CLIPBOARD,
    };
    use nve_clipboard::{
        decode_read_text_wire_reply, encode_read_text_wire_reply, METHOD_READ_TEXT,
    };
    use nve_host_services::{HostServiceByteTransport, HostServiceProvider};
    use nve_studio_workspace::StudioHostServices;

    let studio = StudioHostServices::new();
    studio
        .copy_text("from-fallback")
        .expect("fallback clipboard write");

    // 1. Unbound mode delegates `invoke_with_transport_callback` to the fallback provider.
    let fallback_done = Arc::new(Mutex::new(None::<Result<Vec<u8>, TransportError>>));
    let fallback_cb = Arc::clone(&fallback_done);
    HostServiceByteTransport::new(&studio).call_async(
        SERVICE_CLIPBOARD,
        METHOD_READ_TEXT,
        &[],
        Box::new(move |res| {
            *fallback_cb.lock().unwrap() = Some(res.map(|b| b.to_vec()));
        }),
    );
    let fallback_reply = fallback_done
        .lock()
        .unwrap()
        .take()
        .expect("unbound fallback callback must fire synchronously")
        .expect("unbound fallback reply must succeed");
    assert_eq!(
        decode_read_text_wire_reply(&fallback_reply)
            .expect("decode fallback reply")
            .as_deref(),
        Some("from-fallback")
    );

    // 2. Bound FFI mode delegates `invoke_with_transport_callback` to `self.ffi`, resolving
    //    `Pending` responses and cancellations without leaking pending slots.
    struct PendingHostCtx {
        last_request_id: AtomicU64,
    }

    unsafe extern "C" fn pending_invoke(
        host_ctx: *mut c_void,
        _service_id: u32,
        _method_id: u32,
        request_id: u64,
        _request: NveBufferSlice,
        _out_buf: *mut u8,
        _out_cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        // SAFETY: `host_ctx` points to `ctx` which outlives `studio.bind_host(None)`.
        let ctx = unsafe { &*(host_ctx as *const PendingHostCtx) };
        ctx.last_request_id.store(request_id, Ordering::Release);
        if !out_len.is_null() {
            // SAFETY: caller provides a valid writable `out_len` pointer.
            unsafe { *out_len = 0 };
        }
        NveHostStatus::Pending.as_i32()
    }

    let ctx = Box::new(PendingHostCtx {
        last_request_id: AtomicU64::new(0),
    });
    studio.bind_host(Some(NveHostCallbacks {
        host_ctx: (&*ctx as *const PendingHostCtx).cast_mut().cast(),
        invoke: Some(pending_invoke),
        channel_publish: None,
    }));

    let ffi_done = Arc::new(Mutex::new(None::<Result<Vec<u8>, TransportError>>));
    let ffi_cb = Arc::clone(&ffi_done);
    HostServiceByteTransport::new(&studio).call_async(
        SERVICE_CLIPBOARD,
        METHOD_READ_TEXT,
        &[],
        Box::new(move |res| {
            *ffi_cb.lock().unwrap() = Some(res.map(|b| b.to_vec()));
        }),
    );
    assert!(
        ffi_done.lock().unwrap().is_none(),
        "bound FFI call_async must wait for async response instead of firing synchronously with Pending"
    );
    let req_id = ctx.last_request_id.load(Ordering::Acquire);
    assert_ne!(req_id, 0);

    let reply_bytes = encode_read_text_wire_reply(Some("from-async-ffi")).expect("encode reply");
    let mut batch = NveHostEventBatchBuilder::new();
    batch
        .push_response(
            SERVICE_CLIPBOARD,
            METHOD_READ_TEXT,
            req_id,
            NveHostStatus::Ok,
            &reply_bytes,
        )
        .expect("push response");
    let report = studio
        .ingest_host_batch(batch.as_bytes())
        .expect("ingest response batch");
    assert_eq!(report.non_cancelled_responses, 1);

    let ffi_reply = ffi_done
        .lock()
        .unwrap()
        .take()
        .expect("bound FFI callback must fire on response batch")
        .expect("bound FFI response must succeed");
    assert_eq!(
        decode_read_text_wire_reply(&ffi_reply)
            .expect("decode async reply")
            .as_deref(),
        Some("from-async-ffi")
    );
    assert_eq!(
        studio.cancel_pending(),
        0,
        "resolved async call must not leak pending slots"
    );

    // Cancellation path also delivers `TransportError::Cancelled` and reclaims the slot.
    let cancel_done = Arc::new(Mutex::new(None::<Result<Vec<u8>, TransportError>>));
    let cancel_cb = Arc::clone(&cancel_done);
    HostServiceByteTransport::new(&studio).call_async(
        SERVICE_CLIPBOARD,
        METHOD_READ_TEXT,
        &[],
        Box::new(move |res| {
            *cancel_cb.lock().unwrap() = Some(res.map(|b| b.to_vec()));
        }),
    );
    assert_eq!(studio.cancel_pending(), 1);
    assert_eq!(
        cancel_done.lock().unwrap().take(),
        Some(Err(TransportError::Cancelled))
    );
    assert_eq!(studio.cancel_pending(), 0);

    studio.bind_host(None);
}

#[test]
fn service_window_insets_reach_mounted_studio_store_and_survive_try_restore_state() {
    use nve_abi::{
        encode_single_push_into, NVE_EVENT_WINDOW_KEYBOARD_INSETS,
        NVE_EVENT_WINDOW_SAFE_AREA_INSETS, NVE_KEYBOARD_INSET_FLAG_VISIBLE, SERVICE_WINDOW,
    };
    use nve_interop::traits::{KeyboardInsets, SafeAreaInsets};
    use nve_studio_workspace::ui::store::StudioStore;

    register_studio_tables();
    let mut module = common::headless_module(SurfaceId::ROOT);
    let _ = module.render(FrameId(1));

    // Mounted Studio components must share `DioxusSurface::traits()` directly (no shadowing
    // `<TraitProvider>` creating a disconnected `ReactiveTraitStore`).
    let surface_traits = module.surface().traits().clone();
    let (store_traits, owns_traits, root_ctx_traits) = module.surface_mut().in_root_scope(|| {
        let studio = StudioStore::from_root().expect("StudioStore mounted in root scope");
        (
            studio.traits(),
            studio.owns_traits(),
            nve_dioxus::traits::use_trait_store().expect("root ReactiveTraitStore available"),
        )
    });
    assert!(!owns_traits, "StudioStore mounted inside DioxusSurface must reuse root trait store");
    assert!(
        store_traits == surface_traits && root_ctx_traits == surface_traits,
        "StudioStore and mounted subtree must observe DioxusSurface::traits() directly"
    );

    let mut sa_payload = [0u8; 16];
    sa_payload[0..4].copy_from_slice(&54.0f32.to_le_bytes());
    sa_payload[8..12].copy_from_slice(&34.0f32.to_le_bytes());
    let mut sa_batch = [0u8; 64];
    let sa_wire = encode_single_push_into(
        &mut sa_batch,
        SERVICE_WINDOW,
        NVE_EVENT_WINDOW_SAFE_AREA_INSETS,
        &sa_payload,
    )
    .expect("encode safe-area push");
    assert!(module.dispatch_host_events(sa_wire));

    let mut kb_payload = [0u8; 8];
    kb_payload[0..4].copy_from_slice(&312.0f32.to_le_bytes());
    kb_payload[4..6].copy_from_slice(&250u16.to_le_bytes());
    kb_payload[6..8].copy_from_slice(&(NVE_KEYBOARD_INSET_FLAG_VISIBLE as u16).to_le_bytes());
    let mut kb_batch = [0u8; 64];
    let kb_wire = encode_single_push_into(
        &mut kb_batch,
        SERVICE_WINDOW,
        NVE_EVENT_WINDOW_KEYBOARD_INSETS,
        &kb_payload,
    )
    .expect("encode keyboard push");
    assert!(module.dispatch_host_events(kb_wire));

    let kb = store_traits.peek::<KeyboardInsets>();
    let sa = store_traits.peek::<SafeAreaInsets>();
    assert_eq!(kb.height, 312.0);
    assert_eq!(kb.animation_duration_ms, 250);
    assert!(kb.visible());
    assert_eq!(sa.top, 54.0);
    assert_eq!(sa.bottom, 34.0);

    // Unrelated Studio trait updates must preserve live window insets.
    let _ = module.dispatch_system_env_events(&[SystemEnvEvent::ThemeChanged(ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        contrast: ContrastLevel::Standard,
        reduced_motion: false,
        reduced_transparency: false,
        accent_rgba: 0x38BD_F8FF,
        font_scale_x1000: 1000,
        scale_factor_x100: 200,
    })]);
    assert_eq!(store_traits.peek::<KeyboardInsets>().height, 312.0);
    assert_eq!(store_traits.peek::<SafeAreaInsets>().bottom, 34.0);

    // State restoration rebuilds `self.surface` while preserving live `KeyboardInsets` and
    // `SafeAreaInsets` into the remounted Studio tree.
    let snap = module.snapshot_state().to_vec();
    assert!(module.try_restore_state(&snap));
    let _ = module.render(FrameId(2));

    let restored_surface_traits = module.surface().traits().clone();
    let restored_store_traits = module
        .surface_mut()
        .in_root_scope(|| StudioStore::from_root().expect("remounted StudioStore").traits());
    assert!(restored_store_traits == restored_surface_traits);
    assert_eq!(restored_store_traits.peek::<KeyboardInsets>().height, 312.0);
    assert_eq!(restored_store_traits.peek::<KeyboardInsets>().animation_duration_ms, 250);
    assert!(restored_store_traits.peek::<KeyboardInsets>().visible());
    assert_eq!(restored_store_traits.peek::<SafeAreaInsets>().top, 54.0);
    assert_eq!(restored_store_traits.peek::<SafeAreaInsets>().bottom, 34.0);
}
