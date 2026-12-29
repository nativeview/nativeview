use crate::api::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiLanguage, ApiMember, ApiMemberKind, ApiScope,
    CodeRefTarget, highlighted_source, overlay_code_refs,
};
use crate::highlight::{HighlightLine, HighlightSpan, HighlightedCode, MdxTokenKind};

mod inference;
mod multilang;

fn krate(name: &str) -> ApiCrate {
    ApiCrate {
        name: name.into(),
        lib_name: name.replace('-', "_"),
        version: "0.1.0".into(),
        summary: String::new(),
        docs: String::new(),
        published: false,
    }
}

fn member(kind: ApiMemberKind, name: &str, signature: &str) -> ApiMember {
    ApiMember {
        kind,
        name: name.into(),
        signature: signature.into(),
        summary: format!("{name} summary."),
        docs: String::new(),
        examples: Vec::new(),
    }
}

pub(super) fn item(
    crate_idx: u16,
    kind: ApiItemKind,
    name: &str,
    signature: &str,
    members: Vec<ApiMember>,
) -> ApiItem {
    ApiItem {
        crate_idx,
        language: ApiLanguage::Rust,
        kind,
        name: name.into(),
        module_path: String::new(),
        signature: signature.into(),
        summary: format!("{name} summary."),
        docs: String::new(),
        source_file: String::new(),
        source_line: 0,
        members,
    }
}

pub(super) fn method(name: &str, signature: &str) -> ApiMember {
    member(ApiMemberKind::Method, name, signature)
}

fn field(name: &str, signature: &str) -> ApiMember {
    member(ApiMemberKind::Field, name, signature)
}

/// Camera-shaped index: several owners of `take_photo` like the real generated API.
pub(super) fn index() -> ApiIndex {
    use ApiItemKind::*;
    let client_methods = vec![
        method(
            "new",
            "pub fn new() -> Option<Self>",
        ),
        method(
            "list_devices",
            "pub fn list_devices(&self) -> Result<Vec<CameraDeviceInfo>, NvModStatus>",
        ),
        method(
            "capabilities",
            "pub fn capabilities(&self) -> Result<CameraCapabilities, NvModStatus>",
        ),
        method(
            "take_photo",
            "pub fn take_photo(&self, session_id: u32, on_done: Box<dyn FnOnce(Result<CapturedPhoto, NvModStatus>) + Send>) -> Option<u64>",
        ),
        method(
            "stop_recording",
            "pub fn stop_recording(&self, session_id: u32, on_done: Box<dyn FnOnce(Result<RecordedVideo, NvModStatus>) + Send>) -> Option<u64>",
        ),
        method(
            "set_zoom",
            "pub fn set_zoom(&self, session_id: u32, zoom: f32) -> Result<(), NvModStatus>",
        ),
        method("cancel", "pub fn cancel(&self, req_id: u64)"),
    ];
    let mut negotiate = item(
        1,
        Function,
        "select_device",
        "pub fn select_device(devices: &[CameraDeviceInfo], desired_position: CameraPosition) -> Option<usize>",
        vec![],
    );
    negotiate.module_path = "negotiate".into();
    ApiIndex::new(
        vec![
            krate("nativeview-view"),
            krate("nativeview-camera"),
            krate("nativeview-abi"),
        ],
        vec![
            item(0, Macro, "view", "macro_rules! view", vec![]),
            item(
                1,
                Struct,
                "DirectCameraClient",
                "pub struct DirectCameraClient",
                client_methods,
            ),
            item(
                1,
                Struct,
                "MemoryCameraBackend",
                "pub struct MemoryCameraBackend",
                vec![
                    method("new", "pub fn new() -> Self"),
                    method(
                        "take_photo",
                        "pub fn take_photo(&self, session_id: u32) -> Result<CapturedPhoto, ServiceError>",
                    ),
                    method(
                        "list_devices",
                        "pub fn list_devices(&self) -> Result<Vec<CameraDeviceInfo>, ServiceError>",
                    ),
                ],
            ),
            item(
                1,
                Trait,
                "CameraContract",
                "pub trait CameraContract",
                vec![method("take_photo", "fn take_photo()")],
            ),
            item(
                1,
                Struct,
                "CameraDeviceInfo",
                "pub struct CameraDeviceInfo",
                vec![
                    field("id", "pub id: String"),
                    field("name", "pub name: String"),
                    field("has_flash", "pub has_flash: bool"),
                    field("supports_raw", "pub supports_raw: bool"),
                    field("position", "pub position: CameraPosition"),
                ],
            ),
            item(
                1,
                Struct,
                "CameraDimensions",
                "pub struct CameraDimensions",
                vec![
                    field("width", "pub width: u32"),
                    field("height", "pub height: u32"),
                ],
            ),
            item(
                1,
                Enum,
                "CameraPosition",
                "pub enum CameraPosition",
                vec![
                    member(ApiMemberKind::Variant, "Front", "Front"),
                    member(ApiMemberKind::Variant, "Back", "Back"),
                ],
            ),
            item(
                1,
                Function,
                "select_device",
                "pub fn select_device(devices: &[CameraDeviceInfo], desired_position: CameraPosition) -> Option<usize>",
                vec![],
            ),
            negotiate,
            item(
                1,
                Struct,
                "CameraSessionConfig",
                "pub struct CameraSessionConfig",
                vec![
                    field("device_id", "pub device_id: String"),
                    field("enable_video", "pub enable_video: bool"),
                    field("enable_photo", "pub enable_photo: bool"),
                ],
            ),
            item(
                1,
                Struct,
                "CapturedPhoto",
                "pub struct CapturedPhoto",
                vec![
                    field("file_path", "pub file_path: String"),
                    field("width", "pub width: u32"),
                    field("device", "pub device: CameraDeviceInfo"),
                ],
            ),
            item(
                1,
                Struct,
                "RecordedVideo",
                "pub struct RecordedVideo",
                vec![
                    field("file_path", "pub file_path: String"),
                    field("duration_ms", "pub duration_ms: u64"),
                ],
            ),
            item(
                1,
                Struct,
                "DiskSpacePolicy",
                "pub struct DiskSpacePolicy",
                vec![method(
                    "can_start_recording",
                    "pub const fn can_start_recording(&self, available_bytes: u64) -> Result<(), CameraErrorCode>",
                )],
            ),
            item(
                1,
                Struct,
                "CameraCapabilities",
                "pub struct CameraCapabilities",
                vec![field("has_camera", "pub has_camera: bool")],
            ),
            item(2, Struct, "SurfaceToken", "pub struct SurfaceToken", vec![]),
        ],
    )
}

pub(super) fn camera() -> ApiScope {
    ApiScope::for_crate(Some("nativeview-camera"))
}

/// `(text, route#anchor)` of every API/crate/std ref in `src`.
pub(super) fn refs(idx: &ApiIndex, src: &str, scope: &ApiScope) -> Vec<(String, String)> {
    idx.resolve_code_refs(src, scope)
        .into_iter()
        .map(|r| {
            let target = match r.target {
                CodeRefTarget::Api(l) => match l.anchor {
                    Some(a) => format!("{}#{a}", l.route),
                    None => l.route,
                },
                CodeRefTarget::Crate(c) => c.route(),
                CodeRefTarget::Std(url) => url.rsplit('/').next().unwrap_or(url).to_owned(),
            };
            (src[r.range].to_owned(), target)
        })
        .collect()
}

pub(super) fn inline(idx: &ApiIndex, code: &str, scope: &ApiScope) -> Option<String> {
    idx.resolve_inline_code(code, scope)
        .map(|l| match l.anchor {
            Some(a) => format!("{}#{a}", l.route),
            None => l.route,
        })
}

#[test]
fn inline_code_resolves_items_paths_and_ignores_keywords() {
    let idx = index();
    let none = ApiScope::default();
    assert_eq!(
        inline(&idx, "view!", &none).as_deref(),
        Some("/api/nativeview-view/macro.view")
    );
    assert_eq!(
        inline(&idx, "DirectCameraClient::take_photo()", &camera()).as_deref(),
        Some("/api/nativeview-camera/struct.DirectCameraClient#method.take_photo")
    );
    assert_eq!(
        inline(&idx, "nativeview_camera::CameraPosition::Front", &none).as_deref(),
        Some("/api/nativeview-camera/enum.CameraPosition#variant.Front")
    );
    assert_eq!(
        inline(&idx, "negotiate::select_device", &camera()).as_deref(),
        Some("/api/nativeview-camera/negotiate/fn.select_device")
    );
    assert_eq!(
        inline(&idx, "CameraDeviceInfo", &camera()).as_deref(),
        Some("/api/nativeview-camera/struct.CameraDeviceInfo")
    );
    for plain in [
        "true",
        "Option",
        "new",
        "nativeview.toml",
        "cargo nv docs api",
        "id",
        "Option<u64>",
    ] {
        assert_eq!(inline(&idx, plain, &camera()), None, "{plain}");
    }
}

#[test]
fn unqualified_members_resolve_through_scope_types_or_a_unique_owner() {
    let idx = index();
    // Owners of `take_photo`: the production client wins over the in-memory test double and
    // the trait without types in scope.
    assert_eq!(
        inline(&idx, "take_photo", &camera()).as_deref(),
        Some("/api/nativeview-camera/struct.DirectCameraClient#method.take_photo")
    );
    // A second production struct with the member makes it ambiguous.
    let mut ambiguous = index();
    let mut uvc = item(
        1,
        ApiItemKind::Struct,
        "UvcCameraClient",
        "pub struct UvcCameraClient",
        vec![method("take_photo", "pub fn take_photo(&self)")],
    );
    uvc.module_path = "uvc".into();
    ambiguous.items.push(uvc);
    assert_eq!(inline(&ambiguous, "take_photo", &camera()), None);
    // A page working with `DirectCameraClient` resolves to it.
    let client = ApiScope {
        types: vec![1],
        ..camera()
    };
    assert_eq!(
        inline(&idx, "take_photo", &client).as_deref(),
        Some("/api/nativeview-camera/struct.DirectCameraClient#method.take_photo")
    );
    // Unique owners need no scope types: methods, fields, and variants.
    assert_eq!(
        inline(&idx, "capabilities()", &camera()).as_deref(),
        Some("/api/nativeview-camera/struct.DirectCameraClient#method.capabilities")
    );
    assert_eq!(
        inline(&idx, "has_flash", &camera()).as_deref(),
        Some("/api/nativeview-camera/struct.CameraDeviceInfo#field.has_flash")
    );
    assert_eq!(
        inline(&idx, "Front", &camera()).as_deref(),
        Some("/api/nativeview-camera/enum.CameraPosition#variant.Front")
    );
}

#[test]
fn inline_expressions_link_their_primary_symbol() {
    let idx = index();
    let client = ApiScope {
        types: vec![1],
        ..camera()
    };
    assert_eq!(
        inline(&idx, "client.cancel(req_id)", &client).as_deref(),
        Some("/api/nativeview-camera/struct.DirectCameraClient#method.cancel")
    );
    assert_eq!(
        inline(&idx, "client.list_devices()", &client).as_deref(),
        Some("/api/nativeview-camera/struct.DirectCameraClient#method.list_devices")
    );
    assert_eq!(
        inline(&idx, "&[CameraDeviceInfo]", &camera()).as_deref(),
        Some("/api/nativeview-camera/struct.CameraDeviceInfo")
    );
    assert_eq!(
        inline(
            &idx,
            "Result<Vec<CameraDeviceInfo>, NvModStatus>",
            &camera()
        )
        .as_deref(),
        Some("/api/nativeview-camera/struct.CameraDeviceInfo")
    );
    assert_eq!(
        inline(
            &idx,
            "DirectCameraClient::new()",
            &camera()
        )
        .as_deref(),
        Some("/api/nativeview-camera/struct.DirectCameraClient#method.new")
    );
}

#[test]
fn signature_links_every_type_including_slices_and_std() {
    let idx = index();
    let sig = "pub fn select_device(devices: &[CameraDeviceInfo], desired_position: CameraPosition) -> Option<usize>";
    assert_eq!(
        refs(&idx, sig, &camera()),
        vec![
            (
                "CameraDeviceInfo".into(),
                "/api/nativeview-camera/struct.CameraDeviceInfo".into()
            ),
            (
                "CameraPosition".into(),
                "/api/nativeview-camera/enum.CameraPosition".into()
            ),
            ("Option".into(), "enum.Option.html".into()),
            ("usize".into(), "primitive.usize.html".into()),
        ]
    );
}

#[test]
fn code_blocks_infer_receivers_from_bindings() {
    let idx = index();
    let src = r#"use nativeview_abi::SurfaceToken;
use nativeview_camera::{CameraPosition, DirectCameraClient, select_device};

// client.take_photo() in a comment and "client.cancel()" in a string stay plain.
fn pick(backend: &MemoryCameraBackend) -> Option<usize> {
    let client = DirectCameraClient::new()?;
    let devices = client.list_devices().ok()?;
    let caps = client.capabilities().ok()?;
    let _ = caps.has_camera;
    let _ = devices[0].has_flash;
    backend.take_photo(1);
    let cfg = CameraSessionConfig { device_id: String::new(), ..CameraSessionConfig::default() };
    view! { };
    select_device(&devices, CameraPosition::Back)
}
"#;
    let got = refs(&idx, src, &camera());
    let has = |text: &str, target: &str| {
        assert!(
            got.iter().any(|(t, r)| t == text && r == target),
            "missing {text} -> {target} in {got:#?}"
        );
    };
    has("nativeview_abi", "/api/nativeview-abi");
    has("SurfaceToken", "/api/nativeview-abi/struct.SurfaceToken");
    has("nativeview_camera", "/api/nativeview-camera");
    has(
        "DirectCameraClient",
        "/api/nativeview-camera/struct.DirectCameraClient",
    );
    has("select_device", "/api/nativeview-camera/fn.select_device");
    has(
        "MemoryCameraBackend",
        "/api/nativeview-camera/struct.MemoryCameraBackend",
    );
    has(
        "new",
        "/api/nativeview-camera/struct.DirectCameraClient#method.new",
    );
    has(
        "list_devices",
        "/api/nativeview-camera/struct.DirectCameraClient#method.list_devices",
    );
    has(
        "capabilities",
        "/api/nativeview-camera/struct.DirectCameraClient#method.capabilities",
    );
    // `caps` is bound by the return type of `capabilities()`.
    has(
        "has_camera",
        "/api/nativeview-camera/struct.CameraCapabilities#field.has_camera",
    );
    // `devices[0]` carries the element type `CameraDeviceInfo`.
    has(
        "has_flash",
        "/api/nativeview-camera/struct.CameraDeviceInfo#field.has_flash",
    );
    // `backend: &MemoryCameraBackend` parameter binding beats the scope.
    has(
        "take_photo",
        "/api/nativeview-camera/struct.MemoryCameraBackend#method.take_photo",
    );
    has(
        "device_id",
        "/api/nativeview-camera/struct.CameraSessionConfig#field.device_id",
    );
    has("view", "/api/nativeview-view/macro.view");
    has(
        "Back",
        "/api/nativeview-camera/enum.CameraPosition#variant.Back",
    );
    // Comments, strings, std methods, locals, and the definition name stay plain.
    assert_eq!(
        got.iter().filter(|(t, _)| t == "take_photo").count(),
        1,
        "{got:#?}"
    );
    for plain in ["cancel", "ok", "default", "client", "pick"] {
        assert!(
            !got.iter().any(|(t, _)| t == plain),
            "{plain} linked: {got:#?}"
        );
    }
}

#[test]
fn overlay_cuts_tokens_at_reference_ranges() {
    let code = "&[CameraDeviceInfo]\nx.take_photo()";
    let highlighted = HighlightedCode {
        lines: vec![
            HighlightLine {
                line_no: 1,
                highlighted: false,
                span_start: 0,
                span_end: 2,
            },
            HighlightLine {
                line_no: 2,
                highlighted: false,
                span_start: 2,
                span_end: 3,
            },
        ],
        spans: vec![
            HighlightSpan {
                kind: MdxTokenKind::Punctuation,
                start: 0,
                end: 2,
            },
            HighlightSpan {
                kind: MdxTokenKind::Plain,
                start: 2,
                end: 19,
            },
            HighlightSpan {
                kind: MdxTokenKind::Plain,
                start: 20,
                end: 34,
            },
        ],
    };
    let src = highlighted_source(&highlighted, code);
    assert_eq!(src, "&[CameraDeviceInfo]\nx.take_photo()");
    let a = src.find("CameraDeviceInfo").unwrap();
    let b = src.find("take_photo").unwrap();
    let out = overlay_code_refs(&highlighted, &[a..a + 16, b..b + 10]);
    let texts: Vec<Vec<(&str, Option<usize>)>> = out
        .iter()
        .map(|l| {
            l.iter()
                .map(|r| (r.spans[0].text(code), r.link))
                .collect()
        })
        .collect();
    assert_eq!(
        texts,
        vec![
            vec![("&[", None), ("CameraDeviceInfo", Some(0)), ("]", None)],
            vec![("x.", None), ("take_photo", Some(1)), ("()", None)],
        ]
    );
    assert_eq!(out[0][1].spans[0].kind, MdxTokenKind::Plain);
}

#[test]
fn overlay_keeps_an_identifier_split_across_tokens_in_one_run() {
    let code = "(CameraPosition)";
    let highlighted = HighlightedCode {
        lines: vec![HighlightLine {
            line_no: 1,
            highlighted: false,
            span_start: 0,
            span_end: 3,
        }],
        spans: vec![
            HighlightSpan {
                kind: MdxTokenKind::Punctuation,
                start: 0,
                end: 1,
            },
            HighlightSpan {
                kind: MdxTokenKind::TypeName,
                start: 1,
                end: 7,
            },
            HighlightSpan {
                kind: MdxTokenKind::Plain,
                start: 7,
                end: 16,
            },
        ],
    };
    let range = 1..15;
    let out = overlay_code_refs(&highlighted, std::slice::from_ref(&range));
    let runs: Vec<(Vec<&str>, Option<usize>)> = out[0]
        .iter()
        .map(|r| (r.spans.iter().map(|s| s.text(code)).collect(), r.link))
        .collect();
    assert_eq!(
        runs,
        vec![
            (vec!["("], None),
            (vec!["Camera", "Position"], Some(0)),
            (vec![")"], None),
        ]
    );
}

#[test]
fn page_scope_ranks_types_by_references() {
    let idx = index();
    let page = crate::compile_document(
        "/modules/camera/getting-started",
        "",
        "Use `DirectCameraClient` and `CameraDeviceInfo`.\n\n```rust\nlet c = DirectCameraClient::new()?;\n```\n\nCall `take_photo` next.\n",
    );
    let scope = idx.scope_for_page("/modules/camera/getting-started", &page.blocks);
    assert_eq!(scope.preferred_crate.as_deref(), Some("nativeview-camera"));
    assert_eq!(
        scope.types.first(),
        Some(&1),
        "DirectCameraClient ranks first: {scope:?}"
    );
    assert_eq!(
        inline(&idx, "take_photo", &scope).as_deref(),
        Some("/api/nativeview-camera/struct.DirectCameraClient#method.take_photo")
    );
}

#[test]
fn lexer_survives_raw_strings_lifetimes_and_unicode() {
    let idx = index();
    let src = "fn f<'a>(x: &'a CameraDeviceInfo) { let s = r#\"CameraPosition \"quoted\"\"#; let c = 'é'; let d = '\\n'; /* CameraPosition /* nested */ */ }";
    assert_eq!(
        refs(&idx, src, &camera()),
        vec![(
            "CameraDeviceInfo".into(),
            "/api/nativeview-camera/struct.CameraDeviceInfo".into()
        )]
    );
    assert!(refs(&idx, "", &camera()).is_empty());
    assert!(refs(&idx, "\"unterminated CameraPosition", &camera()).is_empty());
}
