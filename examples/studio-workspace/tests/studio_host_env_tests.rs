//! Host environment integration of the Studio module: the pure-spec entry point starts with
//! deterministic Studio defaults before a host binds, and a bound `NV_IFACE_DIRECT_HOST = 6`
//! host drives clipboard and theme/locale sync before Frame 1 and on live updates.

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

mod common;

use common::register_studio_tables;
use nativeview_abi::{
    FrameId, InterfaceId, NvDirectHostEnv, NvModStatus, OwnedHostOps, SurfaceId, SurfaceToken,
    NV_DIRECT_ABI_VERSION, NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_clipboard::{
    box_clipboard_backend_host_ops, ClipboardBackend, MemoryClipboard, NvModClipboardHostOps,
    NV_MOD_CLIPBOARD_SCHEMA_HASH, NV_MOD_CLIPBOARD_SERVICE_ID,
};
use nativeview_engine::{NvApp, StoreBackend, StoreWireReplica, Viewport};
use nativeview_interop::traits::{ColorScheme, HighContrast, ReducedMotion};
use nativeview_studio_workspace::StudioWorkspaceModule;
use nativeview_system_env::{
    box_system_env_backend_host_ops, encode_locale_changed_event, ContrastLevel, LocaleSnapshot,
    MemorySystemEnv, NvModSystemEnvHostOps, SystemEnvEvent, TextDirection, ThemeSnapshot,
    EVENT_LOCALE_CHANGED, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SCHEMA_HASH,
    NV_MOD_SYSTEM_ENV_SERVICE_ID,
};

struct LocalDirectEnv {
    clip_ops: OwnedHostOps<NvModClipboardHostOps>,
    env_ops: OwnedHostOps<NvModSystemEnvHostOps>,
}

unsafe extern "C" fn local_get_host_ops(
    env_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    if env_ctx.is_null() {
        return std::ptr::null();
    }
    // SAFETY: `env_ctx` points to a pinned `Box<LocalDirectEnv>` outliving the binding.
    let ctx = unsafe { &*(env_ctx as *const LocalDirectEnv) };
    if interface_id == InterfaceId(NV_MOD_CLIPBOARD_SERVICE_ID.raw())
        && schema_hash == NV_MOD_CLIPBOARD_SCHEMA_HASH
        && std::mem::size_of::<NvModClipboardHostOps>() >= expected_size
    {
        return ctx.clip_ops.as_ptr().cast();
    }
    if interface_id == InterfaceId(NV_MOD_SYSTEM_ENV_SERVICE_ID.raw())
        && schema_hash == NV_MOD_SYSTEM_ENV_SCHEMA_HASH
        && std::mem::size_of::<NvModSystemEnvHostOps>() >= expected_size
    {
        return ctx.env_ops.as_ptr().cast();
    }
    std::ptr::null()
}

fn make_direct_env(ctx: &LocalDirectEnv) -> NvDirectHostEnv {
    NvDirectHostEnv {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: std::mem::size_of::<NvDirectHostEnv>() as u32,
        surface: SurfaceToken::new(SurfaceId::ROOT, 1),
        env_ctx: (ctx as *const LocalDirectEnv).cast_mut().cast(),
        get_host_ops: Some(local_get_host_ops),
        alloc_async_slot: None,
        cancel_async_slot: None,
        async_done: None,
        wake: None,
    }
}

#[test]
fn pure_spec_entry_point_uses_defaults_pre_bind_and_syncs_host_env_on_frame_1() {
    let mut module = StudioWorkspaceModule::create(SurfaceId::ROOT);
    let pre_bind = module.state_snapshot().system_env;
    assert_eq!(pre_bind.theme.color_scheme, Some(ColorScheme::Dark));
    assert_eq!(pre_bind.locale.tag, "en-US");

    let host_clip = Arc::new(MemoryClipboard::new());
    let host_theme = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        contrast: ContrastLevel::High,
        reduced_motion: true,
        ..ThemeSnapshot::default()
    };
    let host_locale = LocaleSnapshot {
        tag: "fr-FR".into(),
        language: "fr".into(),
        region: "FR".into(),
        text_direction: TextDirection::Ltr,
        uses_24h_clock: true,
        timezone: "Europe/Paris".into(),
    };
    let host_env = Arc::new(MemorySystemEnv::with_initial(host_theme, host_locale.clone()));
    let direct_ctx = Box::new(LocalDirectEnv {
        clip_ops: box_clipboard_backend_host_ops(host_clip),
        env_ops: box_system_env_backend_host_ops(host_env),
    });

    module.bind_direct_host(Some(make_direct_env(&direct_ctx)));
    let _ = module.render(FrameId(1));
    let synced = module.state_snapshot().system_env;
    assert_eq!(synced.theme, host_theme, "Frame 1 must paint the host-bound OS theme");
    assert_eq!(synced.locale.tag, host_locale.tag);
}

#[test]
fn nv_iface_direct_host_6_clipboard_and_system_env_sync() {
    register_studio_tables();
    let mut module = common::headless_module(SurfaceId::ROOT);
    let first_frame = module.render(FrameId(1)).to_vec();
    assert!(!module.surface().direct_host().is_bound());

    // Prepare a simulated native host behind `NvDirectHostEnv` (`NV_IFACE_DIRECT_HOST = 6`).
    let host_clip = Arc::new(MemoryClipboard::new());
    let host_env = Arc::new(MemorySystemEnv::with_initial(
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
    let direct_ctx = Box::new(LocalDirectEnv {
        clip_ops: box_clipboard_backend_host_ops(Arc::clone(&host_clip)),
        env_ops: box_system_env_backend_host_ops(Arc::clone(&host_env)),
    });

    // Bind Direct-FFI host env across `NV_IFACE_DIRECT_HOST = 6`.
    module.bind_direct_host(Some(make_direct_env(&direct_ctx)));
    assert!(module.surface().direct_host().is_bound());

    // Binding automatically synced host theme & locale via `DirectSystemEnvClient` into `TraitStore`!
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
    let mut rep = StoreWireReplica::new(headless, nativeview_tables::tables::core_realization_order());
    rep.submit_nv02_frame(&first_frame).expect("frame 1");
    rep.submit_nv02_frame(&frame_bytes).expect("frame 2");
    let tree = rep.backend().render_ascii_tree(rep.store());
    assert!(
        tree.contains("Light | de-DE"),
        "Studio panel should render synced host ColorScheme + Locale:\n{tree}"
    );

    // Copying Markdown (>16 KiB single-pass, zero 4 KiB retry!) routes through Direct-FFI into `host_clip`!
    let md = format!("{}\n{}", snap.active_doc_markdown(), "LARGE-DIRECT-CLIP-".repeat(1200));
    module
        .copy_text(&md)
        .expect("Direct-FFI clipboard write");
    assert_eq!(host_clip.read_text().unwrap().as_deref(), Some(md.as_str()));
    assert_eq!(
        module.read_clipboard_text().unwrap().as_deref(),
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
    rep.submit_nv02_frame(module.render(FrameId(3))).expect("frame 3");
    let tree = rep.backend().render_ascii_tree(rep.store());
    assert!(
        tree.contains("Dark | ar-EG"),
        "live theme/locale events must repaint in place:\n{tree}"
    );

    // Direct-FFI push events (`NV_MOD_SYSTEM_ENV_SERVICE_ID`, `EVENT_THEME_CHANGED` / `EVENT_LOCALE_CHANGED`)
    // update Studio cleanly while legacy `dispatch_host_events` ignores raw 12B slices.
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

    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &raw_12,
    ));
    assert_eq!(module.state_snapshot().color_scheme(), ColorScheme::Light);

    let fr_locale = LocaleSnapshot {
        tag: "fr-FR".into(),
        language: "fr".into(),
        region: "FR".into(),
        text_direction: TextDirection::Ltr,
        uses_24h_clock: true,
        timezone: "Europe/Paris".into(),
    };
    let fr_bytes = encode_locale_changed_event(&fr_locale).expect("encode locale event");
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_LOCALE_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &fr_bytes,
    ));
    assert_eq!(module.state_snapshot().locale().as_str(), "fr-FR");

    // LocalAsyncTable completions dispatch cleanly and unbinding clears any remaining pending ops.
    let completed = Arc::new(Mutex::new(None::<(i32, Vec<u8>)>));
    let completed_c = Arc::clone(&completed);
    let req_ok = module
        .surface()
        .direct_host()
        .local_async()
        .insert(Box::new(move |st, data| {
            *completed_c.lock().unwrap() = Some((st, data.to_vec()));
        }));
    assert!(module.dispatch_direct_completion(req_ok, NvModStatus::Ok.as_i32(), b"direct-ok"));
    assert_eq!(
        completed.lock().unwrap().take(),
        Some((NvModStatus::Ok.as_i32(), b"direct-ok".to_vec()))
    );

    let _req_pending = module
        .surface()
        .direct_host()
        .local_async()
        .insert(Box::new(|_, _| {}));
    assert_eq!(module.surface().direct_host().local_async().len(), 1);

    // Unbinding clears pending local async entries and restores fallback to `ServiceSlots`.
    module.bind_direct_host(None);
    assert!(!module.surface().direct_host().is_bound());
    assert!(module.surface().direct_host().local_async().is_empty());
    module
        .copy_text("fallback-memory-ok")
        .expect("fallback clipboard write");
    assert_eq!(
        module.read_clipboard_text().unwrap().as_deref(),
        Some("fallback-memory-ok")
    );
}
#[test]
fn service_window_insets_reach_mounted_studio_store_and_survive_try_restore_state() {
    use nativeview_abi::{
        encode_single_push_into, NV_EVENT_WINDOW_KEYBOARD_INSETS,
        NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_KEYBOARD_INSET_FLAG_VISIBLE, SERVICE_WINDOW,
    };
    use nativeview_interop::traits::{KeyboardInsets, SafeAreaInsets};
    use nativeview_studio_workspace::ui::store::StudioStore;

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
            nativeview_dioxus::traits::use_trait_store().expect("root ReactiveTraitStore available"),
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
        NV_EVENT_WINDOW_SAFE_AREA_INSETS,
        &sa_payload,
    )
    .expect("encode safe-area push");
    assert!(module.dispatch_host_events(sa_wire));

    let mut kb_payload = [0u8; 8];
    kb_payload[0..4].copy_from_slice(&312.0f32.to_le_bytes());
    kb_payload[4..6].copy_from_slice(&250u16.to_le_bytes());
    kb_payload[6..8].copy_from_slice(&(NV_KEYBOARD_INSET_FLAG_VISIBLE as u16).to_le_bytes());
    let mut kb_batch = [0u8; 64];
    let kb_wire = encode_single_push_into(
        &mut kb_batch,
        SERVICE_WINDOW,
        NV_EVENT_WINDOW_KEYBOARD_INSETS,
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

#[test]
fn direct_event_subscriber_on_theme_changed_does_not_short_circuit_studio_env_apply() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use nativeview_interop::traits::TextScale;

    register_studio_tables();
    let mut module = common::headless_module(SurfaceId::ROOT);
    let _ = module.render(FrameId(1));

    // Register a DirectEventBus subscriber on EVENT_THEME_CHANGED so `surface.dispatch_direct_event`
    // returns `true` — StudioWorkspaceModule MUST still run `apply_env_report` (no `||` short-circuit)!
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_cb = Arc::clone(&hits);
    let _sub = module.surface().direct_events().subscribe(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        move |_| {
            hits_cb.fetch_add(1, Ordering::AcqRel);
        },
    );

    let light_hc = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        contrast: ContrastLevel::High,
        reduced_motion: true,
        reduced_transparency: false,
        accent_rgba: 0x2563_EBFF,
        font_scale_x1000: 1500,
        scale_factor_x100: 200,
    }
    .to_repr_c_bytes();
    assert!(module.dispatch_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &light_hc,
    ));
    assert_eq!(hits.load(Ordering::Acquire), 1);

    let traits = module.surface().traits();
    assert_eq!(
        traits.peek::<ColorScheme>(),
        ColorScheme::Light,
        "apply_env_report must still update ColorScheme when a DirectEventBus subscriber handles EVENT_THEME_CHANGED"
    );
    assert!(traits.peek::<HighContrast>());
    assert!(traits.peek::<ReducedMotion>());
    assert!((traits.peek::<TextScale>() - 1.5).abs() < 1e-4);
}
