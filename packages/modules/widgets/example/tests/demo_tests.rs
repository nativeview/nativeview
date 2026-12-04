//! End-to-end tests for `nativeview-example-widgets-demo` across all 3 widgets and the C ABI.

use std::ffi::CString;

use nativeview_abi::{NvBufferSlice, NvRuntimeStatus, NvSceneView};
use nativeview_codec::{ByteReader, NvDecode, NvEncode};
use nativeview_widgets::{
    nv_widget_batch_begin, nv_widget_batch_end, nv_widget_batch_render,
    nv_widget_configure_container, nv_widget_dispatch_action, nv_widget_free_buffer,
    nv_widget_get_timeline, nv_widget_list_config_options, WidgetActionRequest,
    WidgetActionResult, WidgetFamily, WidgetTimelineMeta,
};
use nativeview_widgets_demo::model::{
    extend_focus, load_current_domain, toggle_todo, KIND_FOCUS, KIND_STATUS, KIND_TODOS,
};
use nativeview_widgets_demo::nv_widgets_demo_init;

unsafe fn take_slice(slice: NvBufferSlice) -> Vec<u8> {
    if slice.ptr.is_null() || slice.len == 0 {
        return Vec::new();
    }
    let out = unsafe { std::slice::from_raw_parts(slice.ptr, slice.len) }.to_vec();
    unsafe { nv_widget_free_buffer(slice) };
    out
}

#[test]
fn demo_runtime_renders_all_three_widgets_and_persists_actions() {
    assert_eq!(nv_widgets_demo_init(), NvRuntimeStatus::Ok as i32);
    // Idempotent second call succeeds.
    assert_eq!(nv_widgets_demo_init(), NvRuntimeStatus::Ok as i32);

    let dir = std::env::temp_dir().join(format!("nv-widgets-demo-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp container");

    let c_dir = CString::new(dir.to_string_lossy().as_ref()).expect("cstr");
    assert_eq!(
        unsafe { nv_widget_configure_container(c_dir.as_ptr()) },
        NvRuntimeStatus::Ok as i32
    );

    // 1. Render all 3 widgets across families via C ABI.
    for (kind, family) in [
        (KIND_TODOS, WidgetFamily::SystemMedium),
        (KIND_TODOS, WidgetFamily::SystemSmall),
        (KIND_FOCUS, WidgetFamily::SystemSmall),
        (KIND_STATUS, WidgetFamily::SystemMedium),
    ] {
        let c_kind = CString::new(kind).expect("kind cstr");
        let mut out = NvBufferSlice::EMPTY;
        let status = unsafe {
            nv_widget_get_timeline(c_kind.as_ptr(), family as u8, std::ptr::null(), 0, &mut out)
        };
        assert_eq!(status, NvRuntimeStatus::Ok as i32);
        let bytes = unsafe { take_slice(out) };
        let mut reader = ByteReader::new(&bytes);
        let meta = WidgetTimelineMeta::decode(&mut reader).expect("decode timeline");
        assert!(!meta.entries.is_empty(), "timeline empty for {kind}");

        let mut begin_status = 0i32;
        let batch = unsafe {
            nv_widget_batch_begin(
                c_kind.as_ptr(),
                family as u8,
                std::ptr::null(),
                0,
                &mut begin_status,
            )
        };
        assert_eq!(begin_status, NvRuntimeStatus::Ok as i32);
        assert!(!batch.is_null());

        for entry in &meta.entries {
            let mut render_status = 0i32;
            let view_ptr: *const NvSceneView = unsafe {
                nv_widget_batch_render(
                    batch,
                    entry.effective_epoch_s,
                    entry.state_bytes.as_ptr(),
                    entry.state_bytes.len() as u32,
                    &mut render_status,
                )
            };
            assert_eq!(render_status, NvRuntimeStatus::Ok as i32);
            assert!(!view_ptr.is_null());
            let view = unsafe { &*view_ptr };
            assert!(view.node_capacity > 0);
            assert!(view.table_count > 0);
        }
        unsafe { nv_widget_batch_end(batch) };
    }

    // 2. Dispatch toggle_todo(id=2, done=true) and verify outbox persistence.
    let call = toggle_todo(2);
    let (spec, payload, _dispatch) = call.into_parts();
    let req = WidgetActionRequest {
        action_id: spec.action_id,
        schema_hash: spec.schema_hash,
        payload,
        toggle_value: Some(true),
        now_ns: 0,
    };
    let req_bytes = req.encode_to_vec().expect("encode req");
    let mut res_slice = NvBufferSlice::EMPTY;
    let d_status = unsafe {
        nv_widget_dispatch_action(req_bytes.as_ptr(), req_bytes.len() as u32, &mut res_slice)
    };
    assert_eq!(d_status, NvRuntimeStatus::Ok as i32);
    let res_bytes = unsafe { take_slice(res_slice) };
    let mut res_reader = ByteReader::new(&res_bytes);
    let res = WidgetActionResult::decode(&mut res_reader).expect("decode res");
    assert_eq!(
        res,
        WidgetActionResult::Completed {
            reload_kind: Some(KIND_TODOS.to_owned())
        }
    );

    let folded = load_current_domain();
    assert!(
        folded.todos.iter().find(|t| t.id == 2).expect("todo 2").done,
        "todo 2 must be persisted done=true in outbox"
    );
    let initial_focus_start = folded.focus_start_s;
    let initial_focus_end = folded.focus_end_s;
    assert!(
        dir.join("widget-state.nv").is_file(),
        "initial widget-state.nv snapshot must be seeded to pin focus window"
    );

    // 2b. Dispatch extend_focus(+5 min) and verify focus_end_s advances by exactly 300s.
    let ext_call = extend_focus(5 * 60);
    let (ext_spec, ext_payload, _ext_dispatch) = ext_call.into_parts();
    let ext_req = WidgetActionRequest {
        action_id: ext_spec.action_id,
        schema_hash: ext_spec.schema_hash,
        payload: ext_payload,
        toggle_value: None,
        now_ns: 0,
    };
    let ext_req_bytes = ext_req.encode_to_vec().expect("encode extend req");
    let mut ext_res_slice = NvBufferSlice::EMPTY;
    let ext_status = unsafe {
        nv_widget_dispatch_action(
            ext_req_bytes.as_ptr(),
            ext_req_bytes.len() as u32,
            &mut ext_res_slice,
        )
    };
    assert_eq!(ext_status, NvRuntimeStatus::Ok as i32);
    let ext_res_bytes = unsafe { take_slice(ext_res_slice) };
    let mut ext_res_reader = ByteReader::new(&ext_res_bytes);
    let ext_res = WidgetActionResult::decode(&mut ext_res_reader).expect("decode extend res");
    assert_eq!(
        ext_res,
        WidgetActionResult::Completed {
            reload_kind: Some(KIND_FOCUS.to_owned())
        }
    );
    let after_extend = load_current_domain();
    assert_eq!(after_extend.focus_start_s, initial_focus_start);
    assert_eq!(after_extend.focus_end_s, initial_focus_end + 5 * 60);
    let remaining_ops = std::fs::read_dir(dir.join("outbox"))
        .map(|rd| rd.flatten().count())
        .unwrap_or(0);
    assert_eq!(
        remaining_ops, 0,
        "load_current_domain must drain committed outbox ops into widget-state.nv"
    );

    // 3. Config options lookup.
    let c_todos = CString::new(KIND_TODOS).expect("cstr");
    let c_q = CString::new("eng").expect("cstr");
    let mut opts_slice = NvBufferSlice::EMPTY;
    assert_eq!(
        unsafe { nv_widget_list_config_options(c_todos.as_ptr(), c_q.as_ptr(), &mut opts_slice) },
        NvRuntimeStatus::Ok as i32
    );
    let opts_bytes = unsafe { take_slice(opts_slice) };
    assert!(!opts_bytes.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}
