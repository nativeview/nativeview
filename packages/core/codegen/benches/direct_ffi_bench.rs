//! Criterion benchmark comparing all 4 hybrid capability dispatch tiers across 5 realistic
//! operations (`clear`, `set_preferred_scheme(Dark)`, `write_text("hello")`, `current()` 12-byte
//! POD struct, and `read_text()` returning owned `Option<String>`):
//! 1. **Direct Rust (`ServiceHandle<dyn Backend>`)** — single-binary lock-free `ServiceSlots`
//! 2. **Direct C-ABI (REAL generated `Direct*Client` + `box_*_host_ops`)** — compiled `-C opt-level=3`
//!    from `direct_services.nve.rs` with full `catch_unwind`, `DirectOpsHeader`, `sink_bytes`, and
//!    enum/bool validation!
//! 3. **Zero-Waste `wire` (REAL generated `wire::Wire*Client` + `dispatch_*_wire`)** — compiled
//!    `-C opt-level=3` from `direct_services.nve.rs` over `ByteTransport`!
//! 4. **Legacy `NveBinValue` / `NveHostCallbacks`** — framed `BinWriter` + `BinValueView` + `NveHostCallbacks::invoke`

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use core::ffi::{c_char, c_int, c_void};
    use std::ffi::CString;
    use std::hint::black_box;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::Arc;
    use std::time::{Duration, Instant, SystemTime};

    use criterion::{Criterion, criterion_group};
    use nve_abi::{BinValueView, BinWriter, NveBufferSlice, NveHostCallbacks, NveHostStatus, NveModStatus};
    use nve_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};
    use nve_host_services::{
        SLOT_CLIPBOARD, ServiceHandle, ServiceSlot, ServiceSlotId, ServiceSlots,
    };

    const DIRECT_SERVICES_SPEC: &str = include_str!("../tests/fixtures/direct_services.nve.rs");

    const SVC_ID: u32 = 0x10BB_0001;
    const METHOD_CLEAR: u32 = 1;
    const METHOD_SET_SCHEME: u32 = 2;
    const METHOD_WRITE_TEXT: u32 = 3;
    const METHOD_CURRENT: u32 = 4;
    const METHOD_READ_TEXT: u32 = 5;

    #[repr(u8)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum ColorScheme {
        Light = 1,
        Dark = 2,
    }

    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct ThemeSnapshot {
        scheme: u8,
        high_contrast: u8,
        motion: u8,
        pad: u8,
        accent_rgba: u32,
        font_scale: f32,
    }

    trait BenchBackend: Send + Sync {
        fn clear(&self) -> Result<(), NveModStatus>;
        fn set_preferred_scheme(&self, scheme: ColorScheme) -> Result<(), NveModStatus>;
        fn write_text(&self, text: &str) -> Result<(), NveModStatus>;
        fn current(&self) -> Result<ThemeSnapshot, NveModStatus>;
        fn read_text(&self) -> Result<Option<String>, NveModStatus>;
    }

    impl ServiceSlot for dyn BenchBackend {
        const SLOT: ServiceSlotId = SLOT_CLIPBOARD;
    }

    struct MemBackend {
        snap: ThemeSnapshot,
        text: &'static str,
    }

    impl BenchBackend for MemBackend {
        #[inline(never)]
        fn clear(&self) -> Result<(), NveModStatus> {
            black_box(self.snap.pad);
            Ok(())
        }
        #[inline(never)]
        fn set_preferred_scheme(&self, scheme: ColorScheme) -> Result<(), NveModStatus> {
            black_box(scheme as u8);
            Ok(())
        }
        #[inline(never)]
        fn write_text(&self, text: &str) -> Result<(), NveModStatus> {
            black_box(text.len());
            Ok(())
        }
        #[inline(never)]
        fn current(&self) -> Result<ThemeSnapshot, NveModStatus> {
            Ok(black_box(self.snap))
        }
        #[inline(never)]
        fn read_text(&self) -> Result<Option<String>, NveModStatus> {
            Ok(Some(black_box(self.text).to_owned()))
        }
    }

    // ---- Real compiled generated Direct + Wire benchmark harness (`cdylib` at `-C opt-level=3`) ----
    const GENERATED_BENCH_CDYLIB_SRC: &str = r#"
use core::ffi::c_void;
use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

use direct_services::{
    ClipboardBackend, ColorScheme, DirectClipboardClient, DirectSystemThemeClient,
    MotionPreference, NveModClipboardHostOps, NveModSystemThemeHostOps, SystemThemeBackend,
    ThemeSnapshot, box_clipboard_host_ops, box_system_theme_host_ops,
    wire::{
        WireClipboardClient, WireSystemThemeClient, dispatch_clipboard_wire,
        dispatch_system_theme_wire,
    },
};
use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{NveModStatus, OwnedHostOps, SurfaceId, SurfaceToken};

struct BenchTheme {
    snap: ThemeSnapshot,
}
impl SystemThemeBackend for BenchTheme {
    #[inline(never)]
    fn current(&self) -> Result<ThemeSnapshot, NveModStatus> {
        Ok(black_box(self.snap))
    }
    #[inline(never)]
    fn set_preferred_scheme(&self, scheme: ColorScheme) -> Result<(), NveModStatus> {
        black_box(scheme as u8);
        Ok(())
    }
}

struct BenchClip {
    text: &'static str,
}
impl ClipboardBackend for BenchClip {
    #[inline(never)]
    fn read_text(&self) -> Result<Option<String>, NveModStatus> {
        Ok(Some(black_box(self.text).to_owned()))
    }
    #[inline(never)]
    fn write_text(&self, text: &str) -> Result<(), NveModStatus> {
        black_box(text.len());
        Ok(())
    }
    #[inline(never)]
    fn read_bytes(&self, _mime: &str) -> Result<Option<Vec<u8>>, NveModStatus> {
        Ok(None)
    }
    #[inline(never)]
    fn write_bytes(&self, _mime: &str, data: &[u8]) -> Result<(), NveModStatus> {
        black_box(data.len());
        Ok(())
    }
    #[inline(never)]
    fn clear(&self) -> Result<(), NveModStatus> {
        black_box(self.text.len());
        Ok(())
    }
}

struct GeneratedWireTransport {
    theme: Arc<BenchTheme>,
    clip: Arc<BenchClip>,
}

impl ByteTransport for GeneratedWireTransport {
    #[inline(never)]
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id == direct_services::NVE_MOD_SYSTEM_THEME_SERVICE_ID.raw() {
            dispatch_system_theme_wire(self.theme.as_ref(), method_id, req, on_reply)
        } else if service_id == direct_services::NVE_MOD_CLIPBOARD_SERVICE_ID.raw() {
            dispatch_clipboard_wire(self.clip.as_ref(), method_id, req, on_reply)
        } else {
            Err(TransportError::Unsupported)
        }
    }

    fn call_async(&self, _: u32, _: u32, _: &[u8], done: TransportDoneFn) {
        done(Err(TransportError::Unsupported));
    }
}

struct BenchState {
    _owned_theme: OwnedHostOps<NveModSystemThemeHostOps>,
    _owned_clip: OwnedHostOps<NveModClipboardHostOps>,
    direct_theme: DirectSystemThemeClient,
    direct_clip: DirectClipboardClient,
    wire_theme: WireSystemThemeClient<Arc<GeneratedWireTransport>>,
    wire_clip: WireClipboardClient<Arc<GeneratedWireTransport>>,
}

#[unsafe(no_mangle)]
pub extern "C" fn nve_bench_create() -> *mut c_void {
    let theme = Arc::new(BenchTheme {
        snap: ThemeSnapshot {
            scheme: ColorScheme::Dark,
            high_contrast: true,
            motion: MotionPreference::Reduced,
            pad: 0,
            accent_rgba: 0x1122_3344,
            font_scale: 1.5,
        },
    });
    let clip = Arc::new(BenchClip { text: "hello" });
    let surface = SurfaceToken::new(SurfaceId::new(1, 1), 1);
    let owned_theme = box_system_theme_host_ops(Arc::clone(&theme));
    let owned_clip = box_clipboard_host_ops(Arc::clone(&clip));
    let direct_theme = DirectSystemThemeClient::from_owned_ops(&owned_theme, surface)
        .expect("direct_theme");
    let direct_clip = DirectClipboardClient::from_owned_ops(&owned_clip, surface)
        .expect("direct_clip");
    let transport = Arc::new(GeneratedWireTransport { theme, clip });
    let wire_theme = WireSystemThemeClient::new(Arc::clone(&transport));
    let wire_clip = WireClipboardClient::new(transport);
    Box::into_raw(Box::new(BenchState {
        _owned_theme: owned_theme,
        _owned_clip: owned_clip,
        direct_theme,
        direct_clip,
        wire_theme,
        wire_clip,
    }))
    .cast()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_bench_destroy(ptr: *mut c_void) {
    if !ptr.is_null() {
        drop(unsafe { Box::from_raw(ptr.cast::<BenchState>()) });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_bench_run(ptr: *mut c_void, op: u32, iters: u64) -> u64 {
    let st = unsafe { &*ptr.cast::<BenchState>() };
    let start = Instant::now();
    match op {
        1 => {
            let client = black_box(&st.direct_clip);
            for _ in 0..iters {
                black_box(client.clear().is_ok());
            }
        }
        2 => {
            let client = black_box(&st.wire_clip);
            for _ in 0..iters {
                black_box(client.clear().is_ok());
            }
        }
        3 => {
            let client = black_box(&st.direct_theme);
            for _ in 0..iters {
                black_box(client.set_preferred_scheme(black_box(ColorScheme::Dark)).is_ok());
            }
        }
        4 => {
            let client = black_box(&st.wire_theme);
            for _ in 0..iters {
                black_box(client.set_preferred_scheme(black_box(ColorScheme::Dark)).is_ok());
            }
        }
        5 => {
            let client = black_box(&st.direct_clip);
            for _ in 0..iters {
                black_box(client.write_text(black_box("hello")).is_ok());
            }
        }
        6 => {
            let client = black_box(&st.wire_clip);
            for _ in 0..iters {
                black_box(client.write_text(black_box("hello")).is_ok());
            }
        }
        7 => {
            let client = black_box(&st.direct_theme);
            for _ in 0..iters {
                black_box(client.current().expect("current"));
            }
        }
        8 => {
            let client = black_box(&st.wire_theme);
            for _ in 0..iters {
                black_box(client.current().expect("current"));
            }
        }
        9 => {
            let client = black_box(&st.direct_clip);
            for _ in 0..iters {
                black_box(client.read_text().expect("read_text").map(|s| s.len()));
            }
        }
        10 => {
            let client = black_box(&st.wire_clip);
            for _ in 0..iters {
                black_box(client.read_text().expect("read_text").map(|s| s.len()));
            }
        }
        _ => {}
    }
    start.elapsed().as_nanos() as u64
}
"#;

    // ---- Dynamic loader (`dlopen` on Unix, `LoadLibraryA` on Windows) ----
    #[cfg(unix)]
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }

    #[cfg(windows)]
    unsafe extern "system" {
        fn LoadLibraryA(name: *const c_char) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> c_int;
    }

    struct LoadedGeneratedBench {
        lib: *mut c_void,
        state: *mut c_void,
        destroy: unsafe extern "C" fn(*mut c_void),
        run_fn: unsafe extern "C" fn(*mut c_void, u32, u64) -> u64,
        temp_dir: PathBuf,
    }

    impl LoadedGeneratedBench {
        fn build_and_load() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "nve_direct_ffi_bench_{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("bench temp dir");

            let spec = parse_hybrid_rust_spec(DIRECT_SERVICES_SPEC).expect("parse direct_services");
            let out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate Rust");
            out.write_to_dir(&dir).expect("write generated Rust");

            let (nve_abi_rlib, dep_dirs) = locate_nve_abi_for_bench();
            let gen_rs = dir.join(&out.files[0].relative_path);
            let gen_rlib = dir.join("libdirect_services.rlib");
            run_rustc(
                &dir,
                &nve_abi_rlib,
                &dep_dirs,
                &[
                    "--crate-type=lib",
                    "--crate-name=direct_services",
                    "-C",
                    "opt-level=3",
                ],
                &[],
                &gen_rs,
                &gen_rlib,
            );

            let harness_rs = dir.join("bench_cdylib.rs");
            std::fs::write(&harness_rs, GENERATED_BENCH_CDYLIB_SRC).expect("write bench cdylib");
            let cdylib = dir.join(format!(
                "{}nve_direct_bench.{}",
                std::env::consts::DLL_PREFIX,
                std::env::consts::DLL_EXTENSION
            ));
            run_rustc(
                &dir,
                &nve_abi_rlib,
                &dep_dirs,
                &["--crate-type=cdylib", "-C", "opt-level=3", "-C", "lto=thin"],
                &[("direct_services", gen_rlib.as_path())],
                &harness_rs,
                &cdylib,
            );

            let c_path = CString::new(cdylib.to_str().expect("utf8 path")).expect("cstr path");
            #[cfg(unix)]
            // SAFETY: `c_path` is a valid NUL-terminated path to the cdylib we just compiled (`RTLD_NOW = 2`).
            let lib = unsafe { dlopen(c_path.as_ptr(), 2) };
            #[cfg(windows)]
            // SAFETY: `c_path` is a valid NUL-terminated path to the DLL we just compiled.
            let lib = unsafe { LoadLibraryA(c_path.as_ptr()) };
            assert!(!lib.is_null(), "failed to load compiled generated bench library");

            let load_sym = |name: &str| -> *mut c_void {
                let cname = CString::new(name).expect("cstr sym");
                #[cfg(unix)]
                // SAFETY: `lib` is a live dlopen handle and `cname` is NUL-terminated.
                let ptr = unsafe { dlsym(lib, cname.as_ptr()) };
                #[cfg(windows)]
                // SAFETY: `lib` is a live HMODULE and `cname` is NUL-terminated.
                let ptr = unsafe { GetProcAddress(lib, cname.as_ptr()) };
                assert!(!ptr.is_null(), "missing symbol {name}");
                ptr
            };

            // SAFETY: Symbols match exact `#[unsafe(no_mangle)] extern "C"` signatures in `GENERATED_BENCH_CDYLIB_SRC`.
            let create: extern "C" fn() -> *mut c_void =
                unsafe { core::mem::transmute(load_sym("nve_bench_create")) };
            // SAFETY: Matches `nve_bench_destroy` signature.
            let destroy: unsafe extern "C" fn(*mut c_void) =
                unsafe { core::mem::transmute(load_sym("nve_bench_destroy")) };
            // SAFETY: Matches `nve_bench_run` signature.
            let run_fn: unsafe extern "C" fn(*mut c_void, u32, u64) -> u64 =
                unsafe { core::mem::transmute(load_sym("nve_bench_run")) };

            let state = create();
            assert!(!state.is_null());
            Self {
                lib,
                state,
                destroy,
                run_fn,
                temp_dir: dir,
            }
        }

        fn run(&self, op: u32, iters: u64) -> Duration {
            // SAFETY: `self.state` is live until `Drop`.
            let nanos = unsafe { (self.run_fn)(self.state, op, iters) };
            Duration::from_nanos(nanos)
        }
    }

    impl Drop for LoadedGeneratedBench {
        fn drop(&mut self) {
            // SAFETY: Destroy state before closing the loaded library.
            unsafe { (self.destroy)(self.state) };
            #[cfg(unix)]
            // SAFETY: `self.lib` is a live handle and no references into it remain.
            unsafe {
                dlclose(self.lib);
            }
            #[cfg(windows)]
            // SAFETY: `self.lib` is a live module handle and no references into it remain.
            unsafe {
                FreeLibrary(self.lib);
            }
            let _ = std::fs::remove_dir_all(&self.temp_dir);
        }
    }

    fn locate_nve_abi_for_bench() -> (PathBuf, Vec<PathBuf>) {
        black_box(nve_abi::NveValue::null());
        let exe = std::env::current_exe().expect("current_exe");
        let exe_dir = exe.parent().expect("exe parent");
        let needle = b"nve_hybrid_free_bytes";
        let scan = |dir: &Path| -> Vec<(SystemTime, PathBuf)> {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("libnve_abi-") && n.ends_with(".rlib"))
                })
                .filter(|p| {
                    std::fs::read(p)
                        .is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle))
                })
                .map(|p| {
                    let mtime = std::fs::metadata(&p)
                        .and_then(|m| m.modified())
                        .unwrap_or(SystemTime::UNIX_EPOCH);
                    (mtime, p)
                })
                .collect()
        };
        let classic = scan(exe_dir);
        if let Some((_, best)) = classic.into_iter().max_by_key(|(t, _)| *t) {
            return (best, vec![exe_dir.to_path_buf()]);
        }
        let build_root = exe
            .ancestors()
            .find(|p| p.file_name().and_then(|n| n.to_str()) == Some("build"))
            .expect("build ancestor");
        let mut candidates = Vec::new();
        let mut dep_dirs = Vec::new();
        for pkg in std::fs::read_dir(build_root).into_iter().flatten().flatten() {
            let is_abi = pkg.file_name() == "nve-abi";
            for hash in std::fs::read_dir(pkg.path()).into_iter().flatten().flatten() {
                let out = hash.path().join("out");
                if !out.is_dir() {
                    continue;
                }
                if is_abi {
                    candidates.extend(scan(&out));
                }
                dep_dirs.push(out);
            }
        }
        let (_, best) = candidates
            .into_iter()
            .max_by_key(|(t, _)| *t)
            .expect("wire-enabled libnve_abi-*.rlib");
        (best, dep_dirs)
    }

    fn run_rustc(
        work_dir: &Path,
        nve_abi_rlib: &Path,
        dep_dirs: &[PathBuf],
        args: &[&str],
        externs: &[(&str, &Path)],
        src: &Path,
        out: &Path,
    ) {
        let mut cmd = Command::new("rustc");
        cmd.args(["--edition=2024", "-D", "warnings"]).args(args);
        for d in dep_dirs {
            cmd.arg("-L").arg(format!("dependency={}", d.display()));
        }
        cmd.arg("--extern")
            .arg(format!("nve_abi={}", nve_abi_rlib.display()));
        for (name, rlib) in externs {
            cmd.arg("--extern")
                .arg(format!("{name}={}", rlib.display()));
        }
        let status = cmd
            .current_dir(work_dir)
            .arg(src)
            .arg("-o")
            .arg(out)
            .output()
            .expect("run rustc for bench");
        assert!(
            status.status.success(),
            "bench rustc failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&status.stdout),
            String::from_utf8_lossy(&status.stderr)
        );
    }

    // ---- Tier 2b: Legacy `NveBinValue` / `NveHostCallbacks` ----
    unsafe extern "C" fn legacy_invoke(
        ctx: *mut c_void,
        _service_id: u32,
        method_id: u32,
        _request_id: u64,
        request: NveBufferSlice,
        out_buf: *mut u8,
        out_cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        // SAFETY: `ctx` points to the live `MemBackend` owned by `bench_direct_ffi`.
        let b = unsafe { &*ctx.cast::<MemBackend>() };
        let req = if request.len == 0 {
            &[][..]
        } else {
            // SAFETY: caller provides a valid `NveBufferSlice` for the duration of `legacy_invoke`.
            unsafe { core::slice::from_raw_parts(request.ptr, request.len) }
        };
        let mut writer = BinWriter::with_capacity(64);
        match method_id {
            METHOD_CLEAR => {
                let _ = b.clear();
                writer.null();
            }
            METHOD_SET_SCHEME => {
                if let Ok(v) = BinValueView::parse(req)
                    && let Some(code) = v.as_i64()
                {
                    let s = if code == 1 { ColorScheme::Light } else { ColorScheme::Dark };
                    let _ = b.set_preferred_scheme(s);
                }
                writer.null();
            }
            METHOD_WRITE_TEXT => {
                if let Ok(v) = BinValueView::parse(req)
                    && let Some(s) = v.as_str()
                {
                    let _ = b.write_text(s);
                }
                writer.null();
            }
            METHOD_CURRENT => {
                let snap = b.current().expect("current");
                writer.map(|m| {
                    m.key("scheme").i64(i64::from(snap.scheme));
                    m.key("high_contrast").bool(snap.high_contrast != 0);
                    m.key("motion").i64(i64::from(snap.motion));
                    m.key("pad").i64(i64::from(snap.pad));
                    m.key("accent_rgba").i64(i64::from(snap.accent_rgba));
                    m.key("font_scale").f64(f64::from(snap.font_scale));
                });
            }
            METHOD_READ_TEXT => {
                if let Ok(Some(s)) = b.read_text() {
                    writer.str(&s);
                } else {
                    writer.null();
                }
            }
            _ => return NveHostStatus::Unsupported as i32,
        }
        let resp = writer.finish().expect("bin writer");
        if resp.len() > out_cap {
            return NveHostStatus::BufferTooSmall as i32;
        }
        // SAFETY: `resp.len() <= out_cap` and `out_buf`/`out_len` are valid non-overlapping outputs.
        unsafe {
            core::ptr::copy_nonoverlapping(resp.as_ptr(), out_buf, resp.len());
            *out_len = resp.len();
        }
        NveHostStatus::Ok as i32
    }

    #[inline]
    fn invoke_legacy(cb: &NveHostCallbacks, method_id: u32, req: &[u8], out: &mut [u8]) -> usize {
        let mut out_len = 0usize;
        let invoke = cb.invoke.expect("legacy invoke fn");
        // SAFETY: `cb` points to the live `MemBackend` and `out` has capacity `out.len()`.
        let st = unsafe {
            invoke(
                cb.host_ctx,
                SVC_ID,
                method_id,
                0,
                NveBufferSlice::from_slice(req),
                out.as_mut_ptr(),
                out.len(),
                &mut out_len,
            )
        };
        debug_assert_eq!(st, 0);
        out_len
    }

    fn bench_direct_ffi(c: &mut Criterion) {
        let loaded = LoadedGeneratedBench::build_and_load();
        let backend = Arc::new(MemBackend {
            snap: ThemeSnapshot {
                scheme: ColorScheme::Dark as u8,
                high_contrast: 1,
                motion: 1,
                pad: 0,
                accent_rgba: 0x1122_3344,
                font_scale: 1.5,
            },
            text: "hello",
        });

        let trait_arc: Arc<dyn BenchBackend> = Arc::clone(&backend) as Arc<dyn BenchBackend>;
        let slots = ServiceSlots::builder().set(trait_arc).build();
        let handle: ServiceHandle<dyn BenchBackend> = slots.handle().expect("slot handle");
        let legacy_cb = NveHostCallbacks {
            host_ctx: Arc::as_ptr(&backend).cast_mut().cast(),
            invoke: Some(legacy_invoke),
            channel_publish: None,
        };

        // 1. clear()
        let mut g = c.benchmark_group("direct_ffi/clear");
        g.bench_function("1_service_handle", |b| {
            b.iter(|| black_box(handle.clear().is_ok()));
        });
        g.bench_function("2_direct_c_abi_generated", |b| {
            b.iter_custom(|iters| loaded.run(1, iters));
        });
        g.bench_function("3_zero_waste_wire_generated", |b| {
            b.iter_custom(|iters| loaded.run(2, iters));
        });
        g.bench_function("4_legacy_bin_callbacks", |b| {
            b.iter(|| {
                let mut w = BinWriter::with_capacity(16);
                w.null();
                let req = w.finish().expect("req");
                let mut out = [0u8; 256];
                black_box(invoke_legacy(&legacy_cb, METHOD_CLEAR, &req, &mut out))
            });
        });
        g.finish();

        // 2. set_preferred_scheme(Dark)
        let mut g = c.benchmark_group("direct_ffi/set_preferred_scheme");
        g.bench_function("1_service_handle", |b| {
            b.iter(|| black_box(handle.set_preferred_scheme(black_box(ColorScheme::Dark)).is_ok()));
        });
        g.bench_function("2_direct_c_abi_generated", |b| {
            b.iter_custom(|iters| loaded.run(3, iters));
        });
        g.bench_function("3_zero_waste_wire_generated", |b| {
            b.iter_custom(|iters| loaded.run(4, iters));
        });
        g.bench_function("4_legacy_bin_callbacks", |b| {
            b.iter(|| {
                let mut w = BinWriter::with_capacity(16);
                w.i64(i64::from(black_box(ColorScheme::Dark as u8)));
                let req = w.finish().expect("req");
                let mut out = [0u8; 256];
                black_box(invoke_legacy(&legacy_cb, METHOD_SET_SCHEME, &req, &mut out))
            });
        });
        g.finish();

        // 3. write_text("hello")
        let mut g = c.benchmark_group("direct_ffi/write_text");
        g.bench_function("1_service_handle", |b| {
            b.iter(|| black_box(handle.write_text(black_box("hello")).is_ok()));
        });
        g.bench_function("2_direct_c_abi_generated", |b| {
            b.iter_custom(|iters| loaded.run(5, iters));
        });
        g.bench_function("3_zero_waste_wire_generated", |b| {
            b.iter_custom(|iters| loaded.run(6, iters));
        });
        g.bench_function("4_legacy_bin_callbacks", |b| {
            b.iter(|| {
                let mut w = BinWriter::with_capacity(32);
                w.str(black_box("hello"));
                let req = w.finish().expect("req");
                let mut out = [0u8; 256];
                black_box(invoke_legacy(&legacy_cb, METHOD_WRITE_TEXT, &req, &mut out))
            });
        });
        g.finish();

        // 4. current() -> 12-byte POD ThemeSnapshot
        let mut g = c.benchmark_group("direct_ffi/current_pod_12b");
        g.bench_function("1_service_handle", |b| {
            b.iter(|| black_box(handle.current().expect("current")));
        });
        g.bench_function("2_direct_c_abi_generated", |b| {
            b.iter_custom(|iters| loaded.run(7, iters));
        });
        g.bench_function("3_zero_waste_wire_generated", |b| {
            b.iter_custom(|iters| loaded.run(8, iters));
        });
        g.bench_function("4_legacy_bin_callbacks", |b| {
            b.iter(|| {
                let mut out = [0u8; 256];
                let out_len = invoke_legacy(&legacy_cb, METHOD_CURRENT, &[], &mut out);
                let v = BinValueView::parse(&out[..out_len]).expect("parse bin");
                let mut snap = ThemeSnapshot {
                    scheme: 0, high_contrast: 0, motion: 0, pad: 0, accent_rgba: 0, font_scale: 0.0,
                };
                for (k, val) in v.as_map().expect("map") {
                    match k {
                        "scheme" => snap.scheme = val.as_i64().expect("scheme") as u8,
                        "high_contrast" => {
                            snap.high_contrast = u8::from(val.as_bool().expect("high_contrast"));
                        }
                        "motion" => snap.motion = val.as_i64().expect("motion") as u8,
                        "pad" => snap.pad = val.as_i64().expect("pad") as u8,
                        "accent_rgba" => snap.accent_rgba = val.as_i64().expect("accent") as u32,
                        "font_scale" => snap.font_scale = val.as_f64().expect("scale") as f32,
                        _ => {}
                    }
                }
                black_box(snap)
            });
        });
        g.finish();

        // 5. read_text() -> Option<String> (owned String across ALL 4 tiers for honest comparison)
        let mut g = c.benchmark_group("direct_ffi/read_text");
        g.bench_function("1_service_handle", |b| {
            b.iter(|| black_box(handle.read_text().expect("read_text").map(|s| s.len())));
        });
        g.bench_function("2_direct_c_abi_generated", |b| {
            b.iter_custom(|iters| loaded.run(9, iters));
        });
        g.bench_function("3_zero_waste_wire_generated", |b| {
            b.iter_custom(|iters| loaded.run(10, iters));
        });
        g.bench_function("4_legacy_bin_callbacks", |b| {
            b.iter(|| {
                let mut out = [0u8; 256];
                let out_len = invoke_legacy(&legacy_cb, METHOD_READ_TEXT, &[], &mut out);
                let v = BinValueView::parse(&out[..out_len]).expect("parse bin");
                black_box(v.as_str().expect("str").to_owned().len())
            });
        });
        g.finish();

        // Ensure Instant is kept imported cleanly on all targets.
        let _ = black_box(Instant::now());
    }

    criterion_group!(benches, bench_direct_ffi);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
