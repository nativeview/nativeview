import CNveAbi
import CoreGraphics
import Foundation
import NveHost

/// Published ABI v9 top-layer overlay descriptor in viewport coordinates.
public struct NveTopLayerOverlay: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let flags: UInt16
    public let layer: UInt8

    public init(id: NodeId, frame: CGRect, flags: UInt16, layer: UInt8) {
        self.id = id
        self.frame = frame
        self.flags = flags
        self.layer = layer
    }

    public var isModal: Bool { (flags & UInt16(NVE_OVERLAY_FLAG_MODAL)) != 0 }
    public var hasBackdropScrim: Bool { (flags & UInt16(NVE_OVERLAY_FLAG_BACKDROP_SCRIM)) != 0 }
    public var lightDismiss: Bool { (flags & UInt16(NVE_OVERLAY_FLAG_LIGHT_DISMISS)) != 0 }
}

/// Partitioned native overlay & accessibility sets separating background DOM content from
/// hoisted top-layer overlays so background controls stay inert and never float above scrims.
public struct NveLayeredSceneOverlays: Equatable, Sendable {
    public let backgroundInputs: [NveTextInputDescriptor]
    public let backgroundSelectableTexts: [NveSelectableTextDescriptor]
    public let backgroundAccessibility: [NveSceneAccessibilityElement]
    public let topLayerInputs: [NveTextInputDescriptor]
    public let topLayerSelectableTexts: [NveSelectableTextDescriptor]
    public let topLayerAccessibility: [NveSceneAccessibilityElement]
    public let overlays: [NveTopLayerOverlay]

    public var hasModalOverlay: Bool { overlays.contains { $0.isModal } }
    public var topmostDismissibleOverlayId: NodeId? {
        overlays.last { $0.isModal || $0.lightDismiss }?.id
    }
}

/// Result of evaluating a primary tap/press against active top-layer overlays.
public enum NveTopLayerPressOutcome: Equatable, Sendable {
    /// Point hit inside an overlay or passed through non-modal overlays.
    case passThrough
    /// Outside press dismissed a `LIGHT_DISMISS` overlay (caller sends non-bubbling `"close"`).
    case dismiss(NodeId)
    /// Outside press landed on a modal backdrop without `LIGHT_DISMISS`; background stays blocked.
    case blockedByModal
}

public extension NveSceneStore {
    /// Evaluates whether a primary press at `point` triggers top-layer light-dismissal, is blocked
    /// by a modal backdrop, or passes through to hit-testing.
    func evaluateTopLayerPress(at point: CGPoint) -> NveTopLayerPressOutcome {
        withTables { t -> NveTopLayerPressOutcome in
            for ov in t.scene.overlays.reversed() {
                let ovId = NodeId(raw: ov.node_id)
                let ovRect = CGRect(
                    x: CGFloat(ov.x), y: CGFloat(ov.y),
                    width: CGFloat(ov.width), height: CGFloat(ov.height)
                )
                if ovRect.contains(point) { return .passThrough }
                let isModal = (ov.flags & UInt16(NVE_OVERLAY_FLAG_MODAL)) != 0
                let lightDismiss = (ov.flags & UInt16(NVE_OVERLAY_FLAG_LIGHT_DISMISS)) != 0
                if isModal {
                    return lightDismiss ? .dismiss(ovId) : .blockedByModal
                }
                if lightDismiss {
                    return .dismiss(ovId)
                }
            }
            return .passThrough
        } ?? .passThrough
    }

    var hasOpenModalOverlay: Bool {
        withTables { t in
            t.scene.overlays.contains { ($0.flags & UInt16(NVE_OVERLAY_FLAG_MODAL)) != 0 }
        } ?? false
    }

    var topmostDismissibleOverlayId: NodeId? {
        withTables { t -> NodeId? in
            for ov in t.scene.overlays.reversed() {
                let isModal = (ov.flags & UInt16(NVE_OVERLAY_FLAG_MODAL)) != 0
                let lightDismiss = (ov.flags & UInt16(NVE_OVERLAY_FLAG_LIGHT_DISMISS)) != 0
                if isModal || lightDismiss { return NodeId(raw: ov.node_id) }
            }
            return nil
        } ?? nil
    }

    /// Collects background and top-layer native overlays (editable inputs, selectable text, and
    /// accessibility elements) in one `SceneReader.open()` pass, suppressing background layers
    /// whenever an open modal overlay is active.
    func layeredSceneOverlays(
        includeTextInputs: Bool,
        includeSelectableText: Bool
    ) -> NveLayeredSceneOverlays {
        withTables { tables in
            let overlays = tables.scene.overlays.map { ov in
                NveTopLayerOverlay(
                    id: NodeId(raw: ov.node_id),
                    frame: CGRect(x: CGFloat(ov.x), y: CGFloat(ov.y), width: CGFloat(ov.width), height: CGFloat(ov.height)),
                    flags: ov.flags,
                    layer: ov.layer
                )
            }
            let modalIndex = overlays.lastIndex { $0.isModal }
            var bgInputs: [NveTextInputDescriptor] = []
            var bgSelectable: [NveSelectableTextDescriptor] = []
            var bgA11y: [NveSceneAccessibilityElement] = []
            if modalIndex == nil, let root = tables.scene.index(of: .root) {
                collectSubtreeOverlays(
                    tables, root: root, translate: .zero,
                    includeTextInputs: includeTextInputs, includeSelectableText: includeSelectableText,
                    inputs: &bgInputs, selectable: &bgSelectable, accessibility: &bgA11y
                )
            }
            var topInputs: [NveTextInputDescriptor] = []
            var topSelectable: [NveSelectableTextDescriptor] = []
            var topA11y: [NveSceneAccessibilityElement] = []
            if !overlays.isEmpty {
                let start = modalIndex ?? 0
                for ov in overlays[start...] {
                    guard let idx = tables.scene.index(of: ov.id) else { continue }
                    let base = tables.rect(idx)
                    let shift = CGPoint(x: ov.frame.minX - base.minX, y: ov.frame.minY - base.minY)
                    collectSubtreeOverlays(
                        tables, root: idx, translate: shift,
                        includeTextInputs: includeTextInputs, includeSelectableText: includeSelectableText,
                        inputs: &topInputs, selectable: &topSelectable, accessibility: &topA11y
                    )
                }
            }
            return NveLayeredSceneOverlays(
                backgroundInputs: bgInputs,
                backgroundSelectableTexts: bgSelectable,
                backgroundAccessibility: bgA11y,
                topLayerInputs: topInputs,
                topLayerSelectableTexts: topSelectable,
                topLayerAccessibility: topA11y,
                overlays: overlays
            )
        } ?? NveLayeredSceneOverlays(
            backgroundInputs: [], backgroundSelectableTexts: [], backgroundAccessibility: [],
            topLayerInputs: [], topLayerSelectableTexts: [], topLayerAccessibility: [],
            overlays: []
        )
    }

    /// Resolves scroll targeting within active top-layer overlays (or blocks background scroll
    /// when a modal/scrim covers `point`). Returns `nil` to fall through to background content.
    internal func topLayerScrollResolution(in t: NveRuntimeTables, at point: CGPoint) -> (handled: Bool, target: NodeId?) {
        for ov in t.scene.overlays.reversed() {
            let ovId = NodeId(raw: ov.node_id)
            guard let ovIdx = t.scene.index(of: ovId) else { continue }
            let ovRect = CGRect(
                x: CGFloat(ov.x), y: CGFloat(ov.y),
                width: CGFloat(ov.width), height: CGFloat(ov.height)
            )
            if ovRect.contains(point) {
                let base = t.rect(ovIdx)
                let local = CGPoint(x: point.x - ovRect.minX + base.minX, y: point.y - ovRect.minY + base.minY)
                return (true, walkScrollTarget(in: t, start: ovIdx, point: local))
            }
            let isModal = (ov.flags & UInt16(NVE_OVERLAY_FLAG_MODAL)) != 0
            let hasScrim = (ov.flags & UInt16(NVE_OVERLAY_FLAG_BACKDROP_SCRIM)) != 0
            if isModal || hasScrim { return (true, nil) }
        }
        return (false, nil)
    }
}
