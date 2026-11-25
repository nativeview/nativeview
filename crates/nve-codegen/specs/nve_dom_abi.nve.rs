//! Declarative single-source wire tables for hosts that decode the `NVE1` CommandBuffer and encode
//! the EventRing themselves, without Rust glue (`hosts/web-shell/js/nve_dom_abi.generated.js`,
//! consumed by the hand-written `hosts/web-shell/js/nve_dom.js` DOM interpreter).
//!
//! Opcodes, component kinds (+ their default HTML tags), value tags and event kinds come from
//! `nve_core_abi.nve.rs`. This file adds what a byte-level decoder additionally needs:
//!
//! - `#[nve_hybrid_record(size = N)]`: packed little-endian wire records. Every field carries an
//!   explicit `#[offset(N)]`; fields are contiguous and cover exactly `size` bytes. Op records are
//!   relative to the first byte after the opcode; variable-length tails are documented per record.
//! - The remaining wire enums with their CSS keyword tables (`#[css = "..."]` variant attributes).
//!
//! These items are deliberately outside `NVE_CORE_ABI_SCHEMA_HASH` (pinned by `crates/nve-abi`);
//! `crates/nve-backend-web/tests/dom_parity.rs` pins every record offset, enum value and keyword
//! table against the `nve-abi` codec and `nve-backend-web` CSS translation.

#[nve_hybrid_namespace(name = "NveDomAbi")]

/// `NVE_DRAW1` draw-list version (`nve_components::canvas_ir::NVE_DRAW_VERSION`).
#[nve_hybrid_const]
pub const NVE_DRAW_VERSION: u32 = 1;

/// Upper bound on `NveRecDrawHeader::op_count` (`MAX_DRAW_OPS`).
#[nve_hybrid_const]
pub const NVE_DRAW_MAX_OPS: u32 = 65536;

/// Upper bound on `NveRecStrokePolyline::point_count` (`MAX_POLYLINE_POINTS`).
#[nve_hybrid_const]
pub const NVE_DRAW_MAX_POLYLINE_POINTS: u32 = 16384;

/// `KeyboardEvent.keyCode` browsers report while an IME composition is active.
#[nve_hybrid_const]
pub const NVE_IME_PROCESS_KEY_CODE: u32 = 229;

/// 9-byte ASCII magic opening every `NVE_DRAW1` draw list.
#[nve_hybrid_const]
pub const NVE_DRAW_MAGIC: &str = "NVE_DRAW1";

/// Prefix of a base64 `NVE_DRAW1` draw list carried in a UTF-8 `drawList` raw prop.
#[nve_hybrid_const]
pub const NVE_DRAW_ATTR_PREFIX: &str = "nve-draw1;b64,";

/// 3-byte ASCII magic of the compact `keydown` custom-event payload.
#[nve_hybrid_const]
pub const NVE_KEYDOWN_MAGIC: &str = "NK1";

/// Canonical raw-prop keys (`nve_abi::prop_keys`): the builder writes exactly one spelling per
/// logical key, so the interpreter matches these and no aliases.

/// Raw prop `font-weight`: CSS `font-weight` raw style slot.
#[nve_hybrid_const]
pub const NVE_KEY_FONT_WEIGHT: &str = "font-weight";

/// Raw prop `text-align`: CSS `text-align` raw style slot.
#[nve_hybrid_const]
pub const NVE_KEY_TEXT_ALIGN: &str = "text-align";

/// Raw prop `box-shadow`: CSS `box-shadow` raw style slot.
#[nve_hybrid_const]
pub const NVE_KEY_BOX_SHADOW: &str = "box-shadow";

/// Raw prop `overflow`: CSS `overflow` raw style slot.
#[nve_hybrid_const]
pub const NVE_KEY_OVERFLOW: &str = "overflow";

/// Raw prop `flex-wrap`: CSS `flex-wrap` raw style slot.
#[nve_hybrid_const]
pub const NVE_KEY_FLEX_WRAP: &str = "flex-wrap";

/// Raw prop `resizeMode`: image fit slot (emitted as CSS `object-fit`).
#[nve_hybrid_const]
pub const NVE_KEY_RESIZE_MODE: &str = "resizeMode";

/// Raw prop `drawList`: base64 `NVE_DRAW1` canvas draw list.
#[nve_hybrid_const]
pub const NVE_KEY_DRAW_LIST: &str = "drawList";

/// Raw prop `src`: image source URL.
#[nve_hybrid_const]
pub const NVE_KEY_SRC: &str = "src";

/// Raw prop `accessibilityLabel`: mapped to `aria-label`.
#[nve_hybrid_const]
pub const NVE_KEY_ACCESSIBILITY_LABEL: &str = "accessibilityLabel";

/// Raw prop `accessibilityRole`: mapped to `role`; selects the semantic HTML tag.
#[nve_hybrid_const]
pub const NVE_KEY_ACCESSIBILITY_ROLE: &str = "accessibilityRole";

/// Raw prop `accessibilityHint`: mapped to `aria-description`.
#[nve_hybrid_const]
pub const NVE_KEY_ACCESSIBILITY_HINT: &str = "accessibilityHint";

/// Raw prop `ariaLevel`: heading level of `accessibilityRole = heading`.
#[nve_hybrid_const]
pub const NVE_KEY_ARIA_LEVEL: &str = "ariaLevel";

/// Raw prop `secureTextEntry`: `<input type=password>` flag of a `TextInput`.
#[nve_hybrid_const]
pub const NVE_KEY_SECURE_TEXT_ENTRY: &str = "secureTextEntry";

/// Raw prop `readOnly`: `readonly` attribute flag.
#[nve_hybrid_const]
pub const NVE_KEY_READ_ONLY: &str = "readOnly";

/// `Dimension` wire tag (`unit`: CSS unit suffix; `Auto` has no number).
#[nve_hybrid_enum(c_prefix = "NVE_DIM_")]
#[repr(u8)]
pub enum NveDimensionTag {
    #[unit = ""]
    Auto = 0,
    #[unit = "px"]
    Points = 1,
    #[unit = "%"]
    Percent = 2,
}

/// `FlexDirection` wire value and its CSS `flex-direction` keyword.
#[nve_hybrid_enum(c_prefix = "NVE_FLEX_DIRECTION_")]
#[repr(u8)]
pub enum NveFlexDirection {
    #[css = "column"]
    Column = 0,
    #[css = "row"]
    Row = 1,
    #[css = "column-reverse"]
    ColumnReverse = 2,
    #[css = "row-reverse"]
    RowReverse = 3,
}

/// `FlexJustify` wire value and its CSS `justify-content` keyword.
#[nve_hybrid_enum(c_prefix = "NVE_FLEX_JUSTIFY_")]
#[repr(u8)]
pub enum NveFlexJustify {
    #[css = "flex-start"]
    FlexStart = 0,
    #[css = "center"]
    Center = 1,
    #[css = "flex-end"]
    FlexEnd = 2,
    #[css = "space-between"]
    SpaceBetween = 3,
    #[css = "space-around"]
    SpaceAround = 4,
    #[css = "space-evenly"]
    SpaceEvenly = 5,
}

/// `FlexAlign` wire value and its CSS `align-items` keyword.
#[nve_hybrid_enum(c_prefix = "NVE_FLEX_ALIGN_")]
#[repr(u8)]
pub enum NveFlexAlign {
    #[css = "stretch"]
    Stretch = 0,
    #[css = "flex-start"]
    FlexStart = 1,
    #[css = "center"]
    Center = 2,
    #[css = "flex-end"]
    FlexEnd = 3,
    #[css = "baseline"]
    Baseline = 4,
}

/// `EventMask` bits carried by `SetEventMask` (u64 on the wire; every defined bit is below 2^32).
#[nve_hybrid_enum(c_prefix = "NVE_MASK_")]
#[repr(u32)]
pub enum NveEventMask {
    Press = 1,
    LongPress = 2,
    Scroll = 4,
    TextChange = 8,
    Focus = 16,
    Blur = 32,
    Layout = 64,
    Custom = 128,
}

/// Modifier bits in `NveRecKeydown::flags`.
#[nve_hybrid_enum(c_prefix = "NVE_KEYDOWN_")]
#[repr(u8)]
pub enum NveKeydownFlag {
    Meta = 1,
    Ctrl = 2,
    Shift = 4,
    Alt = 8,
}

/// `ImageResizeMode` (`name`: accepted `resizeMode` string, `css`: CSS `object-fit` keyword).
#[nve_hybrid_enum(c_prefix = "NVE_RESIZE_")]
#[repr(u8)]
pub enum NveImageResizeMode {
    #[name = "cover"]
    #[css = "cover"]
    Cover = 0,
    #[name = "contain"]
    #[css = "contain"]
    Contain = 1,
    #[name = "stretch"]
    #[css = "fill"]
    Stretch = 2,
    #[name = "center"]
    #[css = "none"]
    Center = 3,
}

/// `NVE_DRAW1` draw-op tag (one byte before each draw record).
#[nve_hybrid_enum(c_prefix = "NVE_DRAW_OP_")]
#[repr(u8)]
pub enum NveDrawOpcode {
    Clear = 1,
    FillRect = 2,
    FillRoundedRect = 3,
    FillCircle = 4,
    StrokeLine = 5,
    StrokePolyline = 6,
    ClipRect = 7,
    RestoreClip = 8,
}

// ---------------------------------------------------------------------------------------------
// Shared value records
// ---------------------------------------------------------------------------------------------

/// `Dimension`: `NveDimensionTag` + value (ignored for `Auto`).
#[nve_hybrid_record(size = 5)]
pub struct NveRecDimension {
    #[offset(0)]
    pub tag: u8,
    #[offset(1)]
    pub value: f32,
}

/// `EdgeInsets` in CSS order.
#[nve_hybrid_record(size = 16)]
pub struct NveRecEdgeInsets {
    #[offset(0)]
    pub top: f32,
    #[offset(4)]
    pub right: f32,
    #[offset(8)]
    pub bottom: f32,
    #[offset(12)]
    pub left: f32,
}

/// `ColorRgba` (one byte per channel, `a` = 255 is opaque).
#[nve_hybrid_record(size = 4)]
pub struct NveRecColor {
    #[offset(0)]
    pub r: u8,
    #[offset(1)]
    pub g: u8,
    #[offset(2)]
    pub b: u8,
    #[offset(3)]
    pub a: u8,
}

/// 2D point (`EventPayload::Point`, polyline vertices).
#[nve_hybrid_record(size = 8)]
pub struct NveRecPoint {
    #[offset(0)]
    pub x: f32,
    #[offset(4)]
    pub y: f32,
}

// ---------------------------------------------------------------------------------------------
// CommandBuffer (`NVE1`)
// ---------------------------------------------------------------------------------------------

/// CommandBuffer header; `op_count` ops follow, the buffer ends exactly after the last op.
#[nve_hybrid_record(size = 24)]
pub struct NveRecHeader {
    #[offset(0)]
    pub magic: u32,
    #[offset(4)]
    pub version: u16,
    #[offset(6)]
    pub flags: u16,
    #[offset(8)]
    pub surface_id: u32,
    #[offset(12)]
    pub frame_id: u64,
    #[offset(20)]
    pub op_count: u32,
}

/// `CreateNode`; followed by `name_len` UTF-8 bytes of the custom component name.
#[nve_hybrid_record(size = 8)]
pub struct NveRecCreateNode {
    #[offset(0)]
    pub node_id: u32,
    #[offset(4)]
    pub kind: u16,
    #[offset(6)]
    pub name_len: u16,
}

/// `RemoveNode`.
#[nve_hybrid_record(size = 4)]
pub struct NveRecRemoveNode {
    #[offset(0)]
    pub node_id: u32,
}

/// `SetChildren`; followed by `child_count` u32 node ids.
#[nve_hybrid_record(size = 8)]
pub struct NveRecSetChildren {
    #[offset(0)]
    pub parent_id: u32,
    #[offset(4)]
    pub child_count: u32,
}

/// `SetText`; followed by `text_len` UTF-8 bytes.
#[nve_hybrid_record(size = 8)]
pub struct NveRecSetText {
    #[offset(0)]
    pub node_id: u32,
    #[offset(4)]
    pub text_len: u32,
}

/// `SetLayout` (`LayoutProps`).
#[nve_hybrid_record(size = 81)]
pub struct NveRecSetLayout {
    #[offset(0)]
    pub node_id: u32,
    #[offset(4)]
    pub width: NveRecDimension,
    #[offset(9)]
    pub height: NveRecDimension,
    #[offset(14)]
    pub min_width: NveRecDimension,
    #[offset(19)]
    pub min_height: NveRecDimension,
    #[offset(24)]
    pub max_width: NveRecDimension,
    #[offset(29)]
    pub max_height: NveRecDimension,
    #[offset(34)]
    pub flex_direction: u8,
    #[offset(35)]
    pub justify_content: u8,
    #[offset(36)]
    pub align_items: u8,
    #[offset(37)]
    pub flex_grow: f32,
    #[offset(41)]
    pub flex_shrink: f32,
    #[offset(45)]
    pub gap: f32,
    #[offset(49)]
    pub padding: NveRecEdgeInsets,
    #[offset(65)]
    pub margin: NveRecEdgeInsets,
}

/// `SetStyle` (`StyleProps`).
#[nve_hybrid_record(size = 36)]
pub struct NveRecSetStyle {
    #[offset(0)]
    pub node_id: u32,
    #[offset(4)]
    pub background: NveRecColor,
    #[offset(8)]
    pub text_color: NveRecColor,
    #[offset(12)]
    pub border_color: NveRecColor,
    #[offset(16)]
    pub border_width: f32,
    #[offset(20)]
    pub border_radius: f32,
    #[offset(24)]
    pub opacity: f32,
    #[offset(28)]
    pub font_size: f32,
    #[offset(32)]
    pub z_index: i32,
}

/// `SetRawProp`; followed by `key_len` UTF-8 key bytes, one `NveValueTag` byte (`Null`..`Bytes`)
/// and the value: `Bool` u8, `I64` i64, `F64` f64, `Str`/`Bytes` u32 length + bytes.
#[nve_hybrid_record(size = 6)]
pub struct NveRecSetRawProp {
    #[offset(0)]
    pub node_id: u32,
    #[offset(4)]
    pub key_len: u16,
}

/// `SetEventMask` (`NveEventMask` bits).
#[nve_hybrid_record(size = 12)]
pub struct NveRecSetEventMask {
    #[offset(0)]
    pub node_id: u32,
    #[offset(4)]
    pub mask: u64,
}

/// `DispatchCommand`; followed by `name_len` UTF-8 bytes, a u32 payload length and the payload.
#[nve_hybrid_record(size = 6)]
pub struct NveRecDispatchCommand {
    #[offset(0)]
    pub node_id: u32,
    #[offset(4)]
    pub name_len: u16,
}

/// `Commit` (carries no node id).
#[nve_hybrid_record(size = 1)]
pub struct NveRecCommit {
    #[offset(0)]
    pub sync_mount: u8,
}

// ---------------------------------------------------------------------------------------------
// EventRing (`nve_abi::encode_events`)
// ---------------------------------------------------------------------------------------------

/// EventRing header; `count` `NveRecEvent`s follow, each with its payload.
#[nve_hybrid_record(size = 4)]
pub struct NveRecEventRing {
    #[offset(0)]
    pub count: u32,
}

/// One event; followed by the payload selected by `payload_tag` (`NveEventPayloadTag`).
/// Payload coordinates (`Point` x/y, `Scroll`, `Layout`) are f32 CSS pixels exactly as the
/// browser reports them: sub-pixel values are carried, never truncated or rounded.
#[nve_hybrid_record(size = 18)]
pub struct NveRecEvent {
    #[offset(0)]
    pub surface_id: u32,
    #[offset(4)]
    pub node_id: u32,
    #[offset(8)]
    pub timestamp_us: u64,
    #[offset(16)]
    pub kind: u8,
    #[offset(17)]
    pub payload_tag: u8,
}

/// `EventPayload::Scroll`.
#[nve_hybrid_record(size = 16)]
pub struct NveRecScrollPayload {
    #[offset(0)]
    pub x: f32,
    #[offset(4)]
    pub y: f32,
    #[offset(8)]
    pub content_width: f32,
    #[offset(12)]
    pub content_height: f32,
}

/// `EventPayload::Layout`.
#[nve_hybrid_record(size = 16)]
pub struct NveRecLayoutPayload {
    #[offset(0)]
    pub x: f32,
    #[offset(4)]
    pub y: f32,
    #[offset(8)]
    pub width: f32,
    #[offset(12)]
    pub height: f32,
}

/// `EventPayload::Text`; followed by `len` UTF-8 bytes.
#[nve_hybrid_record(size = 4)]
pub struct NveRecTextPayload {
    #[offset(0)]
    pub len: u32,
}

/// `EventPayload::Custom`; followed by `name_len` UTF-8 bytes, a u32 data length and the data.
#[nve_hybrid_record(size = 2)]
pub struct NveRecCustomPayload {
    #[offset(0)]
    pub name_len: u16,
}

/// `keydown` custom-event data (`NVE_KEYDOWN_MAGIC`, `NveKeydownFlag` bits); followed by the
/// UTF-8 `KeyboardEvent.key`.
#[nve_hybrid_record(size = 4)]
pub struct NveRecKeydown {
    #[offset(0)]
    #[len(3)]
    pub magic: &[u8],
    #[offset(3)]
    pub flags: u8,
}

// ---------------------------------------------------------------------------------------------
// NVE_DRAW1 canvas draw list (`nve_components::canvas_ir`)
// ---------------------------------------------------------------------------------------------

/// Draw-list header; `op_count` (`<= NVE_DRAW_MAX_OPS`) tagged draw records follow, the list ends
/// exactly after the last one. Every f32 must be finite.
#[nve_hybrid_record(size = 15)]
pub struct NveRecDrawHeader {
    #[offset(0)]
    #[len(9)]
    pub magic: &[u8],
    #[offset(9)]
    pub version: u16,
    #[offset(11)]
    pub op_count: u32,
}

/// `Clear`.
#[nve_hybrid_record(size = 4)]
pub struct NveRecDrawClear {
    #[offset(0)]
    pub color: NveRecColor,
}

/// `FillRect`.
#[nve_hybrid_record(size = 20)]
pub struct NveRecDrawFillRect {
    #[offset(0)]
    pub x: f32,
    #[offset(4)]
    pub y: f32,
    #[offset(8)]
    pub w: f32,
    #[offset(12)]
    pub h: f32,
    #[offset(16)]
    pub color: NveRecColor,
}

/// `FillRoundedRect`.
#[nve_hybrid_record(size = 24)]
pub struct NveRecDrawFillRoundedRect {
    #[offset(0)]
    pub x: f32,
    #[offset(4)]
    pub y: f32,
    #[offset(8)]
    pub w: f32,
    #[offset(12)]
    pub h: f32,
    #[offset(16)]
    pub radius: f32,
    #[offset(20)]
    pub color: NveRecColor,
}

/// `FillCircle`.
#[nve_hybrid_record(size = 16)]
pub struct NveRecDrawFillCircle {
    #[offset(0)]
    pub cx: f32,
    #[offset(4)]
    pub cy: f32,
    #[offset(8)]
    pub radius: f32,
    #[offset(12)]
    pub color: NveRecColor,
}

/// `StrokeLine`.
#[nve_hybrid_record(size = 24)]
pub struct NveRecDrawStrokeLine {
    #[offset(0)]
    pub x0: f32,
    #[offset(4)]
    pub y0: f32,
    #[offset(8)]
    pub x1: f32,
    #[offset(12)]
    pub y1: f32,
    #[offset(16)]
    pub width: f32,
    #[offset(20)]
    pub color: NveRecColor,
}

/// `StrokePolyline`; followed by `point_count` (`<= NVE_DRAW_MAX_POLYLINE_POINTS`) `NveRecPoint`s.
#[nve_hybrid_record(size = 12)]
pub struct NveRecDrawStrokePolyline {
    #[offset(0)]
    pub width: f32,
    #[offset(4)]
    pub color: NveRecColor,
    #[offset(8)]
    pub point_count: u32,
}

/// `ClipRect`.
#[nve_hybrid_record(size = 16)]
pub struct NveRecDrawClipRect {
    #[offset(0)]
    pub x: f32,
    #[offset(4)]
    pub y: f32,
    #[offset(8)]
    pub w: f32,
    #[offset(12)]
    pub h: f32,
}
