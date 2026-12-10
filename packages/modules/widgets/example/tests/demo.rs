//! End-to-end tests for `nativeview-example-widgets-demo` across all 3 widgets and the C ABI.

use std::ffi::CString;

use nativeview_abi::{NvBufferSlice, NvRuntimeStatus, NvSceneView};
use nativeview_codec::{ByteReader, NvDecode, NvEncode};
use nativeview_svg_web::SvgWebSystem;
use nativeview_widgets::{
    nv_widget_batch_begin, nv_widget_batch_end, nv_widget_batch_render,
    nv_widget_configure_container, nv_widget_dispatch_action, nv_widget_free_buffer,
    nv_widget_get_timeline, nv_widget_list_config_options, MAX_SVG_OP_BYTES, WidgetActionRequest,
    WidgetActionResult, WidgetBatchSession, WidgetEntryInput, WidgetFamily, WidgetTimelineMeta,
};
use nativeview_widgets_demo::celestial::{
    CelestialLiveActivity, HORIZON_ARC_SVG, MOON_CRESCENT_SVG, SUN_HORIZON_SVG,
};
use nativeview_widgets_demo::model::{
    celestial_summary, extend_focus, load_current_domain, toggle_celestial, toggle_todo,
    CelestialMode, DemoDomain, KIND_CELESTIAL, KIND_FOCUS, KIND_STATUS, KIND_TODOS,
};
use nativeview_widgets_demo::nv_widgets_demo_init;
use nativeview_widgets_view::ViewWidgetBatchSession;
use nativeview_widgets_web::{WidgetPreviewAppearance, WidgetPreviewConfig, WidgetPreviewSurface};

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

const ALL_LIVE_ACTIVITY_FAMILIES: [WidgetFamily; 8] = [
    WidgetFamily::LiveActivityLockScreen,
    WidgetFamily::LiveActivityDynamicIslandCompactLeading,
    WidgetFamily::LiveActivityDynamicIslandCompactTrailing,
    WidgetFamily::LiveActivityDynamicIslandMinimal,
    WidgetFamily::LiveActivityDynamicIslandExpandedLeading,
    WidgetFamily::LiveActivityDynamicIslandExpandedTrailing,
    WidgetFamily::LiveActivityDynamicIslandExpandedCenter,
    WidgetFamily::LiveActivityDynamicIslandExpandedBottom,
];

#[test]
fn celestial_live_activity_renders_all_eight_families_toggles_and_previews_web() {
    assert_eq!(nv_widgets_demo_init(), NvRuntimeStatus::Ok as i32);

    // 1. Verify all 3 celestial SVG assets stay well under MAX_SVG_OP_BYTES (2048 B).
    for (name, pic) in [
        ("horizon-arc.svg", &*HORIZON_ARC_SVG),
        ("sun-horizon.svg", &*SUN_HORIZON_SVG),
        ("moon-crescent.svg", &*MOON_CRESCENT_SVG),
    ] {
        let byte_len = pic
            .as_words()
            .expect("baked svg words")
            .len()
            * std::mem::size_of::<u32>();
        assert!(
            byte_len > 0 && byte_len <= MAX_SVG_OP_BYTES,
            "{name} baked SVG payload ({byte_len} B) must be within 1..={MAX_SVG_OP_BYTES} B"
        );
    }

    // 2. Verify LiveActivitySummary helper for Daytime and Moon (Android 16 ProgressStyle).
    let day_summary = celestial_summary(CelestialMode::Daytime);
    assert_eq!(day_summary.title, "Daytime — 82% done");
    assert_eq!(day_summary.subtitle.as_deref(), Some("Sunset at 6:44 PM"));
    assert_eq!(day_summary.short_critical_text.as_deref(), Some("2h 26m"));
    assert_eq!(day_summary.progress, Some(0.82));
    assert_eq!(day_summary.segments.len(), 2);

    let moon_summary = celestial_summary(CelestialMode::Moon);
    assert_eq!(moon_summary.title, "Almost full — 80.4% lit");
    assert_eq!(
        moon_summary.subtitle.as_deref(),
        Some("Full moon in 4 days")
    );
    assert_eq!(moon_summary.short_critical_text.as_deref(), Some("9h 7m"));
    assert_eq!(moon_summary.progress, Some(0.804));
    assert_eq!(moon_summary.segments.len(), 2);

    // 3. Configure isolated container and verify C ABI rendering across all 8 Live Activity families
    //    in Daytime mode, then dispatch `toggle_celestial` and verify Moon mode + rev increment.
    let dir = std::env::temp_dir().join(format!(
        "nv-widgets-celestial-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp container");

    let c_dir = CString::new(dir.to_string_lossy().as_ref()).expect("cstr");
    assert_eq!(
        unsafe { nv_widget_configure_container(c_dir.as_ptr()) },
        NvRuntimeStatus::Ok as i32
    );

    let initial = load_current_domain();
    assert_eq!(initial.celestial_mode, CelestialMode::Daytime);
    assert_eq!(initial.celestial_rev, 1);

    let render_all_families_c_abi = |expected_mode: CelestialMode| {
        let c_kind = CString::new(KIND_CELESTIAL).expect("kind cstr");
        for family in ALL_LIVE_ACTIVITY_FAMILIES {
            let mut out = NvBufferSlice::EMPTY;
            let status = unsafe {
                nv_widget_get_timeline(
                    c_kind.as_ptr(),
                    family as u8,
                    std::ptr::null(),
                    0,
                    &mut out,
                )
            };
            assert_eq!(status, NvRuntimeStatus::Ok as i32);
            let bytes = unsafe { take_slice(out) };
            let mut reader = ByteReader::new(&bytes);
            let meta = WidgetTimelineMeta::decode(&mut reader).expect("decode celestial timeline");
            assert_eq!(meta.entries.len(), 1);
            let mut state_reader = ByteReader::new(&meta.entries[0].state_bytes);
            let decoded = DemoDomain::decode(&mut state_reader).expect("decode DemoDomain");
            assert_eq!(decoded.celestial_mode, expected_mode);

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

            let entry = &meta.entries[0];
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
            assert!(
                view.node_capacity > 0 && view.table_count > 0,
                "empty scene for {family:?} ({expected_mode:?})"
            );
            unsafe { nv_widget_batch_end(batch) };
        }
    };

    render_all_families_c_abi(CelestialMode::Daytime);

    // Dispatch `toggle_celestial` via C ABI and verify mode flips Daytime -> Moon & rev increments.
    let call = toggle_celestial();
    let (spec, payload, _dispatch) = call.into_parts();
    let req = WidgetActionRequest {
        action_id: spec.action_id,
        schema_hash: spec.schema_hash,
        payload,
        toggle_value: None,
        now_ns: 0,
    };
    let req_bytes = req.encode_to_vec().expect("encode toggle_celestial");
    let mut res_slice = NvBufferSlice::EMPTY;
    let d_status = unsafe {
        nv_widget_dispatch_action(req_bytes.as_ptr(), req_bytes.len() as u32, &mut res_slice)
    };
    assert_eq!(d_status, NvRuntimeStatus::Ok as i32);
    let res_bytes = unsafe { take_slice(res_slice) };
    let mut res_reader = ByteReader::new(&res_bytes);
    let res = WidgetActionResult::decode(&mut res_reader).expect("decode toggle result");
    assert_eq!(
        res,
        WidgetActionResult::Completed {
            reload_kind: Some(KIND_CELESTIAL.to_owned())
        }
    );

    let after_toggle = load_current_domain();
    assert_eq!(after_toggle.celestial_mode, CelestialMode::Moon);
    assert_eq!(after_toggle.celestial_rev, 2);

    render_all_families_c_abi(CelestialMode::Moon);

    // 4. Verify Web Studio preview rendering (`nativeview_widgets_web`) for both Daytime & Moon
    //    across Lock Screen, Dynamic Island Compact, and Expanded families.
    for (mode, expected_title, expected_short) in [
        (CelestialMode::Daytime, "Daytime", "2h 26m"),
        (CelestialMode::Moon, "Almost full", "9h 7m"),
    ] {
        let domain = DemoDomain {
            celestial_mode: mode,
            celestial_rev: 1,
            ..DemoDomain::default()
        };
        let state_bytes = domain.encode_to_vec().expect("encode domain");

        for family in [
            WidgetFamily::LiveActivityLockScreen,
            WidgetFamily::LiveActivityDynamicIslandCompactLeading,
            WidgetFamily::LiveActivityDynamicIslandCompactTrailing,
            WidgetFamily::LiveActivityDynamicIslandExpandedBottom,
        ] {
            let mut session = ViewWidgetBatchSession::new(
                CelestialLiveActivity::new,
                KIND_CELESTIAL,
                family,
                &[],
                None,
            );
            let store = session
                .render_entry(&WidgetEntryInput {
                    kind: KIND_CELESTIAL,
                    family,
                    config: &[],
                    effective_epoch_s: 1_750_000_000,
                    state_bytes: &state_bytes,
                })
                .expect("render web preview family");
            let mut surface = WidgetPreviewSurface::new(
                WidgetPreviewConfig::new(family).with_appearance(WidgetPreviewAppearance::Dark),
            );
            surface.register_table_system(SvgWebSystem);
            let ssr = surface.render_preview_ssr(store);
            assert!(ssr.html.contains("data-nv-widget-preview=\"true\""));
            match family {
                WidgetFamily::LiveActivityLockScreen => {
                    assert!(ssr.html.contains(expected_title));
                    assert!(ssr.html.contains("data-nv-widget-action-id="));
                    assert!(ssr.html.contains("<svg"));
                }
                WidgetFamily::LiveActivityDynamicIslandCompactTrailing => {
                    assert!(ssr.html.contains(expected_short));
                    assert!(ssr.html.contains("data-nv-widget-monospaced-digit=\"true\""));
                }
                WidgetFamily::LiveActivityDynamicIslandExpandedBottom => {
                    assert!(ssr.html.contains("data-nv-widget-action-id="));
                    assert!(ssr.html.contains("<svg"));
                }
                _ => {}
            }
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}
