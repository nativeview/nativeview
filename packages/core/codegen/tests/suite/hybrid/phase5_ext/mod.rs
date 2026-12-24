//! Real-runtime 5-language + Rust verification suite for Phase 5 Wave 0b:
//! - EXT-2: generated `dispatch_*_wire_async` + cancellation for `impl = "rust"`
//! - EXT-3: push `#[event]` / `#[event(retained)]` from `impl = "rust"`
//! - EXT-4: `#[nv_hybrid_handle(close = "...")]` RAII, use-after-close, double-close, wire `0` rejection
//! - EXT-5: recursive `#[nv_hybrid_tagged_enum]` (`Box<Self>` + `Vec<Self>`) + malformed-wire rejection
//! - Zero-cost boundaries: `CountingAlloc` 0-alloc guards on steady-state handle/enum/event/wire paths.

mod cpp_runtime;
mod dart_runtime;
mod kotlin_runtime;
mod rust_runtime;
mod swift_runtime;
mod ts_runtime;

use std::path::PathBuf;

pub(super) const PHASE5_EXT_SPEC: &str = include_str!("../../../fixtures/phase5_ext.rs");

pub(super) fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nv_phase5_ext_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

/// Native Rust provider compiled as a real `staticlib` / `cdylib` for C++, Swift, Kotlin, and Dart
/// tests. Exposes both Direct C-ABI (`export_phase5_ext_direct!`) AND generated wire sync/async
/// dispatch (`dispatch_phase5_ext_wire` / `dispatch_phase5_ext_wire_async`) plus `set_rust_module_event_sink`.
pub(super) const NATIVE_RUST_PROVIDER_SRC: &str = r#"
use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::{
    NvAsyncBytesDone, NvDirectEventSink, NvDirectEventSinkFn, NvModStatus,
    set_rust_module_event_sink,
};
use phase5_ext::{
    AstNode, DocHandle, Phase5ExtHybrid, push_phase5_ext_on_doc_updated,
    push_phase5_ext_on_last_status,
    wire::{dispatch_phase5_ext_wire, dispatch_phase5_ext_wire_async},
};

struct DocEntry {
    title: String,
    root: AstNode,
    revision: u32,
}

#[derive(Default)]
struct Phase5State {
    next_id: u64,
    docs: HashMap<u64, DocEntry>,
    /// Calls that wait for their cancellation, by request.
    pending: HashMap<u64, Box<dyn FnOnce(Result<String, NvModStatus>) + Send>>,
}

pub struct Phase5Service {
    state: Arc<Mutex<Phase5State>>,
}

impl Default for Phase5Service {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(Phase5State {
                next_id: 1,
                docs: HashMap::new(),
                pending: HashMap::new(),
            })),
        }
    }
}

static LAST_CANCELLED_REQ: AtomicU64 = AtomicU64::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn nv_test_phase5_last_cancelled() -> u64 {
    LAST_CANCELLED_REQ.load(Ordering::SeqCst)
}

#[unsafe(no_mangle)]
pub extern "C" fn nv_test_phase5_set_event_sink(sink: Option<NvDirectEventSinkFn>, ctx: *mut c_void) {
    set_rust_module_event_sink(NvDirectEventSink {
        sink_ctx: ctx,
        emit_fn: sink,
    });
}

fn summarize_ast(node: &AstNode) -> String {
    match node {
        AstNode::Empty => "empty".to_owned(),
        AstNode::Text(s) => format!("text({s})"),
        AstNode::Span(a, b) => format!("span({a},{b})"),
        AstNode::Paragraph { id, children } => {
            let inner: Vec<String> = children.iter().map(summarize_ast).collect();
            format!("p#{id}[{}]", inner.join(","))
        }
        AstNode::Link { href, body } => format!("link({href}=>{})", summarize_ast(body)),
    }
}

impl Phase5ExtHybrid for Phase5Service {
    fn open_doc(&mut self, title: &str, root: AstNode) -> Result<DocHandle, NvModStatus> {
        if title.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let mut st = self.state.lock().unwrap();
        let id = st.next_id;
        st.next_id += 1;
        st.docs.insert(
            id,
            DocEntry {
                title: title.to_owned(),
                root,
                revision: 1,
            },
        );
        Ok(DocHandle(id))
    }

    fn read_doc(&mut self, doc: DocHandle) -> Result<AstNode, NvModStatus> {
        let st = self.state.lock().unwrap();
        st.docs
            .get(&doc.raw())
            .map(|e| e.root.clone())
            .ok_or(NvModStatus::NullHandle)
    }

    fn update_doc(&mut self, doc: DocHandle, root: AstNode) -> Result<u32, NvModStatus> {
        let rev = {
            let mut st = self.state.lock().unwrap();
            let Some(entry) = st.docs.get_mut(&doc.raw()) else {
                return Err(NvModStatus::NullHandle);
            };
            entry.root = root.clone();
            entry.revision += 1;
            entry.revision
        };
        let _ = push_phase5_ext_on_doc_updated(doc.raw(), rev, root);
        let _ = push_phase5_ext_on_last_status(&format!("doc:{}:rev:{rev}", doc.raw()));
        Ok(rev)
    }

    fn summarize_async(
        &mut self,
        request_id: u64,
        doc: DocHandle,
        delay_ms: u32,
        done: impl FnOnce(Result<String, NvModStatus>) + Send + 'static,
    ) {
        if delay_ms == 9999 {
            // Stays pending until the caller cancels it.
            self.state.lock().unwrap().pending.insert(request_id, Box::new(done));
            return;
        }
        let state = Arc::clone(&self.state);
        std::thread::spawn(move || {
            if delay_ms > 0 && delay_ms <= 50 {
                std::thread::sleep(std::time::Duration::from_millis(u64::from(delay_ms)));
            }
            let res = {
                let st = state.lock().unwrap();
                match st.docs.get(&doc.raw()) {
                    Some(e) => Ok(format!("{}:r{}:{}", e.title, e.revision, summarize_ast(&e.root))),
                    None => Err(NvModStatus::NullHandle),
                }
            };
            done(res);
        });
    }

    fn summarize_async_cancel(&mut self, request_id: u64) {
        LAST_CANCELLED_REQ.store(request_id, Ordering::SeqCst);
        // A cancelled call completes too: its callback owns the caller's context.
        let done = self.state.lock().unwrap().pending.remove(&request_id);
        if let Some(done) = done {
            done(Err(NvModStatus::Cancelled));
        }
    }

    fn close_doc(&mut self, doc: DocHandle) -> Result<(), NvModStatus> {
        let mut st = self.state.lock().unwrap();
        if st.docs.remove(&doc.raw()).is_some() {
            Ok(())
        } else {
            Err(NvModStatus::NullHandle)
        }
    }

    fn live_handle_count(&mut self) -> u32 {
        self.state.lock().unwrap().docs.len() as u32
    }
}

phase5_ext::export_phase5_ext_direct!(Phase5Service);

fn wire_service() -> &'static Mutex<Phase5Service> {
    static SVC: OnceLock<Mutex<Phase5Service>> = OnceLock::new();
    SVC.get_or_init(|| Mutex::new(Phase5Service::default()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_test_phase5_wire_sync(
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    let req = if req_len == 0 {
        &[][..]
    } else {
        unsafe { core::slice::from_raw_parts(req_ptr, req_len) }
    };
    let mut svc = wire_service().lock().unwrap();
    let mut called = false;
    match dispatch_phase5_ext_wire(&mut *svc, method_id, req, |reply| {
        called = true;
        unsafe { on_done(done_ctx, 0, NvModStatus::Ok.as_i32(), reply.as_ptr(), reply.len()) };
    }) {
        Ok(()) => {
            if !called {
                unsafe { on_done(done_ctx, 0, NvModStatus::Ok.as_i32(), core::ptr::null(), 0) };
            }
            0
        }
        Err(err) => {
            let st = match err {
                nativeview_abi::codec::TransportError::Status(c) => c,
                nativeview_abi::codec::TransportError::Codec(_) => NvModStatus::Codec.as_i32(),
                nativeview_abi::codec::TransportError::Unsupported => NvModStatus::Unsupported.as_i32(),
                nativeview_abi::codec::TransportError::Cancelled => NvModStatus::Cancelled.as_i32(),
                _ => NvModStatus::IoError.as_i32(),
            };
            unsafe { on_done(done_ctx, 0, st, core::ptr::null(), 0) };
            st
        }
    }
}

struct SendPtr(*mut c_void);
unsafe impl Send for SendPtr {}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_test_phase5_wire_async(
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    let req = if req_len == 0 {
        &[][..]
    } else {
        unsafe { core::slice::from_raw_parts(req_ptr, req_len) }
    };
    let mut svc = wire_service().lock().unwrap();
    let ctx_wrap = SendPtr(done_ctx);
    let done_box: nativeview_abi::codec::TransportDoneFn = Box::new(move |res| {
        let ctx_wrap = ctx_wrap;
        match res {
            Ok(bytes) => unsafe {
                on_done(ctx_wrap.0, request_id, NvModStatus::Ok.as_i32(), bytes.as_ptr(), bytes.len());
            },
            Err(err) => {
                let st = match err {
                    nativeview_abi::codec::TransportError::Status(c) => c,
                    nativeview_abi::codec::TransportError::Codec(_) => NvModStatus::Codec.as_i32(),
                    nativeview_abi::codec::TransportError::Unsupported => NvModStatus::Unsupported.as_i32(),
                    nativeview_abi::codec::TransportError::Cancelled => NvModStatus::Cancelled.as_i32(),
                    _ => NvModStatus::IoError.as_i32(),
                };
                unsafe { on_done(ctx_wrap.0, request_id, st, core::ptr::null(), 0) };
            }
        }
    });
    dispatch_phase5_ext_wire_async(&mut *svc, request_id, method_id, req, done_box);
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_test_phase5_wire_async_owned(
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    let req = if req_len == 0 {
        &[][..]
    } else {
        unsafe { core::slice::from_raw_parts(req_ptr, req_len) }
    };
    let mut svc = wire_service().lock().unwrap();
    let ctx_wrap = SendPtr(done_ctx);
    let done_box: nativeview_abi::codec::TransportDoneFn = Box::new(move |res| {
        let ctx_wrap = ctx_wrap;
        match res {
            Ok(bytes) => {
                let owned = bytes.to_vec().into_boxed_slice();
                let len = owned.len();
                let ptr = if len == 0 {
                    core::ptr::null()
                } else {
                    Box::into_raw(owned) as *const u8
                };
                unsafe {
                    on_done(ctx_wrap.0, request_id, NvModStatus::Ok.as_i32(), ptr, len);
                }
            }
            Err(err) => {
                let st = match err {
                    nativeview_abi::codec::TransportError::Status(c) => c,
                    nativeview_abi::codec::TransportError::Codec(_) => NvModStatus::Codec.as_i32(),
                    nativeview_abi::codec::TransportError::Unsupported => NvModStatus::Unsupported.as_i32(),
                    nativeview_abi::codec::TransportError::Cancelled => NvModStatus::Cancelled.as_i32(),
                    _ => NvModStatus::IoError.as_i32(),
                };
                unsafe { on_done(ctx_wrap.0, request_id, st, core::ptr::null(), 0) };
            }
        }
    });
    dispatch_phase5_ext_wire_async(&mut *svc, request_id, method_id, req, done_box);
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_test_phase5_free_buf(ptr: *mut u8, len: usize) {
    if !ptr.is_null() && len > 0 {
        let slice = core::ptr::slice_from_raw_parts_mut(ptr, len);
        unsafe { drop(Box::from_raw(slice)) };
    }
}
"#;
