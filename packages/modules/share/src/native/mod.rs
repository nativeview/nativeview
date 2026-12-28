//! Native OS share sheet backend wrapping the canonical Apple (`NSSharingServicePicker` /
//! `UIActivityViewController`), Linux (XDG Desktop Portal / `xdg-email` / `xdg-open`), and
//! Windows (`IDataTransferManagerInterop` / `ShellExecuteW`) cores.

use std::fmt;

use nativeview_abi::NvModStatus;

use crate::contract::validate_share_payload_if_unchecked;
use crate::spec::{ShareAsyncBackend, ShareBackend, SharePayload, ShareResult};

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use apple as platform;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as platform;

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
)))]
mod platform {
    use nativeview_abi::NvModStatus;
    use crate::spec::{SharePayload, ShareResult};
    pub struct OsHost;
    impl OsHost {
        pub fn new() -> Self { Self }
        pub fn can_share(&self) -> Result<bool, NvModStatus> { Ok(false) }
        pub fn share(
            &self,
            _payload: SharePayload,
            on_done: Box<dyn FnOnce(Result<ShareResult, NvModStatus>) + Send>,
        ) -> Option<u64> {
            on_done(Err(NvModStatus::Unsupported));
            None
        }
        pub fn cancel_request(&self, _request_id: u64) {}
    }
}

/// Native OS [`ShareBackend`] + [`ShareAsyncBackend`] backed by canonical Apple, Linux, and
/// Windows C/ObjC cores.
pub struct NativeShare {
    os_host: platform::OsHost,
}

impl fmt::Debug for NativeShare {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeShare").finish()
    }
}

impl Default for NativeShare {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeShare {
    /// Creates a native OS share backend handle.
    pub fn new() -> Self {
        Self { os_host: platform::OsHost::new() }
    }
}

impl ShareBackend for NativeShare {
    fn can_share(&self) -> Result<bool, NvModStatus> {
        self.os_host.can_share()
    }
}

impl ShareAsyncBackend for NativeShare {
    fn share(
        &self,
        payload: SharePayload,
        on_done: Box<dyn FnOnce(Result<ShareResult, NvModStatus>) + Send>,
    ) -> Option<u64> {
        if let Err(status) = validate_share_payload_if_unchecked(&payload) {
            on_done(Err(status));
            return None;
        }
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        ))]
        {
            let mut payload = payload;
            let Some(file) = payload.attachment.take() else {
                return self.os_host.share(&payload, on_done);
            };
            let mut staging = tempfile::Builder::new();
            staging.prefix("nv-share-");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                staging.permissions(std::fs::Permissions::from_mode(0o700));
            }
            #[cfg(target_os = "linux")]
            let dir_res = prepare_linux_cache_root().and_then(|root| staging.tempdir_in(root));
            #[cfg(not(target_os = "linux"))]
            let dir_res = staging.tempdir();
            let Ok(dir) = dir_res else {
                on_done(Err(NvModStatus::IoError));
                return None;
            };
            let path = dir.path().join(file.name);
            if std::fs::write(&path, file.data).is_err() {
                on_done(Err(NvModStatus::IoError));
                return None;
            }
            let Some(path) = path.to_str() else {
                on_done(Err(NvModStatus::IoError));
                return None;
            };
            payload.file_paths.push(path.to_owned());
            self.os_host.share(&payload, Box::new(move |result| {
                #[cfg(target_os = "linux")]
                if matches!(
                    &result,
                    Ok(res) if res.activity_type.as_deref().is_some_and(|a| a.starts_with("xdg-"))
                ) {
                    let _ = dir.keep();
                } else {
                    drop(dir);
                }
                #[cfg(not(target_os = "linux"))]
                drop(dir);
                on_done(result);
            }))
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            let _ = payload;
            on_done(Err(NvModStatus::Unsupported));
            None
        }
    }

    fn cancel(&self, request_id: u64) {
        self.os_host.cancel_request(request_id);
    }
}

#[cfg(target_os = "linux")]
fn prepare_linux_cache_root() -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use std::time::{Duration, SystemTime};

    let root = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| std::path::Path::new(v).is_absolute())
        .map(|v| std::path::PathBuf::from(v).join("nv-share"))
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| std::path::Path::new(v).is_absolute())
                .map(|v| std::path::PathBuf::from(v).join(".cache").join("nv-share"))
        })
        .unwrap_or_else(|| {
            let uid = std::fs::metadata("/proc/self").ok().map_or(0, |m| m.uid());
            std::env::temp_dir().join(format!("nv-share-{uid}"))
        });
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(&root)?;
    if let Ok(entries) = std::fs::read_dir(&root) {
        let cutoff = SystemTime::now().checked_sub(Duration::from_secs(86_400));
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !name.to_string_lossy().starts_with("nv-share-") {
                continue;
            }
            let expired = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .zip(cutoff)
                .is_some_and(|(m, c)| m < c);
            if expired {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    Ok(root)
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
#[inline]
pub(crate) fn decode_activity_type(ptr: *const u8, len: usize) -> Option<String> {
    if ptr.is_null() || len == 0 {
        return None;
    }
    // SAFETY: caller guarantees `ptr..ptr+len` is readable UTF-8 for the duration of the callback.
    let full = unsafe { std::slice::from_raw_parts(ptr, len) };
    let mut end = len.min(crate::MAX_SHARE_ACTIVITY_TYPE_BYTES);
    while end > 0 && end < len && (full[end] & 0xC0) == 0x80 {
        end -= 1;
    }
    std::str::from_utf8(&full[..end])
        .ok()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
pub(crate) mod async_ffi {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, Weak};

    use nativeview_abi::NvModStatus;

    use super::decode_activity_type;
    use crate::spec::{ShareOutcome, SharePayload, ShareResult};

    #[repr(C)]
    pub(crate) struct RawSharePayload {
        pub(crate) title: *const u8,
        pub(crate) title_len: usize,
        pub(crate) text: *const u8,
        pub(crate) text_len: usize,
        pub(crate) url: *const u8,
        pub(crate) url_len: usize,
        pub(crate) subject: *const u8,
        pub(crate) subject_len: usize,
        pub(crate) file_ptrs: *const *const u8,
        pub(crate) file_lens: *const usize,
        pub(crate) file_count: usize,
    }

    pub(crate) type ShareDoneCb = unsafe extern "C" fn(
        ctx: *mut c_void,
        status: i32,
        outcome: u8,
        activity_type: *const u8,
        activity_type_len: usize,
    );

    pub(crate) type ShareCallback = Box<dyn FnOnce(Result<ShareResult, NvModStatus>) + Send>;
    type PendingMap = Mutex<Vec<(u64, Arc<AtomicBool>)>>;

    struct RequestState {
        request_id: u64,
        cancelled: Arc<AtomicBool>,
        pending: Weak<PendingMap>,
        on_done: ShareCallback,
    }

    pub(crate) unsafe extern "C" fn on_async_share_done(
        ctx: *mut c_void,
        status: i32,
        outcome: u8,
        activity_type: *const u8,
        activity_type_len: usize,
    ) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if ctx.is_null() {
                return;
            }
            // SAFETY: `ctx` was allocated via `Box::into_raw(Box::new(RequestState))` and fires once.
            let state: Box<RequestState> = unsafe { Box::from_raw(ctx as *mut RequestState) };
            if let Some(pending) = state.pending.upgrade() {
                let mut list = pending.lock().unwrap_or_else(|e| e.into_inner());
                list.retain(|(id, _)| *id != state.request_id);
            }
            if state.cancelled.load(Ordering::Acquire) {
                return;
            }
            let res = if status == 0 {
                Ok(ShareResult {
                    outcome: ShareOutcome::from_repr(outcome).unwrap_or(ShareOutcome::Dismissed),
                    activity_type: decode_activity_type(activity_type, activity_type_len),
                })
            } else {
                Err(NvModStatus::from_i32(status))
            };
            (state.on_done)(res);
        }));
    }

    pub(crate) struct AsyncShareTracker {
        next_id: AtomicU64,
        pending: Arc<PendingMap>,
    }

    impl AsyncShareTracker {
        pub(crate) fn new() -> Self {
            Self {
                next_id: AtomicU64::new(1),
                pending: Arc::new(Mutex::new(Vec::new())),
            }
        }

        pub(crate) fn cancel_all(&self) {
            let mut list = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            for (_, flag) in list.drain(..) {
                flag.store(true, Ordering::Release);
            }
        }

        pub(crate) fn cancel(&self, request_id: u64) {
            let mut list = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(pos) = list.iter().position(|(id, _)| *id == request_id) {
                let (_, flag) = list.swap_remove(pos);
                flag.store(true, Ordering::Release);
            }
        }

        pub(crate) fn dispatch<F>(
            &self,
            payload: &SharePayload,
            on_done: ShareCallback,
            invoke: F,
        ) -> Option<u64>
        where
            F: FnOnce(&RawSharePayload, ShareDoneCb, *mut c_void),
        {
            let mut file_ptrs: [*const u8; crate::MAX_SHARE_FILE_PATHS] =
                [std::ptr::null(); crate::MAX_SHARE_FILE_PATHS];
            let mut file_lens: [usize; crate::MAX_SHARE_FILE_PATHS] =
                [0; crate::MAX_SHARE_FILE_PATHS];
            let file_count = payload.file_paths.len().min(crate::MAX_SHARE_FILE_PATHS);
            for (i, path) in payload.file_paths.iter().take(file_count).enumerate() {
                file_ptrs[i] = path.as_ptr();
                file_lens[i] = path.len();
            }
            let raw_payload = RawSharePayload {
                title: payload.title.as_deref().map_or(std::ptr::null(), str::as_ptr),
                title_len: payload.title.as_deref().map_or(0, str::len),
                text: payload.text.as_deref().map_or(std::ptr::null(), str::as_ptr),
                text_len: payload.text.as_deref().map_or(0, str::len),
                url: payload.url.as_deref().map_or(std::ptr::null(), str::as_ptr),
                url_len: payload.url.as_deref().map_or(0, str::len),
                subject: payload
                    .subject
                    .as_deref()
                    .map_or(std::ptr::null(), str::as_ptr),
                subject_len: payload.subject.as_deref().map_or(0, str::len),
                file_ptrs: if file_count > 0 {
                    file_ptrs.as_ptr()
                } else {
                    std::ptr::null()
                },
                file_lens: if file_count > 0 {
                    file_lens.as_ptr()
                } else {
                    std::ptr::null()
                },
                file_count,
            };

            let request_id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let cancelled = Arc::new(AtomicBool::new(false));
            {
                let mut list = self.pending.lock().unwrap_or_else(|e| e.into_inner());
                list.push((request_id, Arc::clone(&cancelled)));
            }
            let boxed = Box::into_raw(Box::new(RequestState {
                request_id,
                cancelled,
                pending: Arc::downgrade(&self.pending),
                on_done,
            }));
            invoke(&raw_payload, on_async_share_done, boxed.cast());
            let still_pending = self
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|(id, _)| *id == request_id);
            still_pending.then_some(request_id)
        }
    }
}
