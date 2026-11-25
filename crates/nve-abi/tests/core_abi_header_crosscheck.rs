//! Cross-check tests verifying that Rust ABI definitions in `crates/nve-abi/src/{ffi,value,codec,events}.rs`
//! (enum discriminants, constants, 64-bit struct/union sizes, field offsets, and schema hash)
//! match the checked-in generated `cxx/nve-fabric-bridge/include/nve_abi.h` and its sibling targets.

use std::mem::{offset_of, size_of};
use std::path::Path;

use nve_abi::codec::Opcode;
use nve_abi::{
    encode_events, ComponentKind, EventPayload, NativeEvent, NativeEventKind, NveBufferSlice,
    NveComponentApi, NveDevApi, NveDirectEvent, NveEventBatch, NveFrameStats,
    NveGestureDisposition, NveIntrinsicSize, NveLayoutApi, NveMapEntry, NveSizeConstraints,
    NveStrSlice, NveSurfaceApi, NveSurfaceConfig, NveValue, NveValueArray, NveValueData,
    NveValueMap, NveValueTag, NVE_ABI_MAGIC, NVE_ABI_VERSION, NVE_BIN_VALUE_MAX_DEPTH,
    NVE_IFACE_COMPONENT, NVE_IFACE_DEV, NVE_IFACE_LAYOUT, NVE_IFACE_SURFACE, ROOT_NODE_ID,
};

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
}

fn read_checked_in_c_header() -> String {
    let path = repo_root().join("cxx/nve-fabric-bridge/include/nve_abi.h");
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed reading {}: {e}", path.display()))
}

fn parse_c_define_u64(header: &str, macro_name: &str) -> u64 {
    let prefix = format!("#define {macro_name} ");
    let line = header
        .lines()
        .find(|l| l.starts_with(&prefix))
        .unwrap_or_else(|| panic!("missing `#define {macro_name}` in nve_abi.h"));
    let rest = line[prefix.len()..].trim();
    let token = rest
        .split_whitespace()
        .next()
        .unwrap_or_else(|| panic!("empty macro value for {macro_name}"));
    parse_c_int_literal(token)
}

fn parse_c_enum_value(header: &str, variant_name: &str) -> u64 {
    let needle = format!("  {variant_name} = ");
    let line = header
        .lines()
        .find(|l| l.starts_with(&needle))
        .unwrap_or_else(|| panic!("missing enum variant `{variant_name}` in nve_abi.h"));
    let rest = line[needle.len()..].trim().trim_end_matches(',');
    parse_c_int_literal(rest)
}

fn parse_c_int_literal(token: &str) -> u64 {
    let stripped = token
        .trim_end_matches("ULL")
        .trim_end_matches("ull")
        .trim_end_matches('U')
        .trim_end_matches('u');
    if let Some(hex) = stripped
        .strip_prefix("0x")
        .or_else(|| stripped.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16)
            .unwrap_or_else(|e| panic!("invalid hex literal `{token}`: {e}"))
    } else {
        stripped
            .parse::<u64>()
            .unwrap_or_else(|e| panic!("invalid decimal literal `{token}`: {e}"))
    }
}

#[test]
fn rust_constants_and_enums_match_checked_in_c_header() {
    let h = read_checked_in_c_header();

    // Scalar wire & interface constants
    assert_eq!(parse_c_define_u64(&h, "NVE_ABI_MAGIC"), NVE_ABI_MAGIC as u64);
    assert_eq!(
        parse_c_define_u64(&h, "NVE_ABI_VERSION"),
        NVE_ABI_VERSION as u64
    );
    assert_eq!(
        parse_c_define_u64(&h, "NVE_ROOT_NODE_ID"),
        ROOT_NODE_ID as u64
    );
    assert_eq!(
        parse_c_define_u64(&h, "NVE_IFACE_SURFACE"),
        NVE_IFACE_SURFACE as u64
    );
    assert_eq!(
        parse_c_define_u64(&h, "NVE_IFACE_LAYOUT"),
        NVE_IFACE_LAYOUT as u64
    );
    assert_eq!(
        parse_c_define_u64(&h, "NVE_IFACE_COMPONENT"),
        NVE_IFACE_COMPONENT as u64
    );
    assert_eq!(parse_c_define_u64(&h, "NVE_IFACE_DEV"), NVE_IFACE_DEV as u64);
    assert_eq!(
        parse_c_define_u64(&h, "NVE_BIN_VALUE_MAX_DEPTH"),
        NVE_BIN_VALUE_MAX_DEPTH as u64
    );

    // Opcode discriminants
    let opcodes = [
        ("NVE_OP_CREATE_NODE", Opcode::CreateNode as u64),
        ("NVE_OP_REMOVE_NODE", Opcode::RemoveNode as u64),
        ("NVE_OP_SET_CHILDREN", Opcode::SetChildren as u64),
        ("NVE_OP_SET_TEXT", Opcode::SetText as u64),
        ("NVE_OP_SET_LAYOUT", Opcode::SetLayout as u64),
        ("NVE_OP_SET_STYLE", Opcode::SetStyle as u64),
        ("NVE_OP_SET_RAW_PROP", Opcode::SetRawProp as u64),
        ("NVE_OP_SET_EVENT_MASK", Opcode::SetEventMask as u64),
        ("NVE_OP_DISPATCH_COMMAND", Opcode::DispatchCommand as u64),
        ("NVE_OP_COMMIT", Opcode::Commit as u64),
    ];
    for (c_name, rust_val) in opcodes {
        assert_eq!(parse_c_enum_value(&h, c_name), rust_val, "opcode {c_name}");
    }

    // ComponentKind discriminants
    let comps = [
        ("NVE_COMP_ROOT", ComponentKind::Root as u64),
        ("NVE_COMP_VIEW", ComponentKind::View as u64),
        ("NVE_COMP_TEXT", ComponentKind::Text as u64),
        ("NVE_COMP_SCROLL_VIEW", ComponentKind::ScrollView as u64),
        ("NVE_COMP_IMAGE", ComponentKind::Image as u64),
        ("NVE_COMP_TEXT_INPUT", ComponentKind::TextInput as u64),
        ("NVE_COMP_PRESSABLE", ComponentKind::Pressable as u64),
        ("NVE_COMP_SKIA_CANVAS", ComponentKind::SkiaCanvas as u64),
        ("NVE_COMP_CUSTOM", ComponentKind::Custom as u64),
    ];
    for (c_name, rust_val) in comps {
        assert_eq!(parse_c_enum_value(&h, c_name), rust_val, "comp {c_name}");
    }

    // NveGestureDisposition discriminants
    let gestures = [
        ("NVE_GESTURE_CLAIM", NveGestureDisposition::Claim as u64),
        (
            "NVE_GESTURE_PASS_THROUGH",
            NveGestureDisposition::PassThrough as u64,
        ),
        (
            "NVE_GESTURE_DEFER_TO_PARENT",
            NveGestureDisposition::DeferToParent as u64,
        ),
    ];
    for (c_name, rust_val) in gestures {
        assert_eq!(
            parse_c_enum_value(&h, c_name),
            rust_val,
            "gesture {c_name}"
        );
    }

    // NveValueTag discriminants
    let val_tags = [
        ("NVE_VAL_NULL", NveValueTag::Null as u64),
        ("NVE_VAL_BOOL", NveValueTag::Bool as u64),
        ("NVE_VAL_I64", NveValueTag::I64 as u64),
        ("NVE_VAL_F64", NveValueTag::F64 as u64),
        ("NVE_VAL_STR", NveValueTag::Str as u64),
        ("NVE_VAL_BYTES", NveValueTag::Bytes as u64),
        ("NVE_VAL_ARRAY", NveValueTag::Array as u64),
        ("NVE_VAL_MAP", NveValueTag::Map as u64),
    ];
    for (c_name, rust_val) in val_tags {
        assert_eq!(parse_c_enum_value(&h, c_name), rust_val, "val {c_name}");
    }

    // NativeEventKind discriminants
    let event_kinds = [
        ("NVE_EVENT_PRESS", NativeEventKind::Press as u64),
        ("NVE_EVENT_LONG_PRESS", NativeEventKind::LongPress as u64),
        ("NVE_EVENT_SCROLL", NativeEventKind::Scroll as u64),
        ("NVE_EVENT_TEXT_CHANGE", NativeEventKind::TextChange as u64),
        ("NVE_EVENT_FOCUS", NativeEventKind::Focus as u64),
        ("NVE_EVENT_BLUR", NativeEventKind::Blur as u64),
        ("NVE_EVENT_LAYOUT", NativeEventKind::Layout as u64),
        ("NVE_EVENT_CUSTOM", NativeEventKind::Custom as u64),
    ];
    for (c_name, rust_val) in event_kinds {
        assert_eq!(
            parse_c_enum_value(&h, c_name),
            rust_val,
            "event kind {c_name}"
        );
    }

    // EventPayload wire tags verified via real `encode_events` output
    let payload_samples = [
        ("NVE_EVENT_PAYLOAD_EMPTY", EventPayload::Empty),
        (
            "NVE_EVENT_PAYLOAD_POINT",
            EventPayload::Point { x: 1.0, y: 2.0 },
        ),
        (
            "NVE_EVENT_PAYLOAD_SCROLL",
            EventPayload::Scroll {
                x: 0.0,
                y: 1.0,
                content_width: 10.0,
                content_height: 20.0,
            },
        ),
        ("NVE_EVENT_PAYLOAD_TEXT", EventPayload::Text("hi".into())),
        (
            "NVE_EVENT_PAYLOAD_LAYOUT",
            EventPayload::Layout {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 20.0,
            },
        ),
        (
            "NVE_EVENT_PAYLOAD_CUSTOM",
            EventPayload::Custom {
                name: "x".into(),
                data: vec![],
            },
        ),
    ];
    for (c_name, payload) in payload_samples {
        let encoded = encode_events(&[NativeEvent {
            surface_id: 1,
            node_id: 2,
            timestamp_us: 3,
            kind: NativeEventKind::Custom,
            payload,
        }]);
        // Wire layout: [count:4][surface_id:4][node_id:4][timestamp_us:8][kind:1][payload_tag:1]
        let wire_tag = encoded[21] as u64;
        assert_eq!(
            parse_c_enum_value(&h, c_name),
            wire_tag,
            "payload tag {c_name}"
        );
    }
}

#[cfg(target_pointer_width = "64")]
#[test]
fn rust_struct_sizes_and_offsets_match_c_header_static_asserts() {
    let h = read_checked_in_c_header();

    let size_checks = [
        ("NveBufferSlice", size_of::<NveBufferSlice>()),
        ("NveStrSlice", size_of::<NveStrSlice>()),
        ("NveValueArray", size_of::<NveValueArray>()),
        ("NveValueMap", size_of::<NveValueMap>()),
        ("NveValueData", size_of::<NveValueData>()),
        ("NveValue", size_of::<NveValue>()),
        ("NveMapEntry", size_of::<NveMapEntry>()),
        ("NveDirectEvent", size_of::<NveDirectEvent>()),
        ("NveEventBatch", size_of::<NveEventBatch>()),
        ("NveSurfaceConfig", size_of::<NveSurfaceConfig>()),
        ("NveFrameStats", size_of::<NveFrameStats>()),
        ("NveSizeConstraints", size_of::<NveSizeConstraints>()),
        ("NveIntrinsicSize", size_of::<NveIntrinsicSize>()),
        ("NveSurfaceApi", size_of::<NveSurfaceApi>()),
        ("NveLayoutApi", size_of::<NveLayoutApi>()),
        ("NveComponentApi", size_of::<NveComponentApi>()),
        ("NveDevApi", size_of::<NveDevApi>()),
    ];
    for (name, rust_size) in size_checks {
        let needle = format!("sizeof({name}) == {rust_size},");
        assert!(
            h.contains(&needle),
            "nve_abi.h missing matching 64-bit size assert `{needle}`"
        );
    }

    let offset_checks = [
        ("NveBufferSlice", "ptr", offset_of!(NveBufferSlice, ptr)),
        ("NveBufferSlice", "len", offset_of!(NveBufferSlice, len)),
        ("NveStrSlice", "ptr", offset_of!(NveStrSlice, ptr)),
        ("NveStrSlice", "len", offset_of!(NveStrSlice, len)),
        ("NveValueArray", "ptr", offset_of!(NveValueArray, ptr)),
        ("NveValueArray", "len", offset_of!(NveValueArray, len)),
        ("NveValueMap", "ptr", offset_of!(NveValueMap, ptr)),
        ("NveValueMap", "len", offset_of!(NveValueMap, len)),
        ("NveValue", "tag", offset_of!(NveValue, tag)),
        ("NveValue", "data", offset_of!(NveValue, data)),
        ("NveMapEntry", "key", offset_of!(NveMapEntry, key)),
        ("NveMapEntry", "value", offset_of!(NveMapEntry, value)),
        ("NveDirectEvent", "surface_id", offset_of!(NveDirectEvent, surface_id)),
        ("NveDirectEvent", "node_id", offset_of!(NveDirectEvent, node_id)),
        ("NveDirectEvent", "timestamp_us", offset_of!(NveDirectEvent, timestamp_us)),
        ("NveDirectEvent", "kind", offset_of!(NveDirectEvent, kind)),
        ("NveDirectEvent", "payload_tag", offset_of!(NveDirectEvent, payload_tag)),
        ("NveDirectEvent", "name", offset_of!(NveDirectEvent, name)),
        ("NveDirectEvent", "x", offset_of!(NveDirectEvent, x)),
        ("NveDirectEvent", "y", offset_of!(NveDirectEvent, y)),
        ("NveDirectEvent", "width", offset_of!(NveDirectEvent, width)),
        ("NveDirectEvent", "height", offset_of!(NveDirectEvent, height)),
        ("NveDirectEvent", "text", offset_of!(NveDirectEvent, text)),
        ("NveDirectEvent", "value", offset_of!(NveDirectEvent, value)),
        ("NveEventBatch", "ptr", offset_of!(NveEventBatch, ptr)),
        ("NveEventBatch", "len", offset_of!(NveEventBatch, len)),
        ("NveSurfaceConfig", "surface_id", offset_of!(NveSurfaceConfig, surface_id)),
        ("NveSurfaceConfig", "width", offset_of!(NveSurfaceConfig, width)),
        ("NveSurfaceConfig", "height", offset_of!(NveSurfaceConfig, height)),
        ("NveSurfaceConfig", "scale_factor", offset_of!(NveSurfaceConfig, scale_factor)),
        ("NveFrameStats", "op_count", offset_of!(NveFrameStats, op_count)),
        ("NveFrameStats", "mutation_count", offset_of!(NveFrameStats, mutation_count)),
        ("NveFrameStats", "decode_us", offset_of!(NveFrameStats, decode_us)),
        ("NveFrameStats", "layout_us", offset_of!(NveFrameStats, layout_us)),
        ("NveFrameStats", "diff_us", offset_of!(NveFrameStats, diff_us)),
        ("NveFrameStats", "mount_us", offset_of!(NveFrameStats, mount_us)),
        ("NveSizeConstraints", "min_w", offset_of!(NveSizeConstraints, min_w)),
        ("NveSizeConstraints", "min_h", offset_of!(NveSizeConstraints, min_h)),
        ("NveSizeConstraints", "max_w", offset_of!(NveSizeConstraints, max_w)),
        ("NveSizeConstraints", "max_h", offset_of!(NveSizeConstraints, max_h)),
        ("NveIntrinsicSize", "width", offset_of!(NveIntrinsicSize, width)),
        ("NveIntrinsicSize", "height", offset_of!(NveIntrinsicSize, height)),
    ];
    for (ty, field, rust_offset) in offset_checks {
        let needle = format!("offsetof({ty}, {field}) == {rust_offset},");
        assert!(
            h.contains(&needle),
            "nve_abi.h missing matching 64-bit offset assert `{needle}`"
        );
    }
}

#[test]
fn core_abi_schema_hash_matches_across_all_checked_in_targets() {
    let root = repo_root();
    let c_header = read_checked_in_c_header();
    let hash = parse_c_define_u64(&c_header, "NVE_CORE_ABI_SCHEMA_HASH");
    assert_ne!(hash, 0, "NVE_CORE_ABI_SCHEMA_HASH must be non-zero");

    let hex_upper = format!("0x{hash:016X}");
    assert!(
        c_header.contains(&format!("#define NVE_CORE_ABI_SCHEMA_HASH {hex_upper}ULL")),
        "C header hash format mismatch"
    );

    let swift_header = std::fs::read_to_string(
        root.join("hosts/swiftui-kit/Sources/CNveAbi/include/nve_abi.h"),
    )
    .expect("read Swift nve_abi.h");
    assert_eq!(
        swift_header, c_header,
        "Swift nve_abi.h drifted from cxx/nve-fabric-bridge/include/nve_abi.h"
    );

    let dart = std::fs::read_to_string(
        root.join("hosts/flutter-plugin/lib/src/nve_core_abi_gen.dart"),
    )
    .expect("read Dart nve_core_abi_gen.dart");
    assert!(
        dart.contains(&format!("const int nveCoreAbiSchemaHash = {};", hash as i64)),
        "Dart signed schema hash mismatch"
    );
    assert!(
        dart.contains(&format!("const String nveCoreAbiSchemaHashHex = '{hex_upper}';")),
        "Dart hex schema hash mismatch"
    );

    let java = std::fs::read_to_string(
        root.join("hosts/android-shell/android-app/src/dev/nve/android/NveCoreAbi.java"),
    )
    .expect("read Java NveCoreAbi.java");
    assert!(
        java.contains(&format!(
            "public static final long NVE_CORE_ABI_SCHEMA_HASH = {hex_upper}L;"
        )),
        "Java schema hash mismatch"
    );

    let ts = std::fs::read_to_string(root.join("hosts/web-shell/nve_core_abi.ts"))
        .expect("read TS nve_core_abi.ts");
    assert!(
        ts.contains(&format!(
            "export const NVE_CORE_ABI_SCHEMA_HASH: bigint = {hex_upper}n;"
        )),
        "TypeScript schema hash mismatch"
    );
}
