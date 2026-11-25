//! Declarative single-source tables for host-side `NativeView` mount adapters that decode the
//! binary `NVNP` prop and `NVNC` command payloads themselves (`nve_backend_web::native_view`
//! semantics, emitted into `hosts/web-shell/js/nve_dom_abi.generated.js` for
//! `hosts/web-shell/js/nve_native_view.js`).
//!
//! `NVNP` (`nve.native_props` raw prop, `RawPropValue::Bytes`): magic `NVNP`, version u8,
//! field count u16, then per field `id: u16` + one tagged value. `NVNC` (`DispatchCommand`
//! payload): magic `NVNC`, version u8, opcode u16, arg count u8, then tagged values. A tagged
//! value is one `NveNativeValueTag` byte followed by its little-endian body (`Str`/`Bytes`:
//! u32 length + bytes; `Bool`: one byte that must be 0 or 1).
//!
//! Outside every pinned schema hash; `crates/nve-backend-web/tests/dom_parity/facts.rs` pins every
//! value against `nve_backend_web::native_view`.

#[nve_hybrid_namespace(name = "NveNativeViewAbi")]

/// 4-byte ASCII magic of an `NVNP` native prop buffer.
#[nve_hybrid_const]
pub const NVE_NV_PROPS_MAGIC: &str = "NVNP";

/// `NVNP` format version.
#[nve_hybrid_const]
pub const NVE_NV_PROPS_VERSION: u32 = 1;

/// Upper bound on the `NVNP` field count.
#[nve_hybrid_const]
pub const NVE_NV_MAX_PROP_FIELDS: u32 = 1024;

/// 4-byte ASCII magic of an `NVNC` native command payload.
#[nve_hybrid_const]
pub const NVE_NV_CMD_MAGIC: &str = "NVNC";

/// `NVNC` format version.
#[nve_hybrid_const]
pub const NVE_NV_CMD_VERSION: u32 = 1;

/// Upper bound on the `NVNC` argument count.
#[nve_hybrid_const]
pub const NVE_NV_MAX_CMD_ARGS: u32 = 64;

/// Raw prop naming the native view kind of a `ComponentKind::Custom` node.
#[nve_hybrid_const]
pub const NVE_NV_KIND_KEY: &str = "nve.native_kind";

/// Alias of `NVE_NV_KIND_KEY`.
#[nve_hybrid_const]
pub const NVE_NV_KIND_KEY_ALIAS: &str = "nve.native.kind";

/// Raw prop carrying the `NVNP` buffer of a native view.
#[nve_hybrid_const]
pub const NVE_NV_PROPS_KEY: &str = "nve.native_props";

/// Alias of `NVE_NV_PROPS_KEY`.
#[nve_hybrid_const]
pub const NVE_NV_PROPS_KEY_ALIAS: &str = "nve.native.props";

/// CSS backdrop-blur surface (`<div>`).
#[nve_hybrid_const]
pub const NVE_NV_KIND_BLUR: &str = "nve.blur_surface";

/// Alias of `NVE_NV_KIND_BLUR`.
#[nve_hybrid_const]
pub const NVE_NV_KIND_BLUR_ALIAS: &str = "nve.blur";

/// Sandboxed `<iframe>` web view.
#[nve_hybrid_const]
pub const NVE_NV_KIND_WEB_VIEW: &str = "nve.web_view";

/// Alias of `NVE_NV_KIND_WEB_VIEW`.
#[nve_hybrid_const]
pub const NVE_NV_KIND_WEB_VIEW_ALIAS: &str = "nve.webview";

/// `<video>` player.
#[nve_hybrid_const]
pub const NVE_NV_KIND_VIDEO: &str = "nve.video_player";

/// Alias of `NVE_NV_KIND_VIDEO`.
#[nve_hybrid_const]
pub const NVE_NV_KIND_VIDEO_ALIAS: &str = "nve.video";

/// Kind prefix of an allowlisted DOM passthrough element (`"web.<tag>"`).
#[nve_hybrid_const]
pub const NVE_NV_WEB_ELEMENT_PREFIX: &str = "web.";

/// `sandbox` attribute of every web view `<iframe>`.
#[nve_hybrid_const]
pub const NVE_NV_WEBVIEW_SANDBOX: &str = "allow-scripts allow-same-origin allow-forms allow-popups";

/// `referrerpolicy` attribute of every web view `<iframe>`.
#[nve_hybrid_const]
pub const NVE_NV_WEBVIEW_REFERRER_POLICY: &str = "no-referrer";

/// Upper bound on a custom-element tag name (`"web.<tag>"`), in bytes.
#[nve_hybrid_const]
pub const NVE_NV_MAX_CUSTOM_TAG_LEN: u32 = 64;

/// Upper bound on a `WebElement` attribute name, in bytes.
#[nve_hybrid_const]
pub const NVE_NV_MAX_ATTR_NAME_LEN: u32 = 64;

/// `NVNP` header; followed by `field_count` (`<= NVE_NV_MAX_PROP_FIELDS`) `id: u16` + value pairs.
#[nve_hybrid_record(size = 7)]
pub struct NveRecNativeProps {
    #[offset(0)]
    #[len(4)]
    pub magic: &[u8],
    #[offset(4)]
    pub version: u8,
    #[offset(5)]
    pub field_count: u16,
}

/// `NVNC` header; followed by `arg_count` (`<= NVE_NV_MAX_CMD_ARGS`) values.
#[nve_hybrid_record(size = 8)]
pub struct NveRecNativeCommand {
    #[offset(0)]
    #[len(4)]
    pub magic: &[u8],
    #[offset(4)]
    pub version: u8,
    #[offset(5)]
    pub opcode: u16,
    #[offset(7)]
    pub arg_count: u8,
}

/// Tag byte of an `NVNP` / `NVNC` value.
#[nve_hybrid_enum(c_prefix = "NVE_NV_VAL_")]
#[repr(u8)]
pub enum NveNativeValueTag {
    Null = 0,
    Bool = 1,
    U32 = 2,
    I64 = 3,
    U64 = 4,
    F32 = 5,
    F64 = 6,
    Str = 7,
    Bytes = 8,
}

/// `BlurSurface` material (`px`: blur radius at intensity 1, `alpha`: untinted white alpha).
#[nve_hybrid_enum(c_prefix = "NVE_BLUR_")]
#[repr(u32)]
pub enum NveBlurMaterial {
    #[px = "8"]
    #[alpha = "0.08"]
    UltraThin = 0,
    #[px = "12"]
    #[alpha = "0.14"]
    Thin = 1,
    #[px = "20"]
    #[alpha = "0.22"]
    Regular = 2,
    #[px = "32"]
    #[alpha = "0.34"]
    Thick = 3,
    #[px = "24"]
    #[alpha = "0.28"]
    Chrome = 4,
    #[px = "16"]
    #[alpha = "0.18"]
    SystemMaterial = 5,
}

/// `BlurSurface` `NVNP` field ids (`material: u32`, `intensity: f32`, `tint: u32 | null` RGBA).
#[nve_hybrid_enum(c_prefix = "NVE_BLUR_FIELD_")]
#[repr(u16)]
pub enum NveBlurField {
    Material = 1,
    Intensity = 2,
    Tint = 3,
}

/// `WebView` `NVNP` field ids (`url: str`, `allows_back_forward: bool`).
#[nve_hybrid_enum(c_prefix = "NVE_WEBVIEW_FIELD_")]
#[repr(u16)]
pub enum NveWebViewField {
    Url = 1,
    AllowsBackForward = 2,
}

/// `VideoPlayer` `NVNP` field ids (`source_uri: str`, then four bools).
#[nve_hybrid_enum(c_prefix = "NVE_VIDEO_FIELD_")]
#[repr(u16)]
pub enum NveVideoField {
    SourceUri = 1,
    Autoplay = 2,
    Muted = 3,
    Looping = 4,
    Controls = 5,
}

/// `WebElement` `NVNP` field ids (`tag: str`, `attr_count: u32`, `attrs: bytes` holding
/// `attr_count` pairs of u32-length-prefixed UTF-8 name and value).
#[nve_hybrid_enum(c_prefix = "NVE_WEB_ELEMENT_FIELD_")]
#[repr(u16)]
pub enum NveWebElementField {
    Tag = 1,
    AttrCount = 2,
    Attrs = 3,
}

/// `WebView` `NVNC` opcodes (`Navigate(str)`, `EvaluateScript(str)`, others without args).
#[nve_hybrid_enum(c_prefix = "NVE_WEBVIEW_CMD_")]
#[repr(u16)]
pub enum NveWebViewCommand {
    Navigate = 1,
    Reload = 2,
    GoBack = 3,
    GoForward = 4,
    EvaluateScript = 5,
}

/// `VideoPlayer` `NVNC` opcodes (`SeekMs(u64)`, `SetVolume(f32)`, others without args).
#[nve_hybrid_enum(c_prefix = "NVE_VIDEO_CMD_")]
#[repr(u16)]
pub enum NveVideoCommand {
    Play = 1,
    Pause = 2,
    SeekMs = 3,
    SetVolume = 4,
}

/// Built-in HTML elements a `"web.<tag>"` native view may create.
#[nve_hybrid_enum(c_prefix = "NVE_WEB_TAG_")]
#[repr(u8)]
pub enum NveWebBuiltinTag {
    #[name = "video"]
    Video = 0,
    #[name = "audio"]
    Audio = 1,
    #[name = "svg"]
    Svg = 2,
    #[name = "iframe"]
    Iframe = 3,
    #[name = "canvas"]
    Canvas = 4,
    #[name = "input"]
    Input = 5,
    #[name = "select"]
    Select = 6,
    #[name = "textarea"]
    Textarea = 7,
    #[name = "progress"]
    Progress = 8,
    #[name = "meter"]
    Meter = 9,
    #[name = "details"]
    Details = 10,
    #[name = "summary"]
    Summary = 11,
}

/// Hyphenated names the HTML spec reserves (never valid custom elements).
#[nve_hybrid_enum(c_prefix = "NVE_RESERVED_TAG_")]
#[repr(u8)]
pub enum NveReservedCustomTag {
    #[name = "annotation-xml"]
    AnnotationXml = 0,
    #[name = "color-profile"]
    ColorProfile = 1,
    #[name = "font-face"]
    FontFace = 2,
    #[name = "font-face-src"]
    FontFaceSrc = 3,
    #[name = "font-face-uri"]
    FontFaceUri = 4,
    #[name = "font-face-format"]
    FontFaceFormat = 5,
    #[name = "font-face-name"]
    FontFaceName = 6,
    #[name = "missing-glyph"]
    MissingGlyph = 7,
}

/// `WebElement` attributes (lowercased) whose value must be a safe URL.
#[nve_hybrid_enum(c_prefix = "NVE_URL_ATTR_")]
#[repr(u8)]
pub enum NveUrlAttr {
    #[name = "src"]
    Src = 0,
    #[name = "href"]
    Href = 1,
    #[name = "xlink:href"]
    XlinkHref = 2,
    #[name = "action"]
    Action = 3,
    #[name = "formaction"]
    Formaction = 4,
    #[name = "poster"]
    Poster = 5,
    #[name = "data"]
    Data = 6,
}

/// URL schemes a native view never loads (matched after stripping ASCII control/whitespace and
/// lowercasing).
#[nve_hybrid_enum(c_prefix = "NVE_UNSAFE_SCHEME_")]
#[repr(u8)]
pub enum NveUnsafeScheme {
    #[name = "javascript:"]
    Javascript = 0,
    #[name = "vbscript:"]
    Vbscript = 1,
    #[name = "data:"]
    Data = 2,
}
