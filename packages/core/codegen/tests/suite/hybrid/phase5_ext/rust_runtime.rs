//! Rust real-runtime + `CountingAlloc` zero-allocation verification for EXT-2, EXT-3, EXT-4, EXT-5.

use std::process::Command;

use crate::common::rustc::Rustc;

use super::{PHASE5_EXT_SPEC, temp_test_dir};

const RUST_DRIVER_SRC: &str = r#"
use core::ffi::c_void;
use std::collections::HashMap;
use std::hint::black_box;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::codec::{
    ByteReader, ByteWriter, CodecError, NvDecode, NvEncode, SliceWriter, TransportError,
};
use nativeview_abi::{
    HostServiceId, NV_DIRECT_EVENT_FLAG_RETAINED, NvDirectEventSink, NvModStatus, SurfaceToken,
    set_rust_module_event_sink,
};
use nativeview_test_support::count_allocs;
use phase5_ext::{
    AstNode, DocHandle, NV_MOD_PHASE5_EXT_EVENT_ON_DOC_UPDATED,
    NV_MOD_PHASE5_EXT_EVENT_ON_LAST_STATUS, NV_MOD_PHASE5_EXT_METHOD_CLOSE_DOC,
    NV_MOD_PHASE5_EXT_METHOD_LIVE_HANDLE_COUNT, NV_MOD_PHASE5_EXT_METHOD_OPEN_DOC,
    NV_MOD_PHASE5_EXT_METHOD_READ_DOC, NV_MOD_PHASE5_EXT_METHOD_SUMMARIZE_ASYNC,
    NV_MOD_PHASE5_EXT_METHOD_UPDATE_DOC, NV_MOD_PHASE5_EXT_SERVICE_ID, Phase5ExtHybrid,
    decode_phase5_ext_on_doc_updated, decode_phase5_ext_on_last_status,
    push_phase5_ext_on_doc_updated, push_phase5_ext_on_last_status,
    wire::{dispatch_phase5_ext_wire, dispatch_phase5_ext_wire_async},
};

nativeview_test_support::install_counting_allocator!();

struct DocEntry {
    title: String,
    root: AstNode,
    revision: u32,
}

#[derive(Default)]
struct State {
    next_id: u64,
    docs: HashMap<u64, DocEntry>,
}

struct TestService {
    state: Arc<Mutex<State>>,
    last_cancelled: Arc<AtomicU64>,
}

impl TestService {
    fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                next_id: 1,
                docs: HashMap::new(),
            })),
            last_cancelled: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl Phase5ExtHybrid for TestService {
    fn open_doc(&mut self, title: &str, root: AstNode) -> Result<DocHandle, NvModStatus> {
        let mut st = self.state.lock().unwrap();
        let id = st.next_id;
        st.next_id += 1;
        st.docs.insert(id, DocEntry { title: title.to_owned(), root, revision: 1 });
        Ok(DocHandle(id))
    }

    fn read_doc(&mut self, doc: DocHandle) -> Result<AstNode, NvModStatus> {
        let st = self.state.lock().unwrap();
        st.docs.get(&doc.raw()).map(|e| e.root.clone()).ok_or(NvModStatus::NullHandle)
    }

    fn update_doc(&mut self, doc: DocHandle, root: AstNode) -> Result<u32, NvModStatus> {
        let rev = {
            let mut st = self.state.lock().unwrap();
            let Some(e) = st.docs.get_mut(&doc.raw()) else {
                return Err(NvModStatus::NullHandle);
            };
            e.root = root.clone();
            e.revision += 1;
            e.revision
        };
        let _ = push_phase5_ext_on_doc_updated(doc.raw(), rev, root);
        let _ = push_phase5_ext_on_last_status(&format!("rev:{rev}"));
        Ok(rev)
    }

    fn summarize_async(
        &mut self,
        _request_id: u64,
        doc: DocHandle,
        delay_ms: u32,
        done: impl FnOnce(Result<String, NvModStatus>) + Send + 'static,
    ) {
        if delay_ms == 9999 {
            std::mem::forget(done);
            return;
        }
        let st = self.state.lock().unwrap();
        match st.docs.get(&doc.raw()) {
            Some(e) => done(Ok(format!("{}:r{}", e.title, e.revision))),
            None => done(Err(NvModStatus::NullHandle)),
        }
    }

    fn summarize_async_cancel(&mut self, request_id: u64) {
        self.last_cancelled.store(request_id, Ordering::SeqCst);
    }

    fn close_doc(&mut self, doc: DocHandle) -> Result<(), NvModStatus> {
        if self.state.lock().unwrap().docs.remove(&doc.raw()).is_some() {
            Ok(())
        } else {
            Err(NvModStatus::NullHandle)
        }
    }

    fn live_handle_count(&mut self) -> u32 {
        self.state.lock().unwrap().docs.len() as u32
    }
}

struct CapturedEvents {
    updated: Vec<(u64, u32, AstNode)>,
    statuses: Vec<(u32, String)>,
}

unsafe extern "C" fn capture_event_sink(
    ctx: *mut c_void,
    _surface: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    assert_eq!(service_id.0, NV_MOD_PHASE5_EXT_SERVICE_ID.raw());
    let bytes = if len == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(ptr, len) } };
    let cap = unsafe { &*(ctx as *const Mutex<CapturedEvents>) };
    let mut guard = cap.lock().unwrap();
    if event_id == NV_MOD_PHASE5_EXT_EVENT_ON_DOC_UPDATED {
        let ev = decode_phase5_ext_on_doc_updated(bytes).expect("decode on_doc_updated");
        guard.updated.push((ev.doc_id, ev.revision, ev.node));
    } else if event_id == NV_MOD_PHASE5_EXT_EVENT_ON_LAST_STATUS {
        let ev = decode_phase5_ext_on_last_status(bytes).expect("decode on_last_status");
        guard.statuses.push((flags, ev.status));
    }
    0
}

static ZERO_ALLOC_EVENTS: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn zero_alloc_event_sink(
    _ctx: *mut c_void,
    _surface: SurfaceToken,
    _service_id: HostServiceId,
    _event_id: u32,
    _flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    black_box((ptr, len));
    ZERO_ALLOC_EVENTS.fetch_add(1, Ordering::Relaxed);
    0
}

fn main() {
    let mut svc = TestService::new();
    let captured = Mutex::new(CapturedEvents {
        updated: Vec::new(),
        statuses: Vec::new(),
    });
    set_rust_module_event_sink(NvDirectEventSink {
        sink_ctx: (&captured as *const Mutex<CapturedEvents>) as *mut c_void,
        emit_fn: Some(capture_event_sink),
    });

    // 1. EXT-5: Nested + recursive tagged union wire round-trip (all 5 variant kinds).
    let complex_ast = AstNode::Paragraph {
        id: 7,
        children: vec![
            AstNode::Empty,
            AstNode::Text("hello 🌍".to_owned()),
            AstNode::Span(10, 42),
            AstNode::Link {
                href: "https://nativeview.org".to_owned(),
                body: Box::new(AstNode::Link {
                    href: "inner".to_owned(),
                    body: Box::new(AstNode::Text("deep".to_owned())),
                }),
            },
        ],
    };

    // Open via generated wire dispatch.
    let mut req = ByteWriter::new();
    "doc-1".encode(&mut req).unwrap();
    complex_ast.encode(&mut req).unwrap();
    let mut reply_buf = Vec::new();
    dispatch_phase5_ext_wire(&mut svc, NV_MOD_PHASE5_EXT_METHOD_OPEN_DOC, req.as_slice(), |r| {
        reply_buf.extend_from_slice(r);
    })
    .expect("open_doc wire");
    let handle = DocHandle::decode_exact(&reply_buf).expect("decode DocHandle");
    assert_eq!(handle.raw(), 1);

    // Read back and verify exact AST equality.
    reply_buf.clear();
    dispatch_phase5_ext_wire(
        &mut svc,
        NV_MOD_PHASE5_EXT_METHOD_READ_DOC,
        &handle.raw().to_le_bytes(),
        |r| reply_buf.extend_from_slice(r),
    )
    .expect("read_doc wire");
    let decoded_ast = AstNode::decode_exact(&reply_buf).expect("decode AstNode");
    assert_eq!(decoded_ast, complex_ast);

    // 2. EXT-3: update_doc pushes on_doc_updated + retained on_last_status through rust_module_event_sink.
    let mut upd_req = ByteWriter::new();
    handle.encode(&mut upd_req).unwrap();
    AstNode::Span(1, 99).encode(&mut upd_req).unwrap();
    reply_buf.clear();
    dispatch_phase5_ext_wire(&mut svc, NV_MOD_PHASE5_EXT_METHOD_UPDATE_DOC, upd_req.as_slice(), |r| {
        reply_buf.extend_from_slice(r);
    })
    .expect("update_doc wire");
    assert_eq!(u32::decode_exact(&reply_buf).unwrap(), 2);
    {
        let cap = captured.lock().unwrap();
        assert_eq!(cap.updated.len(), 1);
        assert_eq!(cap.updated[0], (1, 2, AstNode::Span(1, 99)));
        assert_eq!(cap.statuses.len(), 1);
        assert_eq!(cap.statuses[0], (NV_DIRECT_EVENT_FLAG_RETAINED, "rev:2".to_owned()));
    }

    // 3. EXT-2: generated dispatch_phase5_ext_wire_async (normal call + cancel sentinel + malformed request).
    let mut async_req = ByteWriter::new();
    handle.encode(&mut async_req).unwrap();
    0u32.encode(&mut async_req).unwrap();
    let got_async: Arc<Mutex<Option<Result<Vec<u8>, TransportError>>>> = Arc::new(Mutex::new(None));
    let got_async_cb = Arc::clone(&got_async);
    dispatch_phase5_ext_wire_async(
        &mut svc,
        77,
        NV_MOD_PHASE5_EXT_METHOD_SUMMARIZE_ASYNC,
        async_req.as_slice(),
        Box::new(move |res| {
            *got_async_cb.lock().unwrap() = Some(res.map(|s| s.to_vec()));
        }),
    );
    let summary_bytes = got_async.lock().unwrap().take().unwrap().expect("async ok");
    assert_eq!(core::str::from_utf8(&summary_bytes).unwrap(), "doc-1:r2");

    // Cancel via method_id == 0 cancel sentinel with request_id in 8-byte LE payload.
    dispatch_phase5_ext_wire_async(
        &mut svc,
        0,
        0,
        &888u64.to_le_bytes(),
        Box::new(|_| {}),
    );
    assert_eq!(svc.last_cancelled.load(Ordering::SeqCst), 888);

    // 4. EXT-4: close_doc, use-after-close, double-close, and wire zero-handle rejection.
    dispatch_phase5_ext_wire(
        &mut svc,
        NV_MOD_PHASE5_EXT_METHOD_CLOSE_DOC,
        &handle.raw().to_le_bytes(),
        |_| {},
    )
    .expect("first close ok");
    let use_after = dispatch_phase5_ext_wire(
        &mut svc,
        NV_MOD_PHASE5_EXT_METHOD_READ_DOC,
        &handle.raw().to_le_bytes(),
        |_| {},
    );
    assert_eq!(use_after, Err(TransportError::Status(NvModStatus::NullHandle.as_i32())));
    let double_close = dispatch_phase5_ext_wire(
        &mut svc,
        NV_MOD_PHASE5_EXT_METHOD_CLOSE_DOC,
        &handle.raw().to_le_bytes(),
        |_| {},
    );
    assert_eq!(double_close, Err(TransportError::Status(NvModStatus::NullHandle.as_i32())));

    // 5. Malformed wire rejection (unknown tag, truncated variant, trailing bytes, depth > 64, zero handle).
    assert!(matches!(AstNode::decode_exact(&[0xFF]), Err(CodecError::BadEnum { .. })));
    assert!(matches!(AstNode::decode_exact(&[1]), Err(CodecError::Truncated { .. })));
    assert!(matches!(AstNode::decode_exact(&[0, 0xAA]), Err(CodecError::TrailingBytes(1))));
    assert!(matches!(DocHandle::decode_exact(&0u64.to_le_bytes()), Err(CodecError::BadEnum { .. })));
    assert!(matches!(DocHandle::NULL.encode_to_vec(), Err(CodecError::BadEnum { .. })));
    // Wire call with zero handle ID rejected as Codec error before reaching service.
    let zero_call = dispatch_phase5_ext_wire(
        &mut svc,
        NV_MOD_PHASE5_EXT_METHOD_READ_DOC,
        &0u64.to_le_bytes(),
        |_| {},
    );
    assert!(matches!(zero_call, Err(TransportError::Codec(_))));

    // Depth > 64 recursive Link payload must fail with DepthExceeded (not stack overflow).
    let mut deep_bytes = ByteWriter::new();
    for _ in 0..80 {
        deep_bytes.write_u8(4); // Link tag
        deep_bytes.write_str("x").unwrap();
    }
    deep_bytes.write_u8(0); // Empty leaf
    assert!(matches!(
        AstNode::decode_exact(deep_bytes.as_slice()),
        Err(CodecError::DepthExceeded { .. })
    ));

    // 6. Zero-cost boundaries: CountingAlloc 0-alloc guards on steady-state handle, enum, event, and wire paths.
    // Positive control: prove CountingAlloc observes a real heap allocation.
    let (_, probe_allocs) = count_allocs(|| black_box(vec![1u8; 64]));
    assert!(probe_allocs > 0, "CountingAlloc positive control failed");

    // 6a. DocHandle encode + decode into stack slice: 0 heap allocs.
    let (_, handle_allocs) = count_allocs(|| {
        let mut buf = [0u8; 8];
        let mut sw = SliceWriter::new(&mut buf);
        DocHandle(42).encode(&mut sw).unwrap();
        let mut r = ByteReader::new(&buf);
        let h = DocHandle::decode(&mut r).unwrap();
        r.finish().unwrap();
        black_box(h)
    });
    assert_eq!(handle_allocs, 0, "DocHandle encode/decode allocated {handle_allocs}");

    // 6b. Non-heap tagged-enum variants (Empty, Span) encode + decode into stack slice: 0 heap allocs.
    let (_, enum_allocs) = count_allocs(|| {
        let mut buf = [0u8; 16];
        let mut sw = SliceWriter::new(&mut buf);
        AstNode::Span(11, 22).encode(&mut sw).unwrap();
        let mut r = ByteReader::new(sw.written());
        let dec = AstNode::decode(&mut r).unwrap();
        r.finish().unwrap();
        black_box(dec)
    });
    assert_eq!(enum_allocs, 0, "AstNode::Span encode/decode allocated {enum_allocs}");

    // 6c. Steady-state EXT-3 push event with stack-encoded payload: 0 heap allocs.
    set_rust_module_event_sink(NvDirectEventSink {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: Some(zero_alloc_event_sink),
    });
    let (_, event_allocs) = count_allocs(|| {
        for i in 0..64u32 {
            let st = push_phase5_ext_on_doc_updated(1, i, AstNode::Span(7, 8));
            assert_eq!(st, NvModStatus::Ok);
        }
    });
    assert_eq!(ZERO_ALLOC_EVENTS.load(Ordering::Relaxed), 64);
    assert_eq!(event_allocs, 0, "push_phase5_ext_on_doc_updated allocated {event_allocs}");

    // 6d. Steady-state sync wire dispatch (`live_handle_count`): 0 heap allocs.
    let (_, wire_allocs) = count_allocs(|| {
        for _ in 0..64 {
            let mut got = 0u32;
            dispatch_phase5_ext_wire(&mut svc, NV_MOD_PHASE5_EXT_METHOD_LIVE_HANDLE_COUNT, &[], |r| {
                got = u32::decode_exact(r).unwrap();
            })
            .unwrap();
            black_box(got);
        }
    });
    assert_eq!(wire_allocs, 0, "dispatch_phase5_ext_wire allocated {wire_allocs}");

    set_rust_module_event_sink(NvDirectEventSink {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: None,
    });
    println!("PHASE5_EXT_RUST_OK");
}
"#;

#[test]
fn rust_ext2_ext3_ext4_ext5_and_zero_alloc_guards() {
    let dir = temp_test_dir("rust");
    let rustc = Rustc::locate();
    let rlib = rustc.build_hybrid_spec_lib(&dir, "phase5_ext", PHASE5_EXT_SPEC);
    let main_rs = dir.join("main.rs");
    std::fs::write(&main_rs, RUST_DRIVER_SRC).expect("write rust driver");
    let bin = dir.join("phase5_ext_rust_driver");
    rustc.build(
        &dir,
        &["-O", "--crate-type=bin"],
        &[
            ("phase5_ext", rlib.as_path()),
            (
                "nativeview_test_support",
                rustc.dependency_rlib("nativeview_test_support").as_path(),
            ),
        ],
        &main_rs,
        &bin,
    );
    let out = Command::new(&bin).output().expect("run rust driver");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("PHASE5_EXT_RUST_OK"),
        "Rust EXT-2..5 driver failed:\nstdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
