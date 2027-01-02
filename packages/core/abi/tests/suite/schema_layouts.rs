//! The built-in ABI descriptors against the types rustc compiled: which constants, aliases, enums,
//! records and vtable slots exist, and how large they are.

use core::mem::{offset_of, size_of};

use nativeview_abi::host::NvHostStatus;
use nativeview_abi::schema::{
    core_abi_descriptor, runtime_abi_descriptor, AbiFileDescriptor, AbiItemDescriptor,
    AbiRecordDescriptor, NvAliasSchema, NvEnumSchema, NvSchema, NvStructSchema, NvUnionSchema,
    NvVtableSchema,
};
use nativeview_abi::{
    InteractionEvent, NodeId, NvBufferSlice, NvEvent, NvRuntimeApi, NvSceneView, NvSurfaceApi,
    NvValueData,
};

fn assert_unique_const_names(abi: &AbiFileDescriptor) {
    let mut names: Vec<&str> = abi.consts.iter().map(|c| c.name).collect();
    assert!(!names.is_empty());
    names.sort_unstable();
    let repeated: Vec<_> = names.windows(2).filter(|w| w[0] == w[1]).map(|w| w[0]).collect();
    assert!(repeated.is_empty(), "constants declared twice: {repeated:?}");
}

#[test]
fn core_and_scene_view_descriptors_reflect_real_rustc_layouts() {
    let core = core_abi_descriptor();
    assert_eq!(core.namespace, Some("NvCoreAbi"));
    assert_unique_const_names(&core);
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_LENGTH_EXT_MASK" && c.value == 0x3F));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_LENGTH_EXT_CALC" && c.value == 0x3E));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_SCROLL_SNAP_PROXIMITY_RATIO_NUM" && c.value == 30));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_EVENT_WINDOW_DISPLAY_CUTOUT" && c.value == 5));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_DISPATCH_RESULT_KEY_DEFAULT_PREVENTED" && c.value == 1 << 3));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_DISPATCH_RESULT_DEFAULT_PREVENTED" && c.value == 1 << 4));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_LENGTH_TAG_EXT" && c.value == 0x02));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_POINTER_PRIMARY_BIT" && c.value == 1 << 24));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_DIRECT_OPS_FLAG_SURFACE_SCOPED" && c.value == 1));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_DIRECT_BATCH_VERSION" && c.value == 1));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_DIRECT_METHOD_SUBMIT_BATCH" && c.value == 0x0001_0000));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_EVENT_FLAG_FOCUS_VISIBLE"));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_EVENT_FLAG_IN_TEXT_INPUT"));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_EVENT_FLAG_IN_INTERACTIVE_CONTROL"));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_EVENT_FLAG_TARGET_LOCAL_NORM"));
    assert_eq!(core.aliases.len(), 18);
    assert_eq!(core.aliases[0].name, "NvNodeId");
    assert_eq!(core.aliases[0].rust_name, Some("NodeId"));
    assert_eq!(core.aliases[1].name, "NvSurfaceId");
    assert_eq!(core.aliases[3].name, "NvTableKey");
    assert_eq!(core.aliases[5].name, "NvDurationUs");
    assert_eq!(core.aliases[6].name, "NvDurationMs");
    assert_eq!(core.aliases[11].name, "NvInterfaceId");
    assert_eq!(core.aliases[12].name, "NvHostServiceId");
    assert_eq!(core.aliases[13].name, "NvHostRequestId");
    assert_eq!(core.aliases[14].name, "NvExternalTextureId");
    assert_eq!(core.aliases[15].name, "NvAnimationDurationMs");
    assert_eq!(core.aliases[16].name, "NvKeyboardInsetFlags");
    assert_eq!(core.callbacks.len(), 22);
    assert!(core.callbacks.iter().any(|cb| cb.name == "NvSurfaceWakeFn"));
    assert!(core
        .callbacks
        .iter()
        .any(|cb| cb.name == "NvDirectSurfaceTeardownFn"));
    assert_eq!(core.enums.len(), 23);
    assert!(core
        .enums
        .iter()
        .any(|e| e.name == "NvKeyboardMode" && e.repr == "u8" && e.variants.len() == 3));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_KEYBOARD_REVEAL_MARGIN_PX" && c.value == 8));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_KEYBOARD_DOCK_MIN_WIDTH_PCT" && c.value == 90));
    assert_eq!(core.records.len(), 33);
    for (name, size) in [("NvDisplayCutoutReport", 144), ("NvKeyboardInsets", 8), ("NvSafeAreaInsets", 16)] {
        assert!(
            core.records
                .iter()
                .any(|r| matches!(r, AbiRecordDescriptor::Struct(s) if s.name == name && s.size == size)),
            "{name}"
        );
    }
    assert!(core
        .enums
        .iter()
        .any(|e| e.name == "NvDisplayCutoutKind" && e.repr == "u8" && e.variants.len() == 5));
    assert!(core
        .enums
        .iter()
        .any(|e| e.name == "NvDisplayCutoutEdge" && e.repr == "u8" && e.variants.len() == 5));
    assert!(core
        .records
        .iter()
        .any(|r| matches!(r, AbiRecordDescriptor::Struct(s) if s.name == "NvDisplayCutoutRect" && s.size == 24)));
    assert!(core.consts.iter().any(|c| c.name == "NV_TABLE_GESTURE"));
    assert!(core
        .enums
        .iter()
        .any(|e| e.name == "NvTrackpadPhase" && e.repr == "u8" && e.variants.len() == 4));
    assert!(core
        .enums
        .iter()
        .any(|e| e.name == "NvGestureEvent" && e.variants.len() == 8));
    assert!(core
        .records
        .iter()
        .any(|r| matches!(r, AbiRecordDescriptor::Struct(s) if s.name == "NvPanExt" && s.size == 16)));
    assert!(core
        .records
        .iter()
        .any(|r| matches!(r, AbiRecordDescriptor::Struct(s) if s.name == "NvGestureTouch" && s.size == 16)));
    assert!(core
        .enums
        .iter()
        .any(|e| e.name == "NvGestureTouchPhase" && e.repr == "u8" && e.variants.len() == 5));
    assert_eq!(core.vtables.len(), 9);
    assert!(core.records.iter().any(|r| matches!(
        r,
        AbiRecordDescriptor::Struct(s) if s.name == "NvPointerCaptureRequest" && s.size == 12
    )));
    assert!(core.records.iter().any(|r| matches!(
        r,
        AbiRecordDescriptor::Struct(s) if s.name == "NvMemoryTrimReport" && s.size == 24
    )));

    assert!(core
        .enums
        .iter()
        .any(|e| e.name == "NvDragDropEvent" && e.repr == "u8" && e.variants.len() == 7));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_TABLE_DRAG_DROP"));
    assert!(core
        .enums
        .iter()
        .any(|e| e.name == "NvModStatus" && e.repr == "i32"));
    assert!(core
        .records
        .iter()
        .any(|r| matches!(r, AbiRecordDescriptor::Struct(s) if s.name == "NvDirectOpsHeader" && s.size == 24)));
    assert!(core
        .records
        .iter()
        .any(|r| matches!(r, AbiRecordDescriptor::Struct(s) if s.name == "NvDirectEventSink")));
    assert!(core
        .records
        .iter()
        .any(|r| matches!(r, AbiRecordDescriptor::Struct(s) if s.name == "NvDirectHostEnv")));
    assert!(core
        .consts
        .iter()
        .any(|c| c.name == "NV_VIDEO_FRAME_VERSION" && c.value == 1));
    assert!(core
        .enums
        .iter()
        .any(|e| e.name == "NvFramePixelFormat" && e.repr == "u8" && e.variants.len() == 5));
    assert!(core
        .records
        .iter()
        .any(|r| matches!(r, AbiRecordDescriptor::Struct(s) if s.name == "NvFramePlane" && s.size == 12)));
    assert!(core
        .records
        .iter()
        .any(|r| matches!(r, AbiRecordDescriptor::Struct(s) if s.name == "NvMappedPlane")));
    assert!(core
        .records
        .iter()
        .any(|r| matches!(r, AbiRecordDescriptor::Struct(s) if s.name == "NvVideoFrame")));
    assert!(core
        .vtables
        .iter()
        .any(|v| v.name == "NvDirectHostApi" && v.methods.len() == 3));

    let rt = runtime_abi_descriptor();
    assert_eq!(rt.namespace, Some("NvRuntimeAbi"));
    assert_unique_const_names(&rt);
    assert!(rt
        .consts
        .iter()
        .any(|c| c.name == "NV_MASK_IMAGE_TAG_LINEAR" && c.value == 1));
    assert!(rt
        .consts
        .iter()
        .any(|c| c.name == "NV_OVERRIDE_MIX_BLEND_MODE" && c.value == 1 << 21));
    assert!(rt
        .consts
        .iter()
        .any(|c| c.name == "NV_RES_TEXT_MAX_BYTES" && c.value == 256 * 1024));
    assert!(rt
        .consts
        .iter()
        .any(|c| c.name == "NV_TEXT_RUN_SIZE" && c.value == 84));
    assert!(rt
        .consts
        .iter()
        .any(|c| c.name == "NV_RUNTIME_FLAG_OVERLAY_SCROLLBARS" && c.value == 1 << 1));
    assert!(rt
        .consts
        .iter()
        .any(|c| c.name == "NV_INPUT_DISPOSITION_MASK" && c.value == 0xff));
    let alias_names: Vec<_> = rt.aliases.iter().map(|a| a.name).collect();
    assert_eq!(
        alias_names,
        ["NvRuntimeHandle", "NvModuleHandle", "NvOverlayFlags", "NvOverlayLayer"]
    );
    assert_eq!(rt.callbacks.len(), 32);
    assert_eq!(rt.enums.len(), 2);
    assert_eq!(rt.records.len(), 33);
    assert!(rt.records.iter().any(|r| matches!(
        r,
        AbiRecordDescriptor::Struct(s) if s.name == "NvTickHookVtable" && s.size == 136
    )));
    assert!(rt.records.iter().any(|r| matches!(
        r,
        AbiRecordDescriptor::Struct(s) if s.name == "NvParamOverride" && s.size == 32
    )));
    assert!(rt.consts.iter().any(|c| c.name == "NV_PARAM_OVERRIDE_F32" && c.value == 0));
    assert!(rt.consts.iter().any(|c| c.name == "NV_PARAM_OVERRIDE_I32" && c.value == 5));
    assert!(rt.consts.iter().any(|c| c.name == "NV_PARAM_OVERRIDE_KIND_MAX" && c.value == 5));
    assert!(rt.consts.iter().any(|c| c.name == "NV_SETTLED_PARAMS" && c.value == 1 << 4));
    assert!(rt.callbacks.iter().any(|cb| cb.name == "NvEmitParamOverrideFn"));
    assert!(rt.callbacks.iter().any(|cb| cb.name == "NvTickHookCollectParamOverridesFn"));
    assert!(rt.records.iter().any(|r| matches!(
        r,
        AbiRecordDescriptor::Struct(s) if s.name == "NvTickHookRegistrar" && s.size == 16
    )));
    assert!(rt.vtables.iter().any(|v| v.name == "NvTickHooksApi" && v.methods.len() == 1));
    assert!(rt.records.iter().any(|r| matches!(
        r,
        AbiRecordDescriptor::Struct(s) if s.name == "NvScrollContainer" && s.size == 24
    )));
    assert!(rt.records.iter().any(|r| matches!(
        r,
        AbiRecordDescriptor::Struct(s) if s.name == "NvPublishOverride" && s.size == 128
    )));
    assert!(rt.records.iter().any(|r| matches!(
        r,
        AbiRecordDescriptor::Struct(s) if s.name == "NvGestureSettings" && s.size == 24
    )));
    assert!(rt.records.iter().any(|r| matches!(
        r,
        AbiRecordDescriptor::Struct(s) if s.name == "NvTickOutcome" && s.size == 16
    )));
    assert!(rt.records.iter().any(|r| matches!(
        r,
        AbiRecordDescriptor::Struct(s) if s.name == "NvOverlayItem" && s.size == 32
    )));
    assert!(rt.records.iter().any(|r| matches!(
        r,
        AbiRecordDescriptor::Struct(s) if s.name == "NvWmOpenDesc" && s.size == 76
    )));
    assert_eq!(rt.vtables.len(), 2);
    assert_eq!(rt.vtables[0].name, "NvRuntimeApi");
    assert_eq!(rt.vtables[0].slots_offset, 16);
    assert_eq!(rt.vtables[0].header_fields.len(), 3);
    assert_eq!(rt.vtables[0].methods.len(), 66);
    assert_eq!(rt.vtables[0].methods[55].name, "set_gesture_settings");
    assert_eq!(rt.vtables[0].methods[56].name, "set_reduced_motion");
    assert_eq!(rt.vtables[0].methods[57].name, "add_tick_hook");
    assert_eq!(rt.vtables[0].methods[58].name, "remove_tick_hook");
    assert_eq!(rt.vtables[0].methods[59].name, "set_leaf_measurer");
    assert_eq!(rt.vtables[0].methods[60].name, "set_compositor_anim_caps");
    assert_eq!(rt.vtables[0].methods[61].name, "invoke_host_service");
    assert_eq!(rt.vtables[0].methods[62].name, "cancel_host_request");
    assert_eq!(rt.vtables[0].methods[63].name, "set_host_event_callback");
    assert_eq!(rt.vtables[0].methods[64].name, "frame0_key");
    assert_eq!(rt.vtables[0].methods[65].name, "set_paragraph_placeholder_measurer");

    assert_eq!(
        <NodeId as NvSchema>::ITEM,
        AbiItemDescriptor::Alias(<NodeId as NvAliasSchema>::SCHEMA)
    );
    assert_eq!(
        <NvSurfaceApi as NvSchema>::ITEM,
        AbiItemDescriptor::Vtable(<NvSurfaceApi as NvVtableSchema>::SCHEMA)
    );
    assert_eq!(
        <NvRuntimeApi as NvSchema>::ITEM,
        AbiItemDescriptor::Vtable(<NvRuntimeApi as NvVtableSchema>::SCHEMA)
    );

    let tok_schema = <nativeview_abi::SurfaceToken as NvStructSchema>::SCHEMA;
    assert_eq!(tok_schema.name, "NvSurfaceToken");
    assert_eq!(tok_schema.size, 8);
    assert_eq!(tok_schema.fields.len(), 2);
    assert_eq!(tok_schema.fields[0].abi_type(), "NvSurfaceId");
    assert_eq!(tok_schema.fields[1].offset, 4);
    assert!(core
        .records
        .iter()
        .any(|r| matches!(r, AbiRecordDescriptor::Struct(s) if s.name == "NvSurfaceToken")));

    let ev_schema = <NvEvent as NvStructSchema>::SCHEMA;
    assert_eq!(ev_schema.size, 64);
    assert_eq!(ev_schema.align, 64);
    assert_eq!(ev_schema.explicit_align, Some(64));
    assert_eq!(ev_schema.fields.len(), 8);

    // Union NvValueData stays in exact declaration slot 5 between NvValueMap and NvValue
    assert!(matches!(
        core.records[5],
        AbiRecordDescriptor::Union(u) if u.name == "NvValueData"
    ));

    let table = <nativeview_abi::table::NvTableView as NvStructSchema>::SCHEMA;
    assert!(core.records.iter().any(|r| matches!(r, AbiRecordDescriptor::Struct(s) if s.name == "NvTableView")));
    assert_eq!(table.size, size_of::<nativeview_abi::table::NvTableView>());

    let view = <NvSceneView as NvStructSchema>::SCHEMA;
    assert_eq!(view.size, size_of::<NvSceneView>());
    assert_eq!(view.fields[16].name, "text_slab_epoch");
    assert_eq!(view.fields[16].offset, offset_of!(NvSceneView, text_slab_epoch));
    assert_eq!(view.fields[16].expected_offset, Some(72));
    assert_eq!(view.fields[17].name, "paragraph_epoch");
    assert_eq!(view.fields[17].offset, offset_of!(NvSceneView, paragraph_epoch));
    assert_eq!(view.fields[17].expected_offset, Some(80));
    assert_eq!(view.fields[18].name, "rows");
    assert_eq!(view.fields[18].offset, offset_of!(NvSceneView, rows));
    assert_eq!(view.fields[18].expected_offset, None);

    let union_desc = <NvValueData as NvUnionSchema>::SCHEMA;
    assert_eq!(union_desc.size, size_of::<NvValueData>());
    assert_eq!(union_desc.fields.len(), 7);
    assert!(union_desc.fields.iter().all(|f| f.offset == 0));

    let status = <NvHostStatus as NvEnumSchema>::SCHEMA;
    assert_eq!(status.repr, "i32");
    assert_eq!(status.variants[0].value, 0);
    assert_eq!(status.variants[2].value, -1);
    assert_eq!(status.variants[9].value, -8);

    assert_eq!(
        <NvBufferSlice as NvSchema>::ITEM,
        AbiItemDescriptor::Struct(<NvBufferSlice as NvStructSchema>::SCHEMA)
    );
    assert_eq!(
        <NvValueData as NvSchema>::ITEM,
        AbiItemDescriptor::Union(<NvValueData as NvUnionSchema>::SCHEMA)
    );
    assert_eq!(
        <InteractionEvent as NvSchema>::ITEM,
        AbiItemDescriptor::Enum(<InteractionEvent as NvEnumSchema>::SCHEMA)
    );
}

#[test]
fn param_override_constructors_and_sanitization_cover_all_kinds() {
    use nativeview_abi::{
        NvParamOverride, NV_PARAM_OVERRIDE_COLOR_RGBA, NV_PARAM_OVERRIDE_F32,
        NV_PARAM_OVERRIDE_I32, NV_PARAM_OVERRIDE_KIND_MAX, NV_PARAM_OVERRIDE_VEC2,
        NV_PARAM_OVERRIDE_VEC3, NV_PARAM_OVERRIDE_VEC4,
    };

    let n = NodeId::new(7, 2);
    let k = nativeview_abi::xxh64(b"progress", 0);

    let s = NvParamOverride::f32(n, k, -0.0).sanitized();
    assert_eq!(s.kind, NV_PARAM_OVERRIDE_F32);
    assert_eq!(s.values[0].to_bits(), 0.0f32.to_bits());
    assert_eq!(s.values, [0.0; 4]);

    let s_nan = NvParamOverride { values: [f32::NAN, 9.0, 8.0, 7.0], ..NvParamOverride::f32(n, k, 1.0) }.sanitized();
    assert_eq!(s_nan.values, [0.0; 4]);

    let v2 = NvParamOverride { values: [1.5, f32::INFINITY, 9.0, 9.0], ..NvParamOverride::vec2(n, k, [0.0; 2]) }.sanitized();
    assert_eq!(v2.kind, NV_PARAM_OVERRIDE_VEC2);
    assert_eq!(v2.values, [1.5, 0.0, 0.0, 0.0]);

    let v3 = NvParamOverride { values: [1.0, -2.0, f32::NEG_INFINITY, 9.0], ..NvParamOverride::vec3(n, k, [0.0; 3]) }.sanitized();
    assert_eq!(v3.kind, NV_PARAM_OVERRIDE_VEC3);
    assert_eq!(v3.values, [1.0, -2.0, 0.0, 0.0]);

    let v4 = NvParamOverride::vec4(n, k, [1.0, 2.0, 3.0, f32::NAN]).sanitized();
    assert_eq!(v4.kind, NV_PARAM_OVERRIDE_VEC4);
    assert_eq!(v4.values, [1.0, 2.0, 3.0, 0.0]);

    let col = NvParamOverride::color_rgba(n, k, [-0.5, 0.25, 1.8, f32::NAN]).sanitized();
    assert_eq!(col.kind, NV_PARAM_OVERRIDE_COLOR_RGBA);
    assert_eq!(col.values, [0.0, 0.25, 1.0, 0.0]);

    // Raw i32 bits that correspond to IEEE-754 quiet NaN must survive `sanitized()` intact.
    let nan_like_i32 = 0x7FC0_1234u32 as i32;
    let iv = NvParamOverride { values: [f32::from_bits(nan_like_i32 as u32), 3.0, 4.0, 5.0], ..NvParamOverride::i32(n, k, nan_like_i32) }.sanitized();
    assert_eq!(iv.kind, NV_PARAM_OVERRIDE_I32);
    assert_eq!(iv.as_i32(), nan_like_i32);
    assert_eq!(iv.values[1..], [0.0, 0.0, 0.0]);

    let neg_iv = NvParamOverride::i32(n, k, -42).sanitized();
    assert_eq!(neg_iv.as_i32(), -42);

    let unknown = NvParamOverride { node_id: n, kind: NV_PARAM_OVERRIDE_KIND_MAX + 1, key: k, values: [1.0; 4] }.sanitized();
    assert_eq!(unknown.values, [0.0; 4]);
}
