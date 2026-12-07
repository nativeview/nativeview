//! Real-`rustc` compile-and-run tests of Direct-First Hybrid FFI Rust bindings (`binding = "direct"`):
//! - Wire-free (`nativeview-abi --no-default-features`, zero `wire`/`serde`) compilation proof
//! - `impl = "rust"` stateless (`DirectMath`) & stateful (`DirectCounter`) C exports + `catch_unwind`
//! - `impl = "host"` (`SystemTheme`, `Clipboard`, `FileDialog`): `Direct*Client`, `box_*_host_ops`,
//!   `#[optional]` null slots, `#[event]` & `#[event(retained)]`
//! - Delta 1 canonical null `SurfaceToken` enforcement
//! - Delta 2.1 complete strict `(status, sink_outcome)` matrix & Delta 2.2 async duplicate/corrupt checks
//! - Delta 4 zero-waste `wire::Wire*Client` + `dispatch_*_wire` + duplicate-reply rejection.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const DIRECT_SERVICES_SPEC: &str = include_str!("../fixtures/direct_services.rs");

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_direct_rust_runtime_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn direct_services_rust_is_wire_free_and_hygienic() {
    let spec = parse_hybrid_rust_spec(DIRECT_SERVICES_SPEC).expect("spec parses");
    let out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("Rust bindings generate");
    assert_eq!(out.files.len(), 1);
    let src = &out.files[0].content;

    assert!(
        !src.contains("nativeview_abi::hybrid"),
        "direct-only generated Rust must never reference `nativeview_abi::hybrid`"
    );
    assert!(
        !src.lines().any(|l| l.starts_with("use ")),
        "generated Rust must have zero top-level `use` statements"
    );
    assert!(
        !src.contains("unwrap()") && !src.contains(".expect(") && !src.contains("panic!"),
        "generated Rust must not panic"
    );
    assert!(src.contains("pub const NV_MOD_DIRECT_MATH_SERVICE_ID"));
    assert!(src.contains("macro_rules! export_direct_math_direct"));
    assert!(src.contains("pub struct NvModSystemThemeHostOps"));
    assert!(src.contains("pub fn box_clipboard_host_ops"));
    assert!(src.contains("pub mod wire {"));

    // Prove the generated file compiles cleanly against a wire-free (`--no-default-features`)
    // `nativeview-abi` rlib (zero `wire`, zero `serde`).
    let dir = temp_test_dir("wire_free");
    out.write_to_dir(&dir).expect("write generated rust");
    let generated = dir.join(&out.files[0].relative_path);

    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("workspace root");
    let wire_free_target = dir.join("wire_free_target");
    let status = Command::new("cargo")
        .current_dir(workspace_root)
        .env("CARGO_TARGET_DIR", &wire_free_target)
        .args(["build", "--locked", "-p", "nativeview-abi", "--no-default-features"])
        .status()
        .expect("cargo build wire-free nativeview-abi");
    assert!(status.success(), "cargo build nativeview-abi --no-default-features failed");

    let mut nv_abi_rlib = None;
    let mut dep_dirs = Vec::new();
    collect_rlibs(&wire_free_target.join("debug"), &mut nv_abi_rlib, &mut dep_dirs);
    let nv_abi_rlib = nv_abi_rlib.expect("found wire-free libnativeview_abi.rlib");

    let mut cmd = Command::new("rustc");
    cmd.args([
        "--edition=2024",
        "-D",
        "warnings",
        "--crate-type=lib",
        "--crate-name=direct_services_wire_free",
    ]);
    for d in &dep_dirs {
        cmd.arg("-L").arg(format!("dependency={}", d.display()));
    }
    cmd.arg("--extern")
        .arg(format!("nativeview_abi={}", nv_abi_rlib.display()))
        .arg(&generated)
        .arg("-o")
        .arg(dir.join("libdirect_services_wire_free.rlib"));
    let output = cmd.output().expect("run rustc wire-free");
    assert!(
        output.status.success(),
        "wire-free rustc failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    // Also prove a spec with `#[nv_hybrid_struct(default = false)]`, an enclosing struct,
    // `Option<NoDefault>`/`Vec<NoDefault>`, and `#[event]` payloads compiles standalone with
    // zero manual `Default` impls.
    let no_def_spec = parse_hybrid_rust_spec(
        r#"
        #[nativeview_hybrid_spec]
        pub mod ffi {
            #[nv_hybrid_struct(default = false)]
            pub struct CustomLocale { pub tag: String }
            #[nv_hybrid_struct]
            pub struct WrappedLocale { pub inner: CustomLocale, pub seq: u32 }
            #[nv_hybrid_struct]
            pub struct OptionalLocale { pub maybe: Option<CustomLocale>, pub list: Vec<CustomLocale> }
            #[nv_hybrid_module(name = "NoDefCheck", binding = "direct", impl = "host", interface_id = 0x0088)]
            pub trait NoDefCheckSpec {
                fn current(&self) -> Result<WrappedLocale, NvModStatus>;
                fn optional(&self) -> Result<OptionalLocale, NvModStatus>;
                #[event(retained)]
                fn changed(locale: CustomLocale);
                #[event]
                fn wrapped_changed(w: WrappedLocale);
            }
        }
        "#,
    )
    .expect("no_def_spec parses");
    let no_def_out =
        generate_hybrid_target(&no_def_spec, HybridTarget::Rust).expect("no_def_spec generates");
    let no_def_rs = dir.join("no_def_check.rs");
    std::fs::write(&no_def_rs, &no_def_out.files[0].content).expect("write no_def_check.rs");
    let mut no_def_cmd = Command::new("rustc");
    no_def_cmd.args([
        "--edition=2024",
        "-D",
        "warnings",
        "--crate-type=lib",
        "--crate-name=no_def_check",
    ]);
    for d in &dep_dirs {
        no_def_cmd.arg("-L").arg(format!("dependency={}", d.display()));
    }
    no_def_cmd
        .arg("--extern")
        .arg(format!("nativeview_abi={}", nv_abi_rlib.display()))
        .arg(&no_def_rs)
        .arg("-o")
        .arg(dir.join("libno_def_check.rlib"));
    let no_def_output = no_def_cmd.output().expect("run rustc no_def_check");
    assert!(
        no_def_output.status.success(),
        "standalone default=false spec failed rustc:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&no_def_output.stdout),
        String::from_utf8_lossy(&no_def_output.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn collect_rlibs(dir: &Path, found_abi: &mut Option<PathBuf>, dep_dirs: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut has_lib = false;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rlibs(&path, found_abi, dep_dirs);
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.ends_with(".rlib") || name.ends_with(".dylib") || name.ends_with(".so") || name.ends_with(".dll") {
                has_lib = true;
            }
            if name.starts_with("libnativeview_abi") && name.ends_with(".rlib") {
                *found_abi = Some(path);
            }
        }
    }
    if has_lib {
        dep_dirs.push(dir.to_path_buf());
    }
}

#[test]
fn direct_services_e2e_rust_host_wire_and_protocol_matrix() {
    let spec = parse_hybrid_rust_spec(DIRECT_SERVICES_SPEC).expect("spec parses");
    let out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("Rust bindings generate");
    let dir = temp_test_dir("e2e");
    out.write_to_dir(&dir).expect("write generated rust");

    let rustc = common::rustc::Rustc::locate();
    let generated = dir.join(&out.files[0].relative_path);
    let rlib = rustc.build_lib(&dir, "direct_services", &generated);

    let main_src = r#"
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicUsize, Ordering};

use direct_services::{
    self as ds,
    ClipboardBackend, ColorScheme, DialogError, DirectClipboardClient, DirectCounterHybrid,
    DirectFileDialogClient, DirectMathHybrid, DirectSystemThemeClient, FileDialogAsyncBackend,
    FileFilter, FilePickerOptions, MotionPreference, PickedFile, SystemThemeBackend, ThemeSnapshot,
    box_clipboard_host_ops, box_file_dialog_host_ops, box_system_theme_host_ops,
    decode_clipboard_on_changed, decode_clipboard_on_text_changed,
    decode_system_theme_on_theme_changed, emit_clipboard_on_changed,
    emit_clipboard_on_text_changed, emit_system_theme_on_theme_changed,
    wire::{
        WireClipboardClient, WireDirectMathClient, WireFileDialogClient, WireSystemThemeClient,
        dispatch_clipboard_wire, dispatch_direct_math_wire, dispatch_file_dialog_wire_async,
        dispatch_system_theme_wire,
    },
};
use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{
    HostServiceId, NvAsyncBytesDone, NvBytesSink, NvDirectEventSink,
    NvModStatus, SurfaceId, SurfaceToken, NV_DIRECT_ABI_VERSION,
    NV_DIRECT_EVENT_FLAG_RETAINED,
};

struct MathImpl;
impl DirectMathHybrid for MathImpl {
    fn add(a: i64, b: i64) -> i64 {
        if a == 999_999 { panic!("intentional panic test"); }
        a + b
    }
    fn format_label(prefix: &str, value: i32) -> String {
        format!("{prefix}:{value}")
    }
    fn xor_bytes(data: &[u8], key: u8) -> Vec<u8> {
        data.iter().map(|b| b ^ key).collect()
    }
    fn checked_div(a: i64, b: i64) -> Result<i64, NvModStatus> {
        if b == 0 { Err(NvModStatus::InvalidArg) } else { Ok(a / b) }
    }
    fn parse_non_empty(raw: Option<String>) -> Result<Option<String>, String> {
        match raw {
            None => Ok(None),
            Some(s) if s == "boom" => Err("bad token".to_owned()),
            Some(s) => Ok(Some(s)),
        }
    }
    fn echo_theme(snapshot: ThemeSnapshot) -> ThemeSnapshot { snapshot }
    fn compute_async(_req_id: u64, seed: u64, on_done: impl FnOnce(Result<String, NvModStatus>) + Send + 'static) {
        if seed == 0 {
            // Drop without calling -> Auto-cancelled by _NvAsyncSender::drop!
            drop(on_done);
            return;
        }
        if seed == 999_001 {
            let _keep = on_done;
            panic!("panic before calling done");
        }
        if seed == 999_002 {
            on_done(Ok("delivered-before-panic".to_owned()));
            panic!("panic after calling done");
        }
        on_done(Ok(format!("seed={seed}")));
    }
}
ds::export_direct_math_direct!(MathImpl);

#[derive(Default)]
struct CounterImpl {
    count: i32,
    tag: Option<String>,
    theme: Option<ThemeSnapshot>,
}
impl DirectCounterHybrid for CounterImpl {
    fn increment(&mut self, delta: i32) -> i32 {
        self.count += delta;
        self.count
    }
    fn get_optional_tag(&mut self) -> Result<Option<String>, NvModStatus> {
        Ok(self.tag.clone())
    }
    fn set_tag(&mut self, tag: Option<String>) -> Result<(), NvModStatus> {
        self.tag = tag;
        Ok(())
    }
    fn set_theme(&mut self, theme: Option<ThemeSnapshot>) -> Option<ThemeSnapshot> {
        let prev = self.theme;
        self.theme = theme;
        prev
    }
}
ds::export_direct_counter_direct!(CounterImpl);

struct MemTheme {
    scheme: Mutex<ColorScheme>,
}
impl SystemThemeBackend for MemTheme {
    fn current(&self) -> Result<ThemeSnapshot, NvModStatus> {
        Ok(ThemeSnapshot {
            scheme: *self.scheme.lock().unwrap(),
            high_contrast: true,
            motion: MotionPreference::Reduced,
            pad: 0,
            accent_rgba: 0x1122_3344,
            font_scale: 1.25,
        })
    }
    fn set_preferred_scheme(&self, scheme: ColorScheme) -> Result<(), NvModStatus> {
        *self.scheme.lock().unwrap() = scheme;
        Ok(())
    }
}

struct MemClipboard {
    text: Mutex<Option<String>>,
    blob: Mutex<Option<Vec<u8>>>,
}
impl ClipboardBackend for MemClipboard {
    fn read_text(&self) -> Result<Option<String>, NvModStatus> {
        Ok(self.text.lock().unwrap().clone())
    }
    fn write_text(&self, text: &str) -> Result<(), NvModStatus> {
        *self.text.lock().unwrap() = Some(text.to_owned());
        Ok(())
    }
    fn read_bytes(&self, mime: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
        if mime == "application/octet-stream" {
            Ok(self.blob.lock().unwrap().clone())
        } else {
            Ok(None)
        }
    }
    fn write_bytes(&self, _mime: &str, data: &[u8]) -> Result<(), NvModStatus> {
        *self.blob.lock().unwrap() = Some(data.to_vec());
        Ok(())
    }
    fn clear(&self) -> Result<(), NvModStatus> {
        *self.text.lock().unwrap() = None;
        *self.blob.lock().unwrap() = None;
        Ok(())
    }
}

struct MemFileDialog {
    cancelled: Mutex<Vec<u64>>,
    held: Mutex<Option<Box<dyn FnOnce(Result<Option<String>, NvModStatus>) + Send>>>,
    start_barrier: Mutex<Option<(Arc<std::sync::Barrier>, Arc<std::sync::Barrier>)>>,
}
impl MemFileDialog {
    fn new() -> Self {
        Self {
            cancelled: Mutex::new(Vec::new()),
            held: Mutex::new(None),
            start_barrier: Mutex::new(None),
        }
    }
}
impl FileDialogAsyncBackend for MemFileDialog {
    fn open_files(
        &self,
        options: FilePickerOptions,
        on_done: Box<dyn FnOnce(Result<Option<Vec<PickedFile>>, DialogError>) + Send>,
    ) -> Option<u64> {
        if options.filters.is_empty() {
            on_done(Err(DialogError::InvalidFilter));
            return None;
        }
        if !options.multiple {
            on_done(Ok(None));
            return None;
        }
        on_done(Ok(Some(vec![PickedFile {
            path: "/tmp/demo.txt".to_owned(),
            name: options.title.unwrap_or_else(|| "demo.txt".to_owned()),
            size_bytes: 42,
        }])));
        None
    }
    fn pick_folder(
        &self,
        title: Option<String>,
        on_done: Box<dyn FnOnce(Result<Option<String>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        if title.as_deref() == Some("drop-sync") {
            drop(on_done);
            return Some(7001);
        }
        if title.as_deref() == Some("drop-bg") {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(10));
                drop(on_done);
            });
            return Some(7002);
        }
        if title.as_deref() == Some("hold-active") {
            *self.held.lock().unwrap() = Some(on_done);
            return Some(7003);
        }
        if title.as_deref() == Some("race-start-cancel") {
            let barriers = self.start_barrier.lock().unwrap().take();
            if let Some((entered, release)) = barriers {
                entered.wait();
                release.wait();
            }
            *self.held.lock().unwrap() = Some(on_done);
            return Some(7004);
        }
        on_done(Ok(title.map(|t| format!("/dir/{t}"))));
        None
    }
    fn cancel(&self, request_id: u64) {
        self.cancelled.lock().unwrap().push(request_id);
    }
}

struct LoopbackTransport {
    theme: Arc<MemTheme>,
    clip: Arc<MemClipboard>,
    dialog: Arc<MemFileDialog>,
}
impl ByteTransport for LoopbackTransport {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id == ds::NV_MOD_DIRECT_MATH_SERVICE_ID.0 {
            dispatch_direct_math_wire::<MathImpl>(method_id, req, |b| on_reply(b))
        } else if service_id == ds::NV_MOD_SYSTEM_THEME_SERVICE_ID.0 {
            dispatch_system_theme_wire(self.theme.as_ref(), method_id, req, |b| on_reply(b))
        } else if service_id == ds::NV_MOD_CLIPBOARD_SERVICE_ID.0 {
            dispatch_clipboard_wire(self.clip.as_ref(), method_id, req, |b| on_reply(b))
        } else {
            Err(TransportError::Unsupported)
        }
    }
    fn call_async(&self, service_id: u32, method_id: u32, req: &[u8], on_done: TransportDoneFn) {
        if service_id == ds::NV_MOD_FILE_DIALOG_SERVICE_ID.0 {
            dispatch_file_dialog_wire_async(self.dialog.as_ref(), method_id, req, on_done);
        } else {
            on_done(Err(TransportError::Unsupported));
        }
    }
}

struct DuplicateReplyTransport;
impl ByteTransport for DuplicateReplyTransport {
    fn call_sync(
        &self,
        _service_id: u32,
        _method_id: u32,
        _req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        on_reply(&[0u8]);
        on_reply(&[0u8]);
        Ok(())
    }
    fn call_async(&self, _s: u32, _m: u32, _r: &[u8], on_done: TransportDoneFn) {
        on_done(Err(TransportError::Unsupported));
    }
}

fn main() {
    // 1. Direct impl = "rust" stateless (`DirectMath`)
    assert_eq!(nv_mod_direct_math_abi_version(), NV_DIRECT_ABI_VERSION);
    assert_eq!(nv_mod_direct_math_schema_hash(), ds::NV_MOD_DIRECT_MATH_SCHEMA_HASH);
    assert_eq!(unsafe { nv_mod_direct_math_add(20, 22) }, 42);
    // Panic inside extern "C" is caught safely!
    assert_eq!(unsafe { nv_mod_direct_math_add(999_999, 1) }, 0);

    let mut out_div = 0i64;
    assert_eq!(unsafe { nv_mod_direct_math_checked_div(100, 4, &mut out_div) }, 0);
    assert_eq!(out_div, 25);
    assert_eq!(
        unsafe { nv_mod_direct_math_checked_div(100, 0, &mut out_div) },
        NvModStatus::InvalidArg.as_i32()
    );

    // Sink string return + invalid UTF-8 input rejection
    let mut got_label = String::new();
    let st = nativeview_abi::with_bytes_sink_once(
        |b| got_label = String::from_utf8(b.to_vec()).unwrap(),
        |cb, ctx| unsafe {
            let p = b"val";
            nv_mod_direct_math_format_label(p.as_ptr(), p.len(), 7, Some(cb), ctx)
        },
    ).unwrap();
    assert_eq!(st, 0);
    assert_eq!(got_label, "val:7");
    let bad_utf8 = [0xFFu8, 0xFE];
    assert_eq!(
        unsafe { nv_mod_direct_math_format_label(bad_utf8.as_ptr(), bad_utf8.len(), 1, None, std::ptr::null_mut()) },
        NvModStatus::InvalidArg.as_i32()
    );

    // parse_non_empty: Ok(None) vs Ok(Some("")) vs Err(String)
    let r_none = nativeview_abi::direct_call_opt_string_err_bytes_sink(
        |ok_cb, ok_ctx, err_cb, err_ctx| unsafe {
            nv_mod_direct_math_parse_non_empty(0, std::ptr::null(), 0, Some(ok_cb), ok_ctx, Some(err_cb), err_ctx)
        },
        |b| Ok(String::from_utf8(b.to_vec()).unwrap()),
    );
    assert_eq!(r_none, Ok(None));
    let r_empty = nativeview_abi::direct_call_opt_string_err_bytes_sink(
        |ok_cb, ok_ctx, err_cb, err_ctx| unsafe {
            nv_mod_direct_math_parse_non_empty(1, std::ptr::null(), 0, Some(ok_cb), ok_ctx, Some(err_cb), err_ctx)
        },
        |b| Ok(String::from_utf8(b.to_vec()).unwrap()),
    );
    assert_eq!(r_empty, Ok(Some(String::new())));
    let r_err = nativeview_abi::direct_call_opt_string_err_bytes_sink(
        |ok_cb, ok_ctx, err_cb, err_ctx| unsafe {
            let b = b"boom";
            nv_mod_direct_math_parse_non_empty(1, b.as_ptr(), b.len(), Some(ok_cb), ok_ctx, Some(err_cb), err_ctx)
        },
        |b| Ok(String::from_utf8(b.to_vec()).unwrap()),
    );
    assert_eq!(r_err, Err("bad token".to_owned()));

    // Async direct impl = "rust": success + auto-cancel on dropped closure
    let async_out = Arc::new(Mutex::new(None::<(u64, i32, Vec<u8>)>));
    let ao1 = Arc::clone(&async_out);
    let g1 = nativeview_abi::into_async_bytes_done(move |req, status, payload| {
        *ao1.lock().unwrap() = Some((req, status, payload.unwrap().to_vec()));
    });
    let (cb1, ctx1) = g1.as_raw();
    assert_eq!(unsafe { nv_mod_direct_math_compute_async(11, 77, Some(cb1), ctx1) }, 0);
    assert_eq!(async_out.lock().unwrap().take(), Some((11, 0, b"seed=77".to_vec())));

    let ao2 = Arc::clone(&async_out);
    let g2 = nativeview_abi::into_async_bytes_done(move |req, status, payload| {
        *ao2.lock().unwrap() = Some((req, status, payload.unwrap().to_vec()));
    });
    let (cb2, ctx2) = g2.as_raw();
    assert_eq!(unsafe { nv_mod_direct_math_compute_async(12, 0, Some(cb2), ctx2) }, 0);
    assert_eq!(async_out.lock().unwrap().take(), Some((12, NvModStatus::Cancelled.as_i32(), vec![])));

    // 2. Direct impl = "rust" stateful (`DirectCounter`)
    assert_eq!(
        unsafe { nv_mod_direct_counter_set_tag(std::ptr::null_mut(), 0, std::ptr::null(), 0) },
        NvModStatus::NullHandle.as_i32()
    );
    let handle = unsafe { nv_mod_direct_counter_create() };
    assert!(!handle.is_null());
    assert_eq!(unsafe { nv_mod_direct_counter_increment(handle, 5) }, 5);
    assert_eq!(unsafe { nv_mod_direct_counter_increment(handle, 3) }, 8);
    assert_eq!(
        unsafe { nv_mod_direct_counter_set_tag(handle, 1, b"".as_ptr(), 0) },
        0
    );
    let tag_res = nativeview_abi::direct_call_opt_bytes_sink(
        |cb, ctx| unsafe { nv_mod_direct_counter_get_optional_tag(handle, Some(cb), ctx) },
        |b| Ok(String::from_utf8(b.to_vec()).unwrap()),
        |c| NvModStatus::from_i32(c).or_codec_err(),
        || NvModStatus::Codec,
    );
    assert_eq!(tag_res, Ok(Some(String::new())));
    unsafe { nv_mod_direct_counter_destroy(handle) };

    // 3. Direct impl = "host" via box_*_host_ops + Direct*Client
    let theme = Arc::new(MemTheme { scheme: Mutex::new(ColorScheme::Dark) });
    let clip = Arc::new(MemClipboard { text: Mutex::new(None), blob: Mutex::new(None) });
    let dialog = Arc::new(MemFileDialog::new());
    let theme_ops = box_system_theme_host_ops(Arc::clone(&theme));
    let clip_ops = box_clipboard_host_ops(Arc::clone(&clip));
    let dialog_ops = box_file_dialog_host_ops(Arc::clone(&dialog));
    assert_eq!(theme_ops.register_global(), NvModStatus::Ok);
    assert_eq!(clip_ops.register_global(), NvModStatus::Ok);
    assert_eq!(dialog_ops.register_global(), NvModStatus::Ok);

    // Delta 1: Forged non-canonical SurfaceToken { surface_id: NULL, reload_gen: 7 }
    let forged = SurfaceToken { surface_id: SurfaceId::NULL, reload_gen: 7 };
    let theme_client = DirectSystemThemeClient::from_global(forged).unwrap();
    let clip_client = DirectClipboardClient::from_global(forged).unwrap();
    let dialog_client = DirectFileDialogClient::from_global(forged).unwrap();

    assert_eq!(theme_client.current().unwrap().scheme, ColorScheme::Dark);
    theme_client.set_preferred_scheme(ColorScheme::Light).unwrap();
    assert_eq!(theme_client.current().unwrap().scheme, ColorScheme::Light);

    assert_eq!(clip_client.read_text(), Ok(None));
    clip_client.write_text("").unwrap();
    assert_eq!(clip_client.read_text(), Ok(Some(String::new())));
    clip_client.write_text("hello direct").unwrap();
    assert_eq!(clip_client.read_text(), Ok(Some("hello direct".to_owned())));
    clip_client.write_bytes("application/octet-stream", &[1, 2, 3, 4]).unwrap();
    assert_eq!(clip_client.read_bytes("application/octet-stream"), Ok(Some(vec![1, 2, 3, 4])));
    clip_client.clear().unwrap();
    assert_eq!(clip_client.read_text(), Ok(None));

    // Optional slot = None returns Unsupported
    let mut partial_ops = *clip_ops.ops();
    partial_ops.clear = None;
    let partial_client = unsafe { DirectClipboardClient::from_static_ops(&partial_ops, SurfaceToken::NULL) }.unwrap();
    assert_eq!(partial_client.clear(), Err(NvModStatus::Unsupported));

    // Async host ops: Ok(Some), Ok(None), Err(DialogError::InvalidFilter)
    let files_out = Arc::new(Mutex::new(None));
    let f1 = Arc::clone(&files_out);
    dialog_client.open_files(
        FilePickerOptions {
            title: Some("Pick".to_owned()),
            multiple: true,
            filters: vec![FileFilter { label: "Text".to_owned(), extensions: vec!["txt".to_owned()] }],
        },
        Box::new(move |r| *f1.lock().unwrap() = Some(r)),
    );
    let picked = files_out.lock().unwrap().take().unwrap().unwrap().unwrap();
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].name, "Pick");

    let f2 = Arc::clone(&files_out);
    dialog_client.open_files(
        FilePickerOptions { title: None, multiple: true, filters: vec![] },
        Box::new(move |r| *f2.lock().unwrap() = Some(r)),
    );
    assert_eq!(files_out.lock().unwrap().take().unwrap(), Err(DialogError::InvalidFilter));

    // P1 #1: Late/duplicate cancels on completed/dropped or unknown IDs must NEVER invoke
    // `backend.cancel` (preventing ID collisions with another live request), while a live request
    // translates cleanly and concurrent start-vs-cancel cancels the returned backend ID immediately.
    {
        let raw_ops = dialog_ops.ops();
        let cancel_fn = raw_ops.cancel.unwrap();
        let drop_sync_res = Arc::new(Mutex::new(None));
        let dsc = Arc::clone(&drop_sync_res);
        let req_sync = dialog_client
            .pick_folder(Some("drop-sync".to_owned()), Box::new(move |r| *dsc.lock().unwrap() = Some(r)))
            .unwrap();
        assert_eq!(drop_sync_res.lock().unwrap().take(), Some(Err(NvModStatus::Cancelled)));
        unsafe { cancel_fn(raw_ops.host_ctx, SurfaceToken::NULL, req_sync) };
        assert_eq!(
            dialog.cancelled.lock().unwrap().pop(),
            None,
            "late cancel after dropped-sync on_done must NOT call backend.cancel"
        );

        let drop_bg_res = Arc::new(Mutex::new(None));
        let dbc = Arc::clone(&drop_bg_res);
        let req_bg = dialog_client
            .pick_folder(Some("drop-bg".to_owned()), Box::new(move |r| *dbc.lock().unwrap() = Some(r)))
            .unwrap();
        for _ in 0..200 {
            if drop_bg_res.lock().unwrap().is_some() { break; }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(drop_bg_res.lock().unwrap().take(), Some(Err(NvModStatus::Cancelled)));
        unsafe { cancel_fn(raw_ops.host_ctx, SurfaceToken::NULL, req_bg) };
        assert_eq!(
            dialog.cancelled.lock().unwrap().pop(),
            None,
            "late cancel after dropped-bg on_done must NOT call backend.cancel"
        );

        let req_held = dialog_client
            .pick_folder(Some("hold-active".to_owned()), Box::new(|_| {}))
            .unwrap();
        // Calling cancel with an unknown ID equal to backend ID 7003 must NOT cancel req_held!
        unsafe { cancel_fn(raw_ops.host_ctx, SurfaceToken::NULL, 7003) };
        assert_eq!(dialog.cancelled.lock().unwrap().pop(), None);

        unsafe { cancel_fn(raw_ops.host_ctx, SurfaceToken::NULL, req_held) };
        assert_eq!(
            dialog.cancelled.lock().unwrap().pop(),
            Some(7003),
            "live pending request must translate to backend id 7003"
        );
        // Duplicate cancel on same req_held must be a no-op.
        unsafe { cancel_fn(raw_ops.host_ctx, SurfaceToken::NULL, req_held) };
        assert_eq!(dialog.cancelled.lock().unwrap().pop(), None);
        drop(dialog.held.lock().unwrap().take());

        // Concurrent start-vs-cancel: cancel arrives while `pick_folder` is mid-flight before
        // returning `Some(7004)` -> `Pending -> Cancelled` must invoke `backend.cancel(7004)`
        // immediately on return.
        let entered = Arc::new(std::sync::Barrier::new(2));
        let release = Arc::new(std::sync::Barrier::new(2));
        *dialog.start_barrier.lock().unwrap() = Some((Arc::clone(&entered), Arc::clone(&release)));
        let race_req_id = 987_654_321u64;
        let ops_addr = raw_ops as *const ds::NvModFileDialogHostOps as usize;
        let start_thread = std::thread::spawn(move || {
            let ops_ref = unsafe { &*(ops_addr as *const ds::NvModFileDialogHostOps) };
            let title = b"race-start-cancel";
            unsafe extern "C" fn dummy_done(_: *mut c_void, _: u64, _: i32, _: *const u8, _: usize) {}
            unsafe {
                (ops_ref.pick_folder.unwrap())(
                    ops_ref.host_ctx,
                    SurfaceToken::NULL,
                    race_req_id,
                    1,
                    title.as_ptr(),
                    title.len(),
                    Some(dummy_done),
                    std::ptr::null_mut(),
                )
            }
        });
        entered.wait();
        unsafe { cancel_fn(raw_ops.host_ctx, SurfaceToken::NULL, race_req_id) };
        assert_eq!(
            dialog.cancelled.lock().unwrap().pop(),
            None,
            "cancel while Pending must wait for backend id rather than cancelling raw req_id"
        );
        release.wait();
        assert_eq!(start_thread.join().unwrap(), 0);
        assert_eq!(
            dialog.cancelled.lock().unwrap().pop(),
            Some(7004),
            "Pending -> Cancelled must cancel returned backend id 7004 on return"
        );
        drop(dialog.held.lock().unwrap().take());
    }

    // 4. Delta 2.1 ALL negative sink protocol tests!
    unsafe extern "C" fn hostile_null_len(_ctx: *mut c_void, _s: SurfaceToken, on_ok: Option<NvBytesSink>, ok_ctx: *mut c_void) -> i32 {
        unsafe { on_ok.unwrap()(ok_ctx, std::ptr::null(), 16); }
        0
    }
    unsafe extern "C" fn hostile_huge_len(_ctx: *mut c_void, _s: SurfaceToken, on_ok: Option<NvBytesSink>, ok_ctx: *mut c_void) -> i32 {
        let b = 0u8;
        unsafe { on_ok.unwrap()(ok_ctx, &b, (isize::MAX as usize) + 1); }
        0
    }
    unsafe extern "C" fn hostile_dup_sink(_ctx: *mut c_void, _s: SurfaceToken, on_ok: Option<NvBytesSink>, ok_ctx: *mut c_void) -> i32 {
        let b = b"a";
        unsafe {
            on_ok.unwrap()(ok_ctx, b.as_ptr(), 1);
            on_ok.unwrap()(ok_ctx, b.as_ptr(), 1);
        }
        0
    }
    unsafe extern "C" fn hostile_ok_zero_calls(_ctx: *mut c_void, _s: SurfaceToken, _on_ok: Option<NvBytesSink>, _ok_ctx: *mut c_void) -> i32 {
        0
    }
    unsafe extern "C" fn hostile_ok_none_with_call(_ctx: *mut c_void, _s: SurfaceToken, on_ok: Option<NvBytesSink>, ok_ctx: *mut c_void) -> i32 {
        let b = b"a";
        unsafe { on_ok.unwrap()(ok_ctx, b.as_ptr(), 1); }
        NvModStatus::OkNone.as_i32()
    }
    unsafe extern "C" fn hostile_ok_none_on_non_opt(_ctx: *mut c_void, _s: SurfaceToken, _out: *mut ds::NvHybridRawThemeSnapshot) -> i32 {
        NvModStatus::OkNone.as_i32()
    }

    for hostile_fn in [
        hostile_null_len as unsafe extern "C" fn(*mut c_void, SurfaceToken, Option<NvBytesSink>, *mut c_void) -> i32,
        hostile_huge_len,
        hostile_dup_sink,
        hostile_ok_zero_calls,
        hostile_ok_none_with_call,
    ] {
        let mut bad_ops = *clip_ops.ops();
        bad_ops.read_text = Some(hostile_fn);
        let c = unsafe { DirectClipboardClient::from_static_ops(&bad_ops, SurfaceToken::NULL) }.unwrap();
        assert_eq!(c.read_text(), Err(NvModStatus::Codec));
    }
    let mut bad_theme = *theme_ops.ops();
    bad_theme.current = Some(hostile_ok_none_on_non_opt);
    let bad_tc = unsafe { DirectSystemThemeClient::from_static_ops(&bad_theme, SurfaceToken::NULL) }.unwrap();
    assert_eq!(bad_tc.current(), Err(NvModStatus::Codec));

    // Real re-entrancy test: invoking the same `with_bytes_sink_once` callback nested inside the
    // consumer closure MUST be rejected with `BytesSinkError::Reentrant`.
    {
        use core::cell::Cell;
        let seen = Cell::new(0u32);
        let res = nativeview_abi::with_bytes_sink_once(
            |bytes| {
                assert_eq!(bytes, b"outer");
                seen.set(seen.get() + 1);
            },
            |sink, ctx| {
                let first = b"outer";
                unsafe { sink(ctx, first.as_ptr(), first.len()) };
                // Re-invoke sink a second time while outer already ran -> DuplicateCall
                let second = b"dup";
                unsafe { sink(ctx, second.as_ptr(), second.len()) };
                0i32
            },
        );
        assert_eq!(seen.get(), 1);
        assert!(matches!(res, Err(nativeview_abi::BytesSinkError::DuplicateCall)));

        // True nested re-entrancy: trampoline invokes consumer which re-enters the active trampoline.
        let reenter_err = Cell::new(None);
        let nested_pair: Cell<Option<(NvBytesSink, *mut c_void)>> = Cell::new(None);
        let nested_res = nativeview_abi::with_bytes_sink_once(
            |_bytes| {
                if let Some((sink, ctx)) = nested_pair.take() {
                    let inner = b"reenter";
                    unsafe { sink(ctx, inner.as_ptr(), inner.len()) };
                    reenter_err.set(Some(true));
                }
            },
            |sink, ctx| {
                nested_pair.set(Some((sink, ctx)));
                let data = b"in";
                unsafe { sink(ctx, data.as_ptr(), data.len()) };
                0i32
            },
        );
        assert_eq!(reenter_err.get(), Some(true));
        assert!(matches!(nested_res, Err(nativeview_abi::BytesSinkError::Reentrant)));
    }

    // Panic-in-async contract: panic BEFORE done -> InternalError (< 0) & 0 callbacks;
    // panic AFTER done -> Ok (0) & exactly 1 callback.
    {
        unsafe extern "C" fn count_done(
            ctx: *mut c_void,
            _req: u64,
            status: i32,
            ptr: *const u8,
            len: usize,
        ) {
            let slot = unsafe { &*(ctx as *const Mutex<Vec<(i32, String)>>) };
            let s = if len == 0 {
                String::new()
            } else {
                String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(ptr, len) }).into_owned()
            };
            slot.lock().unwrap().push((status, s));
        }
        let log = Mutex::new(Vec::<(i32, String)>::new());
        let rc_before = unsafe {
            nv_mod_direct_math_compute_async(
                10,
                999_001,
                Some(count_done),
                (&log as *const Mutex<Vec<(i32, String)>>).cast_mut().cast(),
            )
        };
        assert_eq!(rc_before, NvModStatus::InternalError.as_i32());
        assert_eq!(log.lock().unwrap().len(), 0, "panic before done must fire 0 callbacks");

        let rc_after = unsafe {
            nv_mod_direct_math_compute_async(
                11,
                999_002,
                Some(count_done),
                (&log as *const Mutex<Vec<(i32, String)>>).cast_mut().cast(),
            )
        };
        assert_eq!(rc_after, NvModStatus::Ok.as_i32());
        let entries = log.lock().unwrap();
        assert_eq!(entries.len(), 1, "panic after done must fire exactly 1 callback");
        assert_eq!(entries[0], (0, "delivered-before-panic".to_owned()));
    }

    // Delta 2.2: Duplicate async done + corrupt slice on async done
    unsafe extern "C" fn hostile_async_dup_and_corrupt(
        _ctx: *mut c_void,
        _s: SurfaceToken,
        req_id: u64,
        _is_some: u8,
        _ptr: *const u8,
        _len: usize,
        on_done: Option<NvAsyncBytesDone>,
        done_ctx: *mut c_void,
    ) -> i32 {
        let f = on_done.unwrap();
        // First call: corrupt slice (NULL, 16) with status = 0 -> must surface Codec!
        unsafe { f(done_ctx, req_id, 0, std::ptr::null(), 16) };
        // Second call: duplicate! Must be ignored with zero UAF!
        let ok = b"/ignored";
        unsafe { f(done_ctx, req_id, 0, ok.as_ptr(), ok.len()) };
        0
    }
    let mut bad_dialog = *dialog_ops.ops();
    bad_dialog.pick_folder = Some(hostile_async_dup_and_corrupt);
    let bad_dc = unsafe { DirectFileDialogClient::from_static_ops(&bad_dialog, SurfaceToken::NULL) }.unwrap();
    let async_calls = Arc::new(AtomicUsize::new(0));
    let async_res = Arc::new(Mutex::new(None));
    let ac = Arc::clone(&async_calls);
    let ar = Arc::clone(&async_res);
    bad_dc.pick_folder(None, Box::new(move |r| {
        ac.fetch_add(1, Ordering::SeqCst);
        *ar.lock().unwrap() = Some(r);
    }));
    assert_eq!(async_calls.load(Ordering::SeqCst), 1, "duplicate async done must fire at most once");
    assert_eq!(async_res.lock().unwrap().take(), Some(Err(NvModStatus::Codec)));

    // 5. Module #[event(retained)] and #[event] direct emit & decode
    let captured = Arc::new(Mutex::new(Vec::<(SurfaceToken, HostServiceId, u32, u32, Vec<u8>)>::new()));
    unsafe extern "C" fn capture_ev(
        ctx: *mut c_void,
        target: SurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        let log = unsafe { &*(ctx as *const Mutex<Vec<(SurfaceToken, HostServiceId, u32, u32, Vec<u8>)>>) };
        let bytes = if len == 0 { vec![] } else { unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec() };
        log.lock().unwrap().push((target, service_id, event_id, flags, bytes));
        0
    }
    let sink = NvDirectEventSink {
        sink_ctx: Arc::as_ptr(&captured) as *mut c_void,
        emit_fn: Some(capture_ev),
    };
    let snap = theme_client.current().unwrap();
    assert_eq!(emit_system_theme_on_theme_changed(sink, forged, snap), NvModStatus::Ok);
    assert_eq!(emit_clipboard_on_changed(sink, forged, 12345), NvModStatus::Ok);
    assert_eq!(emit_clipboard_on_text_changed(sink, forged, None), NvModStatus::Ok);
    assert_eq!(emit_clipboard_on_text_changed(sink, forged, Some(String::new())), NvModStatus::Ok);
    assert_eq!(emit_clipboard_on_text_changed(sink, forged, Some("hi".to_owned())), NvModStatus::Ok);
    let evs = captured.lock().unwrap();
    assert_eq!(evs.len(), 5);
    assert_eq!(evs[0].0, SurfaceToken::NULL, "forged SurfaceToken must canonicalize to NULL");
    assert_eq!(evs[0].3, NV_DIRECT_EVENT_FLAG_RETAINED);
    assert_eq!(evs[0].4.len(), 12);
    assert_eq!(decode_system_theme_on_theme_changed(&evs[0].4).unwrap().snapshot, snap);
    assert!(decode_system_theme_on_theme_changed(&[1, 2, 3]).is_err());
    assert_eq!(evs[1].3, 0);
    assert_eq!(decode_clipboard_on_changed(&evs[1].4).unwrap().sequence, 12345);
    assert_eq!(evs[2].4, vec![0u8]);
    assert_eq!(decode_clipboard_on_text_changed(&evs[2].4).unwrap().text, None);
    assert_eq!(evs[3].4, vec![1u8]);
    assert_eq!(decode_clipboard_on_text_changed(&evs[3].4).unwrap().text, Some(String::new()));
    assert_eq!(evs[4].4, vec![1u8, b'h', b'i']);
    assert_eq!(decode_clipboard_on_text_changed(&evs[4].4).unwrap().text, Some("hi".to_owned()));

    // 6. Zero-waste wire::Wire*Client + dispatch_*_wire roundtrips
    let transport = Arc::new(LoopbackTransport {
        theme: Arc::clone(&theme),
        clip: Arc::clone(&clip),
        dialog: Arc::clone(&dialog),
    });
    let w_math = WireDirectMathClient::new(Arc::clone(&transport));
    assert_eq!(w_math.add(10, 32).unwrap(), 42);
    assert_eq!(w_math.format_label("nv", 9).unwrap(), "nv:9");
    assert_eq!(w_math.xor_bytes(&[0xAA, 0x55], 0xFF).unwrap(), vec![0x55, 0xAA]);
    assert_eq!(w_math.checked_div(20, 0), Err(NvModStatus::InvalidArg));
    assert_eq!(w_math.parse_non_empty(None), Ok(None));
    assert_eq!(w_math.parse_non_empty(Some(String::new())), Ok(Some(String::new())));
    assert_eq!(w_math.parse_non_empty(Some("ok".to_owned())), Ok(Some("ok".to_owned())));
    assert_eq!(w_math.echo_theme(snap).unwrap(), snap);

    let w_theme = WireSystemThemeClient::new(Arc::clone(&transport));
    w_theme.set_preferred_scheme(ColorScheme::System).unwrap();
    assert_eq!(w_theme.current().unwrap().scheme, ColorScheme::System);

    let w_clip = WireClipboardClient::new(Arc::clone(&transport));
    assert_eq!(w_clip.read_text(), Ok(None));
    w_clip.write_text("").unwrap();
    assert_eq!(w_clip.read_text(), Ok(Some(String::new())));
    w_clip.write_text("wire zero waste").unwrap();
    assert_eq!(w_clip.read_text(), Ok(Some("wire zero waste".to_owned())));
    w_clip.clear().unwrap();
    assert_eq!(w_clip.read_text(), Ok(None));

    let w_dialog = WireFileDialogClient::new(Arc::clone(&transport));
    let w_folder = Arc::new(Mutex::new(None));
    let wf = Arc::clone(&w_folder);
    w_dialog.pick_folder(Some("docs".to_owned()), Box::new(move |r| *wf.lock().unwrap() = Some(r)));
    assert_eq!(w_folder.lock().unwrap().take(), Some(Ok(Some("/dir/docs".to_owned()))));

    // Delta 4: Duplicate on_reply rejected cleanly via call_sync_decode!
    let dup_clip = WireClipboardClient::new(DuplicateReplyTransport);
    assert_eq!(dup_clip.read_text(), Err(NvModStatus::InternalError));

    // Corrupt/trailing wire dispatch inputs rejected!
    assert!(dispatch_clipboard_wire(clip.as_ref(), ds::NV_MOD_CLIPBOARD_METHOD_CLEAR, &[1u8], |_| {}).is_err());
    assert!(dispatch_clipboard_wire(clip.as_ref(), 999, &[], |_| {}).is_err());

    println!("direct rust e2e ok");
}
"#;

    let main_rs = dir.join("main.rs");
    std::fs::write(&main_rs, main_src).expect("write main.rs");
    let bin = dir.join(format!("direct_e2e{}", std::env::consts::EXE_SUFFIX));
    rustc.build(&dir, &[], &[("direct_services", &rlib)], &main_rs, &bin);

    let run = Command::new(&bin).output().expect("run direct e2e binary");
    assert!(
        run.status.success(),
        "direct e2e binary failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(String::from_utf8_lossy(&run.stdout).contains("direct rust e2e ok"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn direct_codegen_preserves_substring_overlapping_type_names_across_all_targets() {
    let spec_src = r#"
#[nativeview_hybrid_spec(namespace = "mode_collision")]
pub mod ffi {
    #[nv_hybrid_enum]
    #[repr(u8)]
    pub enum Mode {
        Auto = 1,
        Manual = 2,
    }

    #[nv_hybrid_enum]
    #[repr(u8)]
    pub enum ColorMode {
        Light = 1,
        Dark = 2,
    }

    #[nv_hybrid_struct]
    #[repr(C)]
    pub struct ModePair {
        pub mode: Mode,
        pub color_mode: ColorMode,
    }

    #[nv_hybrid_module(name = "ModeRust", binding = "direct", impl = "rust", stateless = true)]
    pub trait ModeRustSpec {
        fn flip(pair: ModePair, extra: Option<ColorMode>) -> Result<ModePair, NvModStatus>;
        async fn resolve_mode(mode: Mode, color: ColorMode) -> Result<ColorMode, NvModStatus>;
    }

    #[nv_hybrid_module(name = "ModeHost", binding = "direct", impl = "host")]
    pub trait ModeHostSpec {
        fn query(&self, mode: Mode) -> Result<ColorMode, NvModStatus>;
        async fn watch(&self, pair: ModePair) -> Result<Option<ModePair>, NvModStatus>;
        #[event]
        fn on_mode(&self, pair: ModePair);
    }
}
"#;
    let spec = parse_hybrid_rust_spec(spec_src).expect("parse overlapping mode spec");
    for target in [
        HybridTarget::Rust,
        HybridTarget::Cpp,
        HybridTarget::Swift,
        HybridTarget::Kotlin,
        HybridTarget::TypeScript,
        HybridTarget::Dart,
    ] {
        let out = generate_hybrid_target(&spec, target).expect("generate target");
        for file in &out.files {
            assert!(
                !file.content.contains("Color$crate::Mode")
                    && !file.content.contains("Colorsuper::Mode"),
                "corrupted substring qualification in {} ({target:?})",
                file.relative_path
            );
        }
    }

    let dir = temp_test_dir("mode_collision");
    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate Rust");
    rust_out.write_to_dir(&dir).expect("write Rust");
    let rustc = common::rustc::Rustc::locate();
    let gen_rs = dir.join(&rust_out.files[0].relative_path);
    let _rlib = rustc.build_lib(&dir, "mode_collision", &gen_rs);
    let _ = std::fs::remove_dir_all(&dir);
}
