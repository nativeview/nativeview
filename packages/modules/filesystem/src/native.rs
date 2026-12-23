//! Native OS standard paths & file picker backends delegating to canonical per-OS C cores:
//! - Apple (macOS `NSFileManager`/`NSOpenPanel`/`NSSavePanel` & iOS `NSFileManager`):
//!   `core.m`
//! - Windows (`SHGetKnownFolderPath`/`GetTempPathW` & COM STA `IFileOpenDialog`/`IFileSaveDialog`):
//!   `core.c`
//! - Linux (XDG paths + `org.freedesktop.portal.FileChooser` over pure GIO GDBus):
//!   `core.c` (with pure-Rust XDG standard-path fallback when GIO is absent)
//! - WebAssembly (`wasm32`): honest [`ServiceError::Unsupported`].

use nativeview_abi::NvModStatus;
use nativeview_host_services::ServiceError;

use crate::{
    AccessMode, FilePickerOptions, FilesystemAsyncBackend, FilesystemBackend,
    FilesystemCapabilities, GrantState, SaveFileOptions, StandardPathKind,
};

/// Resolves a well-known OS directory directly for callers that need native paths in-process.
pub fn native_standard_path(kind: StandardPathKind) -> Result<String, ServiceError> {
    platform::standard_path(kind)
}

/// Native OS [`FilesystemBackend`] backed by canonical per-OS C cores.
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeFilesystem;

impl NativeFilesystem {
    pub const fn new() -> Self {
        Self
    }
}

impl FilesystemBackend for NativeFilesystem {
    fn capabilities(&self) -> Result<FilesystemCapabilities, NvModStatus> {
        Ok(crate::io::native_capabilities())
    }

    fn standard_path(&self, kind: StandardPathKind) -> Result<String, NvModStatus> {
        platform::standard_path(kind).map_err(NvModStatus::from)
    }
}

impl FilesystemAsyncBackend for NativeFilesystem {
    fn pick_files(
        &self,
        opts: FilePickerOptions,
        on_done: Box<dyn FnOnce(Result<Vec<String>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(platform::pick_files(&opts).map_err(NvModStatus::from));
        None
    }

    fn save_file(
        &self,
        opts: SaveFileOptions,
        on_done: Box<dyn FnOnce(Result<Option<String>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(platform::save_file(&opts).map_err(NvModStatus::from));
        None
    }

    fn read_file(
        &self,
        uri: &str,
        on_done: Box<dyn FnOnce(Result<Vec<u8>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let uri = uri.to_owned();
        crate::io::spawn_io(move || crate::io::read_file(&uri), on_done)
    }

    fn write_file(
        &self,
        uri: &str,
        data: &[u8],
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        let uri = uri.to_owned();
        let data = data.to_vec();
        crate::io::spawn_io(move || crate::io::write_file(&uri, &data), on_done)
    }

    fn delete_file(
        &self,
        uri: &str,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        let uri = uri.to_owned();
        crate::io::spawn_io(move || crate::io::delete_file(&uri), on_done)
    }

    fn persist_grant(
        &self,
        uri: &str,
        mode: AccessMode,
        on_done: Box<dyn FnOnce(Result<String, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let uri = uri.to_owned();
        crate::io::spawn_io(move || crate::io::persist_grant(&uri, mode), on_done)
    }

    fn resolve_grant(
        &self,
        token: &str,
        on_done: Box<dyn FnOnce(Result<String, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let token = token.to_owned();
        crate::io::spawn_io(move || crate::io::resolve_grant(&token), on_done)
    }

    fn check_grant(
        &self,
        uri: &str,
        mode: AccessMode,
        on_done: Box<dyn FnOnce(Result<GrantState, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let uri = uri.to_owned();
        crate::io::spawn_io(move || crate::io::check_grant(&uri, mode), on_done)
    }

    fn request_grant(
        &self,
        uri: &str,
        mode: AccessMode,
        on_done: Box<dyn FnOnce(Result<GrantState, NvModStatus>) + Send>,
    ) -> Option<u64> {
        let uri = uri.to_owned();
        crate::io::spawn_io(move || crate::io::request_grant(&uri, mode), on_done)
    }

    fn release_grant(
        &self,
        token: &str,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        let token = token.to_owned();
        crate::io::spawn_io(move || crate::io::release_grant(&token), on_done)
    }

    fn cancel(&self, request_id: u64) {
        crate::io::cancel_io(request_id);
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    all(target_os = "linux", nv_linux_gio)
))]
mod c_core {
    use core::ffi::{c_char, c_void};
    use nativeview_abi::NvModStatus;
    use nativeview_host_services::ServiceError;

    use crate::{FileFilter, FilePickerOptions, SaveFileOptions, StandardPathKind};

    pub type StrCb = unsafe extern "C" fn(*mut c_void, *const u8, usize);
    pub type PickCb = unsafe extern "C" fn(*mut c_void, i32, *const *const u8, *const usize, usize);
    pub type SaveCb = unsafe extern "C" fn(*mut c_void, i32, *const u8, usize, u8);

    #[repr(C)]
    pub(super) struct CFilter {
        pub name: *const c_char,
        pub name_len: usize,
        pub extensions: *const *const c_char,
        pub extension_lens: *const usize,
        pub extension_count: usize,
    }

    pub struct PackedFilters {
        _ext_ptrs: Vec<Vec<*const c_char>>,
        _ext_lens: Vec<Vec<usize>>,
        pub filters: Vec<CFilter>,
    }

    impl PackedFilters {
        pub fn new(src: &[FileFilter]) -> Self {
            let mut ext_ptrs = Vec::with_capacity(src.len());
            let mut ext_lens = Vec::with_capacity(src.len());
            let mut filters = Vec::with_capacity(src.len());
            for f in src {
                let ptrs: Vec<*const c_char> =
                    f.extensions.iter().map(|e| e.as_ptr().cast::<c_char>()).collect();
                let lens: Vec<usize> = f.extensions.iter().map(String::len).collect();
                filters.push(CFilter {
                    name: if f.name.is_empty() {
                        core::ptr::null()
                    } else {
                        f.name.as_ptr().cast::<c_char>()
                    },
                    name_len: f.name.len(),
                    extensions: if ptrs.is_empty() { core::ptr::null() } else { ptrs.as_ptr() },
                    extension_lens: if lens.is_empty() { core::ptr::null() } else { lens.as_ptr() },
                    extension_count: ptrs.len(),
                });
                ext_ptrs.push(ptrs);
                ext_lens.push(lens);
            }
            Self { _ext_ptrs: ext_ptrs, _ext_lens: ext_lens, filters }
        }

        pub fn as_ptr(&self) -> *const CFilter {
            if self.filters.is_empty() { core::ptr::null() } else { self.filters.as_ptr() }
        }
    }

    pub fn opt_str_parts(opt: &Option<String>) -> (*const c_char, usize) {
        match opt {
            Some(s) if !s.is_empty() => (s.as_ptr().cast::<c_char>(), s.len()),
            _ => (core::ptr::null(), 0),
        }
    }

    pub fn map_status(rc: i32, op: &str) -> ServiceError {
        match rc {
            x if x == NvModStatus::Unsupported.as_i32() => ServiceError::Unsupported,
            x if x == NvModStatus::PermissionDenied.as_i32() => ServiceError::PermissionDenied,
            x if x == NvModStatus::InvalidArg.as_i32() => {
                ServiceError::InvalidArg(format!("{op}: invalid argument"))
            }
            x if x == NvModStatus::Cancelled.as_i32() => ServiceError::Cancelled,
            _ => ServiceError::IoError(format!("{op} failed (status {rc})")),
        }
    }

    unsafe extern "C" fn collect_str(ctx: *mut c_void, ptr: *const u8, len: usize) {
        if ctx.is_null() || ptr.is_null() || len == 0 {
            return;
        }
        // SAFETY: `ctx` is `&mut String` passed synchronously by `run_standard_path`.
        let out = unsafe { &mut *ctx.cast::<String>() };
        // SAFETY: `ptr..ptr+len` is valid for reads during this synchronous C callback.
        let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
        *out = String::from_utf8_lossy(bytes).into_owned();
    }

    struct PickCollect {
        status: i32,
        paths: Vec<String>,
    }

    unsafe extern "C" fn collect_pick(
        ctx: *mut c_void,
        status: i32,
        paths: *const *const u8,
        lens: *const usize,
        count: usize,
    ) {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` is `&mut PickCollect`; arrays have `count` valid entries during the call.
        let out = unsafe { &mut *ctx.cast::<PickCollect>() };
        out.status = status;
        out.paths.clear();
        if status == NvModStatus::Ok.as_i32() && !paths.is_null() && !lens.is_null() && count > 0 {
            out.paths.reserve(count);
            for i in 0..count {
                // SAFETY: `paths` points to `count` valid pointer entries for the duration of the callback.
                let p = unsafe { *paths.add(i) };
                // SAFETY: `lens` points to `count` valid length entries paired with `paths`.
                let l = unsafe { *lens.add(i) };
                if !p.is_null() && l > 0 {
                    // SAFETY: `p..p+l` is valid UTF-8 for the duration of this synchronous callback.
                    let bytes = unsafe { core::slice::from_raw_parts(p, l) };
                    out.paths.push(String::from_utf8_lossy(bytes).into_owned());
                }
            }
        }
    }

    struct SaveCollect {
        status: i32,
        path: Option<String>,
    }

    unsafe extern "C" fn collect_save(
        ctx: *mut c_void,
        status: i32,
        path: *const u8,
        path_len: usize,
        has_path: u8,
    ) {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` is `&mut SaveCollect`; `path..path+path_len` is valid UTF-8 when `has_path != 0`.
        let out = unsafe { &mut *ctx.cast::<SaveCollect>() };
        out.status = status;
        out.path = if status == NvModStatus::Ok.as_i32()
            && has_path != 0
            && !path.is_null()
            && path_len > 0
        {
            // SAFETY: `path..path+path_len` is valid for reads during this synchronous callback.
            let bytes = unsafe { core::slice::from_raw_parts(path, path_len) };
            Some(String::from_utf8_lossy(bytes).into_owned())
        } else {
            None
        };
    }

    pub fn run_standard_path(
        kind: StandardPathKind,
        op: &str,
        call: impl FnOnce(u8, StrCb, *mut c_void) -> i32,
    ) -> Result<String, ServiceError> {
        let mut out = String::new();
        let rc = call(kind as u8, collect_str, (&raw mut out).cast());
        if rc == NvModStatus::Ok.as_i32() && !out.is_empty() {
            Ok(out)
        } else {
            Err(map_status(rc, op))
        }
    }

    pub fn run_pick_files(
        opts: &FilePickerOptions,
        op: &str,
        call: impl FnOnce(&PackedFilters, (*const c_char, usize), (*const c_char, usize), PickCb, *mut c_void) -> i32,
    ) -> Result<Vec<String>, ServiceError> {
        let pf = PackedFilters::new(&opts.filters);
        let mut collected = PickCollect { status: NvModStatus::IoError.as_i32(), paths: Vec::new() };
        let rc = call(
            &pf,
            opt_str_parts(&opts.title),
            opt_str_parts(&opts.initial_dir),
            collect_pick,
            (&raw mut collected).cast(),
        );
        let final_rc = if rc != NvModStatus::Ok.as_i32() { rc } else { collected.status };
        if final_rc == NvModStatus::Ok.as_i32() {
            Ok(collected.paths)
        } else {
            Err(map_status(final_rc, op))
        }
    }

    pub fn run_save_file(
        opts: &SaveFileOptions,
        op: &str,
        call: impl FnOnce(
            &PackedFilters,
            (*const c_char, usize),
            (*const c_char, usize),
            (*const c_char, usize),
            SaveCb,
            *mut c_void,
        ) -> i32,
    ) -> Result<Option<String>, ServiceError> {
        let pf = PackedFilters::new(&opts.filters);
        let mut collected = SaveCollect { status: NvModStatus::IoError.as_i32(), path: None };
        let rc = call(
            &pf,
            opt_str_parts(&opts.title),
            opt_str_parts(&opts.default_name),
            opt_str_parts(&opts.initial_dir),
            collect_save,
            (&raw mut collected).cast(),
        );
        let final_rc = if rc != NvModStatus::Ok.as_i32() { rc } else { collected.status };
        if final_rc == NvModStatus::Ok.as_i32() {
            Ok(collected.path)
        } else {
            Err(map_status(final_rc, op))
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
mod platform {
    use core::ffi::{c_char, c_void};
    use nativeview_host_services::ServiceError;

    use super::c_core::{
        run_pick_files, run_save_file, run_standard_path, CFilter, PickCb, SaveCb, StrCb,
    };
    use crate::{FilePickerOptions, SaveFileOptions, StandardPathKind};

    #[repr(C)]
    struct NativePickOpts {
        title: *const c_char,
        title_len: usize,
        initial_dir: *const c_char,
        initial_dir_len: usize,
        filters: *const CFilter,
        filter_count: usize,
        allow_multiple: u8,
        pick_directories: u8,
        owner_handle: *mut c_void,
    }

    #[repr(C)]
    struct NativeSaveOpts {
        title: *const c_char,
        title_len: usize,
        default_name: *const c_char,
        default_name_len: usize,
        initial_dir: *const c_char,
        initial_dir_len: usize,
        filters: *const CFilter,
        filter_count: usize,
        owner_handle: *mut c_void,
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    unsafe extern "C" {
        fn nv_fs_apple_rs_standard_path(kind: u8, on_path: StrCb, ctx: *mut c_void) -> i32;
        fn nv_fs_apple_rs_pick_files_sync(
            opts: *const NativePickOpts,
            on_done: PickCb,
            ctx: *mut c_void,
        ) -> i32;
        fn nv_fs_apple_rs_save_file_sync(
            opts: *const NativeSaveOpts,
            on_done: SaveCb,
            ctx: *mut c_void,
        ) -> i32;
    }

    #[cfg(target_os = "windows")]
    unsafe extern "C" {
        fn nv_fs_win_rs_standard_path(kind: u8, on_path: StrCb, ctx: *mut c_void) -> i32;
        fn nv_fs_win_rs_pick_files(
            opts: *const NativePickOpts,
            cancel: *mut c_void,
            on_done: PickCb,
            ctx: *mut c_void,
        ) -> i32;
        fn nv_fs_win_rs_save_file(
            opts: *const NativeSaveOpts,
            cancel: *mut c_void,
            on_done: SaveCb,
            ctx: *mut c_void,
        ) -> i32;
    }

    pub fn standard_path(kind: StandardPathKind) -> Result<String, ServiceError> {
        run_standard_path(kind, "native standard_path", |k, cb, ctx| {
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            // SAFETY: `ctx` stays valid for the synchronous C callback.
            unsafe { nv_fs_apple_rs_standard_path(k, cb, ctx) }
            #[cfg(target_os = "windows")]
            // SAFETY: `ctx` stays valid for the synchronous C callback.
            unsafe { nv_fs_win_rs_standard_path(k, cb, ctx) }
        })
    }

    pub fn pick_files(opts: &FilePickerOptions) -> Result<Vec<String>, ServiceError> {
        run_pick_files(opts, "native pick_files", |pf, (t, tl), (d, dl), cb, ctx| {
            let c_opts = NativePickOpts {
                title: t,
                title_len: tl,
                initial_dir: d,
                initial_dir_len: dl,
                filters: pf.as_ptr(),
                filter_count: pf.filters.len(),
                allow_multiple: u8::from(opts.allow_multiple),
                pick_directories: u8::from(opts.pick_directories),
                owner_handle: core::ptr::null_mut(),
            };
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            // SAFETY: `c_opts`, `pf`, and `ctx` remain valid for the synchronous C call.
            unsafe { nv_fs_apple_rs_pick_files_sync(&c_opts, cb, ctx) }
            #[cfg(target_os = "windows")]
            // SAFETY: `c_opts`, `pf`, and `ctx` remain valid for the synchronous C call.
            unsafe { nv_fs_win_rs_pick_files(&c_opts, core::ptr::null_mut(), cb, ctx) }
        })
    }

    pub fn save_file(opts: &SaveFileOptions) -> Result<Option<String>, ServiceError> {
        run_save_file(opts, "native save_file", |pf, (t, tl), (n, nl), (d, dl), cb, ctx| {
            let c_opts = NativeSaveOpts {
                title: t,
                title_len: tl,
                default_name: n,
                default_name_len: nl,
                initial_dir: d,
                initial_dir_len: dl,
                filters: pf.as_ptr(),
                filter_count: pf.filters.len(),
                owner_handle: core::ptr::null_mut(),
            };
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            // SAFETY: `c_opts`, `pf`, and `ctx` remain valid for the synchronous C call.
            unsafe { nv_fs_apple_rs_save_file_sync(&c_opts, cb, ctx) }
            #[cfg(target_os = "windows")]
            // SAFETY: `c_opts`, `pf`, and `ctx` remain valid for the synchronous C call.
            unsafe { nv_fs_win_rs_save_file(&c_opts, core::ptr::null_mut(), cb, ctx) }
        })
    }
}

#[cfg(all(target_os = "linux", nv_linux_gio))]
mod platform {
    use core::ffi::{c_char, c_void};
    use nativeview_host_services::ServiceError;

    use super::c_core::{
        run_pick_files, run_save_file, run_standard_path, CFilter, PickCb, SaveCb, StrCb,
    };
    use crate::{FilePickerOptions, SaveFileOptions, StandardPathKind};

    #[repr(C)]
    struct LinuxPickOpts {
        title: *const c_char,
        title_len: usize,
        initial_dir: *const c_char,
        initial_dir_len: usize,
        filters: *const CFilter,
        filter_count: usize,
        allow_multiple: u8,
        pick_directories: u8,
        parent_window: *const c_char,
        parent_window_len: usize,
    }

    #[repr(C)]
    struct LinuxSaveOpts {
        title: *const c_char,
        title_len: usize,
        default_name: *const c_char,
        default_name_len: usize,
        initial_dir: *const c_char,
        initial_dir_len: usize,
        filters: *const CFilter,
        filter_count: usize,
        parent_window: *const c_char,
        parent_window_len: usize,
    }

    unsafe extern "C" {
        fn nv_fs_linux_rs_standard_path(kind: u8, on_path: StrCb, ctx: *mut c_void) -> i32;
        fn nv_fs_linux_rs_pick_files(
            opts: *const LinuxPickOpts,
            cancel: *mut c_void,
            on_done: PickCb,
            ctx: *mut c_void,
        ) -> i32;
        fn nv_fs_linux_rs_save_file(
            opts: *const LinuxSaveOpts,
            cancel: *mut c_void,
            on_done: SaveCb,
            ctx: *mut c_void,
        ) -> i32;
    }

    pub fn standard_path(kind: StandardPathKind) -> Result<String, ServiceError> {
        run_standard_path(kind, "linux standard_path", |k, cb, ctx| {
            // SAFETY: `ctx` stays valid for the synchronous C callback.
            unsafe { nv_fs_linux_rs_standard_path(k, cb, ctx) }
        })
    }

    pub fn pick_files(opts: &FilePickerOptions) -> Result<Vec<String>, ServiceError> {
        run_pick_files(opts, "linux pick_files", |pf, (t, tl), (d, dl), cb, ctx| {
            let c_opts = LinuxPickOpts {
                title: t,
                title_len: tl,
                initial_dir: d,
                initial_dir_len: dl,
                filters: pf.as_ptr(),
                filter_count: pf.filters.len(),
                allow_multiple: u8::from(opts.allow_multiple),
                pick_directories: u8::from(opts.pick_directories),
                parent_window: core::ptr::null(),
                parent_window_len: 0,
            };
            // SAFETY: `c_opts`, `pf`, and `ctx` remain valid for the synchronous C call.
            unsafe { nv_fs_linux_rs_pick_files(&c_opts, core::ptr::null_mut(), cb, ctx) }
        })
    }

    pub fn save_file(opts: &SaveFileOptions) -> Result<Option<String>, ServiceError> {
        run_save_file(opts, "linux save_file", |pf, (t, tl), (n, nl), (d, dl), cb, ctx| {
            let c_opts = LinuxSaveOpts {
                title: t,
                title_len: tl,
                default_name: n,
                default_name_len: nl,
                initial_dir: d,
                initial_dir_len: dl,
                filters: pf.as_ptr(),
                filter_count: pf.filters.len(),
                parent_window: core::ptr::null(),
                parent_window_len: 0,
            };
            // SAFETY: `c_opts`, `pf`, and `ctx` remain valid for the synchronous C call.
            unsafe { nv_fs_linux_rs_save_file(&c_opts, core::ptr::null_mut(), cb, ctx) }
        })
    }
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    all(target_os = "linux", nv_linux_gio)
)))]
mod platform {
    pub use crate::io::fallback_platform::{pick_files, save_file, standard_path};
}
