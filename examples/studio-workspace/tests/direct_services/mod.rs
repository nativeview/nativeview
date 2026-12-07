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

// ---- Test Async Slab + Controllable OS Host Harness ----

pub type PickDoneCb = Box<dyn FnOnce(Result<Vec<String>, NvModStatus>) + Send>;
pub type SaveDoneCb = Box<dyn FnOnce(Result<Option<String>, NvModStatus>) + Send>;

#[derive(Default)]
pub struct AsyncHostRecord {
    pub ready_completions: Mutex<Vec<(u64, i32, Vec<u8>)>>,
    pub cancelled_slab_ids: Mutex<Vec<u64>>,
    pub inline_local_async: Mutex<Option<Arc<LocalAsyncTable>>>,
}

impl AsyncHostRecord {
    pub fn drain_completions(&self) -> Vec<(u64, i32, Vec<u8>)> {
        std::mem::take(&mut *self.ready_completions.lock().expect("ready lock"))
    }

    pub fn cancelled_ids(&self) -> Vec<u64> {
        self.cancelled_slab_ids.lock().expect("cancelled lock").clone()
    }

    pub fn set_inline_local_async(&self, table: Option<Arc<LocalAsyncTable>>) {
        *self.inline_local_async.lock().expect("inline lock") = table;
    }
}

pub struct SlabSlotEntry {
    pub local_req_id: u64,
    pub surface: SurfaceToken,
    pub host_cancel_fn: Option<NvDirectCancelFn>,
    pub host_cancel_ctx: *mut c_void,
    pub host: Arc<AsyncHostRecord>,
}

// SAFETY: Test-only harness pointers (`host_cancel_ctx`) belong to `OwnedHostOps` kept alive by
// the enclosing `Box<FullMockDirectEnv>` for the entire test scope.
unsafe impl Send for SlabSlotEntry {}

pub fn mock_slab() -> &'static Mutex<HashMap<u64, SlabSlotEntry>> {
    static SLAB: OnceLock<Mutex<HashMap<u64, SlabSlotEntry>>> = OnceLock::new();
    SLAB.get_or_init(|| Mutex::new(HashMap::new()))
}

pub static NEXT_SLAB_ID: AtomicU64 = AtomicU64::new(100);

pub enum FsDispatchMode {
    Deferred,
    InlinePick(Result<Vec<String>, NvModStatus>),
    InlineSave(Result<Option<String>, NvModStatus>),
}

pub struct ControllableAsyncFs {
    pub mode: Mutex<FsDispatchMode>,
    pub pending_picks: Mutex<Vec<PickDoneCb>>,
    pub pending_saves: Mutex<Vec<SaveDoneCb>>,
    pub pick_calls: AtomicUsize,
    pub save_calls: AtomicUsize,
    pub cancel_calls: AtomicUsize,
    pub next_backend_id: AtomicU64,
}

impl ControllableAsyncFs {
    pub fn deferred() -> Self {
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

    pub fn set_mode(&self, mode: FsDispatchMode) {
        *self.mode.lock().expect("fs mode lock") = mode;
    }

    pub fn complete_next_pick(&self, res: Result<Vec<String>, NvModStatus>) -> bool {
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

    pub fn complete_next_save(&self, res: Result<Option<String>, NvModStatus>) -> bool {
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

impl FilesystemBackend for ControllableAsyncFs {
    fn standard_path(&self, _kind: StandardPathKind) -> Result<String, NvModStatus> {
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

pub struct ControllableClipboard {
    pub inner: MemoryClipboard,
    pub fail_write: AtomicBool,
}

impl ControllableClipboard {
    pub fn new() -> Self {
        Self {
            inner: MemoryClipboard::new(),
            fail_write: AtomicBool::new(false),
        }
    }

    pub fn set_fail_write(&self, fail: bool) {
        self.fail_write.store(fail, Ordering::Release);
    }
}

impl ClipboardBackend for ControllableClipboard {
    fn read_text(&self) -> Result<Option<String>, NvModStatus> {
        self.inner.read_text()
    }

    fn write_text(&self, text: &str) -> Result<(), NvModStatus> {
        if self.fail_write.load(Ordering::Acquire) {
            return Err(NvModStatus::Unsupported);
        }
        self.inner.write_text(text)
    }

    fn has_text(&self) -> Result<bool, NvModStatus> {
        self.inner.has_text()
    }

    fn clear(&self) -> Result<(), NvModStatus> {
        self.inner.clear()
    }

    fn read_rich(&self) -> Result<Option<nativeview_clipboard::RichClipboardPayload>, NvModStatus> {
        self.inner.read_rich()
    }

    fn write_rich(&self, payload: nativeview_clipboard::RichClipboardPayload) -> Result<(), NvModStatus> {
        if self.fail_write.load(Ordering::Acquire) {
            return Err(NvModStatus::Unsupported);
        }
        self.inner.write_rich(payload)
    }

    fn has_format(&self, format: nativeview_clipboard::ClipboardFormat) -> Result<bool, NvModStatus> {
        self.inner.has_format(format)
    }

    fn read_image_png(&self) -> Result<Option<Vec<u8>>, NvModStatus> {
        self.inner.read_image_png()
    }

    fn write_image_png(&self, png: &[u8]) -> Result<(), NvModStatus> {
        if self.fail_write.load(Ordering::Acquire) {
            return Err(NvModStatus::Unsupported);
        }
        self.inner.write_image_png(png)
    }

    fn read_files(&self) -> Result<Option<Vec<String>>, NvModStatus> {
        self.inner.read_files()
    }

    fn write_files(&self, paths: Vec<String>) -> Result<(), NvModStatus> {
        if self.fail_write.load(Ordering::Acquire) {
            return Err(NvModStatus::Unsupported);
        }
        self.inner.write_files(paths)
    }
}

impl ClipboardAsyncBackend for ControllableClipboard {}

pub struct CountingSecureStore {
    pub inner: MemorySecureStore,
    pub get_calls: AtomicUsize,
    pub set_calls: AtomicUsize,
    pub delete_calls: AtomicUsize,
    pub fail_delete: Mutex<Option<ServiceError>>,
}

impl CountingSecureStore {
    pub fn new() -> Self {
        Self {
            inner: MemorySecureStore::new(),
            get_calls: AtomicUsize::new(0),
            set_calls: AtomicUsize::new(0),
            delete_calls: AtomicUsize::new(0),
            fail_delete: Mutex::new(None),
        }
    }

    pub fn seed(&self, service: &str, account: &str, value: &[u8]) {
        self.inner.set(service, account, value).expect("seed secret");
    }

    pub fn peek(&self, service: &str, account: &str) -> Option<Vec<u8>> {
        self.inner.get(service, account).expect("peek secret")
    }

    pub fn set_fail_delete(&self, err: Option<ServiceError>) {
        *self.fail_delete.lock().expect("fail_delete lock") = err;
    }
}

impl SecureStoreBackend for CountingSecureStore {
    fn set(&self, service: &str, account: &str, value: &[u8]) -> Result<(), NvModStatus> {
        self.set_calls.fetch_add(1, Ordering::AcqRel);
        self.inner.set(service, account, value)
    }

    fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
        self.get_calls.fetch_add(1, Ordering::AcqRel);
        self.inner.get(service, account)
    }

    fn delete(&self, service: &str, account: &str) -> Result<bool, NvModStatus> {
        self.delete_calls.fetch_add(1, Ordering::AcqRel);
        if let Some(err) = self.fail_delete.lock().expect("fail_delete lock").clone() {
            return Err(NvModStatus::from(err));
        }
        self.inner.delete(service, account)
    }
}

pub struct FullMockDirectEnv {
    pub clip: Arc<ControllableClipboard>,
    pub menu: Arc<MemoryDesktopMenu>,
    pub linking: Arc<MemoryLinking>,
    pub haptics: Arc<MemoryHaptics>,
    pub fs: Arc<ControllableAsyncFs>,
    pub secure: Arc<CountingSecureStore>,
    pub async_host: Arc<AsyncHostRecord>,
    pub expose_secure: bool,
    pub clip_ops: OwnedHostOps<NvModClipboardHostOps>,
    pub env_ops: OwnedHostOps<NvModSystemEnvHostOps>,
    pub menu_ops: OwnedHostOps<NvModDesktopMenuHostOps>,
    pub linking_ops: OwnedHostOps<NvModLinkingHostOps>,
    pub haptics_ops: OwnedHostOps<NvModHapticsHostOps>,
    pub fs_ops: OwnedHostOps<NvModFilesystemHostOps>,
    pub secure_ops: OwnedHostOps<NvModSecureStoreHostOps>,
}

impl FullMockDirectEnv {
    pub fn new(theme: ThemeSnapshot, locale: LocaleSnapshot) -> Box<Self> {
        let clip = Arc::new(ControllableClipboard::new());
        let env = Arc::new(MemorySystemEnv::with_initial(theme, locale));
        let menu = Arc::new(MemoryDesktopMenu::new());
        let linking = Arc::new(MemoryLinking::new());
        let haptics = Arc::new(MemoryHaptics::new());
        let fs = Arc::new(ControllableAsyncFs::deferred());
        let secure = Arc::new(CountingSecureStore::new());
        Box::new(Self {
            clip_ops: box_clipboard_host_ops(Arc::clone(&clip)),
            env_ops: box_system_env_host_ops(Arc::clone(&env)),
            menu_ops: box_desktop_menu_host_ops(Arc::clone(&menu)),
            linking_ops: box_linking_host_ops(Arc::clone(&linking)),
            haptics_ops: box_haptics_host_ops(Arc::clone(&haptics)),
            fs_ops: box_filesystem_host_ops(Arc::clone(&fs)),
            secure_ops: box_secure_store_host_ops(Arc::clone(&secure)),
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

    pub fn direct_env(&self) -> NvDirectHostEnv {
        NvDirectHostEnv {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: std::mem::size_of::<NvDirectHostEnv>() as u32,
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

pub unsafe extern "C" fn full_get_host_ops(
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
    if interface_id == InterfaceId(NV_MOD_DESKTOP_MENU_SERVICE_ID.raw())
        && schema_hash == NV_MOD_DESKTOP_MENU_SCHEMA_HASH
        && std::mem::size_of::<NvModDesktopMenuHostOps>() >= expected_size
    {
        return ctx.menu_ops.as_ptr().cast();
    }
    if interface_id == InterfaceId(NV_MOD_LINKING_SERVICE_ID.raw())
        && schema_hash == NV_MOD_LINKING_SCHEMA_HASH
        && std::mem::size_of::<NvModLinkingHostOps>() >= expected_size
    {
        return ctx.linking_ops.as_ptr().cast();
    }
    if interface_id == InterfaceId(NV_MOD_HAPTICS_SERVICE_ID.raw())
        && schema_hash == NV_MOD_HAPTICS_SCHEMA_HASH
        && std::mem::size_of::<NvModHapticsHostOps>() >= expected_size
    {
        return ctx.haptics_ops.as_ptr().cast();
    }
    if interface_id == InterfaceId(NV_MOD_FILESYSTEM_SERVICE_ID.raw())
        && schema_hash == NV_MOD_FILESYSTEM_SCHEMA_HASH
        && std::mem::size_of::<NvModFilesystemHostOps>() >= expected_size
    {
        return ctx.fs_ops.as_ptr().cast();
    }
    if ctx.expose_secure
        && interface_id == InterfaceId(NV_MOD_SECURE_STORE_SERVICE_ID.raw())
        && schema_hash == NV_MOD_SECURE_STORE_SCHEMA_HASH
        && std::mem::size_of::<NvModSecureStoreHostOps>() >= expected_size
    {
        return ctx.secure_ops.as_ptr().cast();
    }
    std::ptr::null()
}

pub unsafe extern "C" fn full_alloc_async_slot(
    env_ctx: *mut c_void,
    surface: SurfaceToken,
    local_req_id: u64,
    host_cancel_fn: Option<NvDirectCancelFn>,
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

pub unsafe extern "C" fn full_cancel_async_slot(env_ctx: *mut c_void, slab_id: u64) -> i32 {
    if env_ctx.is_null() {
        return NvModStatus::InvalidArg.as_i32();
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
    NvModStatus::Ok.as_i32()
}

pub unsafe extern "C" fn full_async_done(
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
