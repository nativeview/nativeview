//! End-to-end integration tests for **Aether Studio Workspace — Slice 1**:
//! unified Direct-FFI (`NVE_IFACE_DIRECT_HOST = 6`) bridge + live OS host services
//! (`clipboard`, `system-env`, `desktop-menu`, `linking`, `haptics`, `filesystem`, `secure-store`),
//! including a real `CAbiAppAdapter` (`nve_get_interface`) round-trip.

#![cfg(all(
    feature = "filesystem",
    feature = "secure-store",
    not(target_arch = "wasm32")
))]

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

mod common;

use common::{find_in_store, headless_module, register_studio_tables, unique_test_dir};
use nve_abi::{
    EventBatchBuf, FrameId, InterfaceId, LocalAsyncTable, NveDirectCancelFn, NveDirectEventSink,
    NveDirectHostEnv, NveModStatus, OwnedHostOps, SurfaceId, SurfaceToken, TimestampUs,
    NVE_DIRECT_ABI_VERSION, NVE_DIRECT_EVENT_FLAG_RETAINED,
};
use nve_backend_headless::HeadlessBackend;
use nve_clipboard::{
    box_clipboard_backend_host_ops, ClipboardBackend, MemoryClipboard, NveModClipboardHostOps,
    NVE_MOD_CLIPBOARD_SCHEMA_HASH, NVE_MOD_CLIPBOARD_SERVICE_ID,
};
use nve_desktop_menu::generated::emit_desktop_menu_menu_action;
use nve_desktop_menu::{
    box_desktop_menu_backend_host_ops, MemoryDesktopMenu, MenuEventSource,
    NveModDesktopMenuHostOps, EVENT_MENU_ACTION, NVE_MOD_DESKTOP_MENU_SCHEMA_HASH,
    NVE_MOD_DESKTOP_MENU_SERVICE_ID,
};
use nve_engine::{AppFrame, NveApp, StoreBackend, StoreWireReplica, Viewport};
use nve_filesystem::generated::{
    FilesystemAsyncBackend, FilesystemBackend as GeneratedFilesystemBackend,
};
use nve_filesystem::{
    box_filesystem_backend_host_ops, box_filesystem_host_ops, FilePickerOptions,
    FilesystemBackend, MemoryFilesystem, NveModFilesystemHostOps, SaveFileOptions,
    StandardPathKind, NVE_MOD_FILESYSTEM_SCHEMA_HASH, NVE_MOD_FILESYSTEM_SERVICE_ID,
};
use nve_haptics::{
    box_haptics_backend_host_ops, MemoryHaptics, NotificationHaptic, NveModHapticsHostOps,
    RecordedHaptic, NVE_MOD_HAPTICS_SCHEMA_HASH, NVE_MOD_HAPTICS_SERVICE_ID,
};
use nve_host_services::{ServiceError, ServiceSlots};
use nve_interop::traits::ColorScheme;
use nve_linking::{
    box_linking_backend_host_ops, encode_url_received_payload, LinkingBackend, MemoryLinking,
    NveModLinkingHostOps, EVENT_URL_RECEIVED, MAX_PENDING_URLS, NVE_MOD_LINKING_SCHEMA_HASH,
    NVE_MOD_LINKING_SERVICE_ID,
};
use nve_runtime::{CAbiAppAdapter, RuntimeApp};
use nve_secure_store::{
    box_secure_store_backend_host_ops, MemorySecureStore, NveModSecureStoreHostOps,
    SecureStoreBackend, NVE_MOD_SECURE_STORE_SCHEMA_HASH, NVE_MOD_SECURE_STORE_SERVICE_ID,
};
use nve_studio_workspace::collab::try_use_studio_sync;
use nve_studio_workspace::direct_host::{
    self, STUDIO_EXTERNAL_DOCS_URL, STUDIO_KEYCHAIN_ACCOUNT, STUDIO_KEYCHAIN_SERVICE,
};
use nve_studio_workspace::menu::{
    MENU_FILE_EXPORT_MD, MENU_FILE_IMPORT_MD, MENU_VIEW_WORKBENCH,
};
use nve_studio_workspace::{
    ActiveView, DocBlockKind, StudioHostServices, StudioWorkspaceModule,
};
use nve_system_env::{
    box_system_env_backend_host_ops, encode_locale_changed_event, ContrastLevel, LocaleSnapshot,
    MemorySystemEnv, NveModSystemEnvHostOps, TextDirection, ThemeSnapshot, EVENT_LOCALE_CHANGED,
    EVENT_THEME_CHANGED, NVE_MOD_SYSTEM_ENV_SCHEMA_HASH, NVE_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nve_tables::tables::TextInput;

nve_engine::export_nve_app!(StudioWorkspaceModule, symbol = nve_studio_cabi_direct_test_iface);

unsafe extern "C" {
    fn nve_studio_cabi_direct_test_iface(id: InterfaceId) -> *const c_void;
}

// ---- Test Async Slab + Controllable OS Host Harness ----

type PickDoneCb = Box<dyn FnOnce(Result<Vec<String>, NveModStatus>) + Send>;
type SaveDoneCb = Box<dyn FnOnce(Result<Option<String>, NveModStatus>) + Send>;

#[derive(Default)]
struct AsyncHostRecord {
    ready_completions: Mutex<Vec<(u64, i32, Vec<u8>)>>,
    cancelled_slab_ids: Mutex<Vec<u64>>,
    inline_local_async: Mutex<Option<Arc<LocalAsyncTable>>>,
}

impl AsyncHostRecord {
    fn drain_completions(&self) -> Vec<(u64, i32, Vec<u8>)> {
        std::mem::take(&mut *self.ready_completions.lock().expect("ready lock"))
    }

    fn cancelled_ids(&self) -> Vec<u64> {
        self.cancelled_slab_ids.lock().expect("cancelled lock").clone()
    }

    fn set_inline_local_async(&self, table: Option<Arc<LocalAsyncTable>>) {
        *self.inline_local_async.lock().expect("inline lock") = table;
    }
}

struct SlabSlotEntry {
    local_req_id: u64,
    surface: SurfaceToken,
    host_cancel_fn: Option<NveDirectCancelFn>,
    host_cancel_ctx: *mut c_void,
    host: Arc<AsyncHostRecord>,
}

// SAFETY: Test-only harness pointers (`host_cancel_ctx`) belong to `OwnedHostOps` kept alive by
// the enclosing `Box<FullMockDirectEnv>` for the entire test scope.
unsafe impl Send for SlabSlotEntry {}

fn mock_slab() -> &'static Mutex<HashMap<u64, SlabSlotEntry>> {
    static SLAB: OnceLock<Mutex<HashMap<u64, SlabSlotEntry>>> = OnceLock::new();
    SLAB.get_or_init(|| Mutex::new(HashMap::new()))
}

static NEXT_SLAB_ID: AtomicU64 = AtomicU64::new(100);

enum FsDispatchMode {
    Deferred,
    InlinePick(Result<Vec<String>, NveModStatus>),
    InlineSave(Result<Option<String>, NveModStatus>),
}

struct ControllableAsyncFs {
    mode: Mutex<FsDispatchMode>,
    pending_picks: Mutex<Vec<PickDoneCb>>,
    pending_saves: Mutex<Vec<SaveDoneCb>>,
    pick_calls: AtomicUsize,
    save_calls: AtomicUsize,
    cancel_calls: AtomicUsize,
    next_backend_id: AtomicU64,
}

impl ControllableAsyncFs {
    fn deferred() -> Self {
        Self {
            mode: Mutex::new(FsDispatchMode::Deferred),
            pending_picks: Mutex::new(Vec::new()),
            pending_saves: Mutex::new(Vec::new()),
            pick_calls: AtomicUsize::new(0),
            save_calls: AtomicUsize::new(0),
            cancel_calls: AtomicUsize::new(0),
            next_backend_id: AtomicU64::new(1),
        }
    }

    fn set_mode(&self, mode: FsDispatchMode) {
        *self.mode.lock().expect("fs mode lock") = mode;
    }

    fn complete_next_pick(&self, res: Result<Vec<String>, NveModStatus>) -> bool {
        let cb = {
            let mut q = self.pending_picks.lock().expect("picks lock");
            if q.is_empty() { None } else { Some(q.remove(0)) }
        };
        if let Some(cb) = cb {
            cb(res);
            true
        } else {
            false
        }
    }

    fn complete_next_save(&self, res: Result<Option<String>, NveModStatus>) -> bool {
        let cb = {
            let mut q = self.pending_saves.lock().expect("saves lock");
            if q.is_empty() { None } else { Some(q.remove(0)) }
        };
        if let Some(cb) = cb {
            cb(res);
            true
        } else {
            false
        }
    }
}

impl GeneratedFilesystemBackend for ControllableAsyncFs {
    fn standard_path(&self, _kind: StandardPathKind) -> Result<String, NveModStatus> {
        Ok(std::env::temp_dir().to_string_lossy().into_owned())
    }
}

impl FilesystemAsyncBackend for ControllableAsyncFs {
    fn pick_files(&self, _opts: FilePickerOptions, on_done: PickDoneCb) -> Option<u64> {
        self.pick_calls.fetch_add(1, Ordering::AcqRel);
        let inline = match &*self.mode.lock().expect("fs mode lock") {
            FsDispatchMode::InlinePick(res) => Some(res.clone()),
            _ => None,
        };
        if let Some(res) = inline {
            on_done(res);
            return None;
        }
        self.pending_picks.lock().expect("picks lock").push(on_done);
        Some(self.next_backend_id.fetch_add(1, Ordering::Relaxed))
    }

    fn save_file(&self, _opts: SaveFileOptions, on_done: SaveDoneCb) -> Option<u64> {
        self.save_calls.fetch_add(1, Ordering::AcqRel);
        let inline = match &*self.mode.lock().expect("fs mode lock") {
            FsDispatchMode::InlineSave(res) => Some(res.clone()),
            _ => None,
        };
        if let Some(res) = inline {
            on_done(res);
            return None;
        }
        self.pending_saves.lock().expect("saves lock").push(on_done);
        Some(self.next_backend_id.fetch_add(1, Ordering::Relaxed))
    }

    fn cancel(&self, _request_id: u64) {
        self.cancel_calls.fetch_add(1, Ordering::AcqRel);
    }
}

struct ControllableClipboard {
    inner: MemoryClipboard,
    fail_write: AtomicBool,
}

impl ControllableClipboard {
    fn new() -> Self {
        Self {
            inner: MemoryClipboard::new(),
            fail_write: AtomicBool::new(false),
        }
    }

    fn set_fail_write(&self, fail: bool) {
        self.fail_write.store(fail, Ordering::Release);
    }
}

impl ClipboardBackend for ControllableClipboard {
    fn read_text(&self) -> Result<Option<String>, ServiceError> {
        self.inner.read_text()
    }

    fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        if self.fail_write.load(Ordering::Acquire) {
            return Err(ServiceError::Unsupported);
        }
        self.inner.write_text(text)
    }

    fn has_text(&self) -> Result<bool, ServiceError> {
        self.inner.has_text()
    }

    fn clear(&self) -> Result<(), ServiceError> {
        self.inner.clear()
    }
}

struct CountingSecureStore {
    inner: MemorySecureStore,
    get_calls: AtomicUsize,
    set_calls: AtomicUsize,
    delete_calls: AtomicUsize,
    fail_delete: Mutex<Option<ServiceError>>,
}

impl CountingSecureStore {
    fn new() -> Self {
        Self {
            inner: MemorySecureStore::new(),
            get_calls: AtomicUsize::new(0),
            set_calls: AtomicUsize::new(0),
            delete_calls: AtomicUsize::new(0),
            fail_delete: Mutex::new(None),
        }
    }

    fn seed(&self, service: &str, account: &str, value: &[u8]) {
        self.inner.set(service, account, value).expect("seed secret");
    }

    fn peek(&self, service: &str, account: &str) -> Option<Vec<u8>> {
        self.inner.get(service, account).expect("peek secret")
    }

    fn set_fail_delete(&self, err: Option<ServiceError>) {
        *self.fail_delete.lock().expect("fail_delete lock") = err;
    }
}

impl SecureStoreBackend for CountingSecureStore {
    fn set(&self, service: &str, account: &str, value: &[u8]) -> Result<(), ServiceError> {
        self.set_calls.fetch_add(1, Ordering::AcqRel);
        self.inner.set(service, account, value)
    }

    fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, ServiceError> {
        self.get_calls.fetch_add(1, Ordering::AcqRel);
        self.inner.get(service, account)
    }

    fn delete(&self, service: &str, account: &str) -> Result<bool, ServiceError> {
        self.delete_calls.fetch_add(1, Ordering::AcqRel);
        if let Some(err) = self.fail_delete.lock().expect("fail_delete lock").clone() {
            return Err(err);
        }
        self.inner.delete(service, account)
    }
}

struct FullMockDirectEnv {
    clip: Arc<ControllableClipboard>,
    menu: Arc<MemoryDesktopMenu>,
    linking: Arc<MemoryLinking>,
    haptics: Arc<MemoryHaptics>,
    fs: Arc<ControllableAsyncFs>,
    secure: Arc<CountingSecureStore>,
    async_host: Arc<AsyncHostRecord>,
    expose_secure: bool,
    clip_ops: OwnedHostOps<NveModClipboardHostOps>,
    env_ops: OwnedHostOps<NveModSystemEnvHostOps>,
    menu_ops: OwnedHostOps<NveModDesktopMenuHostOps>,
    linking_ops: OwnedHostOps<NveModLinkingHostOps>,
    haptics_ops: OwnedHostOps<NveModHapticsHostOps>,
    fs_ops: OwnedHostOps<NveModFilesystemHostOps>,
    secure_ops: OwnedHostOps<NveModSecureStoreHostOps>,
}

impl FullMockDirectEnv {
    fn new(theme: ThemeSnapshot, locale: LocaleSnapshot) -> Box<Self> {
        let clip = Arc::new(ControllableClipboard::new());
        let env = Arc::new(MemorySystemEnv::with_initial(theme, locale));
        let menu = Arc::new(MemoryDesktopMenu::new());
        let linking = Arc::new(MemoryLinking::new());
        let haptics = Arc::new(MemoryHaptics::new());
        let fs = Arc::new(ControllableAsyncFs::deferred());
        let secure = Arc::new(CountingSecureStore::new());
        Box::new(Self {
            clip_ops: box_clipboard_backend_host_ops(Arc::clone(&clip)),
            env_ops: box_system_env_backend_host_ops(Arc::clone(&env)),
            menu_ops: box_desktop_menu_backend_host_ops(Arc::clone(&menu)),
            linking_ops: box_linking_backend_host_ops(Arc::clone(&linking)),
            haptics_ops: box_haptics_backend_host_ops(Arc::clone(&haptics)),
            fs_ops: box_filesystem_host_ops(Arc::clone(&fs)),
            secure_ops: box_secure_store_backend_host_ops(Arc::clone(&secure)),
            clip,
            menu,
            linking,
            haptics,
            fs,
            secure,
            async_host: Arc::new(AsyncHostRecord::default()),
            expose_secure: true,
        })
    }

    fn direct_env(&self) -> NveDirectHostEnv {
        NveDirectHostEnv {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: std::mem::size_of::<NveDirectHostEnv>() as u32,
            surface: SurfaceToken::new(SurfaceId::ROOT, 1),
            env_ctx: (self as *const Self).cast_mut().cast(),
            get_host_ops: Some(full_get_host_ops),
            alloc_async_slot: Some(full_alloc_async_slot),
            cancel_async_slot: Some(full_cancel_async_slot),
            async_done: Some(full_async_done),
            wake: None,
        }
    }
}

unsafe extern "C" fn full_get_host_ops(
    env_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    if env_ctx.is_null() {
        return std::ptr::null();
    }
    // SAFETY: `env_ctx` points to a pinned `Box<FullMockDirectEnv>` outliving the binding.
    let ctx = unsafe { &*(env_ctx as *const FullMockDirectEnv) };
    if interface_id == InterfaceId(NVE_MOD_CLIPBOARD_SERVICE_ID.raw())
        && schema_hash == NVE_MOD_CLIPBOARD_SCHEMA_HASH
        && std::mem::size_of::<NveModClipboardHostOps>() >= expected_size
    {
        return ctx.clip_ops.as_ptr().cast();
    }
    if interface_id == InterfaceId(NVE_MOD_SYSTEM_ENV_SERVICE_ID.raw())
        && schema_hash == NVE_MOD_SYSTEM_ENV_SCHEMA_HASH
        && std::mem::size_of::<NveModSystemEnvHostOps>() >= expected_size
    {
        return ctx.env_ops.as_ptr().cast();
    }
    if interface_id == InterfaceId(NVE_MOD_DESKTOP_MENU_SERVICE_ID.raw())
        && schema_hash == NVE_MOD_DESKTOP_MENU_SCHEMA_HASH
        && std::mem::size_of::<NveModDesktopMenuHostOps>() >= expected_size
    {
        return ctx.menu_ops.as_ptr().cast();
    }
    if interface_id == InterfaceId(NVE_MOD_LINKING_SERVICE_ID.raw())
        && schema_hash == NVE_MOD_LINKING_SCHEMA_HASH
        && std::mem::size_of::<NveModLinkingHostOps>() >= expected_size
    {
        return ctx.linking_ops.as_ptr().cast();
    }
    if interface_id == InterfaceId(NVE_MOD_HAPTICS_SERVICE_ID.raw())
        && schema_hash == NVE_MOD_HAPTICS_SCHEMA_HASH
        && std::mem::size_of::<NveModHapticsHostOps>() >= expected_size
    {
        return ctx.haptics_ops.as_ptr().cast();
    }
    if interface_id == InterfaceId(NVE_MOD_FILESYSTEM_SERVICE_ID.raw())
        && schema_hash == NVE_MOD_FILESYSTEM_SCHEMA_HASH
        && std::mem::size_of::<NveModFilesystemHostOps>() >= expected_size
    {
        return ctx.fs_ops.as_ptr().cast();
    }
    if ctx.expose_secure
        && interface_id == InterfaceId(NVE_MOD_SECURE_STORE_SERVICE_ID.raw())
        && schema_hash == NVE_MOD_SECURE_STORE_SCHEMA_HASH
        && std::mem::size_of::<NveModSecureStoreHostOps>() >= expected_size
    {
        return ctx.secure_ops.as_ptr().cast();
    }
    std::ptr::null()
}

unsafe extern "C" fn full_alloc_async_slot(
    env_ctx: *mut c_void,
    surface: SurfaceToken,
    local_req_id: u64,
    host_cancel_fn: Option<NveDirectCancelFn>,
    host_cancel_ctx: *mut c_void,
) -> u64 {
    if env_ctx.is_null() {
        return 0;
    }
    // SAFETY: `env_ctx` points to a pinned `Box<FullMockDirectEnv>` outliving the binding.
    let ctx = unsafe { &*(env_ctx as *const FullMockDirectEnv) };
    let slab_id = NEXT_SLAB_ID.fetch_add(1, Ordering::Relaxed);
    mock_slab().lock().expect("slab lock").insert(
        slab_id,
        SlabSlotEntry {
            local_req_id,
            surface,
            host_cancel_fn,
            host_cancel_ctx,
            host: Arc::clone(&ctx.async_host),
        },
    );
    slab_id
}

unsafe extern "C" fn full_cancel_async_slot(env_ctx: *mut c_void, slab_id: u64) -> i32 {
    if env_ctx.is_null() {
        return NveModStatus::InvalidArg.as_i32();
    }
    // SAFETY: `env_ctx` points to a pinned `Box<FullMockDirectEnv>` outliving the binding.
    let ctx = unsafe { &*(env_ctx as *const FullMockDirectEnv) };
    let entry = mock_slab().lock().expect("slab lock").remove(&slab_id);
    ctx.async_host
        .cancelled_slab_ids
        .lock()
        .expect("cancelled lock")
        .push(slab_id);
    if let Some(slot) = entry
        && let Some(cancel_fn) = slot.host_cancel_fn
    {
        // SAFETY: `host_cancel_ctx` belongs to the live `OwnedHostOps` for this test.
        unsafe { cancel_fn(slot.host_cancel_ctx, slot.surface, slab_id) };
    }
    NveModStatus::Ok.as_i32()
}

unsafe extern "C" fn full_async_done(
    _done_ctx: *mut c_void,
    slab_id: u64,
    status: i32,
    bytes_ptr: *const u8,
    bytes_len: usize,
) {
    let bytes = if bytes_len == 0 || bytes_ptr.is_null() {
        &[][..]
    } else {
        // SAFETY: `(bytes_ptr, bytes_len)` is valid for the duration of `async_done`.
        unsafe { std::slice::from_raw_parts(bytes_ptr, bytes_len) }
    };
    let Some(slot) = mock_slab().lock().expect("slab lock").remove(&slab_id) else {
        return;
    };
    let inline = slot
        .host
        .inline_local_async
        .lock()
        .expect("inline lock")
        .clone();
    if let Some(table) = inline {
        let _ = table.complete(slot.local_req_id, status, bytes);
    } else {
        slot.host
            .ready_completions
            .lock()
            .expect("ready lock")
            .push((slot.local_req_id, status, bytes.to_vec()));
    }
}

fn encode_menu_action(item_id: u32) -> Vec<u8> {
    let buf: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    unsafe extern "C" fn capture(
        ctx: *mut c_void,
        _target: SurfaceToken,
        _service: nve_abi::HostServiceId,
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
        NveModStatus::Ok.as_i32()
    }
    let sink = NveDirectEventSink {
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
    assert_eq!(st, NveModStatus::Ok);
    buf.into_inner().expect("capture inner")
}

fn make_replica(width: f32, height: f32) -> StoreWireReplica<HeadlessBackend> {
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width,
            height,
            scale_factor: 1.0,
        },
    );
    StoreWireReplica::new(headless, nve_tables::tables::core_realization_order())
}

fn render_module_frame(
    module: &mut StudioWorkspaceModule,
    rep: &mut StoreWireReplica<HeadlessBackend>,
    frame_no: u64,
) {
    let bytes = module.render(FrameId(frame_no)).to_vec();
    rep.submit_nve2_frame(&bytes).expect("submit frame");
}

fn press_test_id(
    module: &mut StudioWorkspaceModule,
    rep: &mut StoreWireReplica<HeadlessBackend>,
    test_id: &str,
    frame_no: &mut u64,
) {
    let node_id = find_in_store(module.surface().store(), test_id);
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

fn type_test_id(
    module: &mut StudioWorkspaceModule,
    rep: &mut StoreWireReplica<HeadlessBackend>,
    test_id: &str,
    text: &str,
    frame_no: &mut u64,
) {
    let node_id = find_in_store(module.surface().store(), test_id);
    assert!(node_id.is_some(), "missing textinput testID='{test_id}'");
    let node_id = node_id.expect("checked above");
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

fn sample_light_de_theme_locale() -> (ThemeSnapshot, LocaleSnapshot) {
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

fn sample_dark_en_theme_locale() -> (ThemeSnapshot, LocaleSnapshot) {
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

fn drain_completions_into_module(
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

#[test]
fn cabi_app_adapter_full_round_trip_system_env_frame1_linking_menu_and_async_fs() {
    register_studio_tables();
    let (light_theme, de_locale) = sample_light_de_theme_locale();
    let host = FullMockDirectEnv::new(light_theme, de_locale);
    host.linking
        .set_initial_url(Some("nve-studio://doc/2".into()));

    // SAFETY: `nve_studio_cabi_direct_test_iface` is statically linked by `export_nve_app!`.
    let mut app = unsafe {
        CAbiAppAdapter::from_get_interface(nve_studio_cabi_direct_test_iface, SurfaceId::ROOT)
    }
    .expect("CAbiAppAdapter must bind exported StudioWorkspaceModule");

    // Bind BEFORE Frame 1: Frame 1 must paint Light | de-DE (NOT clobbered by ServiceSlots)
    // and open Doc #2 from launch `initial_url()`.
    app.bind_direct_host(Some(host.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let AppFrame::Wire(f1) = app.render_frame(FrameId(1)) else {
        panic!("expected NVE2 wire frame");
    };
    rep.submit_nve2_frame(f1).expect("frame 1");
    let tree1 = rep.backend().render_ascii_tree(rep.store());
    assert!(
        tree1.contains("Light | de-DE"),
        "Frame 1 must reflect bound Direct-FFI SystemEnv (not ServiceSlots):\n{tree1}"
    );
    assert!(
        tree1.contains("Release Checklist: v1.0"),
        "Frame 1 must route to initial_url nve-studio://doc/2:\n{tree1}"
    );
    assert!(
        !host.menu.app_menu().is_empty(),
        "binding Direct-FFI desktop-menu host must install Studio app menu"
    );

    // Live theme + locale push events over C ABI (`NVE_IFACE_DIRECT_HOST = 6`).
    let (dark_theme, _) = sample_dark_en_theme_locale();
    assert!(app.dispatch_direct_event(
        NVE_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NVE_DIRECT_EVENT_FLAG_RETAINED,
        &dark_theme.to_repr_c_bytes(),
    ));
    let fr_bytes = encode_locale_changed_event(&LocaleSnapshot {
        tag: "fr-FR".into(),
        language: "fr".into(),
        region: "FR".into(),
        text_direction: TextDirection::Ltr,
        uses_24h_clock: true,
        timezone: "Europe/Paris".into(),
    })
    .expect("encode fr locale");
    assert!(app.dispatch_direct_event(
        NVE_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_LOCALE_CHANGED,
        NVE_DIRECT_EVENT_FLAG_RETAINED,
        &fr_bytes,
    ));

    // Menu action + unknown menu ID rejection over C ABI.
    assert!(app.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_VIEW_WORKBENCH),
    ));
    assert!(
        !app.dispatch_direct_event(
            NVE_MOD_DESKTOP_MENU_SERVICE_ID,
            EVENT_MENU_ACTION,
            0,
            &encode_menu_action(99_999),
        ),
        "unknown menu ID must return false"
    );

    // Live deep-link event + duplicate no-op + unmatched URL rejection over C ABI. Hosts enqueue
    // every URL before emitting `url_received`, which only wakes the drain.
    let link_payload = encode_url_received_payload("nve-studio://channel/design").expect("url");
    host.linking.enqueue_pending_url("nve-studio://channel/design").expect("enqueue");
    assert!(app.dispatch_direct_event(
        NVE_MOD_LINKING_SERVICE_ID,
        EVENT_URL_RECEIVED,
        0,
        &link_payload,
    ));
    assert!(
        !app.dispatch_direct_event(
            NVE_MOD_LINKING_SERVICE_ID,
            EVENT_URL_RECEIVED,
            0,
            &link_payload,
        ),
        "a wake-up with an already-drained queue must return false (no wasted frame)"
    );
    let external_payload = encode_url_received_payload("https://example.com/nope").expect("ext");
    host.linking.enqueue_pending_url("https://example.com/nope").expect("enqueue");
    assert!(
        !app.dispatch_direct_event(
            NVE_MOD_LINKING_SERVICE_ID,
            EVENT_URL_RECEIVED,
            0,
            &external_payload,
        ),
        "non-Studio URL must return false"
    );

    // Trigger async Markdown import via desktop menu action across the C ABI!
    let dir = unique_test_dir("cabi-import");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let md_path = dir.join("cabi-note.md");
    std::fs::write(&md_path, "# C-ABI Imported Spec\n\n- [x] Verified across FFI\n")
        .expect("write md");
    let _ = app.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert_eq!(host.fs.pick_calls.load(Ordering::Acquire), 1);
    assert!(host.fs.complete_next_pick(Ok(vec![md_path.to_string_lossy().into_owned()])));
    let completions = host.async_host.drain_completions();
    assert_eq!(completions.len(), 1);
    let (local_id, st, payload) = &completions[0];
    assert!(app.dispatch_direct_completion(*local_id, *st, payload));

    let AppFrame::Wire(f2) = app.render_frame(FrameId(2)) else {
        panic!("expected NVE2 wire frame 2");
    };
    rep.submit_nve2_frame(f2).expect("frame 2");
    let tree2 = rep.backend().render_ascii_tree(rep.store());
    assert!(tree2.contains("Dark | fr-FR"), "expected updated Dark | fr-FR:\n{tree2}");
    assert!(
        tree2.contains("C-ABI Imported Spec"),
        "expected imported Markdown doc rendered after C-ABI async completion:\n{tree2}"
    );
    let haptics_log = host.haptics.log();
    assert!(
        haptics_log.contains(&RecordedHaptic::Notification(NotificationHaptic::Success)),
        "expected #[batchable] confirm haptic batch after C-ABI import: {haptics_log:?}"
    );

    app.bind_direct_host(None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn filesystem_async_import_save_busy_guard_and_inline_sync_completion_no_deadlock() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale);
    let mut module = headless_module(SurfaceId::ROOT);
    module.bind_direct_host(Some(host.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);
    // Navigate to Docs view so `DocsFileActions` (`doc-import-md` / `doc-save-md`) mounts.
    press_test_id(&mut module, &mut rep, "nav-docs", &mut frame_no);

    let dir = unique_test_dir("fs-import-save");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let import_path = dir.join("rfc.md");
    std::fs::write(
        &import_path,
        "# Architecture RFC\n\n## Goals\n\n- [x] Done item\n- [ ] Todo item\n> Important callout\n```rust\nlet x = 42;\n```\nClosing summary paragraph.\n",
    )
    .expect("write rfc.md");

    // 1. Deferred async import + non-overlapping busy guard.
    press_test_id(&mut module, &mut rep, "doc-import-md", &mut frame_no);
    assert_eq!(host.fs.pick_calls.load(Ordering::Acquire), 1);
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Opening Markdown file...")
    );
    // Clicking again while busy MUST NOT start an overlapping picker!
    press_test_id(&mut module, &mut rep, "doc-import-md", &mut frame_no);
    assert_eq!(
        host.fs.pick_calls.load(Ordering::Acquire),
        1,
        "fs_busy guard must reject overlapping picker clicks"
    );

    assert!(host
        .fs
        .complete_next_pick(Ok(vec![import_path.to_string_lossy().into_owned()])));
    assert_eq!(drain_completions_into_module(&host, &mut module), 1);
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);

    let snap = module.state_snapshot();
    let doc = snap.active_doc().expect("imported doc active");
    assert_eq!(doc.title, "Architecture RFC");
    let kinds: Vec<DocBlockKind> = doc.blocks.iter().map(|b| b.kind).collect();
    assert_eq!(
        kinds,
        vec![
            DocBlockKind::Heading1,
            DocBlockKind::Heading2,
            DocBlockKind::Checklist { checked: true },
            DocBlockKind::Checklist { checked: false },
            DocBlockKind::Callout,
            DocBlockKind::Code,
            DocBlockKind::Paragraph,
        ]
    );
    assert!(
        host.haptics
            .log()
            .contains(&RecordedHaptic::Notification(NotificationHaptic::Success))
    );

    // 2. Deferred async save writes exported Markdown to disk.
    let save_path = dir.join("exported.md");
    press_test_id(&mut module, &mut rep, "doc-save-md", &mut frame_no);
    assert_eq!(host.fs.save_calls.load(Ordering::Acquire), 1);
    assert!(host
        .fs
        .complete_next_save(Ok(Some(save_path.to_string_lossy().into_owned()))));
    assert_eq!(drain_completions_into_module(&host, &mut module), 1);
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    let written = std::fs::read_to_string(&save_path).expect("saved markdown exists");
    assert!(written.contains("# Architecture RFC"));
    assert!(written.contains("Important callout"));
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Saved exported.md")
    );

    // 3. Inline synchronous completion inside `pick_files` (before `pick_files` returns) must
    // neither deadlock `WorkspaceState` nor leave `fs_busy` stuck!
    let sync_path = dir.join("inline-sync.md");
    std::fs::write(&sync_path, "# Inline Sync Doc\n\nNo deadlock.\n").expect("write inline");
    host.async_host
        .set_inline_local_async(Some(Arc::clone(module.surface().direct_host().local_async())));
    host.fs
        .set_mode(FsDispatchMode::InlinePick(Ok(vec![sync_path
            .to_string_lossy()
            .into_owned()])));
    press_test_id(&mut module, &mut rep, "doc-import-md", &mut frame_no);
    assert_eq!(
        module.state_snapshot().active_doc().map(|d| d.title.as_str()),
        Some("Inline Sync Doc")
    );
    // Immediately clicking again proves `fs_busy` was NOT left stuck `true`!
    let sync_path_2 = dir.join("inline-sync-2.md");
    std::fs::write(&sync_path_2, "# Inline Sync Two\n").expect("write inline 2");
    host.fs
        .set_mode(FsDispatchMode::InlinePick(Ok(vec![sync_path_2
            .to_string_lossy()
            .into_owned()])));
    press_test_id(&mut module, &mut rep, "doc-import-md", &mut frame_no);
    assert_eq!(
        module.state_snapshot().active_doc().map(|d| d.title.as_str()),
        Some("Inline Sync Two")
    );
    let inline_save_path = dir.join("inline-saved.md");
    host.fs.set_mode(FsDispatchMode::InlineSave(Ok(Some(
        inline_save_path.to_string_lossy().into_owned(),
    ))));
    press_test_id(&mut module, &mut rep, "doc-save-md", &mut frame_no);
    assert!(
        std::fs::read_to_string(&inline_save_path)
            .expect("inline saved md")
            .contains("# Inline Sync Two")
    );
    host.async_host.set_inline_local_async(None);
    module.bind_direct_host(None);

    // 4. `ServiceSlots` inline synchronous fallback (`MemoryFilesystem`) must also work deadlock-free.
    let mem_fs = Arc::new(MemoryFilesystem::new());
    mem_fs.set_pick_files_result(Ok(vec![sync_path.to_string_lossy().into_owned()]));
    let slots = ServiceSlots::builder()
        .set::<dyn FilesystemBackend>(mem_fs)
        .build();
    let mut slot_mod =
        StudioWorkspaceModule::with_services(SurfaceId::ROOT, Arc::new(StudioHostServices::with_slots(slots)));
    let mut rep2 = make_replica(1280.0, 800.0);
    let mut f2 = 1u64;
    render_module_frame(&mut slot_mod, &mut rep2, f2);
    press_test_id(&mut slot_mod, &mut rep2, "nav-docs", &mut f2);
    press_test_id(&mut slot_mod, &mut rep2, "doc-import-md", &mut f2);
    assert_eq!(
        slot_mod.state_snapshot().active_doc().map(|d| d.title.as_str()),
        Some("Inline Sync Doc")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn filesystem_cancellation_on_docs_unmount_host_unbind_and_try_restore_state() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale);
    let mut module = headless_module(SurfaceId::ROOT);
    module.bind_direct_host(Some(host.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);
    press_test_id(&mut module, &mut rep, "nav-docs", &mut frame_no);

    // (a) Unmount DocsView while DocsFileActions picker is in flight -> cancels host slot + resets busy!
    press_test_id(&mut module, &mut rep, "doc-import-md", &mut frame_no);
    assert_eq!(module.surface().direct_host().local_async().len(), 1);
    press_test_id(&mut module, &mut rep, "nav-board", &mut frame_no);
    assert_eq!(
        host.async_host.cancelled_ids().len(),
        1,
        "unmounting DocsView must cancel its owned in-flight picker slot"
    );
    assert!(
        module.surface().direct_host().local_async().is_empty(),
        "unmount cancellation must remove LocalAsyncTable entry"
    );
    // Navigate back to Docs and confirm picker can start again (fs_busy reset).
    press_test_id(&mut module, &mut rep, "nav-docs", &mut frame_no);
    press_test_id(&mut module, &mut rep, "doc-import-md", &mut frame_no);
    assert_eq!(host.fs.pick_calls.load(Ordering::Acquire), 2);
    // Unmount cleanup cancels #2 as well before we test (b).
    press_test_id(&mut module, &mut rep, "nav-board", &mut frame_no);
    assert_eq!(host.async_host.cancelled_ids().len(), 2);

    // (b) Bridge-owned picker (via Desktop Menu) cancelled on `bind_direct_host(None)`.
    let _ = module.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert_eq!(module.surface().direct_host().local_async().len(), 1);
    module.bind_direct_host(None);
    assert_eq!(
        host.async_host.cancelled_ids().len(),
        3,
        "unbinding host must cancel in-flight Bridge picker slot"
    );
    assert!(module.surface().direct_host().local_async().is_empty());
    assert!(
        !module.dispatch_direct_completion(1, NveModStatus::Ok.as_i32(), &[]),
        "stale completion after unbind must return false"
    );

    // (c) `try_restore_state` drops old surface (invoking `unbind_for_drop` -> `cancel_async_slot`),
    // while new surface inherits live `NveDirectHostEnv` WITHOUT re-running `initial_url()`.
    host.linking
        .set_initial_url(Some("nve-studio://channel/engineering".into()));
    module.bind_direct_host(Some(host.direct_env()));
    assert_eq!(
        module.state_snapshot().current.active_view,
        ActiveView::ChannelEngineering
    );
    // Navigate to Board, then snapshot & start an in-flight menu picker before restoring!
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    press_test_id(&mut module, &mut rep, "nav-board", &mut frame_no);
    let snap = module.snapshot_state().to_vec();
    let _ = module.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert_eq!(module.surface().direct_host().local_async().len(), 1);
    let cancelled_before = host.async_host.cancelled_ids().len();
    assert!(module.try_restore_state(&snap));
    assert_eq!(
        host.async_host.cancelled_ids().len(),
        cancelled_before + 1,
        "try_restore_state must drop old surface and cancel its in-flight slab slot"
    );
    assert!(module.surface().direct_host().is_bound());
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    assert_eq!(
        module.state_snapshot().current.active_view,
        ActiveView::Board,
        "remounting after try_restore_state must not clobber restored route with initial_url"
    );
    module.bind_direct_host(None);
}

#[test]
fn filesystem_512kib_limit_android_content_uri_and_unsupported_save_fallback() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale);
    let mut module = headless_module(SurfaceId::ROOT);
    module.bind_direct_host(Some(host.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);
    let initial_doc_count = module.state_snapshot().current.docs.len();

    let dir = unique_test_dir("fs-guards");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let huge_path = dir.join("huge.md");
    std::fs::write(&huge_path, vec![b'a'; direct_host::MAX_IMPORT_MARKDOWN_BYTES + 1])
        .expect("write huge");

    // 1. 512 KiB + 1 byte file rejected cleanly.
    let _ = module.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert!(host
        .fs
        .complete_next_pick(Ok(vec![huge_path.to_string_lossy().into_owned()])));
    assert_eq!(drain_completions_into_module(&host, &mut module), 1);
    assert_eq!(module.state_snapshot().current.docs.len(), initial_doc_count);
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Markdown file exceeds 512 KiB limit")
    );

    // 2. Android `content://` URI rejected gracefully on both import and save.
    let _ = module.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert!(host
        .fs
        .complete_next_pick(Ok(vec!["content://com.android.providers/doc/1".into()])));
    assert_eq!(drain_completions_into_module(&host, &mut module), 1);
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Android SAF content:// stream I/O not yet supported")
    );

    let _ = module.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_EXPORT_MD),
    );
    assert!(host
        .fs
        .complete_next_save(Ok(Some("content://com.android.providers/doc/2".into()))));
    assert_eq!(drain_completions_into_module(&host, &mut module), 1);
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Android SAF content:// stream I/O not yet supported")
    );

    // 3. `Unsupported` on Save degrades gracefully: copies MD to clipboard + opens preview!
    let _ = module.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_EXPORT_MD),
    );
    assert!(host.fs.complete_next_save(Err(NveModStatus::Unsupported)));
    assert_eq!(drain_completions_into_module(&host, &mut module), 1);
    let snap = module.state_snapshot();
    assert!(snap.current.doc_markdown_preview_open);
    assert_eq!(
        snap.last_clipboard_notice.as_deref(),
        Some("File picker unavailable — copied MD & opened preview")
    );
    assert_eq!(
        host.clip.read_text().expect("clip").as_deref(),
        Some(snap.active_doc_markdown().as_str())
    );

    // 4. `Unsupported` on Save when clipboard write ALSO fails reports honestly (P2-2).
    host.clip.set_fail_write(true);
    let _ = module.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_EXPORT_MD),
    );
    assert!(host.fs.complete_next_save(Err(NveModStatus::Unsupported)));
    assert_eq!(drain_completions_into_module(&host, &mut module), 1);
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("File picker unavailable — opened MD preview (clipboard unavailable)")
    );
    host.clip.set_fail_write(false);

    // Also test `box_filesystem_backend_host_ops` returning `ServiceError::Unsupported` cleanly.
    let unsupported_fs = Arc::new(MemoryFilesystem::new());
    unsupported_fs.set_save_file_result(Err(ServiceError::Unsupported));
    let _ops = box_filesystem_backend_host_ops(unsupported_fs);

    module.bind_direct_host(None);
    frame_no += 1;
    let _ = frame_no;
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn linking_pending_queue_is_loss_free_across_unbound_and_unmounted_windows_without_duplicates() {
    register_studio_tables();
    let default_env = nve_studio_workspace::StudioSystemEnv::default();
    let host = FullMockDirectEnv::new(default_env.theme, default_env.locale);
    let view = |m: &StudioWorkspaceModule| m.state_snapshot().current.active_view;
    let queue_empty = |h: &FullMockDirectEnv| h.linking.take_pending_url().unwrap().is_none();

    // Cold start: launch URL plus a second URL arrive before any binding; bind drains both FIFO.
    host.linking.set_initial_url(Some("nve-studio://doc/2".into()));
    host.linking.enqueue_pending_url("nve-studio://channel/engineering").expect("enqueue");
    let mut module = headless_module(SurfaceId::ROOT);
    module.bind_direct_host(Some(host.direct_env()));
    assert_eq!(view(&module), ActiveView::ChannelEngineering, "both URLs applied in order");
    assert!(queue_empty(&host), "bind must drain the whole queue");

    let mut rep = make_replica(1280.0, 800.0);
    render_module_frame(&mut module, &mut rep, 1);

    // Two URLs coalesce into one drain; the second wake-up finds nothing (no duplicate routing).
    let design = encode_url_received_payload("nve-studio://channel/design").expect("url");
    let docs = encode_url_received_payload("nve-studio://doc/2").expect("url");
    host.linking.enqueue_pending_url("nve-studio://channel/design").expect("enqueue");
    host.linking.enqueue_pending_url("nve-studio://doc/2").expect("enqueue");
    assert!(module.dispatch_direct_event(NVE_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED, 0, &design));
    assert_eq!(view(&module), ActiveView::Docs);
    assert!(!module.dispatch_direct_event(NVE_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED, 0, &docs));
    assert!(!module.dispatch_direct_event(NVE_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED, 0, &design));
    assert_eq!(view(&module), ActiveView::Docs, "stale payloads must never re-route");

    // URLs queued while unbound survive and are applied exactly once on rebind.
    module.bind_direct_host(None);
    host.linking.enqueue_pending_url("nve-studio://channel/design").expect("enqueue");
    module.bind_direct_host(Some(host.direct_env()));
    assert_eq!(view(&module), ActiveView::ChannelDesign);
    assert!(queue_empty(&host));

    // Overflowing burst: the host keeps the newest MAX_PENDING_URLS; one bounded drain empties it.
    for _ in 0..MAX_PENDING_URLS {
        host.linking.enqueue_pending_url("nve-studio://doc/2").expect("enqueue");
    }
    host.linking.enqueue_pending_url("nve-studio://channel/engineering").expect("enqueue");
    assert!(module.dispatch_direct_event(NVE_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED, 0, &docs));
    assert_eq!(view(&module), ActiveView::ChannelEngineering, "newest URL wins after overflow");
    assert!(queue_empty(&host));
}

#[test]
fn linking_initial_url_silent_ignore_live_events_and_external_url_scheme_guard() {
    register_studio_tables();
    let default_env = nve_studio_workspace::StudioSystemEnv::default();
    let host = FullMockDirectEnv::new(default_env.theme, default_env.locale);
    // Cold-start with non-Studio web shell URL must be ignored silently!
    host.linking
        .set_initial_url(Some("http://127.0.0.1:8080/?app=studio".into()));
    let mut module = headless_module(SurfaceId::ROOT);
    let initial_frames = module.state_snapshot().frame_count;
    module.bind_direct_host(Some(host.direct_env()));
    let snap0 = module.state_snapshot();
    assert_eq!(snap0.current.active_view, ActiveView::Board);
    assert_eq!(snap0.frame_count, initial_frames);
    assert_eq!(snap0.last_clipboard_notice, None);

    let mut rep = make_replica(1280.0, 800.0);
    render_module_frame(&mut module, &mut rep, 1);

    // Live `EVENT_URL_RECEIVED` routes once, sets notice, and rejects duplicates & non-Studio URLs.
    let eng_url = encode_url_received_payload("nve-studio://channel/engineering").expect("url");
    host.linking.enqueue_pending_url("nve-studio://channel/engineering").expect("enqueue");
    assert!(module.dispatch_direct_event(
        NVE_MOD_LINKING_SERVICE_ID,
        EVENT_URL_RECEIVED,
        0,
        &eng_url,
    ));
    let snap1 = module.state_snapshot();
    assert_eq!(snap1.current.active_view, ActiveView::ChannelEngineering);
    assert_eq!(
        snap1.last_clipboard_notice.as_deref(),
        Some("Link -> /channels")
    );
    assert!(!module.dispatch_direct_event(
        NVE_MOD_LINKING_SERVICE_ID,
        EVENT_URL_RECEIVED,
        0,
        &eng_url,
    ));
    let bogus = encode_url_received_payload("javascript:alert(1)").expect("js url");
    host.linking.enqueue_pending_url("javascript:alert(1)").expect("enqueue");
    assert!(!module.dispatch_direct_event(
        NVE_MOD_LINKING_SERVICE_ID,
        EVENT_URL_RECEIVED,
        0,
        &bogus,
    ));

    // `open_external_url` scheme validation blocks unsafe schemes BEFORE hitting host FFI.
    let dh = Some(module.surface().direct_host());
    let slots = Some(module.host_services().slots());
    assert!(direct_host::open_external_url(dh, slots, STUDIO_EXTERNAL_DOCS_URL).is_ok());
    assert!(
        direct_host::open_external_url(dh, slots, &format!("  {STUDIO_EXTERNAL_DOCS_URL}  "))
            .is_ok()
    );
    assert!(direct_host::open_external_url(dh, slots, "mailto:team@example.com").is_ok());
    assert!(direct_host::open_external_url(dh, slots, "http:foo").is_err());
    assert!(direct_host::open_external_url(dh, slots, "https:foo").is_err());
    assert!(direct_host::open_external_url(dh, slots, "https://").is_err());
    assert!(direct_host::open_external_url(dh, slots, "mailto:").is_err());
    assert!(direct_host::open_external_url(dh, slots, "javascript:alert(1)").is_err());
    assert!(direct_host::open_external_url(dh, slots, "data:text/html,hi").is_err());
    assert!(direct_host::open_external_url(dh, slots, "file:///etc/passwd").is_err());
    assert_eq!(
        host.linking.opened_urls(),
        vec![
            STUDIO_EXTERNAL_DOCS_URL.to_owned(),
            STUDIO_EXTERNAL_DOCS_URL.to_owned(),
            "mailto:team@example.com".to_owned(),
        ]
    );

    module.bind_direct_host(None);
}

#[test]
fn keychain_zero_startup_probe_masked_save_load_clear_and_zero_plaintext_leak() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale.clone());
    let mut module = headless_module(SurfaceId::ROOT);
    module.bind_direct_host(Some(host.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);

    // 1. ZERO startup `get(...)` call; UI reports `"Keychain: Ready"`.
    assert_eq!(
        host.secure.get_calls.load(Ordering::Acquire),
        0,
        "booting Studio must NEVER call secure_store.get() eagerly"
    );
    let tree1 = rep.backend().render_ascii_tree(rep.store());
    assert!(tree1.contains("Keychain: Ready"), "expected Keychain: Ready:\n{tree1}");

    // 2. Open masked editor, verify `TextInput.secure == true`, save token, verify zero plaintext leak!
    press_test_id(&mut module, &mut rep, "keychain-edit-btn", &mut frame_no);
    let input_id =
        find_in_store(module.surface().store(), "keychain-token-input").expect("token input");
    let ti = module
        .surface()
        .store()
        .try_row::<TextInput>(input_id)
        .expect("TextInput row");
    assert!(ti.secure(), "keychain-token-input MUST set secure: true");

    let secret = "tok-secret-999";
    type_test_id(&mut module, &mut rep, "keychain-token-input", secret, &mut frame_no);
    press_test_id(&mut module, &mut rep, "keychain-save-btn", &mut frame_no);

    assert_eq!(
        host.secure.peek(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT),
        Some(secret.as_bytes().to_vec())
    );
    let (has_tok, tok_len) = module.surface_mut().in_root_scope(|| {
        let ctrl = try_use_studio_sync().expect("StudioSyncController mounted");
        (ctrl.has_auth_token(), ctrl.auth_token_len())
    });
    assert!(has_tok && tok_len == Some(secret.len()));
    let tree_saved = rep.backend().render_ascii_tree(rep.store());
    assert!(
        tree_saved.contains("Keychain: Stored (14B)"),
        "expected Stored (14B):\n{tree_saved}"
    );
    assert!(
        !tree_saved.contains(secret),
        "rendered UI tree must NEVER contain plaintext secret"
    );
    let snap_bytes = module.snapshot_state().to_vec();
    assert!(
        !snap_bytes.windows(secret.len()).any(|w| w == secret.as_bytes()),
        "persisted WorkspaceState snapshot must NEVER contain plaintext secret"
    );

    // Toggling the Studio inspector panel off and back on keeps the in-memory token without `get()`.
    press_test_id(&mut module, &mut rep, "btn-toggle-studio", &mut frame_no);
    press_test_id(&mut module, &mut rep, "btn-toggle-studio", &mut frame_no);
    assert_eq!(host.secure.get_calls.load(Ordering::Acquire), 0);
    let tree_reopen = rep.backend().render_ascii_tree(rep.store());
    assert!(tree_reopen.contains("Keychain: Stored (14B)"));

    // 3. Clear deletes from Keychain and clears in-memory controller.
    press_test_id(&mut module, &mut rep, "keychain-clear-btn", &mut frame_no);
    assert_eq!(
        host.secure.peek(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT),
        None
    );
    let has_tok_after_clear = module
        .surface_mut()
        .in_root_scope(|| try_use_studio_sync().expect("sync").has_auth_token());
    assert!(!has_tok_after_clear);
    let tree_cleared = rep.backend().render_ascii_tree(rep.store());
    assert!(tree_cleared.contains("Keychain: Empty"));

    // 4. Fresh module with pre-seeded Keychain secret: 0 startup `get()`, then lazy `"Load Token"`.
    let host2 = FullMockDirectEnv::new(theme, locale);
    let seeded = "preseeded-key-42";
    host2
        .secure
        .seed(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT, seeded.as_bytes());
    let mut mod2 = headless_module(SurfaceId::ROOT);
    mod2.bind_direct_host(Some(host2.direct_env()));
    let mut rep2 = make_replica(1280.0, 800.0);
    let mut f2 = 1u64;
    render_module_frame(&mut mod2, &mut rep2, f2);
    assert_eq!(host2.secure.get_calls.load(Ordering::Acquire), 0);
    assert!(rep2.backend().render_ascii_tree(rep2.store()).contains("Keychain: Ready"));

    press_test_id(&mut mod2, &mut rep2, "keychain-load-btn", &mut f2);
    assert_eq!(host2.secure.get_calls.load(Ordering::Acquire), 1);
    let loaded_ok = mod2
        .surface_mut()
        .in_root_scope(|| try_use_studio_sync().expect("sync").has_auth_token());
    assert!(loaded_ok);
    let tree_loaded = rep2.backend().render_ascii_tree(rep2.store());
    assert!(tree_loaded.contains("Keychain: Stored (16B)"));
    assert!(!tree_loaded.contains(seeded));
    let snap2 = mod2.snapshot_state().to_vec();
    assert!(!snap2.windows(seeded.len()).any(|w| w == seeded.as_bytes()));

    // 5. Unbound host cleanly reports `"Keychain: Unavailable"` and clears volatile auth token.
    mod2.bind_direct_host(None);
    f2 += 1;
    render_module_frame(&mut mod2, &mut rep2, f2);
    assert!(rep2.backend().render_ascii_tree(rep2.store()).contains("Keychain: Unavailable"));
    let cleared_on_unbind = mod2
        .surface_mut()
        .in_root_scope(|| !try_use_studio_sync().expect("sync").has_auth_token());
    assert!(cleared_on_unbind);
    assert!(matches!(
        direct_host::secure_store_set(
            Some(mod2.surface().direct_host()),
            Some(mod2.host_services().slots()),
            b"blocked",
        ),
        Err(ServiceError::Unsupported)
    ));

    module.bind_direct_host(None);
}

#[test]
fn mobile_docs_header_preserves_compact_budget_while_palette_keeps_fs_actions() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale);
    let mut module = headless_module(SurfaceId::ROOT);
    module.bind_direct_host(Some(host.direct_env()));

    // Narrow mobile viewport (390x844): Docs header keeps its 3 compact buttons without desktop
    // `doc-import-md` / `doc-save-md` controls.
    let mut rep = make_replica(390.0, 844.0);
    let mut batch = EventBatchBuf::new();
    batch.push_layout(
        SurfaceId::ROOT,
        nve_abi::ROOT_NODE_ID,
        TimestampUs(1_000),
        0.0,
        0.0,
        390.0,
        844.0,
    );
    let _ = module.dispatch_events(batch.as_validated());
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);
    press_test_id(&mut module, &mut rep, "mobile-toggle-nav", &mut frame_no);
    press_test_id(&mut module, &mut rep, "nav-docs", &mut frame_no);

    assert!(
        find_in_store(module.surface().store(), "doc-import-md").is_none(),
        "compact mobile docs-header must not mount desktop doc-import-md button"
    );
    assert!(
        find_in_store(module.surface().store(), "doc-save-md").is_none(),
        "compact mobile docs-header must not mount desktop doc-save-md button"
    );
    // Still reachable via Command Palette / Menu on compact viewports!
    let _ = module.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert_eq!(host.fs.pick_calls.load(Ordering::Acquire), 1);

    module.bind_direct_host(None);
}

#[test]
fn p1_1_host_unbind_with_closed_panel_and_host_swap_clears_auth_token_and_repaints() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host_a = FullMockDirectEnv::new(theme, locale.clone());
    let host_b = FullMockDirectEnv::new(theme, locale);
    let mut module = headless_module(SurfaceId::ROOT);
    assert!(!module.bind_direct_host_sync(None));
    let _ = module.bind_direct_host_sync(Some(host_a.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);

    // Save a secret under Host A, then close StudioPanel so `KeychainSyncRow` is unmounted.
    press_test_id(&mut module, &mut rep, "keychain-edit-btn", &mut frame_no);
    type_test_id(&mut module, &mut rep, "keychain-token-input", "secret-host-a", &mut frame_no);
    press_test_id(&mut module, &mut rep, "keychain-save-btn", &mut frame_no);
    press_test_id(&mut module, &mut rep, "btn-toggle-studio", &mut frame_no);
    assert!(
        find_in_store(module.surface().store(), "sync-keychain-status").is_none(),
        "StudioPanel must be closed before testing unbind cleanup"
    );

    // (a) Unbind with StudioPanel closed: must return true AND clear auth_token BEFORE any render!
    assert!(
        module.bind_direct_host_sync(None),
        "unbinding a bound mounted surface must return true so leaves repaint"
    );
    let has_tok_after_unbind = module
        .surface_mut()
        .in_root_scope(|| try_use_studio_sync().expect("sync").has_auth_token());
    assert!(
        !has_tok_after_unbind,
        "auth_token must be cleared synchronously on unbind even when StudioPanel is closed"
    );
    assert!(
        !module.bind_direct_host_sync(None),
        "second idempotent unbind must return false"
    );

    // (b) Re-open StudioPanel, bind Host A, save secret, then directly swap Host A -> Host B
    // (both supporting secure-store, identical theme/locale).
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    press_test_id(&mut module, &mut rep, "btn-toggle-studio", &mut frame_no);
    assert!(module.bind_direct_host_sync(Some(host_a.direct_env())));
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    press_test_id(&mut module, &mut rep, "keychain-edit-btn", &mut frame_no);
    type_test_id(&mut module, &mut rep, "keychain-token-input", "secret-host-a", &mut frame_no);
    press_test_id(&mut module, &mut rep, "keychain-save-btn", &mut frame_no);
    assert!(rep.backend().render_ascii_tree(rep.store()).contains("Keychain: Stored (13B)"));

    assert!(
        module.bind_direct_host_sync(Some(host_b.direct_env())),
        "direct Host A -> Host B swap on mounted surface must return true for repaint"
    );
    let has_tok_after_swap = module
        .surface_mut()
        .in_root_scope(|| try_use_studio_sync().expect("sync").has_auth_token());
    assert!(
        !has_tok_after_swap,
        "Host A's auth_token must be cleared synchronously on Host A -> Host B swap"
    );
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    let tree_b = rep.backend().render_ascii_tree(rep.store());
    assert!(
        tree_b.contains("Keychain: Ready"),
        "KeychainSyncRow must reset from Stored to Ready after Host A -> Host B swap:\n{tree_b}"
    );

    // (c) Standalone DioxusSurface (bypassing StudioWorkspaceModule) clears token via
    // StudioDirectHostBridge even when StudioPanel is closed.
    press_test_id(&mut module, &mut rep, "btn-toggle-studio", &mut frame_no);
    module.surface_mut().in_root_scope(|| {
        try_use_studio_sync()
            .expect("sync")
            .set_auth_token(Some("standalone-tok".into()));
    });
    assert!(module.surface_mut().bind_direct_host(Some(host_a.direct_env())));
    frame_no += 1;
    render_module_frame(&mut module, &mut rep, frame_no);
    let standalone_cleared = module
        .surface_mut()
        .in_root_scope(|| !try_use_studio_sync().expect("sync").has_auth_token());
    assert!(
        standalone_cleared,
        "StudioDirectHostBridge must clear auth_token on standalone DioxusSurface host swap"
    );

    let _ = module.bind_direct_host_sync(None);
}

#[test]
fn p1_2_idempotent_bind_preserves_inflight_fs_op_and_does_not_hijack_navigation() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale);
    host.linking
        .set_initial_url(Some("nve-studio://doc/2".into()));
    let mut module = headless_module(SurfaceId::ROOT);
    let _ = module.bind_direct_host_sync(Some(host.direct_env()));
    assert_eq!(module.state_snapshot().current.active_view, ActiveView::Docs);

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);

    // User navigates to Board and kicks off an async Markdown import via menu.
    press_test_id(&mut module, &mut rep, "nav-board", &mut frame_no);
    assert_eq!(module.state_snapshot().current.active_view, ActiveView::Board);
    let _ = module.dispatch_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        0,
        &encode_menu_action(MENU_FILE_IMPORT_MD),
    );
    assert_eq!(module.surface().direct_host().local_async().len(), 1);

    // Idempotent re-bind with the exact same NveDirectHostEnv MUST NOT cancel in-flight ops,
    // MUST NOT hijack navigation back to initial_url, and MUST return false!
    assert!(
        !module.bind_direct_host_sync(Some(host.direct_env())),
        "idempotent bind_direct_host_sync(Some(same_env)) must return false"
    );
    assert!(
        host.async_host.cancelled_ids().is_empty(),
        "idempotent rebind must NOT abort live FsOpController ops"
    );
    assert_eq!(module.surface().direct_host().local_async().len(), 1);
    assert_eq!(
        module.state_snapshot().current.active_view,
        ActiveView::Board,
        "idempotent rebind must NOT hijack navigation back to initial_url"
    );

    // The preserved in-flight import still completes cleanly.
    let dir = unique_test_dir("idempotent-rebind");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let md_path = dir.join("kept.md");
    std::fs::write(&md_path, "# Survived Rebind\n\nStill alive.\n").expect("write");
    assert!(host
        .fs
        .complete_next_pick(Ok(vec![md_path.to_string_lossy().into_owned()])));
    assert_eq!(drain_completions_into_module(&host, &mut module), 1);
    assert_eq!(
        module.state_snapshot().active_doc().map(|d| d.title.as_str()),
        Some("Survived Rebind")
    );

    let _ = module.bind_direct_host_sync(None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p1_3_keychain_delete_error_and_load_invalid_utf8_or_empty_bytes() {
    register_studio_tables();
    let (theme, locale) = sample_dark_en_theme_locale();
    let host = FullMockDirectEnv::new(theme, locale.clone());
    let mut module = headless_module(SurfaceId::ROOT);
    let _ = module.bind_direct_host_sync(Some(host.direct_env()));

    let mut rep = make_replica(1280.0, 800.0);
    let mut frame_no = 1u64;
    render_module_frame(&mut module, &mut rep, frame_no);

    // (a) Failed `secure_store_delete` (IoError) must keep Stored status & volatile token honestly.
    press_test_id(&mut module, &mut rep, "keychain-edit-btn", &mut frame_no);
    type_test_id(&mut module, &mut rep, "keychain-token-input", "tok-keep-me", &mut frame_no);
    press_test_id(&mut module, &mut rep, "keychain-save-btn", &mut frame_no);
    host.secure
        .set_fail_delete(Some(ServiceError::IoError("keychain locked".into())));
    press_test_id(&mut module, &mut rep, "keychain-clear-btn", &mut frame_no);
    assert_eq!(
        module.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Keychain clear failed")
    );
    assert!(
        rep.backend()
            .render_ascii_tree(rep.store())
            .contains("Keychain: Stored (11B)"),
        "failed delete must NOT transition status to Empty"
    );
    assert!(
        module
            .surface_mut()
            .in_root_scope(|| try_use_studio_sync().expect("sync").has_auth_token())
    );

    // `Err(ServiceError::Unsupported)` on delete transitions cleanly to Unavailable + clears token.
    host.secure.set_fail_delete(Some(ServiceError::Unsupported));
    press_test_id(&mut module, &mut rep, "keychain-clear-btn", &mut frame_no);
    assert!(
        rep.backend()
            .render_ascii_tree(rep.store())
            .contains("Keychain: Unavailable")
    );
    assert!(
        module
            .surface_mut()
            .in_root_scope(|| !try_use_studio_sync().expect("sync").has_auth_token())
    );

    // (b) Invalid UTF-8 bytes on `Load Token`: scrubs bytes, does NOT set Stored, reports honestly.
    let host_utf8 = FullMockDirectEnv::new(theme, locale.clone());
    host_utf8
        .secure
        .seed(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT, &[0xFF, 0xFE, 0x80]);
    let mut mod_utf8 = headless_module(SurfaceId::ROOT);
    let _ = mod_utf8.bind_direct_host_sync(Some(host_utf8.direct_env()));
    let mut rep_utf8 = make_replica(1280.0, 800.0);
    let mut f_utf8 = 1u64;
    render_module_frame(&mut mod_utf8, &mut rep_utf8, f_utf8);
    press_test_id(&mut mod_utf8, &mut rep_utf8, "keychain-load-btn", &mut f_utf8);
    assert_eq!(
        mod_utf8.state_snapshot().last_clipboard_notice.as_deref(),
        Some("Keychain token is not valid UTF-8")
    );
    assert!(
        rep_utf8
            .backend()
            .render_ascii_tree(rep_utf8.store())
            .contains("Keychain: Ready")
    );
    assert!(
        mod_utf8
            .surface_mut()
            .in_root_scope(|| !try_use_studio_sync().expect("sync").has_auth_token())
    );

    // (c) Empty bytes `&[]` on `Load Token`: treated as Empty, not Stored (0B).
    let host_empty = FullMockDirectEnv::new(theme, locale);
    host_empty
        .secure
        .seed(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT, &[]);
    let mut mod_empty = headless_module(SurfaceId::ROOT);
    let _ = mod_empty.bind_direct_host_sync(Some(host_empty.direct_env()));
    let mut rep_empty = make_replica(1280.0, 800.0);
    let mut f_empty = 1u64;
    render_module_frame(&mut mod_empty, &mut rep_empty, f_empty);
    press_test_id(&mut mod_empty, &mut rep_empty, "keychain-load-btn", &mut f_empty);
    assert_eq!(
        mod_empty.state_snapshot().last_clipboard_notice.as_deref(),
        Some("No Keychain token stored")
    );
    assert!(
        rep_empty
            .backend()
            .render_ascii_tree(rep_empty.store())
            .contains("Keychain: Empty")
    );
    assert!(
        mod_empty
            .surface_mut()
            .in_root_scope(|| !try_use_studio_sync().expect("sync").has_auth_token())
    );

    let _ = module.bind_direct_host_sync(None);
    let _ = mod_utf8.bind_direct_host_sync(None);
    let _ = mod_empty.bind_direct_host_sync(None);
}
