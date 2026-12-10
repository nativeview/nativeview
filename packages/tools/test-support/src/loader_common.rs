//! Shared test-only `cdylib` compilation and temp-directory guard helpers for `nativeview-engine`
//! and `nativeview-runtime` loader tests.

use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

pub struct TempDirGuard(PathBuf);

impl TempDirGuard {
    pub fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nv-engine-loader-test-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn dylib_ext() -> &'static str {
    if cfg!(target_os = "macos") {
        "dylib"
    } else if cfg!(target_os = "windows") {
        "dll"
    } else {
        "so"
    }
}

pub fn compile_test_cdylib(dir: &Path, name: &str, rust_source: &str) -> PathBuf {
    let src_path = dir.join(format!("{name}.rs"));
    let out_path = dir.join(format!("lib{name}.{}", dylib_ext()));
    std::fs::write(&src_path, rust_source).expect("write test cdylib source");
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let output = ProcessCommand::new(rustc)
        .args([
            "--crate-type=cdylib",
            "--edition=2024",
            "-C",
            "opt-level=0",
            "-o",
        ])
        .arg(&out_path)
        .arg(&src_path)
        .output()
        .expect("invoke rustc for test cdylib");
    assert!(
        output.status.success(),
        "rustc failed for {name}:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    out_path
}

pub const SHARED_ABI_DEFS: &str = r#"
use std::ffi::c_void;

pub const NV_IFACE_SURFACE: u32 = 8;
pub const NV_IFACE_LAYOUT: u32 = 2;
pub const NV_IFACE_COMPONENT: u32 = 3;
pub const NV_IFACE_DEV: u32 = 4;
pub const NV_IFACE_HOST: u32 = 5;
pub const NV_IFACE_DIRECT_HOST: u32 = 6;
pub const NV_IFACE_POINTER: u32 = 7;
pub const NV_IFACE_FRAME: u32 = 9;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvFrameApi {
    pub tick: unsafe extern "C" fn(*mut c_void, u64) -> u32,
    pub demand: unsafe extern "C" fn(*mut c_void, u64, *mut u32) -> u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvBufferSlice { pub ptr: *const u8, pub len: usize }

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvStrSlice { pub ptr: *const u8, pub len: usize }

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvValue {
    pub tag: u32,
    pub _pad: u32,
    pub payload: [u64; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvMapEntry {
    pub key: NvStrSlice,
    pub value: NvValue,
}

#[repr(C, align(64))]
#[derive(Clone, Copy)]
pub struct NvEvent {
    pub timestamp_us: u64,
    pub table: u64,
    pub surface: u32,
    pub node: u32,
    pub event: u32,
    pub flags: u32,
    pub payload: [u32; 6],
    pub bytes_offset: u32,
    pub bytes_len: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvEventBatch {
    pub events: *const NvEvent,
    pub bytes: *const u8,
    pub event_count: u32,
    pub bytes_len: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvSizeConstraints { pub min_w: f32, pub min_h: f32, pub max_w: f32, pub max_h: f32 }

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvIntrinsicSize { pub width: f32, pub height: f32 }

#[repr(C)]
pub struct NvSurfaceApi {
    pub create: unsafe extern "C" fn(u32) -> *mut c_void,
    pub destroy: unsafe extern "C" fn(*mut c_void),
    pub render: unsafe extern "C" fn(*mut c_void, u64) -> NvBufferSlice,
    pub dispatch_events: unsafe extern "C" fn(*mut c_void, NvEventBatch) -> u32,
    pub poll_work: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
    pub set_wake_callback: Option<unsafe extern "C" fn(*mut c_void, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void)>,
}

#[repr(C)]
pub struct NvLayoutApi {
    pub measure: unsafe extern "C" fn(*mut c_void, NvSizeConstraints) -> NvIntrinsicSize,
    pub hit_test: unsafe extern "C" fn(*mut c_void, f32, f32, u8) -> u8,
}

#[repr(C)]
pub struct NvComponentApi {
    pub set_props: unsafe extern "C" fn(*mut c_void, *const NvMapEntry, u32) -> u32,
    pub drain_emitted_events: unsafe extern "C" fn(*mut c_void) -> NvEventBatch,
}

#[repr(C)]
pub struct NvDevApi {
    pub apply_hot_patch: unsafe extern "C" fn(*mut c_void, NvBufferSlice) -> u32,
    pub snapshot_state: unsafe extern "C" fn(*mut c_void) -> NvBufferSlice,
    pub restore_state: unsafe extern "C" fn(*mut c_void, NvBufferSlice),
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvHostCallbacks {
    pub host_ctx: *mut c_void,
    pub invoke: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u64, NvBufferSlice, *mut u8, usize, *mut usize) -> i32>,
    pub channel_publish: Option<unsafe extern "C" fn(*mut c_void, u32, u32, NvBufferSlice) -> i32>,
}

#[repr(C)]
pub struct NvHostApi {
    pub bind_host: unsafe extern "C" fn(*mut c_void, *const NvHostCallbacks),
    pub dispatch_host_events: unsafe extern "C" fn(*mut c_void, NvBufferSlice) -> u32,
}
"#;
