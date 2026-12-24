//! Integration tests verifying `#[derive(NvAbi)]` on real compiled types (both built-in
//! `nativeview-abi` descriptors and downstream structs, unions, and signed/unsigned enums).

use core::mem::{offset_of, size_of};

use nativeview_abi::host::NvHostStatus;
use nativeview_abi::schema::{
    core_abi_descriptor, runtime_abi_descriptor, AbiFileDescriptor, AbiItemDescriptor, AbiRecordDescriptor,
    NvAliasSchema, NvEnumSchema, NvSchema, NvStructSchema, NvUnionSchema, NvVtableSchema,
};
use nativeview_abi::{
    InteractionEvent, NodeId, NvAbi, NvBufferSlice, NvEvent, NvRuntimeApi, NvSceneView,
    NvSurfaceApi, NvValueData, ReprEnum,
};

/// Custom aligned POD struct exercising all `#[nativeview_abi(...)]` struct & field options.
/// Line 2 with "quotes" and `backticks`.
#[repr(C, align(16))]
#[derive(Clone, Copy, NvAbi)]
#[nativeview_abi(name = "CustomAlignedPod", size = 32, align = 16)]
struct LocalPod {
    #[nativeview_abi(offset = 0, doc = "Explicit doc override")]
    pub tag: u32,
    #[nativeview_abi(offset = 4)]
    pub pad: [u8; 4],
    #[nativeview_abi(offset = 8, c_type = "const void*")]
    pub raw_ptr: *const core::ffi::c_void,
    #[nativeview_abi(offset = 16)]
    pub payload: [u64; 2],
}

#[repr(C)]
#[derive(Clone, Copy, NvAbi)]
#[nativeview_abi(size = 8)]
union LocalUnion {
    pub as_u64: u64,
    pub as_f64: f64,
    pub as_bytes: [u8; 8],
}

#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq, NvAbi)]
#[nativeview_abi(name = "LocalSignedCode", c_prefix = "LOCAL_ERR_", dart_fallback = "Unknown")]
enum LocalSigned {
    Ok = 0,
    Unknown = -1,
    CustomHigh = 0x100,
}

#[test]
fn derive_nv_abi_handles_downstream_struct_union_and_signed_enum() {
    let s = <LocalPod as NvStructSchema>::SCHEMA;
    assert_eq!(s.name, "CustomAlignedPod");
    assert_eq!(s.size, size_of::<LocalPod>());
    assert_eq!(s.align, 16);
    assert_eq!(s.explicit_align, Some(16));
    assert_eq!(s.expected_size, Some(32));
    assert!(s.doc.unwrap().contains("\"quotes\""));
    assert_eq!(s.fields.len(), 4);
    assert_eq!(s.fields[0].offset, offset_of!(LocalPod, tag));
    assert_eq!(s.fields[0].doc, Some("Explicit doc override"));
    assert_eq!(s.fields[1].ty, "[u8; 4]");
    assert_eq!(s.fields[2].ty, "*const c_void");
    assert_eq!(s.fields[2].c_type, Some("const void*"));
    assert_eq!(s.fields[2].abi_type(), "const void*");
    assert_eq!(s.fields[3].offset, offset_of!(LocalPod, payload));

    let u = <LocalUnion as NvUnionSchema>::SCHEMA;
    assert_eq!(u.name, "LocalUnion");
    assert_eq!(u.size, 8);
    assert_eq!(u.fields.len(), 3);
    assert!(u.fields.iter().all(|f| f.offset == 0));

    let e = <LocalSigned as NvEnumSchema>::SCHEMA;
    assert_eq!(e.name, "LocalSignedCode");
    assert_eq!(e.repr, "i32");
    assert_eq!(e.c_prefix, Some("LOCAL_ERR_"));
    assert_eq!(e.dart_fallback, Some("Unknown"));
    assert_eq!(e.variants.len(), 3);
    assert_eq!(e.variants[0].value, 0);
    assert_eq!(e.variants[1].value, -1);
    assert_eq!(e.variants[2].value, 256);

    assert_eq!(<LocalPod as NvSchema>::ITEM, AbiItemDescriptor::Struct(s));
    assert_eq!(<LocalUnion as NvSchema>::ITEM, AbiItemDescriptor::Union(u));
    assert_eq!(<LocalSigned as NvSchema>::ITEM, AbiItemDescriptor::Enum(e));
}

/// Hosts get every constant by name, so a repeated one would silently win or lose.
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
        .any(|c| c.name == "NV_EVENT_FLAG_TARGET_LOCAL_NORM"));
    assert_eq!(core.aliases.len(), 16);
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
    assert_eq!(core.callbacks.len(), 22);
    assert!(core.callbacks.iter().any(|cb| cb.name == "NvSurfaceWakeFn"));
    assert!(core
        .callbacks
        .iter()
        .any(|cb| cb.name == "NvDirectSurfaceTeardownFn"));
    assert_eq!(core.enums.len(), 20);
    assert_eq!(core.records.len(), 29);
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
    assert_eq!(core.vtables.len(), 8);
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
        .any(|c| c.name == "NV_TEXT_RUN_SIZE" && c.value == 72));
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
    assert_eq!(rt.callbacks.len(), 29);
    assert_eq!(rt.enums.len(), 2);
    assert_eq!(rt.records.len(), 29);
    assert!(rt.records.iter().any(|r| matches!(
        r,
        AbiRecordDescriptor::Struct(s) if s.name == "NvTickHookVtable" && s.size == 128
    )));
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
    assert_eq!(rt.vtables[0].methods.len(), 63);
    assert_eq!(rt.vtables[0].methods[54].name, "set_gesture_settings");
    assert_eq!(rt.vtables[0].methods[55].name, "set_reduced_motion");
    assert_eq!(rt.vtables[0].methods[56].name, "add_tick_hook");
    assert_eq!(rt.vtables[0].methods[57].name, "remove_tick_hook");
    assert_eq!(rt.vtables[0].methods[58].name, "set_leaf_measurer");
    assert_eq!(rt.vtables[0].methods[59].name, "set_compositor_anim_caps");
    assert_eq!(rt.vtables[0].methods[60].name, "invoke_host_service");
    assert_eq!(rt.vtables[0].methods[61].name, "cancel_host_request");
    assert_eq!(rt.vtables[0].methods[62].name, "set_host_event_callback");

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

#[repr(i8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, ReprEnum)]
enum MinI8 {
    Min = -128,
    Zero = 0,
    Max = 127,
}

#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, ReprEnum)]
enum MinI32 {
    Min = -2147483648,
    NegOne = -1,
    Max = 2147483647,
}

#[repr(i64)]
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, ReprEnum)]
#[repr_enum(fallback = r#type)]
enum MinI64Raw {
    Min = -9223372036854775808,
    r#type = 0,
    r#match = 9223372036854775807,
}

#[repr(C)]
#[derive(Clone, Copy, NvAbi)]
#[nativeview_abi(vtable)]
struct RawIdentVtable {
    pub r#match: Option<unsafe extern "C" fn(r#type: u32, r#fn: *const u8) -> i32>,
}

#[test]
fn repr_enum_signed_min_boundaries_and_raw_idents_round_trip() {
    assert_eq!(MinI8::COUNT, 3);
    assert_eq!(MinI8::ALL, [MinI8::Min, MinI8::Zero, MinI8::Max]);
    assert_eq!(MinI8::Min.as_i8(), i8::MIN);
    assert_eq!(MinI8::try_from_i8(i8::MIN), Some(MinI8::Min));
    assert_eq!(MinI8::try_from_i8(i8::MAX), Some(MinI8::Max));
    assert_eq!(MinI8::try_from_i8(1), None);

    assert_eq!(MinI32::Min.as_i32(), i32::MIN);
    assert_eq!(MinI32::try_from_i32(i32::MIN), Some(MinI32::Min));
    assert_eq!(MinI32::try_from_i32(-1), Some(MinI32::NegOne));
    assert_eq!(MinI32::try_from_i32(i32::MAX), Some(MinI32::Max));
    assert_eq!(MinI32::try_from_i32(42), None);

    assert_eq!(MinI64Raw::COUNT, 3);
    assert_eq!(
        MinI64Raw::ALL,
        [MinI64Raw::Min, MinI64Raw::r#type, MinI64Raw::r#match]
    );
    assert_eq!(MinI64Raw::Min.as_i64(), i64::MIN);
    assert_eq!(MinI64Raw::try_from_i64(i64::MIN), Some(MinI64Raw::Min));
    assert_eq!(MinI64Raw::try_from_i64(0), Some(MinI64Raw::r#type));
    assert_eq!(MinI64Raw::try_from_i64(i64::MAX), Some(MinI64Raw::r#match));
    assert_eq!(MinI64Raw::try_from_i64(99), None);
    assert_eq!(MinI64Raw::from_i64(99), MinI64Raw::r#type);

    let vt = <RawIdentVtable as NvVtableSchema>::SCHEMA;
    assert_eq!(vt.methods.len(), 1);
    assert_eq!(vt.methods[0].name, "match");
    assert!(vt.methods[0].optional);
    assert_eq!(vt.methods[0].params.len(), 2);
    assert_eq!(vt.methods[0].params[0].name, "type");
    assert_eq!(vt.methods[0].params[0].ty, "u32");
    assert_eq!(vt.methods[0].params[1].name, "fn");
    assert_eq!(vt.methods[0].params[1].ty, "*const u8");
    assert_eq!(vt.methods[0].return_type, "i32");
}

#[test]
fn schema_hash_is_sensitive_to_every_abi_category_mutation() {
    use nativeview_abi::schema::{
        hash_abi_descriptor_into, AbiAliasDescriptor, AbiCallbackDescriptor, AbiConstDescriptor,
        AbiEnumDescriptor, AbiEnumVariantDescriptor, AbiFieldDescriptor, AbiFileDescriptor,
        AbiMethodDescriptor, AbiParamDescriptor, AbiStructDescriptor, AbiVtableDescriptor,
    };
    use nativeview_abi::Xxh64Hasher;

    let hash_desc = |d: &AbiFileDescriptor| -> u64 {
        let mut h = Xxh64Hasher::new(0);
        hash_abi_descriptor_into(&mut h, d);
        h.digest()
    };

    let base_core = core_abi_descriptor();
    let base_h = hash_desc(&base_core);

    // 1. Namespace mutation
    let mut ns_mut = base_core;
    ns_mut.namespace = Some("DifferentNamespace");
    assert_ne!(hash_desc(&ns_mut), base_h, "namespace must affect hash");

    // 2. Const value mutation
    let mut consts = base_core.consts.to_vec();
    consts[0] = AbiConstDescriptor {
        value: consts[0].value.wrapping_add(1),
        ..consts[0]
    };
    let mut const_mut = base_core;
    const_mut.consts = Box::leak(consts.into_boxed_slice());
    assert_ne!(hash_desc(&const_mut), base_h, "const value must affect hash");

    // 3. Alias target mutation
    let mut aliases = base_core.aliases.to_vec();
    aliases[0] = AbiAliasDescriptor {
        target: "u64",
        ..aliases[0]
    };
    let mut alias_mut = base_core;
    alias_mut.aliases = Box::leak(aliases.into_boxed_slice());
    assert_ne!(hash_desc(&alias_mut), base_h, "alias target must affect hash");

    // 4. Callback param & return mutations
    let mut cbs = base_core.callbacks.to_vec();
    let mut cb_params = cbs[0].params.to_vec();
    cb_params[0] = AbiParamDescriptor {
        ty: "u64",
        ..cb_params[0]
    };
    cbs[0] = AbiCallbackDescriptor {
        params: Box::leak(cb_params.into_boxed_slice()),
        ..cbs[0]
    };
    let mut cb_param_mut = base_core;
    cb_param_mut.callbacks = Box::leak(cbs.into_boxed_slice());
    assert_ne!(
        hash_desc(&cb_param_mut),
        base_h,
        "callback param type must affect hash"
    );

    let mut cbs_ret = base_core.callbacks.to_vec();
    cbs_ret[0] = AbiCallbackDescriptor {
        return_type: "u64",
        ..cbs_ret[0]
    };
    let mut cb_ret_mut = base_core;
    cb_ret_mut.callbacks = Box::leak(cbs_ret.into_boxed_slice());
    assert_ne!(
        hash_desc(&cb_ret_mut),
        base_h,
        "callback return type must affect hash"
    );

    // 5. Enum discriminant mutation
    let mut enums = base_core.enums.to_vec();
    let mut vars = enums[0].variants.to_vec();
    vars[0] = AbiEnumVariantDescriptor {
        value: vars[0].value + 99,
        ..vars[0]
    };
    enums[0] = AbiEnumDescriptor {
        variants: Box::leak(vars.into_boxed_slice()),
        ..enums[0]
    };
    let mut enum_mut = base_core;
    enum_mut.enums = Box::leak(enums.into_boxed_slice());
    assert_ne!(
        hash_desc(&enum_mut),
        base_h,
        "enum discriminant must affect hash"
    );

    // 6. Struct field type, expected_offset, and explicit_align mutations
    let mut recs = base_core.records.to_vec();
    let AbiRecordDescriptor::Struct(first_s) = recs[0] else {
        panic!("expected struct record at index 0");
    };
    let mut fields = first_s.fields.to_vec();
    fields[0] = AbiFieldDescriptor {
        ty: "*mut u8",
        ..fields[0]
    };
    recs[0] = AbiRecordDescriptor::Struct(AbiStructDescriptor {
        fields: Box::leak(fields.into_boxed_slice()),
        ..first_s
    });
    let mut field_ty_mut = base_core;
    field_ty_mut.records = Box::leak(recs.into_boxed_slice());
    assert_ne!(
        hash_desc(&field_ty_mut),
        base_h,
        "struct field type must affect hash"
    );

    let mut recs_off = base_core.records.to_vec();
    let mut fields_off = first_s.fields.to_vec();
    fields_off[0] = AbiFieldDescriptor {
        expected_offset: Some(8),
        ..fields_off[0]
    };
    recs_off[0] = AbiRecordDescriptor::Struct(AbiStructDescriptor {
        fields: Box::leak(fields_off.into_boxed_slice()),
        ..first_s
    });
    let mut field_off_mut = base_core;
    field_off_mut.records = Box::leak(recs_off.into_boxed_slice());
    assert_ne!(
        hash_desc(&field_off_mut),
        base_h,
        "struct field expected_offset must affect hash"
    );

    let mut recs_al = base_core.records.to_vec();
    recs_al[0] = AbiRecordDescriptor::Struct(AbiStructDescriptor {
        explicit_align: Some(16),
        ..first_s
    });
    let mut align_mut = base_core;
    align_mut.records = Box::leak(recs_al.into_boxed_slice());
    assert_ne!(
        hash_desc(&align_mut),
        base_h,
        "struct explicit_align must affect hash"
    );

    // 7. Vtable slot order, optionality, and signature mutations
    let rt = runtime_abi_descriptor();
    let rt_h = hash_desc(&rt);
    let mut vts_order = rt.vtables.to_vec();
    let mut methods_order = vts_order[0].methods.to_vec();
    methods_order.swap(0, 1);
    vts_order[0] = AbiVtableDescriptor {
        methods: Box::leak(methods_order.into_boxed_slice()),
        ..vts_order[0]
    };
    let mut vt_order_mut = rt;
    vt_order_mut.vtables = Box::leak(vts_order.into_boxed_slice());
    assert_ne!(
        hash_desc(&vt_order_mut),
        rt_h,
        "vtable slot order must affect hash"
    );

    let mut vts_opt = rt.vtables.to_vec();
    let mut methods_opt = vts_opt[0].methods.to_vec();
    methods_opt[0] = AbiMethodDescriptor {
        optional: !methods_opt[0].optional,
        ..methods_opt[0]
    };
    vts_opt[0] = AbiVtableDescriptor {
        methods: Box::leak(methods_opt.into_boxed_slice()),
        ..vts_opt[0]
    };
    let mut vt_opt_mut = rt;
    vt_opt_mut.vtables = Box::leak(vts_opt.into_boxed_slice());
    assert_ne!(
        hash_desc(&vt_opt_mut),
        rt_h,
        "vtable slot optionality must affect hash"
    );

    let mut vts_sig = rt.vtables.to_vec();
    let mut methods_sig = vts_sig[0].methods.to_vec();
    methods_sig[0] = AbiMethodDescriptor {
        return_type: "u64",
        ..methods_sig[0]
    };
    vts_sig[0] = AbiVtableDescriptor {
        methods: Box::leak(methods_sig.into_boxed_slice()),
        ..vts_sig[0]
    };
    let mut vt_sig_mut = rt;
    vt_sig_mut.vtables = Box::leak(vts_sig.into_boxed_slice());
    assert_ne!(
        hash_desc(&vt_sig_mut),
        rt_h,
        "vtable slot signature must affect hash"
    );

    // 8. Core hash chained into Runtime hash (reconstructs exact `NV_RUNTIME_SCHEMA_HASH`)
    let rt_tag = "nv.runtime_abi.v2";
    let mut rt_hasher_actual = Xxh64Hasher::new(0);
    rt_hasher_actual.update_u64(rt_tag.len() as u64);
    rt_hasher_actual.update(rt_tag.as_bytes());
    rt_hasher_actual.update_u64(nativeview_abi::NV_CORE_ABI_SCHEMA_HASH);
    hash_abi_descriptor_into(&mut rt_hasher_actual, &rt);
    nativeview_abi::SceneFact::hash_registry_into(&mut rt_hasher_actual);
    assert_eq!(
        rt_hasher_actual.digest(),
        nativeview_abi::NV_RUNTIME_SCHEMA_HASH,
        "reconstructed runtime hash must match NV_RUNTIME_SCHEMA_HASH"
    );

    let mut rt_hasher_perturbed = Xxh64Hasher::new(0);
    rt_hasher_perturbed.update_u64(rt_tag.len() as u64);
    rt_hasher_perturbed.update(rt_tag.as_bytes());
    rt_hasher_perturbed.update_u64(nativeview_abi::NV_CORE_ABI_SCHEMA_HASH ^ 1);
    hash_abi_descriptor_into(&mut rt_hasher_perturbed, &rt);
    nativeview_abi::SceneFact::hash_registry_into(&mut rt_hasher_perturbed);
    assert_ne!(
        rt_hasher_perturbed.digest(),
        nativeview_abi::NV_RUNTIME_SCHEMA_HASH,
        "perturbing NV_CORE_ABI_SCHEMA_HASH must change NV_RUNTIME_SCHEMA_HASH"
    );
}
