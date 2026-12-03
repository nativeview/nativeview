//! C ABI provider & batch entry-point coverage, error/panic containment, and `CountingAlloc`
//! 0-allocation verification for `NveWidgetBatch::render_entry_view` + populated
//! `WidgetActionRouter::lookup_spec`.

use std::ffi::CString;
use std::fs;
use std::sync::{Arc, OnceLock};

use minicbor::{Decode, Encode};
use nve_abi::{NveBufferSlice, NveRuntimeStatus, NveSceneView};
use nve_codec::{ByteReader, NveCodec, NveDecode, NveEncode};
use nve_rpc::{Action, DomainStatus, Procedure};
use nve_store::{ChangeSet, FlatResource, NodeId, NodeStore};
use nve_tables::tables::TextContent;
use nve_test_support::measure_allocs;
use nve_widgets::{
    nve_widget_batch_begin, nve_widget_batch_end, nve_widget_batch_render,
    nve_widget_batch_resource_payload, nve_widget_complete_http_action,
    nve_widget_configure_container, nve_widget_dispatch_action, nve_widget_free_buffer,
    nve_widget_get_timeline, nve_widget_list_config_options, widget_action, widget_rpc,
    HttpActionCompletion, HttpCompletionErrorKind, ImageAccentMode, NveWidgetBatch,
    RpcWidgetIntent, WidgetAction, WidgetActionBinding, WidgetActionCodec, WidgetActionPayload,
    WidgetActionRequest, WidgetActionResult, WidgetActionRow, WidgetActionRouter,
    WidgetBatchSession, WidgetConfigOption, WidgetDomain, WidgetEntryInput, WidgetError,
    WidgetFamily, WidgetOutboxStore, WidgetProducer, WidgetReloadPolicy, WidgetRuntime,
    WidgetStyleRow, WidgetTimelineEntry, WidgetTimelineMeta,
};

use super::init_tables;

#[derive(Debug, Clone, PartialEq, Eq, Default, NveCodec)]
struct FfiDomain {
    clicks: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, NveCodec)]
enum FfiOp {
    Add(u64),
}

impl WidgetDomain for FfiDomain {
    type Op = FfiOp;

    fn apply(&mut self, op: &Self::Op) {
        let FfiOp::Add(n) = *op;
        self.clicks = self.clicks.saturating_add(n);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
struct PingArgs {
    #[n(0)]
    delta: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
struct PingErr;
impl DomainStatus for PingErr {}

struct PingProc;
impl Procedure for PingProc {
    const NAME: &'static str = "ffi.v1.Ping/Run";
    type Effect = Action;
    type Args = PingArgs;
    type Output = ();
    type Error = PingErr;
}

#[widget_action(name = "ffi.v1.bump", reload = "demo")]
fn ffi_bump(delta: u64) -> FfiOp {
    FfiOp::Add(delta)
}

#[widget_action(name = "ffi.v1.reset", reload = "demo")]
fn ffi_reset() -> FfiOp {
    FfiOp::Add(0)
}

#[widget_rpc(procedure = PingProc, reload = "demo")]
fn ffi_ping(delta: u64) -> RpcWidgetIntent<PingProc, FfiOp> {
    RpcWidgetIntent::new(PingArgs { delta }).optimistic(FfiOp::Add(delta))
}

struct DemoSession {
    store: NodeStore,
    changes: ChangeSet,
    text_node: NodeId,
    action_res_id: u32,
    rendered: bool,
}

impl DemoSession {
    fn new() -> Self {
        init_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let text_node = tx.create();
        tx.set_children(NodeId::ROOT, &[text_node]);
        tx.edit::<TextContent>(text_node).text("init");
        let payload = vec![0xDE, 0xAD, 0xBE, 0xEF, 0x42];
        assert!(WidgetActionRow::write(
            &mut tx,
            text_node,
            &WidgetActionRow {
                action_id: 0x1234,
                schema_hash: 0x5678,
                flags: 0,
                codec: WidgetActionCodec::NveCodec,
                route: String::new(),
                payload,
            }
        ));
        tx.commit_into(&mut changes);
        let action_res_id = store
            .try_row::<WidgetAction>(text_node)
            .expect("action row")
            .payload()
            .raw();
        Self {
            store,
            changes,
            text_node,
            action_res_id,
            rendered: false,
        }
    }
}

impl WidgetBatchSession for DemoSession {
    fn render_entry(&mut self, input: &WidgetEntryInput<'_>) -> Result<&NodeStore, WidgetError> {
        let mut tx = self.store.tx();
        let mode = if input.effective_epoch_s % 2 == 0 {
            ImageAccentMode::Accented
        } else {
            ImageAccentMode::FullColor
        };
        WidgetStyleRow::write(
            &mut tx,
            self.text_node,
            &WidgetStyleRow::new().image_accent_mode(mode),
        );
        tx.commit_into(&mut self.changes);
        self.rendered = true;
        Ok(&self.store)
    }

    fn current_store(&self) -> Option<&NodeStore> {
        self.rendered.then_some(&self.store)
    }
}

struct DemoProducer;

impl WidgetProducer for DemoProducer {
    fn get_timeline(
        &self,
        kind: &str,
        _family: WidgetFamily,
        _config: &[u8],
    ) -> Result<WidgetTimelineMeta, WidgetError> {
        assert_ne!(kind, "panic_me", "intentional FFI panic containment probe");
        if kind != "demo" {
            return Err(WidgetError::UnknownKind(kind.to_owned()));
        }
        Ok(WidgetTimelineMeta {
            entries: vec![WidgetTimelineEntry {
                effective_epoch_s: 1_700_000_000,
                relevance_score: 1.0,
                state_bytes: vec![1, 2, 3],
            }],
            reload_policy: WidgetReloadPolicy::AtEnd,
        })
    }

    fn begin_batch(
        &self,
        kind: &str,
        _family: WidgetFamily,
        _config: &[u8],
    ) -> Result<Box<dyn WidgetBatchSession>, WidgetError> {
        assert_ne!(kind, "panic_me", "intentional FFI panic containment probe");
        if kind != "demo" {
            return Err(WidgetError::UnknownKind(kind.to_owned()));
        }
        Ok(Box::new(DemoSession::new()))
    }

    fn list_config_options(
        &self,
        kind: &str,
        query: &str,
    ) -> Result<Vec<WidgetConfigOption>, WidgetError> {
        assert_ne!(kind, "panic_me", "intentional FFI panic containment probe");
        let all = vec![
            WidgetConfigOption {
                id: "inbox".into(),
                title: "Inbox".into(),
                subtitle: Some("Default list".into()),
            },
            WidgetConfigOption {
                id: "work".into(),
                title: "Work".into(),
                subtitle: None,
            },
        ];
        Ok(all
            .into_iter()
            .filter(|o| query.is_empty() || o.title.to_lowercase().contains(&query.to_lowercase()))
            .collect())
    }
}

fn ensure_runtime_installed() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let router = WidgetActionRouter::builder()
            .action::<FfiDomain>(ffi_bump::descriptor())
            .action::<FfiDomain>(ffi_reset::descriptor())
            .rpc(ffi_ping::descriptor())
            .build()
            .expect("build ffi router");
        let _ = WidgetRuntime::install(WidgetRuntime::new(
            Arc::new(DemoProducer),
            Arc::new(router),
        ));
    });
}

#[test]
fn c_abi_batch_resource_payload_timeline_options_and_thread_guard() {
    ensure_runtime_installed();
    let kind = CString::new("demo").unwrap();

    // 1. Timeline metadata round-trip + free_buffer.
    let mut meta_buf = NveBufferSlice::EMPTY;
    // SAFETY: valid C string and writable output slice.
    let rc = unsafe {
        nve_widget_get_timeline(
            kind.as_ptr(),
            WidgetFamily::SystemSmall as u8,
            core::ptr::null(),
            0,
            &mut meta_buf,
        )
    };
    assert_eq!(rc, NveRuntimeStatus::Ok as i32);
    // SAFETY: `meta_buf` returned by `nve_widget_get_timeline` is live until freed.
    let meta_slice = unsafe { meta_buf.try_as_slice() }.expect("non-empty meta");
    let meta = WidgetTimelineMeta::decode(&mut ByteReader::new(meta_slice)).expect("decode meta");
    assert_eq!(meta.entries.len(), 1);
    assert_eq!(meta.entries[0].state_bytes, vec![1, 2, 3]);
    // SAFETY: freeing owned buffer returned by `nve_widget_get_timeline` once.
    unsafe { nve_widget_free_buffer(meta_buf) };

    // 2. Config options round-trip.
    let query = CString::new("work").unwrap();
    let mut opt_buf = NveBufferSlice::EMPTY;
    // SAFETY: valid C strings and writable output slice.
    let rc = unsafe { nve_widget_list_config_options(kind.as_ptr(), query.as_ptr(), &mut opt_buf) };
    assert_eq!(rc, NveRuntimeStatus::Ok as i32);
    // SAFETY: `opt_buf` returned by `nve_widget_list_config_options` is live until freed.
    let opt_slice = unsafe { opt_buf.try_as_slice() }.expect("options slice");
    let opts = Vec::<WidgetConfigOption>::decode(&mut ByteReader::new(opt_slice)).expect("decode");
    assert_eq!(opts.len(), 1);
    assert_eq!(opts[0].id, "work");
    // SAFETY: freeing owned buffer returned by `nve_widget_list_config_options` once.
    unsafe { nve_widget_free_buffer(opt_buf) };

    // 3. Scoped batch render + borrowed resource payload + ThreadId guard.
    let mut status = -1;
    // SAFETY: valid C string and writable status out-pointer.
    let batch = unsafe {
        nve_widget_batch_begin(
            kind.as_ptr(),
            WidgetFamily::SystemSmall as u8,
            core::ptr::null(),
            0,
            &mut status,
        )
    };
    assert_eq!(status, NveRuntimeStatus::Ok as i32);
    assert!(!batch.is_null());

    // SAFETY: `batch` created on this thread via `nve_widget_batch_begin`.
    let view_ptr = unsafe { nve_widget_batch_render(batch, 100, core::ptr::null(), 0, &mut status) };
    assert_eq!(status, NveRuntimeStatus::Ok as i32);
    assert!(!view_ptr.is_null());

    let expected_res_id = DemoSession::new().action_res_id;
    let mut res_kind = 0u64;
    let mut res_payload = NveBufferSlice::EMPTY;
    // SAFETY: `batch` is live on owner thread and output pointers are valid.
    let rc = unsafe {
        nve_widget_batch_resource_payload(batch, expected_res_id, &mut res_kind, &mut res_payload)
    };
    assert_eq!(rc, NveRuntimeStatus::Ok as i32);
    assert_eq!(res_kind, WidgetActionPayload::KIND.0);
    // SAFETY: borrowed slice valid until next `batch_render` or `batch_end`.
    let raw_bytes = unsafe { res_payload.try_as_slice() }.expect("borrowed payload");
    assert_eq!(
        WidgetActionPayload::decode_canonical_bytes(raw_bytes),
        Some(&[0xDE, 0xAD, 0xBE, 0xEF, 0x42][..])
    );

    // ThreadId guard: calling batch_render / resource_payload from another thread returns Busy.
    let batch_addr = batch as usize;
    let (other_render_status, other_res_status) = std::thread::spawn(move || {
        let b = batch_addr as *mut NveWidgetBatch;
        let mut st = 0i32;
        // SAFETY: testing cross-thread ThreadId guard while owner thread blocks on join.
        let v = unsafe { nve_widget_batch_render(b, 200, core::ptr::null(), 0, &mut st) };
        assert!(v.is_null());
        let mut k = 0u64;
        let mut s = NveBufferSlice::EMPTY;
        // SAFETY: testing cross-thread ThreadId guard while owner thread blocks on join.
        let r = unsafe { nve_widget_batch_resource_payload(b, expected_res_id, &mut k, &mut s) };
        (st, r)
    })
    .join()
    .expect("join thread");
    assert_eq!(other_render_status, NveRuntimeStatus::Busy as i32);
    assert_eq!(other_res_status, NveRuntimeStatus::Busy as i32);

    // SAFETY: destroying `batch` on its owning thread.
    unsafe { nve_widget_batch_end(batch) };
}

#[test]
fn c_abi_container_dispatch_http_completion_validation_and_panic_containment() {
    ensure_runtime_installed();
    let dir = std::env::temp_dir().join(format!("nve_widgets_ffi_dir_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create container dir");

    // `nve_widget_configure_container` + `WidgetRuntime::container_dir` / `set_container_dir`.
    let c_dir = CString::new(dir.to_str().unwrap()).unwrap();
    // SAFETY: valid NUL-terminated UTF-8 path.
    let cfg_rc = unsafe { nve_widget_configure_container(c_dir.as_ptr()) };
    assert_eq!(cfg_rc, NveRuntimeStatus::Ok as i32);
    assert_eq!(WidgetRuntime::container_dir(), Some(dir.clone()));
    WidgetRuntime::set_container_dir(dir.clone());
    assert_eq!(WidgetRuntime::container_dir(), Some(dir.clone()));

    // Dispatch local `#[widget_action]` over C ABI.
    let bump = ffi_bump(7);
    let req_bytes = WidgetActionRequest {
        action_id: bump.spec().action_id,
        schema_hash: bump.spec().schema_hash,
        payload: bump.payload_bytes().to_vec(),
        toggle_value: None,
        now_ns: 1_000,
    }
    .encode_to_vec()
    .unwrap();
    let mut out_res = NveBufferSlice::EMPTY;
    // SAFETY: valid request bytes and writable output slice.
    let rc = unsafe {
        nve_widget_dispatch_action(req_bytes.as_ptr(), req_bytes.len() as u32, &mut out_res)
    };
    assert_eq!(rc, NveRuntimeStatus::Ok as i32);
    // SAFETY: `out_res` is owned by this call until freed below.
    let decoded_res = WidgetActionResult::decode(&mut ByteReader::new(
        unsafe { out_res.try_as_slice() }.unwrap(),
    ))
    .unwrap();
    assert_eq!(
        decoded_res,
        WidgetActionResult::Completed {
            reload_kind: Some("demo".to_owned()),
        }
    );
    // SAFETY: freeing owned buffer once.
    unsafe { nve_widget_free_buffer(out_res) };

    // Dispatch `#[widget_rpc]` + settle via `nve_widget_complete_http_action` over C ABI.
    let ping = ffi_ping(5);
    let rpc_req_bytes = WidgetActionRequest {
        action_id: ping.spec().action_id,
        schema_hash: ping.spec().schema_hash,
        payload: ping.payload_bytes().to_vec(),
        toggle_value: None,
        now_ns: 2_000,
    }
    .encode_to_vec()
    .unwrap();
    let mut rpc_out = NveBufferSlice::EMPTY;
    // SAFETY: valid request bytes and writable output slice.
    let rc = unsafe {
        nve_widget_dispatch_action(
            rpc_req_bytes.as_ptr(),
            rpc_req_bytes.len() as u32,
            &mut rpc_out,
        )
    };
    assert_eq!(rc, NveRuntimeStatus::Ok as i32);
    // SAFETY: `rpc_out` is live until freed below.
    let WidgetActionResult::PerformHttp { op_id, .. } = WidgetActionResult::decode(
        &mut ByteReader::new(unsafe { rpc_out.try_as_slice() }.unwrap()),
    )
    .unwrap() else {
        panic!("expected PerformHttp");
    };
    // SAFETY: freeing owned buffer once.
    unsafe { nve_widget_free_buffer(rpc_out) };

    let comp_bytes = HttpActionCompletion {
        op_id,
        reload_kind: "demo".to_owned(),
        http_status: 200,
        err_kind: HttpCompletionErrorKind::None,
        body: Vec::new(),
    }
    .encode_to_vec()
    .unwrap();
    let mut comp_out = NveBufferSlice::EMPTY;
    // SAFETY: valid completion bytes and writable output slice.
    let rc = unsafe {
        nve_widget_complete_http_action(
            comp_bytes.as_ptr(),
            comp_bytes.len() as u32,
            &mut comp_out,
        )
    };
    assert_eq!(rc, NveRuntimeStatus::Ok as i32);
    // SAFETY: freeing owned buffer once.
    unsafe { nve_widget_free_buffer(comp_out) };

    let folded = WidgetOutboxStore::new(&dir)
        .fold_state::<FfiDomain>(5_000)
        .unwrap();
    assert_eq!(folded.domain.clicks, 12);

    // Null pointers, empty strings, invalid UTF-8, invalid WidgetFamily, batch_end(null), panic.
    let empty_c = CString::new("").unwrap();
    let bad_utf8: [core::ffi::c_char; 2] = [-1, 0];
    let valid_kind = CString::new("demo").unwrap();
    let panic_kind = CString::new("panic_me").unwrap();
    let mut out = NveBufferSlice::EMPTY;
    let mut status = 0i32;

    // SAFETY: exercising FFI validation guards with null/invalid inputs.
    unsafe {
        assert_eq!(
            nve_widget_configure_container(core::ptr::null()),
            NveRuntimeStatus::InvalidArg as i32
        );
        assert_eq!(
            nve_widget_configure_container(empty_c.as_ptr()),
            NveRuntimeStatus::InvalidArg as i32
        );
        assert_eq!(
            nve_widget_configure_container(bad_utf8.as_ptr()),
            NveRuntimeStatus::InvalidArg as i32
        );
        assert_eq!(
            nve_widget_get_timeline(valid_kind.as_ptr(), 0, core::ptr::null(), 0, core::ptr::null_mut()),
            NveRuntimeStatus::InvalidArg as i32
        );
        assert_eq!(
            nve_widget_get_timeline(bad_utf8.as_ptr(), 0, core::ptr::null(), 0, &mut out),
            NveRuntimeStatus::InvalidArg as i32
        );
        assert_eq!(
            nve_widget_get_timeline(valid_kind.as_ptr(), 99, core::ptr::null(), 0, &mut out),
            NveRuntimeStatus::InvalidArg as i32
        );
        assert_eq!(
            nve_widget_get_timeline(valid_kind.as_ptr(), 0, core::ptr::null(), 4, &mut out),
            NveRuntimeStatus::InvalidArg as i32
        );
        assert_eq!(
            nve_widget_get_timeline(panic_kind.as_ptr(), 0, core::ptr::null(), 0, &mut out),
            NveRuntimeStatus::Panic as i32
        );
        assert_eq!(
            nve_widget_list_config_options(panic_kind.as_ptr(), core::ptr::null(), &mut out),
            NveRuntimeStatus::Panic as i32
        );
        assert_eq!(
            nve_widget_dispatch_action(core::ptr::null(), 8, &mut out),
            NveRuntimeStatus::InvalidArg as i32
        );
        assert_eq!(
            nve_widget_complete_http_action(core::ptr::null(), 8, &mut out),
            NveRuntimeStatus::InvalidArg as i32
        );
        assert!(nve_widget_batch_begin(panic_kind.as_ptr(), 0, core::ptr::null(), 0, &mut status).is_null());
        assert_eq!(status, NveRuntimeStatus::Panic as i32);
        assert!(nve_widget_batch_begin(valid_kind.as_ptr(), 99, core::ptr::null(), 0, &mut status).is_null());
        assert_eq!(status, NveRuntimeStatus::InvalidArg as i32);
        assert!(nve_widget_batch_render(core::ptr::null_mut(), 0, core::ptr::null(), 0, &mut status).is_null());
        assert_eq!(status, NveRuntimeStatus::InvalidArg as i32);
        let mut k = 0u64;
        assert_eq!(
            nve_widget_batch_resource_payload(core::ptr::null(), 1, &mut k, &mut out),
            NveRuntimeStatus::InvalidArg as i32
        );
        nve_widget_batch_end(core::ptr::null_mut());
        nve_widget_free_buffer(NveBufferSlice::EMPTY);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn counting_alloc_24_entry_batch_render_and_populated_router_lookup_are_zero_alloc() {
    init_tables();
    let producer = DemoProducer;
    let mut batch = NveWidgetBatch::begin_with(
        &producer,
        "demo",
        WidgetFamily::SystemSmall,
        &[1, 2, 3, 4],
    )
    .expect("begin_with");
    let state = [0xAAu8, 0xBB, 0xCC, 0xDD];
    // Warm up grow-only slabs once.
    let _ = batch.render_entry_view(0, &state).expect("warmup");

    let (last_frame, stats) = measure_allocs(|| {
        let mut last = 0u64;
        for entry_idx in 0..24i64 {
            let v = batch
                .render_entry_view(entry_idx * 3600, &state)
                .expect("render_entry_view");
            last = v.frame_id;
        }
        last
    });
    assert_eq!(last_frame, 25);
    assert_eq!(
        stats.allocs, 0,
        "24-entry NveWidgetBatch::render_entry_view steady-state loop must perform 0 heap allocs, got {stats:?}"
    );

    let router = WidgetActionRouter::builder()
        .action::<FfiDomain>(ffi_bump::descriptor())
        .action::<FfiDomain>(ffi_reset::descriptor())
        .rpc(ffi_ping::descriptor())
        .build()
        .expect("populated router");
    let ((hit1, hit2, miss), router_stats) = measure_allocs(|| {
        (
            router.lookup_spec(ffi_bump::ACTION_ID).is_some(),
            router.lookup_spec(ffi_ping::ACTION_ID).is_some(),
            router.lookup_spec(0xDEAD_BEEF).is_none(),
        )
    });
    assert!(hit1 && hit2 && miss);
    assert_eq!(
        router_stats.allocs, 0,
        "populated WidgetActionRouter::lookup_spec must perform 0 heap allocs, got {router_stats:?}"
    );

    let _ = core::mem::size_of::<NveSceneView>();
}
