//! Classification and default-collapsed disclosure for low-level wire/host-plumbing API symbols
//! (`Host Internals`) shared by the crate overview page, item method lists, and API sidebar.

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_ui::{Collapsible, CollapsibleSlots, use_theme};
use nativeview_view::{AnyView, Node, Text};

use crate::tokens::text;

/// Returns `true` when an API item name belongs to low-level wire codecs, C ABI frame/vtable
/// plumbing, or host registration helpers rather than app-developer APIs.
#[must_use]
pub(crate) fn is_host_internal_item(name: &str) -> bool {
    let leaf = name.rsplit("::").next().unwrap_or(name).trim_end_matches('!');
    let is_event_codec_suffix = |s: &str| {
        s.contains("_wire")
            || s.contains("_request")
            || s.contains("_response")
            || s.contains("_event")
            || s.ends_with("_changed")
            || s.ends_with("_detected")
            || s.ends_with("_interrupted")
            || s.ends_with("_progress")
            || s.ends_with("_error")
    };
    let is_wire_decoder = leaf.starts_with("decode_")
        && (leaf.starts_with("decode_camera_") || is_event_codec_suffix(leaf));
    let is_wire_emitter = leaf.starts_with("emit_")
        && (leaf.starts_with("emit_camera_") || is_event_codec_suffix(leaf));
    let is_web_host_export = leaf.starts_with("export_") && leaf.ends_with("_web_host");
    let is_nv_frame_fn = leaf.starts_with("NvFrame") && leaf.ends_with("Fn");

    is_wire_decoder
        || is_wire_emitter
        || is_web_host_export
        || is_nv_frame_fn
        || leaf.starts_with("NV_VIDEO_FRAME_")
        || leaf.ends_with("_wire_bridge")
        || leaf.contains("_host_ops")
        || (leaf.starts_with("Raw") && leaf.ends_with("Ops"))
        || leaf.ends_with("HostOps")
        || leaf.contains("_WIRE_")
        || leaf.ends_with("_WIRE")
        || leaf.ends_with("_SCHEMA_HASH")
        || leaf.ends_with("_REPR_C_LEN")
        || (leaf.starts_with("register_") && leaf.contains("_host"))
}

/// Returns `true` when an inherent method on `owner_name` is low-level host-ops wiring rather than
/// an app-developer method (e.g. `DirectCameraClient::from_static_ops`, `raw_ops`).
#[must_use]
pub(crate) fn is_host_internal_method(owner_name: &str, method_name: &str) -> bool {
    let owner_leaf = owner_name.rsplit("::").next().unwrap_or(owner_name);
    owner_leaf.starts_with("Direct")
        && owner_leaf.ends_with("Client")
        && matches!(
            method_name,
            "from_static_ops" | "from_owned_ops" | "from_env" | "raw_ops"
        )
}

/// Default-collapsed Stripe-style hairline disclosure for `Host Internals`.
pub(crate) fn host_internals_disclosure(
    test_id: &str,
    count: usize,
    subtitle: Option<&'static str>,
    default_open: bool,
    children: impl Fn() -> AnyView + 'static,
) -> AnyView {
    let trigger = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .gap(2.0)
                .padding_y(2.0),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0),
                )
                .child(Text("Host Internals").style(move || {
                    let theme = use_theme();
                    let size = if subtitle.is_some() {
                        theme.typography.ui.size
                    } else {
                        theme.typography.caption.size
                    };
                    text(size, 600, theme.text.secondary)
                }))
                .child(
                    Node::new()
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .padding_xy(6.0, 1.0)
                                .radius(999.0)
                                .bg(theme.surface.subtle)
                                .border(1.0, theme.border.default)
                        })
                        .child(Text(count.to_string()).style(move || {
                            let theme = use_theme();
                            text(theme.typography.caption.size, 600, theme.text.tertiary)
                                .font_family(theme.typography.code.family.css())
                        })),
                ),
        )
        .child(subtitle.map(|caption| {
            Text(caption).style(move || {
                let theme = use_theme();
                text(theme.typography.caption.size, 400, theme.text.tertiary)
            })
        }));

    let top_pad = if subtitle.is_some() { 14.0 } else { 8.0 };
    let slots = CollapsibleSlots {
        trigger: StyleSpec::from_owned(TypedStyle::new().bg(ColorRgba::TRANSPARENT)),
        content: if subtitle.is_none() {
            StyleSpec::from_owned(TypedStyle::new().padding(0.0))
        } else {
            StyleSpec::default()
        },
        ..Default::default()
    };
    let rule = Node::new().style(move || {
        let theme = use_theme();
        TypedStyle::new()
            .width_pct(100.0)
            .height_px(1.0)
            .bg(theme.border.default)
    });
    AnyView::new(
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(top_pad))
            .child(rule)
            .child(
                Collapsible::new(AnyView::new(trigger))
                    .default_open(default_open)
                    .test_id(test_id.to_owned())
                    .accessibility_label(format!("Host Internals ({count} items)"))
                    .slots(slots)
                    .nv_style(TypedStyle::new().width_pct(100.0))
                    .children(children),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::{is_host_internal_item, is_host_internal_method};

    #[test]
    fn classifies_host_internal_items_and_keeps_user_apis_primary() {
        for internal in [
            "decode_camera_event",
            "decode_camera_barcode_detected",
            "decode_camera_device_list_changed",
            "decode_camera_error",
            "decode_camera_interrupted",
            "decode_camera_recording_progress",
            "decode_camera_session_state_changed",
            "decode_camera_thermal_state_changed",
            "decode_camera_video_effects_changed",
            "spec::decode_camera_wire_reply",
            "decode_camera_request",
            "decode_camera_response",
            "decode_qr_luma_wire",
            "emit_camera_wire",
            "emit_camera_event_wire",
            "emit_camera_barcode_detected",
            "emit_camera_device_list_changed",
            "emit_camera_error",
            "emit_camera_interrupted",
            "emit_camera_recording_progress",
            "emit_camera_session_state_changed",
            "emit_camera_thermal_state_changed",
            "emit_camera_video_effects_changed",
            "export_camera_web_host!",
            "export_clipboard_web_host!",
            "spec::export_system_env_web_host!",
            "register_camera_wire_bridge",
            "box_camera_host_ops",
            "install_camera_host_ops",
            "camera_host_ops_v1",
            "RawCameraOps",
            "RawCameraHostOps",
            "NV_MOD_CAMERA_WIRE_VERSION",
            "NV_MOD_CAMERA_SCHEMA_HASH",
            "CAMERA_CAPABILITIES_REPR_C_LEN",
            "NvModCameraHostOps",
            "OwnedHostOps",
            "register_camera_host",
            "register_camera_host_ops",
            "NvFrameRetainFn",
            "NvFrameReleaseFn",
            "NvFrameMapCpuFn",
            "NvFrameUnmapCpuFn",
            "NV_VIDEO_FRAME_VERSION",
            "NV_VIDEO_FRAME_MAX_PLANES",
            "NV_VIDEO_FRAME_SIZE",
        ] {
            assert!(is_host_internal_item(internal), "expected internal: {internal}");
        }
        for primary in [
            // Public decoders / emitters must never be hidden as host internals.
            "nativeview-image::decode_png",
            "decode_png",
            "decode_base64",
            "decode_image_uri",
            "decode_qr_luma",
            "decode_frame_qr",
            "nativeview-clipboard::decode_cf_html",
            "decode_cf_html",
            "nativeview-tables::emit_box_shape",
            "emit_box_shape",
            "NvVideoFrame",
            "DirectCameraClient",
            "CameraSessionConfig",
            "CameraDeviceInfo",
            "CameraEvent",
            "CameraErrorCode",
            "CameraPreviewTable",
            "EVENT_DEVICE_LIST_CHANGED",
            "NV_MOD_CAMERA_SERVICE_ID",
            "select_device",
            "negotiate_format",
            "resolve_preview_transform",
            "MemoryCameraBackend",
            "view!",
        ] {
            assert!(!is_host_internal_item(primary), "expected primary: {primary}");
        }
    }

    #[test]
    fn classifies_direct_client_host_internal_methods_only() {
        for m in ["from_static_ops", "from_owned_ops", "from_env", "raw_ops"] {
            assert!(is_host_internal_method("DirectCameraClient", m), "{m}");
            assert!(is_host_internal_method("spec::DirectCameraClient", m), "{m}");
            assert!(!is_host_internal_method("CameraSessionConfig", m), "{m}");
        }
        for primary in [
            "new",
            "for_surface",
            "list_devices",
            "open_session",
            "take_photo",
            "stop_recording",
            "cancel",
        ] {
            assert!(
                !is_host_internal_method("DirectCameraClient", primary),
                "{primary}"
            );
        }
    }
}
