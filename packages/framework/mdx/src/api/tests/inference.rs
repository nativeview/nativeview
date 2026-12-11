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
    let scoped = "let client = DirectCameraClient::from_global(t)?;\n\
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
