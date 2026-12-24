//! Controllable OS host harness for the Direct-FFI tests: async slab, mock services, and the
//! `FullMockDirectEnv` that exposes them through `NvDirectHostEnv`.

use super::*;


pub type PickDoneCb = Box<dyn FnOnce(Result<Vec<String>, NvModStatus>) + Send>;
pub type ReadDoneCb = Box<dyn FnOnce(Result<Vec<u8>, NvModStatus>) + Send>;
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
    pub uris: Mutex<HashMap<String, std::path::PathBuf>>,
    /// While set, `read_file` stays pending and parks its callback here.
    pub parked_reads: Mutex<Option<Vec<ReadDoneCb>>>,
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
            uris: Mutex::new(HashMap::new()),
            parked_reads: Mutex::new(None),
            pending_picks: Mutex::new(Vec::new()),
            pending_saves: Mutex::new(Vec::new()),
            pick_calls: AtomicUsize::new(0),
            save_calls: AtomicUsize::new(0),
            cancel_calls: AtomicUsize::new(0),
            next_backend_id: AtomicU64::new(1),
        }
    }

    /// Maps an opaque document URI to a file on disk, like Android SAF or a browser file handle.
    pub fn map_uri(&self, uri: &str, path: &std::path::Path) {
        self.uris.lock().expect("uris lock").insert(uri.to_owned(), path.to_owned());
    }

    fn disk_path(&self, uri: &str) -> std::path::PathBuf {
        self.uris.lock().expect("uris lock").get(uri).cloned().unwrap_or_else(|| uri.into())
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
    fn capabilities(&self) -> Result<nativeview_filesystem::FilesystemCapabilities, NvModStatus> {
        Ok(nativeview_filesystem::FilesystemCapabilities {
            supports_app_storage: true,
            supports_user_dirs: true,
            supports_pick_files: true,
            supports_pick_directories: true,
            supports_save_in_place: true,
            supports_file_io: true,
            supports_persistable_grants: false,
            supports_raw_paths: true,
        })
    }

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

    fn read_file(
        &self,
        uri: &str,
        on_done: Box<dyn FnOnce(Result<Vec<u8>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        if let Some(parked) = self.parked_reads.lock().expect("reads lock").as_mut() {
            parked.push(on_done);
            return Some(self.next_backend_id.fetch_add(1, Ordering::Relaxed));
        }
        on_done(std::fs::read(self.disk_path(uri)).map_err(|_| NvModStatus::NotFound));
        None
    }

    fn write_file(
        &self,
        uri: &str,
        data: &[u8],
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(std::fs::write(self.disk_path(uri), data).map_err(|_| NvModStatus::IoError));
        None
    }

    fn delete_file(
        &self,
        _uri: &str,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }

    fn persist_grant(
        &self,
        _uri: &str,
        _mode: nativeview_filesystem::AccessMode,
        on_done: Box<dyn FnOnce(Result<String, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }

    fn resolve_grant(
        &self,
        _token: &str,
        on_done: Box<dyn FnOnce(Result<String, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }

    fn check_grant(
        &self,
        _uri: &str,
        _mode: nativeview_filesystem::AccessMode,
        on_done: Box<dyn FnOnce(Result<nativeview_filesystem::GrantState, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Ok(nativeview_filesystem::GrantState::Unsupported));
        None
    }

    fn request_grant(
        &self,
        _uri: &str,
        _mode: nativeview_filesystem::AccessMode,
        on_done: Box<dyn FnOnce(Result<nativeview_filesystem::GrantState, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Ok(nativeview_filesystem::GrantState::Unsupported));
        None
    }

    fn release_grant(
        &self,
        _token: &str,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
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

