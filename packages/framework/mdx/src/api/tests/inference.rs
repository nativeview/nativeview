//! Type inference of code references: `use` trees, `let` typing at the statement's own level,
//! block scoping, shadowing, and test-double demotion.

use super::{camera, index, inline, refs};
use crate::api::ApiScope;

const CLIENT: &str = "/api/nativeview-camera/struct.DirectCameraClient";

fn targets_of<'a>(got: &'a [(String, String)], text: &str) -> Vec<&'a str> {
    got.iter()
        .filter(|(t, _)| t == text)
        .map(|(_, r)| r.as_str())
        .collect()
}

#[test]
fn use_crate_group_links_every_name_in_the_page_crate() {
    let idx = index();
    let got = refs(
        &idx,
        "use crate::{CameraPosition, DirectCameraClient};\nuse self::CameraDeviceInfo;",
        &camera(),
    );
    assert_eq!(
        targets_of(&got, "CameraPosition"),
        ["/api/nativeview-camera/enum.CameraPosition"]
    );
    assert_eq!(targets_of(&got, "DirectCameraClient"), [CLIENT]);
    assert_eq!(
        targets_of(&got, "CameraDeviceInfo"),
        ["/api/nativeview-camera/struct.CameraDeviceInfo"]
    );
    // Without a page crate, `crate::` names stay plain; foreign trees never link.
    let none = refs(&idx, "use crate::{CameraPosition};", &ApiScope::default());
    assert!(none.is_empty(), "{none:?}");
    let std = refs(&idx, "use std::{fmt, nativeview_camera};", &camera());
    assert!(std.is_empty(), "{std:?}");
}

#[test]
fn call_arguments_never_type_the_let_binding() {
    let idx = index();
    let src = "let session_id = camera.open_session(CameraSessionConfig { device_id: d })?;\n\
               let _ = session_id.device_id;";
    let got = refs(&idx, src, &camera());
    // Only the struct-literal field links; `session_id` is not a `CameraSessionConfig`.
    assert_eq!(
        targets_of(&got, "device_id"),
        ["/api/nativeview-camera/struct.CameraSessionConfig#field.device_id"],
        "{got:#?}"
    );
    // A struct literal at the statement's level does type it, and `[x; n]` does not end it.
    let got = refs(
        &idx,
        "let cfg = CameraSessionConfig { device_id: [0; 4] };\nlet _ = cfg.device_id;",
        &camera(),
    );
    assert_eq!(targets_of(&got, "device_id").len(), 2, "{got:#?}");
}

#[test]
fn bindings_are_block_scoped_and_shadowed_by_unknown_types() {
    let idx = index();
    let scoped = "let client = DirectCameraClient::new()?;\n\
                  { let caps = client.capabilities()?; let _ = caps.has_camera; }\n\
                  let _ = caps.has_camera;";
    let got = refs(&idx, scoped, &camera());
    assert_eq!(
        targets_of(&got, "has_camera"),
        ["/api/nativeview-camera/struct.CameraCapabilities#field.has_camera"],
        "{got:#?}"
    );
    let shadowed =
        "let caps = client.capabilities()?;\nlet caps = unknown();\nlet _ = caps.has_camera;";
    let got = refs(&idx, shadowed, &camera());
    assert!(targets_of(&got, "has_camera").is_empty(), "{got:#?}");
    // A parameter belongs to its function body only.
    let params = "fn f(backend: &MemoryCameraBackend) { backend.take_photo(1); }\n\
                  fn g() { backend.take_photo(2); }";
    let got = refs(&idx, params, &camera());
    assert_eq!(
        targets_of(&got, "take_photo"),
        [
            "/api/nativeview-camera/struct.MemoryCameraBackend#method.take_photo",
            "/api/nativeview-camera/struct.DirectCameraClient#method.take_photo",
        ],
        "{got:#?}"
    );
}

#[test]
fn escaped_quote_char_literal_keeps_later_tokens() {
    let idx = index();
    let got = refs(
        &idx,
        r"let q = '\''; let c = DirectCameraClient::list_devices(&c)?;",
        &camera(),
    );
    assert_eq!(targets_of(&got, "DirectCameraClient"), [CLIENT]);
    assert_eq!(
        targets_of(&got, "list_devices"),
        [format!("{CLIENT}#method.list_devices").as_str()]
    );
}

#[test]
fn test_doubles_rank_below_production_types_in_page_scope() {
    let idx = index();
    let route = "/modules/camera/testing";
    let page = crate::compile_document(
        route,
        "",
        "Swap in `MemoryCameraBackend`: `MemoryCameraBackend::new()` replaces the \
         `DirectCameraClient`.\n\n```rust\nlet backend = MemoryCameraBackend::new();\n```\n\n\
         Then `client.list_devices()` lists the cameras.\n",
    );
    let scope = idx.scope_for_page(route, &page.blocks);
    assert_eq!(scope.types.first(), Some(&1), "{scope:?}");
    let list = format!("{CLIENT}#method.list_devices");
    assert_eq!(
        inline(&idx, "client.list_devices()", &scope).as_deref(),
        Some(list.as_str())
    );
    let got = refs(&idx, "let devices = client.list_devices()?;", &scope);
    assert_eq!(targets_of(&got, "list_devices"), [list.as_str()]);
    // Without scope types the production owner is still the unique best one.
    assert_eq!(
        inline(&idx, "list_devices()", &camera()).as_deref(),
        Some(list.as_str())
    );
}

#[test]
fn bare_raw_ident_prefix_never_panics() {
    let idx = index();
    let _ = refs(&idx, "r#", &camera());
    let _ = refs(&idx, "r# + 1; r#match", &camera());
}

#[test]
fn struct_literal_named_shorthand_and_match_arm_fields_resolve() {
    let idx = index();
    let src = r#"
fn build(device_id: String, ok: bool) -> CameraSessionConfig {
    match ok {
        true => CameraSessionConfig {
            device_id,
            enable_video: true,
            enable_photo: true,
            ..CameraSessionConfig::default()
        },
        false => CameraSessionConfig {
            enable_photo: false,
            ..CameraSessionConfig::default()
        },
    }
}
"#;
    let got = refs(&idx, src, &camera());
    assert_eq!(
        targets_of(&got, "device_id"),
        ["/api/nativeview-camera/struct.CameraSessionConfig#field.device_id"],
        "{got:#?}"
    );
    assert_eq!(
        targets_of(&got, "enable_video"),
        ["/api/nativeview-camera/struct.CameraSessionConfig#field.enable_video"],
        "{got:#?}"
    );
    assert_eq!(
        targets_of(&got, "enable_photo"),
        [
            "/api/nativeview-camera/struct.CameraSessionConfig#field.enable_photo",
            "/api/nativeview-camera/struct.CameraSessionConfig#field.enable_photo",
        ],
        "{got:#?}"
    );
}

#[test]
fn field_access_chains_resolve_through_locals_indexing_and_nested_fields() {
    let idx = index();
    let src = r#"
fn inspect(client: &DirectCameraClient, photo: &CapturedPhoto) {
    let devices = client.list_devices().expect("devices");
    let device = &devices[0];
    let _ = (device.supports_raw, device.has_flash);
    let _ = (photo.file_path, photo.width, photo.device.supports_raw);
    let _ = client.capabilities().ok().unwrap().has_camera;
}
"#;
    let got = refs(&idx, src, &camera());
    assert_eq!(
        targets_of(&got, "supports_raw"),
        [
            "/api/nativeview-camera/struct.CameraDeviceInfo#field.supports_raw",
            "/api/nativeview-camera/struct.CameraDeviceInfo#field.supports_raw",
        ],
        "{got:#?}"
    );
    assert_eq!(
        targets_of(&got, "has_flash"),
        ["/api/nativeview-camera/struct.CameraDeviceInfo#field.has_flash"],
        "{got:#?}"
    );
    assert_eq!(
        targets_of(&got, "file_path"),
        ["/api/nativeview-camera/struct.CapturedPhoto#field.file_path"],
        "{got:#?}"
    );
    assert_eq!(
        targets_of(&got, "device"),
        ["/api/nativeview-camera/struct.CapturedPhoto#field.device"],
        "{got:#?}"
    );
    assert_eq!(
        targets_of(&got, "has_camera"),
        ["/api/nativeview-camera/struct.CameraCapabilities#field.has_camera"],
        "{got:#?}"
    );
}

#[test]
fn closure_and_pattern_bindings_propagate_types_in_scope() {
    let idx = index();
    let src = r#"
fn run(client: &DirectCameraClient, sid: u32) {
    client.take_photo(
        sid,
        Box::new(move |result| match result {
            Ok(photo) => {
                println!("{} {}", photo.file_path, photo.width);
            }
            Err(_) => {}
        }),
    );
    client.stop_recording(
        sid,
        Box::new(move |result| {
            if let Ok(video) = result {
                println!("{} {}", video.file_path, video.duration_ms);
            }
            let _ = video.duration_ms;
        }),
    );
    let devices = client.list_devices().unwrap();
    if let Some(dev) = devices.first() {
        let _ = dev.supports_raw;
    }
    let _ = dev.supports_raw;
    let Some(first_dev) = devices.first() else { return; };
    let _ = first_dev.has_flash;
    for d in &devices {
        let _ = d.position;
    }
}
"#;
    let got = refs(&idx, src, &camera());
    assert_eq!(
        targets_of(&got, "file_path"),
        [
            "/api/nativeview-camera/struct.CapturedPhoto#field.file_path",
            "/api/nativeview-camera/struct.RecordedVideo#field.file_path",
        ],
        "{got:#?}"
    );
    assert_eq!(
        targets_of(&got, "width"),
        ["/api/nativeview-camera/struct.CapturedPhoto#field.width"],
        "{got:#?}"
    );
    // `video` is block-scoped to the `if let Ok(video)` body, so the trailing access stays plain.
    assert_eq!(
        targets_of(&got, "duration_ms"),
        ["/api/nativeview-camera/struct.RecordedVideo#field.duration_ms"],
        "{got:#?}"
    );
    // `dev` is block-scoped to `if let Some(dev)`, while `first_dev` lives in the outer block.
    assert_eq!(
        targets_of(&got, "supports_raw"),
        ["/api/nativeview-camera/struct.CameraDeviceInfo#field.supports_raw"],
        "{got:#?}"
    );
    assert_eq!(
        targets_of(&got, "has_flash"),
        ["/api/nativeview-camera/struct.CameraDeviceInfo#field.has_flash"],
        "{got:#?}"
    );
    assert_eq!(
        targets_of(&got, "position"),
        ["/api/nativeview-camera/struct.CameraDeviceInfo#field.position"],
        "{got:#?}"
    );
}

#[test]
fn prose_inline_calls_with_arguments_resolve_methods_and_functions() {
    let idx = index();
    assert_eq!(
        inline(&idx, "can_start_recording(available_bytes)", &camera()).as_deref(),
        Some("/api/nativeview-camera/struct.DiskSpacePolicy#method.can_start_recording")
    );
    assert_eq!(
        inline(&idx, "set_zoom(2.0)", &camera()).as_deref(),
        Some("/api/nativeview-camera/struct.DirectCameraClient#method.set_zoom")
    );
    assert_eq!(
        inline(&idx, "DirectCameraClient::set_zoom(sid, 2.0)", &camera()).as_deref(),
        Some("/api/nativeview-camera/struct.DirectCameraClient#method.set_zoom")
    );
    assert_eq!(
        inline(&idx, "select_device(&devices, CameraPosition::Back)", &camera()).as_deref(),
        Some("/api/nativeview-camera/fn.select_device")
    );
    // Wrapper expressions with ignored outer names still link their inner API type.
    assert_eq!(
        inline(&idx, "Ok(CameraPosition::Back)", &camera()).as_deref(),
        Some("/api/nativeview-camera/enum.CameraPosition")
    );
}

#[test]
fn match_arm_body_some_never_binds_scrutinee_type() {
    let idx = index();
    let src = r#"
fn inspect(client: &DirectCameraClient, sid: u32, other: UnknownType) {
    client.take_photo(
        sid,
        Box::new(move |res| {
            let _ = match res {
                Ok(p) => {
                    let _ = p.file_path;
                    Some(other)
                }
                Err(_) => None,
            };
            let _ = match res {
                Ok(p) => (p.width, Some(other), other.file_path),
                Err(_) => (0, None, String::new()),
            };
            let _ = other.file_path;
        }),
    );
}
"#;
    let got = refs(&idx, src, &camera());
    // Only `p.file_path` and `p.width` bind to `CapturedPhoto`; `other.file_path` stays unlinked.
    assert_eq!(
        targets_of(&got, "file_path"),
        ["/api/nativeview-camera/struct.CapturedPhoto#field.file_path"],
        "{got:#?}"
    );
    assert_eq!(
        targets_of(&got, "width"),
        ["/api/nativeview-camera/struct.CapturedPhoto#field.width"],
        "{got:#?}"
    );
}

#[test]
fn nested_closures_inside_callback_do_not_inherit_outer_callback_type() {
    let idx = index();
    let src = r#"
fn run(client: &DirectCameraClient, sid: u32, items: &[UnknownItem]) {
    client.take_photo(
        sid,
        Box::new(move |res| {
            let _ = items.iter().map(|item| (item.file_path, item.width));
            let f = |local| local.file_path;
            let _ = f;
            if let Ok(photo) = res {
                let _ = photo.file_path;
            }
        }),
    );
    client.take_photo(
        sid,
        Box::new(|res| items.iter().map(|item| item.file_path)),
    );
}
"#;
    let got = refs(&idx, src, &camera());
    // Only `photo.file_path` inside the direct `|res|` callback links to `CapturedPhoto`.
    assert_eq!(
        targets_of(&got, "file_path"),
        ["/api/nativeview-camera/struct.CapturedPhoto#field.file_path"],
        "{got:#?}"
    );
    assert!(targets_of(&got, "width").is_empty(), "{got:#?}");
}

#[test]
fn struct_literal_fields_in_ignored_identifiers_still_link() {
    let idx = index();
    let src = r#"
fn build(id: String, name: String) {
    let dims = CameraDimensions { width: 1920, height: 1080 };
    let dev = CameraDeviceInfo { id, name, ..CameraDeviceInfo::default() };
    let _ = (dims, dev);
}
"#;
    let got = refs(&idx, src, &camera());
    assert_eq!(
        targets_of(&got, "width"),
        ["/api/nativeview-camera/struct.CameraDimensions#field.width"],
        "{got:#?}"
    );
    assert_eq!(
        targets_of(&got, "height"),
        ["/api/nativeview-camera/struct.CameraDimensions#field.height"],
        "{got:#?}"
    );
    assert_eq!(
        targets_of(&got, "id"),
        ["/api/nativeview-camera/struct.CameraDeviceInfo#field.id"],
        "{got:#?}"
    );
    assert_eq!(
        targets_of(&got, "name"),
        ["/api/nativeview-camera/struct.CameraDeviceInfo#field.name"],
        "{got:#?}"
    );
}

#[test]
fn malformed_delimiters_closures_and_match_patterns_stay_linear_and_safe() {
    let idx = index();
    let mut bad_closures = String::new();
    let mut bad_match = String::from("match res { ");
    for _ in 0..1000 {
        bad_closures.push_str("|< |( ");
        bad_match.push_str("Ok(a) ");
    }
    bad_match.push('}');
    let _ = refs(&idx, &bad_closures, &camera());
    let _ = refs(&idx, &bad_match, &camera());
    let _ = refs(
        &idx,
        "client.take_photo( [ ) ] ); devices[0) .has_flash; ((( ]]]",
        &camera(),
    );
}
