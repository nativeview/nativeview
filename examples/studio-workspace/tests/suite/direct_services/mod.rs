//! Shared harness for the Studio Slice 1 Direct-FFI (`NV_IFACE_DIRECT_HOST = 6`) integration
//! tests: a controllable async slab, a full mock OS host env (`FullMockDirectEnv`), headless
//! render/press/type helpers, and a prelude of the imports every area test needs.

#![allow(dead_code, unused_imports)]

pub use std::collections::HashMap;
pub use std::ffi::c_void;
pub use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
pub use std::sync::{Arc, Mutex, OnceLock};


pub use crate::common::{headless_module, register_studio_tables, unique_test_dir};
pub use nativeview_tables::TestIdExt;
pub use nativeview_abi::{
    EventBatchBuf, FrameId, InterfaceId, LocalAsyncTable, NvDirectCancelFn, NvDirectEventSink,
    NvDirectHostEnv, NvModStatus, OwnedHostOps, SurfaceId, SurfaceToken, TimestampUs,
    NV_DIRECT_ABI_VERSION, NV_DIRECT_EVENT_FLAG_RETAINED,
};
pub use nativeview_backend_headless::HeadlessBackend;
pub use nativeview_clipboard::{
    box_clipboard_host_ops, ClipboardAsyncBackend, ClipboardBackend, MemoryClipboard, NvModClipboardHostOps,
    NV_MOD_CLIPBOARD_SCHEMA_HASH, NV_MOD_CLIPBOARD_SERVICE_ID,
};
pub use nativeview_desktop_menu::spec::emit_desktop_menu_menu_action;
pub use nativeview_desktop_menu::{
    box_desktop_menu_host_ops, MemoryDesktopMenu,
    MenuEventSource, NvModDesktopMenuHostOps, EVENT_MENU_ACTION,
    NV_MOD_DESKTOP_MENU_SCHEMA_HASH, NV_MOD_DESKTOP_MENU_SERVICE_ID,
};
pub use nativeview_engine::{AppFrame, NvApp, StoreBackend, StoreWireReplica, Viewport};
pub use nativeview_filesystem::{
    box_filesystem_host_ops, FilePickerOptions, FilesystemAsyncBackend, FilesystemBackend,
    FilesystemService, MemoryFilesystem, NvModFilesystemHostOps, SaveFileOptions,
    StandardPathKind, NV_MOD_FILESYSTEM_SCHEMA_HASH, NV_MOD_FILESYSTEM_SERVICE_ID,
};
pub use nativeview_haptics::{
    box_haptics_host_ops, MemoryHaptics, NotificationHaptic, NvModHapticsHostOps, RecordedHaptic,
    NV_MOD_HAPTICS_SCHEMA_HASH, NV_MOD_HAPTICS_SERVICE_ID,
};
pub use nativeview_host_services::{ServiceError, ServiceSlots};
pub use nativeview_interop::traits::ColorScheme;
pub use nativeview_linking::{
    box_linking_host_ops, LinkingBackend, MemoryLinking,
    NvModLinkingHostOps, EVENT_URL_RECEIVED, MAX_PENDING_URLS, NV_MOD_LINKING_SCHEMA_HASH,
    NV_MOD_LINKING_SERVICE_ID,
};
pub use nv_runtime::{CAbiAppAdapter, RuntimeApp};
pub use nativeview_secure_store::{
    box_secure_store_host_ops, MemorySecureStore, NvModSecureStoreHostOps,
    SecureStoreBackend, NV_MOD_SECURE_STORE_SCHEMA_HASH, NV_MOD_SECURE_STORE_SERVICE_ID,
};
pub use nativeview_studio_workspace_app::collab::try_use_studio_sync;
pub use nativeview_studio_workspace_app::direct_host::{
    self, STUDIO_EXTERNAL_DOCS_URL, STUDIO_KEYCHAIN_ACCOUNT, STUDIO_KEYCHAIN_SERVICE,
};
pub use nativeview_studio_workspace_app::menu::{
    MENU_FILE_EXPORT_MD, MENU_FILE_IMPORT_MD, MENU_VIEW_WORKBENCH,
};
pub use nativeview_studio_workspace_app::{
    ActiveView, DocBlockKind, StudioHostServices, StudioWorkspaceModule,
};
pub use nativeview_system_env::{
    box_system_env_host_ops, encode_locale_changed_event, ContrastLevel, LocaleSnapshot,
    MemorySystemEnv, NvModSystemEnvHostOps, TextDirection, ThemeSnapshot, EVENT_LOCALE_CHANGED,
    EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SCHEMA_HASH, NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
pub use nativeview_text_input::TextInput;

mod host;
pub use host::*;

mod filesystem;
mod host_lifecycle;
mod keychain;
mod linking;

pub fn encode_menu_action(item_id: u32) -> Vec<u8> {
    let buf: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    unsafe extern "C" fn capture(
        ctx: *mut c_void,
        _target: SurfaceToken,
        _service: nativeview_abi::HostServiceId,
        _event_id: u32,
        _flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        // SAFETY: `ctx` points to `buf` for this synchronous emit call.
        let target = unsafe { &*(ctx as *const Mutex<Vec<u8>>) };
        let slice = if len == 0 || ptr.is_null() {
            &[]
        } else {
            // SAFETY: `(ptr, len)` is valid during `capture`.
            unsafe { std::slice::from_raw_parts(ptr, len) }
        };
        *target.lock().expect("capture lock") = slice.to_vec();
        NvModStatus::Ok.as_i32()
    }
    let sink = NvDirectEventSink {
        sink_ctx: (&buf as *const Mutex<Vec<u8>>).cast_mut().cast(),
        emit_fn: Some(capture),
    };
    let st = emit_desktop_menu_menu_action(
        sink,
        SurfaceToken::new(SurfaceId::ROOT, 1),
        MenuEventSource::AppMenuBar,
        0,
        item_id,
    );
    assert_eq!(st, NvModStatus::Ok);
    buf.into_inner().expect("capture inner")
}

pub fn make_replica(width: f32, height: f32) -> StoreWireReplica<HeadlessBackend> {
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width,
            height,
            scale_factor: 1.0,
        },
    );
    StoreWireReplica::new(headless, nativeview_tables::tables::core_realization_order())
}

pub fn render_module_frame(
    module: &mut StudioWorkspaceModule,
    rep: &mut StoreWireReplica<HeadlessBackend>,
    frame_no: u64,
) {
    let bytes = module.render(FrameId(frame_no)).to_vec();
    if !bytes.is_empty() {
        rep.submit_nv02_frame(&bytes).expect("submit frame");
    }
}

pub fn press_test_id(
    module: &mut StudioWorkspaceModule,
    rep: &mut StoreWireReplica<HeadlessBackend>,
    test_id: &str,
    frame_no: &mut u64,
) {
    let node_id = module.surface().store().find_by_test_id(test_id);
    assert!(
        node_id.is_some(),
        "missing testID='{test_id}' in tree:\n{}",
        rep.backend().render_ascii_tree(rep.store())
    );
    let node_id = node_id.expect("checked above");
    let mut batch = EventBatchBuf::new();
    batch.push_press(
        SurfaceId::ROOT,
        node_id,
        TimestampUs(*frame_no * 16_000),
        10.0,
        10.0,
    );
    assert!(
        module.dispatch_events(batch.as_validated()),
        "press on '{test_id}' was not handled"
    );
    *frame_no += 1;
    render_module_frame(module, rep, *frame_no);
}

pub fn type_test_id(
    module: &mut StudioWorkspaceModule,
    rep: &mut StoreWireReplica<HeadlessBackend>,
    test_id: &str,
    text: &str,
    frame_no: &mut u64,
) {
    let node_id = module.surface().store().find_by_test_id(test_id);
    assert!(node_id.is_some(), "missing textinput testID='{test_id}'");
    let node_id = node_id.expect("checked above");
    use nativeview_text_input::TextInputEventBufExt;
    let mut batch = EventBatchBuf::new();
    batch.push_text_change(
        SurfaceId::ROOT,
        node_id,
        TimestampUs(*frame_no * 16_000),
        text,
    );
    assert!(
        module.dispatch_events(batch.as_validated()),
        "text_change on '{test_id}' was not handled"
    );
    *frame_no += 1;
    render_module_frame(module, rep, *frame_no);
}

pub fn sample_light_de_theme_locale() -> (ThemeSnapshot, LocaleSnapshot) {
    (
        ThemeSnapshot {
            color_scheme: Some(ColorScheme::Light),
            contrast: ContrastLevel::High,
            reduced_motion: true,
            reduced_transparency: false,
            accent_rgba: 0x38BD_F8FF,
            font_scale_x1000: 1500,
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
    )
}

pub fn sample_dark_en_theme_locale() -> (ThemeSnapshot, LocaleSnapshot) {
    (
        ThemeSnapshot {
            color_scheme: Some(ColorScheme::Dark),
            contrast: ContrastLevel::Standard,
            reduced_motion: false,
            reduced_transparency: false,
            accent_rgba: 0xA78B_FAFF,
            font_scale_x1000: 1000,
            scale_factor_x100: 200,
        },
        LocaleSnapshot::default(),
    )
}

pub fn drain_completions_into_module(
    host: &FullMockDirectEnv,
    module: &mut StudioWorkspaceModule,
) -> usize {
    let list = host.async_host.drain_completions();
    let count = list.len();
    for (local_id, st, payload) in list {
        assert!(
            module.dispatch_direct_completion(local_id, st, &payload),
            "expected dispatch_direct_completion to handle local_req_id={local_id}"
        );
    }
    count
}

/// Delivers a picker completion, then the completion of the file I/O it started.
pub fn drain_pick_then_io(host: &FullMockDirectEnv, module: &mut StudioWorkspaceModule) {
    assert_eq!(drain_completions_into_module(host, module), 1, "picker completion");
    assert_eq!(drain_completions_into_module(host, module), 1, "file I/O completion");
}
