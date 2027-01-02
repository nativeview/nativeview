/// The record shapes `SceneReader` is generic over: one protocol per generated C struct of the
/// runtime scene ABI (conformed by `extension NvNodeRow: NodeRowABI {}` etc.), plus the
/// node identity, row-flag constants and validation errors they share.

/// Shape of the generated C `NvNodeRow` (32 bytes, Rust `nativeview_store::NodeRow`).
public protocol NodeRowABI {
    /// 128-bit attached-table bitset as little-endian `u32` words (`[u32; 4]` imports as a tuple).
    var table_set: (UInt32, UInt32, UInt32, UInt32) { get }
    var parent: UInt32 { get }
    var child_off: UInt32 { get }
    var child_len: UInt32 { get }
    var generation: UInt8 { get }
    var primary_slot: UInt8 { get }
    var effects: UInt8 { get }
    var flags: UInt8 { get }
}

/// Shape of the generated C `NvLayoutRect` (16 bytes, absolute surface coordinates).
public protocol LayoutRectABI {
    var x: Float { get }
    var y: Float { get }
    var width: Float { get }
    var height: Float { get }
}

/// Shape of the generated C `NvScrollOffset` (12 bytes): the visual child shift of one scroll container.
public protocol ScrollOffsetABI {
    var node_id: UInt32 { get }
    var x: Float { get }
    var y: Float { get }
}

/// Shape of the generated C `NvTextRun` (84 bytes): one styled UTF-8 run inside a compiled paragraph.
public protocol TextRunABI {
    var text_off: UInt32 { get }
    var text_len: UInt32 { get }
    var node_id: UInt32 { get }
    var color: UInt32 { get }
    var background: UInt32 { get }
    var font_size: Float { get }
    var letter_spacing: Float { get }
    var line_height: Float { get }
    var font_family_off: UInt32 { get }
    var font_family_len: UInt32 { get }
    var font_weight: UInt16 { get }
    var line_height_unit: UInt8 { get }
    var font_style: UInt8 { get }
    var text_decoration: UInt8 { get }
    var run_flags: UInt8 { get }
    var text_decoration_style: UInt8 { get }
    /// `NV_TEXT_DECORATION_SET_*` bits: which of the three values of the lines below are set.
    var text_decoration_set: UInt8 { get }
    var text_decoration_color: UInt32 { get }
    var text_decoration_thickness: Float { get }
    var text_underline_offset: Float { get }
    var font_variations: UInt32 { get }
    var font_var_off: UInt16 { get }
    var font_var_len: UInt16 { get }
    var font_features: UInt32 { get }
    var font_feat_off: UInt16 { get }
    var font_feat_len: UInt16 { get }
    /// Core-resolved superscript / subscript baseline shift in points (positive raises).
    var baseline_shift: Float { get }
    /// Resolved inherited `nv.res.text` `ResourceId` for `Typography::font_family` (`0` = host default).
    var font_family: UInt32 { get }
}

/// Shape of the generated C `NvOverlayItem` (32 bytes): one open top-layer overlay in viewport coordinates.
public protocol OverlayItemABI {
    var node_id: UInt32 { get }
    var x: Float { get }
    var y: Float { get }
    var width: Float { get }
    var height: Float { get }
    var flags: UInt16 { get }
    var layer: UInt8 { get }
    var placement: UInt8 { get }
    var backdrop_color: UInt32 { get }
    /// Live `NodeId` of the resolved anchor, `0` when unanchored.
    var anchor_node_id: UInt32 { get }
}

/// `flags` predicates over the generated `nvOverlayFlag*` bits.
public extension OverlayItemABI {
    var nodeId: NodeId { NodeId(raw: node_id) }
    var isModal: Bool { UInt32(flags) & nvOverlayFlagModal != 0 }
    var hasBackdropScrim: Bool { UInt32(flags) & nvOverlayFlagBackdropScrim != 0 }
    var lightDismiss: Bool { UInt32(flags) & nvOverlayFlagLightDismiss != 0 }
    /// The overlay requests platform-native presentation (`NATIVE`: set only on hosts declaring
    /// `nvHostCapNativeOverlay`).
    var isNative: Bool { UInt32(flags) & nvOverlayFlagNative != 0 }
    /// A `Popover`-layer overlay the host presents in an OS popover (`NSPopover` /
    /// `UIPopoverPresentationController`) instead of its own top layer.
    var isNativePopover: Bool { isNative && UInt32(layer) == nvOverlayLayerPopover }
    /// `placement` (`0...nvOverlayPlacementMax`), `nil` when out of range.
    var overlayPlacement: NvOverlayPlacement? { NvOverlayPlacement(rawValue: UInt32(placement)) }
    /// Scrim color, RGBA8888 `r | g<<8 | b<<16 | a<<24`.
    var backdropColor: UInt32 { backdrop_color }
}

/// `top_layer_states` scene-fact byte of one node (`NV_TOP_LAYER_STATE_*`).
public enum TopLayerState: UInt8, Sendable {
    /// Not a top-layer root.
    case none = 0
    /// Effectively-open top-layer root (listed in `overlays`).
    case hoisted = 1
    /// Closed overlay root: keep its subtree alive but hidden.
    case hidden = 2
}

/// Shape of the generated C `NvParagraphSpan` (40 bytes): compact descriptor for one paragraph root.
public protocol ParagraphSpanABI {
    var owner_node_id: UInt32 { get }
    var text_off: UInt32 { get }
    var text_len: UInt32 { get }
    var run_off: UInt32 { get }
    var run_len: UInt32 { get }
    var max_lines: UInt32 { get }
    var text_align: UInt8 { get }
    var white_space: UInt8 { get }
    var word_break: UInt8 { get }
    var overflow_wrap: UInt8 { get }
    var base_direction: UInt8 { get }
    var flags: UInt8 { get }
    var full_text_off: UInt32 { get }
    var full_text_len: UInt32 { get }
}

extension ParagraphSpanABI {
    /// `true` while the painted text is a `text-overflow` cut of the logical text.
    public var isTruncated: Bool { text_off != full_text_off || text_len != full_text_len }
}

/// Shape of the generated C `NvParamOverride` (32 bytes): one per-node typed parameter override.
public protocol ParamOverrideABI {
    var node_id: UInt32 { get }
    var kind: UInt32 { get }
    var key: UInt64 { get }
    var values: (Float, Float, Float, Float) { get }
}

public extension ParamOverrideABI {
    var nodeId: NodeId { NodeId(raw: node_id) }
    var asInt32: Int32 { Int32(bitPattern: values.0.bitPattern) }
}

/// Shape of the generated C `NvSceneView` (pointers implicitly unwrapped, as Swift imports C).
public protocol SceneViewABI {
    associatedtype Row: NodeRowABI
    associatedtype Rect: LayoutRectABI
    associatedtype Table: TableViewABI
    associatedtype Scroll: ScrollOffsetABI
    associatedtype ParagraphSpan: ParagraphSpanABI
    associatedtype TextRun: TextRunABI
    associatedtype OverlayItem: OverlayItemABI
    associatedtype Fact: SceneFactABI
    associatedtype ParamOverride: ParamOverrideABI

    var schema_hash: UInt64 { get }
    var frame_id: UInt64 { get }
    var node_capacity: UInt32 { get }
    var dirty_count: UInt32 { get }
    var removed_count: UInt32 { get }
    var text_slab_len: UInt32 { get }
    var children_slab_len: UInt32 { get }
    var table_count: UInt32 { get }
    var scroll_count: UInt32 { get }
    var scene_epoch: UInt32 { get }
    var dirty_resource_count: UInt32 { get }
    var moved_count: UInt32 { get }
    var paragraph_count: UInt32 { get }
    var paragraph_run_count: UInt32 { get }
    var paragraph_text_len: UInt32 { get }
    var overlay_count: UInt32 { get }
    var text_slab_epoch: UInt64 { get }
    var paragraph_epoch: UInt64 { get }
    var rows: UnsafePointer<Row>! { get }
    var rects: UnsafePointer<Rect>! { get }
    var text_slab: UnsafePointer<UInt8>! { get }
    var children_slab: UnsafePointer<UInt32>! { get }
    var dirty_indices: UnsafePointer<UInt32>! { get }
    var removed_ids: UnsafePointer<UInt32>! { get }
    var tables: UnsafePointer<Table>! { get }
    var scroll_offsets: UnsafePointer<Scroll>! { get }
    var dirty_resources: UnsafePointer<UInt32>! { get }
    var moved_indices: UnsafePointer<UInt32>! { get }
    var node_to_paragraph: UnsafePointer<UInt32>! { get }
    var paragraphs: UnsafePointer<ParagraphSpan>! { get }
    var paragraph_runs: UnsafePointer<TextRun>! { get }
    var paragraph_text: UnsafePointer<UInt8>! { get }
    var overlays: UnsafePointer<OverlayItem>! { get }
    var facts: UnsafePointer<Fact>! { get }
    var fact_count: UInt32 { get }
    var param_override_count: UInt32 { get }
    var param_overrides: UnsafePointer<ParamOverride>! { get }
}

public extension SceneViewABI {
    var text_slab_epoch: UInt64 { 0 }
    var paragraph_epoch: UInt64 { 0 }
}

public enum SceneError: Error, Equatable, Sendable {
    case nullView
    case schemaMismatch(expected: Key64, actual: Key64)
    case nullSlab
    case misalignedSlab
    case invalidUtf8
    /// Table `index` is malformed, its slot is `>= 128`, or an earlier table took its slot.
    case invalidTable(index: Int)
    /// A dirty or moved index is `>= node_capacity`.
    case nodeIndexOutOfRange
    /// Scroll-offset node ids or dirty resource ids are not strictly ascending.
    case unsortedIds
    /// Paragraph mapping, span range, run partition, UTF-8 boundary, or font-family slice is invalid.
    case invalidParagraph
    /// An `NvOverlayItem` entry has an invalid/dead/stale/duplicate node id, non-finite rect, layer, flags, or pad.
    case invalidOverlay
    /// The `facts` table is rejected by the generated `SceneFacts.resolve`.
    case invalidSceneFact(SceneFactError)
    /// An overlay item is not hoisted, or the close target / topmost modal is no open overlay.
    case invalidTopLayerState
    /// `param_overrides` has an invalid kind or is not strictly ascending by `(node_id, key)`.
    case invalidParamOverride
}

/// Node identity (Rust `nativeview_store::NodeId`): `index: 24 | generation: 8`; raw `0` is the null node.
public struct NodeId: Hashable, Sendable, CustomStringConvertible {
    public static let indexBits: UInt32 = 24
    public static let maxIndex: UInt32 = (1 << indexBits) - 1
    public static let null = NodeId(raw: 0)
    /// Root of every surface (index 1, generation 0).
    public static let root = NodeId(raw: 1)

    public let raw: UInt32

    public init(raw: UInt32) { self.raw = raw }

    /// `index` is masked to 24 bits exactly like Rust `NodeId::new`.
    public init(index: UInt32, generation: UInt8) {
        raw = UInt32(generation) << Self.indexBits | (index & Self.maxIndex)
    }

    /// Slot index into `rows` / `rects` / dense table rows.
    public var index: Int { Int(raw & Self.maxIndex) }
    public var generation: UInt8 { UInt8(truncatingIfNeeded: raw >> Self.indexBits) }
    public var isNull: Bool { raw == 0 }
    public var description: String { "NodeId(\(index)v\(generation))" }
}

/// `NvNodeRow.flags` bit of an allocated live slot (`NV_NODE_ROW_FLAG_LIVE`).
public let nodeRowFlagLive: UInt8 = 1 << 0
/// `NvNodeRow.flags` bit of an inline run/container inside a paragraph (`NV_NODE_ROW_FLAG_INLINE`).
public let nodeRowFlagInline: UInt8 = 1 << 1
/// `NvParagraphSpan.flags`: text slice lives zero-copy in `text_slab`.
public let paragraphFlagStoreTextSlab: UInt8 = 1 << 0
/// Sentinel value in `node_to_paragraph` meaning the node is not a paragraph root.
public let paragraphNone: UInt32 = UInt32.max
/// `NvNodeRow.primary_slot` of a plain container (no realizing table).
public let primarySlotNone: UInt8 = 0xFF

public extension NodeRowABI {
    var isLive: Bool { flags & nodeRowFlagLive != 0 }
    var isInline: Bool { isLive && (flags & nodeRowFlagInline != 0) }
    var parentId: NodeId { NodeId(raw: parent) }

    /// `true` when table `slot` (`0..<128`) is attached to this node.
    func hasTable(slot: UInt8) -> Bool {
        guard slot < 128 else { return false }
        let bit = UInt32(1) << UInt32(slot & 31)
        switch slot >> 5 {
        case 0: return table_set.0 & bit != 0
        case 1: return table_set.1 & bit != 0
        case 2: return table_set.2 & bit != 0
        default: return table_set.3 & bit != 0
        }
    }
}
