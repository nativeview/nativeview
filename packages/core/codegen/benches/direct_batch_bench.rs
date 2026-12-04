//! Real `-C opt-level=3 -C lto=thin` `dlopen`'d `cdylib` Criterion benchmark suite for Phase 5
//! `#[batchable]` command buffers generated from `batch_services.rs`.
//!
//! Feeds `black_box`ed runtime op slices into two benchmark groups sweeping `N ∈ {1, 16, 64, 256}`:
//! 1. **`batch_void_burst`** (`DesktopMenu` — both lock-free and `Mutex`-backed `execute_batch`):
//!    - `direct_loop`, `batch_stack_256`, `batch_stack_512` (at `N=1, 64`), `batch_reusable`,
//!      `wire_loop`, `wire_batch`, `mutex_direct_loop`, `mutex_batch_reusable`.
//! 2. **`batch_mixed_replies_some64`** (`NoteVault` — mixed `put_note` + `get_note -> Some(64 B)`
//!    + `delete_note -> bool`):
//!    - `direct_loop`, `batch_submit_owned`, `batch_submit_with_borrowed`, `wire_loop`,
//!      `wire_batch_with`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use core::ffi::{c_char, c_int, c_void};
    use std::ffi::CString;
    use std::hint::black_box;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, SystemTime};

    use criterion::{BenchmarkId, Criterion, Throughput, criterion_group};
    use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

    const BATCH_SERVICES_SPEC: &str = include_str!("../tests/fixtures/batch_services.rs");

    const GENERATED_BATCH_CDYLIB_SRC: &str = r#"
use core::ffi::c_void;
use std::hint::black_box;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use batch_services::{
    BatchRecord, DesktopMenuBackend, DesktopMenuBatch, DesktopMenuBatchIter, DesktopMenuBatchOpRef,
    DirectDesktopMenuClient, DirectNoteVaultClient, MenuError, MenuItemKind, MenuRect,
    NoteVaultAsyncBackend, NoteVaultBackend, NoteVaultBatch, NvModDesktopMenuHostOps,
    NvModNoteVaultHostOps, box_desktop_menu_host_ops, box_note_vault_host_ops,
    wire::{
        WireDesktopMenuClient, WireNoteVaultClient, dispatch_desktop_menu_wire,
        dispatch_note_vault_wire,
    },
};
use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{BatchError, BatchReplyToken, OwnedHostOps, SurfaceId, SurfaceToken};

struct LockFreeMenu;
impl DesktopMenuBackend for LockFreeMenu {
    #[inline(never)]
    fn create_submenu(&self, p: u32, id: u32, t: &str) -> Result<(), MenuError> {
        black_box((p, id, t.len()));
        Ok(())
    }
    #[inline(never)]
    fn add_item(&self, m: u32, id: u32, k: MenuItemKind, l: &str) -> Result<(), MenuError> {
        black_box((m, id, k as u8, l.len()));
        Ok(())
    }
    #[inline(never)]
    fn set_item_checked(&self, id: u32, checked: bool) -> Result<(), MenuError> {
        black_box((id, checked));
        Ok(())
    }
    #[inline(never)]
    fn set_rect(&self, id: u32, r: MenuRect) -> Result<(), MenuError> {
        black_box((id, r.flags));
        Ok(())
    }
}

#[derive(Default)]
struct MutexMenu {
    state: Mutex<u64>,
}
impl DesktopMenuBackend for MutexMenu {
    #[inline(never)]
    fn create_submenu(&self, _: u32, id: u32, _: &str) -> Result<(), MenuError> {
        let mut g = self.state.lock().unwrap();
        *g = g.wrapping_add(u64::from(id));
        Ok(())
    }
    #[inline(never)]
    fn add_item(&self, _: u32, id: u32, _: MenuItemKind, _: &str) -> Result<(), MenuError> {
        let mut g = self.state.lock().unwrap();
        *g = g.wrapping_add(u64::from(id));
        Ok(())
    }
    #[inline(never)]
    fn set_item_checked(&self, id: u32, checked: bool) -> Result<(), MenuError> {
        let mut g = self.state.lock().unwrap();
        *g = g.wrapping_add(u64::from(id) ^ u64::from(checked));
        Ok(())
    }
    #[inline(never)]
    fn set_rect(&self, id: u32, r: MenuRect) -> Result<(), MenuError> {
        let mut g = self.state.lock().unwrap();
        *g = g.wrapping_add(u64::from(id) ^ u64::from(r.flags));
        Ok(())
    }
    fn execute_batch(&self, cmds: &[u8]) -> Result<(), BatchError<MenuError>> {
        if cmds.is_empty() {
            return Ok(());
        }
        let mut iter = DesktopMenuBatchIter::parse(cmds).map_err(BatchError::protocol)?;
        let mut g = self.state.lock().unwrap();
        let mut acc = *g;
        for item in &mut iter {
            let (_idx, op) = item.map_err(|(i, s)| BatchError::protocol_at(i, s))?;
            match op {
                DesktopMenuBatchOpRef::CreateSubmenu { submenu_id, .. } => {
                    acc = acc.wrapping_add(u64::from(submenu_id));
                }
                DesktopMenuBatchOpRef::AddItem { item_id, .. } => {
                    acc = acc.wrapping_add(u64::from(item_id));
                }
                DesktopMenuBatchOpRef::SetItemChecked { item_id, checked } => {
                    acc = acc.wrapping_add(u64::from(item_id) ^ u64::from(checked));
                }
                DesktopMenuBatchOpRef::SetRect { menu_id, rect } => {
                    acc = acc.wrapping_add(u64::from(menu_id) ^ u64::from(rect.flags));
                }
            }
        }
        *g = black_box(acc);
        iter.finish().map_err(BatchError::protocol)
    }
}

struct Some64Vault {
    payload64: String,
}
impl NoteVaultBackend for Some64Vault {
    #[inline(never)]
    fn put_note(&self, key: &str, body: &str) -> Result<(), String> {
        black_box((key.len(), body.len()));
        Ok(())
    }
    #[inline(never)]
    fn get_note(&self, key: &str) -> Result<Option<String>, String> {
        black_box(key.len());
        Ok(Some(self.payload64.clone()))
    }
    #[inline(never)]
    fn delete_note(&self, key: &str) -> Result<bool, String> {
        Ok(black_box(key.len()) > 0)
    }
    #[inline(never)]
    fn echo_record(&self, rec: BatchRecord) -> Result<BatchRecord, String> {
        Ok(black_box(rec))
    }
    #[inline(never)]
    fn flush_sync(&self) -> Result<(), String> {
        Ok(())
    }
}

impl NoteVaultAsyncBackend for Some64Vault {
    fn sync_remote(&self, _: &str, done: Box<dyn FnOnce(Result<u32, String>) + Send>) -> Option<u64> {
        done(Ok(0));
        None
    }
}

struct BatchWireTransport {
    menu: Arc<LockFreeMenu>,
    vault: Arc<Some64Vault>,
}
impl ByteTransport for BatchWireTransport {
    #[inline(never)]
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id == batch_services::NV_MOD_DESKTOP_MENU_SERVICE_ID.raw() {
            dispatch_desktop_menu_wire(self.menu.as_ref(), method_id, req, on_reply)
        } else if service_id == batch_services::NV_MOD_NOTE_VAULT_SERVICE_ID.raw() {
            dispatch_note_vault_wire(self.vault.as_ref(), method_id, req, on_reply)
        } else {
            Err(TransportError::Unsupported)
        }
    }
    fn call_async(&self, _: u32, _: u32, _: &[u8], done: TransportDoneFn) {
        done(Err(TransportError::Unsupported));
    }
}

struct BenchState {
    _owned_menu: OwnedHostOps<NvModDesktopMenuHostOps>,
    _owned_mutex_menu: OwnedHostOps<NvModDesktopMenuHostOps>,
    _owned_vault: OwnedHostOps<NvModNoteVaultHostOps>,
    direct_menu: DirectDesktopMenuClient,
    mutex_menu: DirectDesktopMenuClient,
    direct_vault: DirectNoteVaultClient,
    wire_menu: WireDesktopMenuClient<Arc<BatchWireTransport>>,
    wire_vault: WireNoteVaultClient<Arc<BatchWireTransport>>,
    void_inputs: Vec<(u32, bool)>,
    vault_keys: Vec<String>,
    vault_body: String,
    reusable_menu: DesktopMenuBatch<'static>,
    reusable_vault: NoteVaultBatch<'static>,
    get_tokens: Vec<BatchReplyToken<Option<String>>>,
    del_tokens: Vec<BatchReplyToken<bool>>,
}

#[unsafe(no_mangle)]
pub extern "C" fn nv_batch_bench_create() -> *mut c_void {
    let menu = Arc::new(LockFreeMenu);
    let mm = Arc::new(MutexMenu::default());
    let vault = Arc::new(Some64Vault {
        payload64: "V".repeat(64),
    });
    let surface = SurfaceToken::new(SurfaceId::new(1, 1), 1);
    let owned_menu = box_desktop_menu_host_ops(Arc::clone(&menu));
    let owned_mutex_menu = box_desktop_menu_host_ops(mm);
    let owned_vault = box_note_vault_host_ops(Arc::clone(&vault));
    let direct_menu = DirectDesktopMenuClient::from_owned_ops(&owned_menu, surface).unwrap();
    let mutex_menu = DirectDesktopMenuClient::from_owned_ops(&owned_mutex_menu, surface).unwrap();
    let direct_vault = DirectNoteVaultClient::from_owned_ops(&owned_vault, surface).unwrap();
    let transport = Arc::new(BatchWireTransport { menu, vault });
    let wire_menu = WireDesktopMenuClient::new(Arc::clone(&transport));
    let wire_vault = WireNoteVaultClient::new(transport);
    let void_inputs: Vec<(u32, bool)> = (0..256u32).map(|i| (i + 1, (i & 1) == 0)).collect();
    let vault_keys: Vec<String> = (0..256u32).map(|i| format!("note:{i:04}")).collect();
    let vault_body = "B".repeat(32);
    let reusable_menu = DesktopMenuBatch::with_capacity(4096);
    let reusable_vault = NoteVaultBatch::with_capacity(16384);
    Box::into_raw(Box::new(BenchState {
        _owned_menu: owned_menu,
        _owned_mutex_menu: owned_mutex_menu,
        _owned_vault: owned_vault,
        direct_menu,
        mutex_menu,
        direct_vault,
        wire_menu,
        wire_vault,
        void_inputs,
        vault_keys,
        vault_body,
        reusable_menu,
        reusable_vault,
        get_tokens: Vec::with_capacity(256),
        del_tokens: Vec::with_capacity(256),
    }))
    .cast()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_batch_bench_destroy(ptr: *mut c_void) {
    if !ptr.is_null() {
        drop(unsafe { Box::from_raw(ptr.cast::<BenchState>()) });
    }
}

#[inline]
fn encode_mixed_vault(
    batch: &mut NoteVaultBatch<'_>,
    keys: &[String],
    body: &str,
    n: usize,
    get_tokens: &mut Vec<BatchReplyToken<Option<String>>>,
    del_tokens: &mut Vec<BatchReplyToken<bool>>,
) {
    batch.reset_batch();
    get_tokens.clear();
    del_tokens.clear();
    if n == 1 {
        get_tokens.push(batch.get_note(keys[0].as_str()));
        return;
    }
    for (i, key) in keys.iter().take(n).enumerate() {
        match i % 3 {
            0 => {
                batch.put_note(key.as_str(), body);
            }
            1 => {
                get_tokens.push(batch.get_note(key.as_str()));
            }
            _ => {
                del_tokens.push(batch.delete_note(key.as_str()));
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_batch_bench_run(ptr: *mut c_void, op: u32, n: u32, iters: u64) -> u64 {
    let st = unsafe { &mut *ptr.cast::<BenchState>() };
    let n = (n as usize).min(st.void_inputs.len());
    let start = Instant::now();
    match op {
        // ---- Group 1: batch_void_burst ----
        1 => {
            let inputs = black_box(&st.void_inputs[..n]);
            let client = black_box(&st.direct_menu);
            for _ in 0..iters {
                for &(id, chk) in inputs {
                    black_box(client.set_item_checked(id, chk).is_ok());
                }
            }
        }
        2 => {
            let inputs = black_box(&st.void_inputs[..n]);
            let client = black_box(&st.direct_menu);
            for _ in 0..iters {
                black_box(
                    client
                        .batch(|b| {
                            for &(id, chk) in inputs {
                                b.set_item_checked(id, chk);
                            }
                        })
                        .is_ok(),
                );
            }
        }
        3 => {
            let inputs = black_box(&st.void_inputs[..n]);
            let client = black_box(&st.direct_menu);
            for _ in 0..iters {
                let mut stack = [0u8; 512];
                let mut b = DesktopMenuBatch::new_in(&mut stack);
                for &(id, chk) in inputs {
                    b.set_item_checked(id, chk);
                }
                black_box(client.submit_batch(&b).is_ok());
            }
        }
        4 => {
            let inputs = black_box(&st.void_inputs[..n]);
            let client = black_box(&st.direct_menu);
            let b = &mut st.reusable_menu;
            for _ in 0..iters {
                b.reset_batch();
                for &(id, chk) in inputs {
                    b.set_item_checked(id, chk);
                }
                black_box(client.submit_batch(b).is_ok());
            }
        }
        5 => {
            let inputs = black_box(&st.void_inputs[..n]);
            let client = black_box(&st.wire_menu);
            for _ in 0..iters {
                for &(id, chk) in inputs {
                    black_box(client.set_item_checked(id, chk).is_ok());
                }
            }
        }
        6 => {
            let inputs = black_box(&st.void_inputs[..n]);
            let client = black_box(&st.wire_menu);
            let b = &mut st.reusable_menu;
            for _ in 0..iters {
                b.reset_batch();
                for &(id, chk) in inputs {
                    b.set_item_checked(id, chk);
                }
                black_box(client.submit_batch(b).is_ok());
            }
        }
        7 => {
            let inputs = black_box(&st.void_inputs[..n]);
            let client = black_box(&st.mutex_menu);
            for _ in 0..iters {
                for &(id, chk) in inputs {
                    black_box(client.set_item_checked(id, chk).is_ok());
                }
            }
        }
        8 => {
            let inputs = black_box(&st.void_inputs[..n]);
            let client = black_box(&st.mutex_menu);
            let b = &mut st.reusable_menu;
            for _ in 0..iters {
                b.reset_batch();
                for &(id, chk) in inputs {
                    b.set_item_checked(id, chk);
                }
                black_box(client.submit_batch(b).is_ok());
            }
        }
        // ---- Group 2: batch_mixed_replies_some64 ----
        11 => {
            let keys = black_box(&st.vault_keys[..n]);
            let body = black_box(st.vault_body.as_str());
            let client = black_box(&st.direct_vault);
            for _ in 0..iters {
                let mut acc = 0usize;
                if n == 1 {
                    if let Ok(Some(v)) = client.get_note(keys[0].as_str()) {
                        acc += v.len();
                    }
                } else {
                    for (i, key) in keys.iter().enumerate() {
                        match i % 3 {
                            0 => {
                                let _ = client.put_note(key.as_str(), body);
                            }
                            1 => {
                                if let Ok(Some(v)) = client.get_note(key.as_str()) {
                                    acc += v.len();
                                }
                            }
                            _ => {
                                if let Ok(d) = client.delete_note(key.as_str()) {
                                    acc += usize::from(d);
                                }
                            }
                        }
                    }
                }
                black_box(acc);
            }
        }
        12 => {
            let keys = black_box(&st.vault_keys[..n]);
            let body = black_box(st.vault_body.as_str());
            let client = black_box(&st.direct_vault);
            for _ in 0..iters {
                encode_mixed_vault(
                    &mut st.reusable_vault,
                    keys,
                    body,
                    n,
                    &mut st.get_tokens,
                    &mut st.del_tokens,
                );
                let owned = client.submit_batch(&st.reusable_vault).unwrap();
                let mut acc = 0usize;
                for &tok in &st.get_tokens {
                    if let Ok(Some(v)) = owned.read(tok) {
                        acc += v.len();
                    }
                }
                for &tok in &st.del_tokens {
                    if let Ok(d) = owned.read(tok) {
                        acc += usize::from(d);
                    }
                }
                black_box(acc);
            }
        }
        13 => {
            let keys = black_box(&st.vault_keys[..n]);
            let body = black_box(st.vault_body.as_str());
            let client = black_box(&st.direct_vault);
            for _ in 0..iters {
                encode_mixed_vault(
                    &mut st.reusable_vault,
                    keys,
                    body,
                    n,
                    &mut st.get_tokens,
                    &mut st.del_tokens,
                );
                let get_toks = &st.get_tokens;
                let del_toks = &st.del_tokens;
                let acc = client
                    .submit_batch_with(&st.reusable_vault, |tbl| {
                        let mut sum = 0usize;
                        for &tok in get_toks {
                            if let Some(v) = tbl.read(tok)? {
                                sum += v.len();
                            }
                        }
                        for &tok in del_toks {
                            sum += usize::from(tbl.read(tok)?);
                        }
                        Ok(sum)
                    })
                    .unwrap();
                black_box(acc);
            }
        }
        14 => {
            let keys = black_box(&st.vault_keys[..n]);
            let body = black_box(st.vault_body.as_str());
            let client = black_box(&st.wire_vault);
            for _ in 0..iters {
                let mut acc = 0usize;
                if n == 1 {
                    if let Ok(Some(v)) = client.get_note(keys[0].as_str()) {
                        acc += v.len();
                    }
                } else {
                    for (i, key) in keys.iter().enumerate() {
                        match i % 3 {
                            0 => {
                                let _ = client.put_note(key.as_str(), body);
                            }
                            1 => {
                                if let Ok(Some(v)) = client.get_note(key.as_str()) {
                                    acc += v.len();
                                }
                            }
                            _ => {
                                if let Ok(d) = client.delete_note(key.as_str()) {
                                    acc += usize::from(d);
                                }
                            }
                        }
                    }
                }
                black_box(acc);
            }
        }
        15 => {
            let keys = black_box(&st.vault_keys[..n]);
            let body = black_box(st.vault_body.as_str());
            let client = black_box(&st.wire_vault);
            for _ in 0..iters {
                encode_mixed_vault(
                    &mut st.reusable_vault,
                    keys,
                    body,
                    n,
                    &mut st.get_tokens,
                    &mut st.del_tokens,
                );
                let get_toks = &st.get_tokens;
                let del_toks = &st.del_tokens;
                let acc = client
                    .submit_batch_with(&st.reusable_vault, |tbl| {
                        let mut sum = 0usize;
                        for &tok in get_toks {
                            if let Some(v) = tbl.read(tok)? {
                                sum += v.len();
                            }
                        }
                        for &tok in del_toks {
                            sum += usize::from(tbl.read(tok)?);
                        }
                        Ok(sum)
                    })
                    .unwrap();
                black_box(acc);
            }
        }
        _ => {}
    }
    start.elapsed().as_nanos() as u64
}
"#;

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

    struct LoadedBatchBench {
        lib: *mut c_void,
        state: *mut c_void,
        destroy: unsafe extern "C" fn(*mut c_void),
        run_fn: unsafe extern "C" fn(*mut c_void, u32, u32, u64) -> u64,
        temp_dir: PathBuf,
    }

    impl LoadedBatchBench {
        fn build_and_load() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "nv_direct_batch_bench_{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("batch bench temp dir");

            let spec = parse_hybrid_rust_spec(BATCH_SERVICES_SPEC).expect("parse batch_services");
            let out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate Rust");
            out.write_to_dir(&dir).expect("write generated Rust");

            let (nv_abi_rlib, dep_dirs) = locate_nv_abi_for_bench();
            let gen_rs = dir.join(&out.files[0].relative_path);
            let gen_rlib = dir.join("libbatch_services.rlib");
            run_rustc(
                &dir,
                &nv_abi_rlib,
                &dep_dirs,
                &["--crate-type=lib", "--crate-name=batch_services", "-C", "opt-level=3"],
                &[],
                &gen_rs,
                &gen_rlib,
            );

            let harness_rs = dir.join("bench_batch_cdylib.rs");
            std::fs::write(&harness_rs, GENERATED_BATCH_CDYLIB_SRC).expect("write batch cdylib");
            let cdylib = dir.join(format!(
                "{}nv_direct_batch_bench.{}",
                std::env::consts::DLL_PREFIX,
                std::env::consts::DLL_EXTENSION
            ));
            run_rustc(
                &dir,
                &nv_abi_rlib,
                &dep_dirs,
                &["--crate-type=cdylib", "-C", "opt-level=3", "-C", "lto=thin"],
                &[("batch_services", gen_rlib.as_path())],
                &harness_rs,
                &cdylib,
            );

            let c_path = CString::new(cdylib.to_str().expect("utf8 path")).expect("cstr path");
            #[cfg(unix)]
            // SAFETY: `c_path` points to the compiled cdylib; `RTLD_NOW = 2`.
            let lib = unsafe { dlopen(c_path.as_ptr(), 2) };
            #[cfg(windows)]
            // SAFETY: `c_path` points to the compiled DLL.
            let lib = unsafe { LoadLibraryA(c_path.as_ptr()) };
            assert!(!lib.is_null(), "failed to load compiled batch bench library");

            let load_sym = |name: &str| -> *mut c_void {
                let cname = CString::new(name).expect("cstr sym");
                #[cfg(unix)]
                // SAFETY: `lib` is live and `cname` is NUL-terminated.
                let ptr = unsafe { dlsym(lib, cname.as_ptr()) };
                #[cfg(windows)]
                // SAFETY: `lib` is live and `cname` is NUL-terminated.
                let ptr = unsafe { GetProcAddress(lib, cname.as_ptr()) };
                assert!(!ptr.is_null(), "missing symbol {name}");
                ptr
            };

            // SAFETY: Exported symbol signatures match `GENERATED_BATCH_CDYLIB_SRC`.
            let create: extern "C" fn() -> *mut c_void =
                unsafe { core::mem::transmute(load_sym("nv_batch_bench_create")) };
            // SAFETY: Matches `nv_batch_bench_destroy`.
            let destroy: unsafe extern "C" fn(*mut c_void) =
                unsafe { core::mem::transmute(load_sym("nv_batch_bench_destroy")) };
            // SAFETY: Matches `nv_batch_bench_run`.
            let run_fn: unsafe extern "C" fn(*mut c_void, u32, u32, u64) -> u64 =
                unsafe { core::mem::transmute(load_sym("nv_batch_bench_run")) };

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

        fn run(&self, op: u32, n: u32, iters: u64) -> Duration {
            // SAFETY: `self.state` is live until `Drop`.
            let nanos = unsafe { (self.run_fn)(self.state, op, n, iters) };
            Duration::from_nanos(nanos)
        }
    }

    impl Drop for LoadedBatchBench {
        fn drop(&mut self) {
            // SAFETY: Destroy state before unloading library.
            unsafe { (self.destroy)(self.state) };
            #[cfg(unix)]
            // SAFETY: No references into `self.lib` remain.
            unsafe {
                dlclose(self.lib);
            }
            #[cfg(windows)]
            // SAFETY: No references into `self.lib` remain.
            unsafe {
                FreeLibrary(self.lib);
            }
            let _ = std::fs::remove_dir_all(&self.temp_dir);
        }
    }

    fn locate_nv_abi_for_bench() -> (PathBuf, Vec<PathBuf>) {
        black_box(nativeview_abi::NV_DIRECT_BATCH_VERSION);
        let exe = std::env::current_exe().expect("current_exe");
        let exe_dir = exe.parent().expect("exe parent");
        let needle = b"run_direct_batch_ffi";
        let scan = |dir: &Path| -> Vec<(SystemTime, PathBuf)> {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("libnativeview_abi-") && n.ends_with(".rlib"))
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
        if let Some((_, best)) = scan(exe_dir).into_iter().max_by_key(|(t, _)| *t) {
            return (best, vec![exe_dir.to_path_buf()]);
        }
        let build_root = exe
            .ancestors()
            .find(|p| p.file_name().and_then(|n| n.to_str()) == Some("build"))
            .expect("build ancestor");
        let mut candidates = Vec::new();
        let mut dep_dirs = Vec::new();
        for pkg in std::fs::read_dir(build_root).into_iter().flatten().flatten() {
            let is_abi = pkg.file_name() == "nativeview-abi";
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
            .expect("Phase 5 batch-enabled libnativeview_abi-*.rlib");
        (best, dep_dirs)
    }

    fn run_rustc(
        work_dir: &Path,
        nv_abi_rlib: &Path,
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
            .arg(format!("nativeview_abi={}", nv_abi_rlib.display()));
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
            .expect("run rustc for batch bench");
        assert!(
            status.status.success(),
            "batch bench rustc failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&status.stdout),
            String::from_utf8_lossy(&status.stderr)
        );
    }

    fn bench_direct_batch(c: &mut Criterion) {
        let loaded = LoadedBatchBench::build_and_load();

        {
            let mut g = c.benchmark_group("batch_void_burst");
            for &n in &[1u32, 16, 64, 256] {
                g.throughput(Throughput::Elements(u64::from(n)));
                for &(name, op) in &[
                    ("direct_loop", 1u32),
                    ("batch_stack_256", 2),
                    ("batch_reusable", 4),
                    ("wire_loop", 5),
                    ("wire_batch", 6),
                    ("mutex_direct_loop", 7),
                    ("mutex_batch_reusable", 8),
                ] {
                    g.bench_with_input(BenchmarkId::new(name, n), &n, |b, &n| {
                        b.iter_custom(|iters| loaded.run(op, n, iters));
                    });
                }
                if n == 1 || n == 64 {
                    g.bench_with_input(BenchmarkId::new("batch_stack_512", n), &n, |b, &n| {
                        b.iter_custom(|iters| loaded.run(3, n, iters));
                    });
                }
            }
            g.finish();
        }

        {
            let mut g = c.benchmark_group("batch_mixed_replies_some64");
            for &n in &[1u32, 16, 64, 256] {
                g.throughput(Throughput::Elements(u64::from(n)));
                for &(name, op) in &[
                    ("direct_loop", 11u32),
                    ("batch_submit_owned", 12),
                    ("batch_submit_with_borrowed", 13),
                    ("wire_loop", 14),
                    ("wire_batch_with", 15),
                ] {
                    g.bench_with_input(BenchmarkId::new(name, n), &n, |b, &n| {
                        b.iter_custom(|iters| loaded.run(op, n, iters));
                    });
                }
            }
            g.finish();
        }
    }

    criterion_group!(benches, bench_direct_batch);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
