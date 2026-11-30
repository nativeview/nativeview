import CNveAbi
import CoreGraphics
import Foundation
import NveHost

/// Native overlay & accessibility sets of one published frame, partitioned into background content
/// and hoisted top-layer overlays (`NveHost.TopLayerPolicy`): while a modal is open the background
/// and the overlays below the modal are inert (nothing of them is mounted, so they are
/// non-targetable, non-focusable and hidden from accessibility) and never float above the scrim.
/// Built once per frame (`NveSceneStore.layeredSceneOverlays`), so view bodies only read it.
public struct NveLayeredSceneOverlays: Equatable, Sendable {
    public let backgroundInputs: [NveTextInputDescriptor]
    public let backgroundSelectableTexts: [NveSelectableTextDescriptor]
    public let backgroundAccessibility: [NveSceneAccessibilityElement]
    public let topLayerInputs: [NveTextInputDescriptor]
    public let topLayerSelectableTexts: [NveSelectableTextDescriptor]
    public let topLayerAccessibility: [NveSceneAccessibilityElement]
    /// The accessibility elements the canvases expose: those no native input / selectable-text view
    /// already exposes.
    public let backgroundAccessibilityLayer: [NveSceneAccessibilityElement]
    public let topLayerAccessibilityLayer: [NveSceneAccessibilityElement]
    /// Open overlays (`NveSceneView.overlays`).
    public let overlayCount: Int
    public let hasModalOverlay: Bool
    /// The top-layer canvas takes pointer input: an overlay blocks input below it (modal / scrim)
    /// or light-dismisses on an outside press.
    public let capturesHits: Bool
    /// Ids the canvases skip because a native view draws them (inputs, selectable text) and the
    /// accessibility elements those native views already expose.
    public let backgroundSkip: Skip
    public let topLayerSkip: Skip

    public struct Skip: Equatable, Sendable {
        public let inputs: Set<NodeId>
        public let texts: Set<NodeId>
        public let accessibility: Set<NodeId>

        init(_ inputs: [NveTextInputDescriptor], _ texts: [NveSelectableTextDescriptor]) {
            self.inputs = Set(inputs.map(\.id))
            self.texts = Set(texts.map(\.id))
            accessibility = self.inputs.union(self.texts)
        }
    }

    public static let empty = NveLayeredSceneOverlays(
        background: ([], [], []), topLayer: ([], [], []), overlayCount: 0, hasModalOverlay: false, capturesHits: false)

    init(
        background: ([NveTextInputDescriptor], [NveSelectableTextDescriptor], [NveSceneAccessibilityElement]),
        topLayer: ([NveTextInputDescriptor], [NveSelectableTextDescriptor], [NveSceneAccessibilityElement]),
        overlayCount: Int, hasModalOverlay: Bool, capturesHits: Bool
    ) {
        let bgSkip = Skip(background.0, background.1)
        let topSkip = Skip(topLayer.0, topLayer.1)
        backgroundInputs = background.0
        backgroundSelectableTexts = background.1
        topLayerInputs = topLayer.0
        topLayerSelectableTexts = topLayer.1
        backgroundAccessibility = background.2
        topLayerAccessibility = topLayer.2
        backgroundAccessibilityLayer = background.2.filter { !bgSkip.accessibility.contains($0.id) }
        topLayerAccessibilityLayer = topLayer.2.filter { !topSkip.accessibility.contains($0.id) }
        backgroundSkip = bgSkip
        topLayerSkip = topSkip
        self.overlayCount = overlayCount
        self.hasModalOverlay = hasModalOverlay
        self.capturesHits = capturesHits
    }
}

/// Cache key of `NveSceneStore.layeredSceneOverlays`: one build per published frame and options.
struct NveLayeredSceneKey: Equatable {
    let epoch: UInt32
    let frame: UInt64
    let includeTextInputs: Bool
    let includeSelectableText: Bool
}

public extension NveSceneStore {
    /// Primary pointer-DOWN outcome at `point` against the open overlays (`TopLayerPolicy`):
    /// `dismiss` receives every overlay to close (front to back; the caller sends them `"close"`
    /// in one batch once this returns) and the caller swallows the press on a modal barrier.
    func topLayerPress(at point: CGPoint, dismiss: (NodeId) -> Void = { _ in }) -> TopLayerPress {
        // The press hit is the deepest painted node (the `nve_layout::top_layer_press` contract).
        // When the runtime cannot answer, the hit is unknown, never "nothing hit": the policy is
        // skipped instead of light-dismissing every overlay.
        guard let painted = try? session.hitTestPainted(point) else { return .none }
        let hit = painted.isNull ? nil : painted
        return withTables { t in
            t.scene.topLayer.pressOutcome(
                x: Float(point.x), y: Float(point.y), hit: hit, tree: SceneTopLayerTree(t.scene), dismiss: dismiss)
        } ?? .none
    }

    /// The overlay the runtime closes for an unconsumed close-request key (the published
    /// `close_target` fact; `nil`: none).
    var closeRequestTarget: NodeId? { withTables { $0.scene.topLayer.closeTarget } ?? nil }

    /// Whether raw `nodeId` is live in the published frame and can hold focus (the runtime's
    /// `focusable` fact; never re-derived).
    func isFocusable(_ nodeId: UInt32) -> Bool {
        withTables { t in
            t.scene.index(of: NodeId(raw: nodeId)).map { t.scene.facts.focusableAt(UInt32($0)) != 0 } ?? false
        } ?? false
    }

    /// Background and top-layer native overlays (editable inputs, selectable text, accessibility
    /// elements) of the published frame, built in one `SceneReader` pass and cached per frame.
    func layeredSceneOverlays(includeTextInputs: Bool, includeSelectableText: Bool) -> NveLayeredSceneOverlays {
        withTables { tables in
            let key = NveLayeredSceneKey(
                epoch: tables.scene.sceneEpoch, frame: tables.scene.frameId,
                includeTextInputs: includeTextInputs, includeSelectableText: includeSelectableText)
            if let cached = layeredCache, cached.key == key { return cached.value }
            let value = buildLayered(tables, includeTextInputs: includeTextInputs, includeSelectableText: includeSelectableText)
            layeredCache = (key, value)
            return value
        } ?? .empty
    }

    private func buildLayered(
        _ tables: NveRuntimeTables, includeTextInputs: Bool, includeSelectableText: Bool
    ) -> NveLayeredSceneOverlays {
        let policy = tables.scene.topLayer
        let modalIndex = policy.topmostModalIndex
        let hasModal = modalIndex < policy.overlays.count
        var background: ([NveTextInputDescriptor], [NveSelectableTextDescriptor], [NveSceneAccessibilityElement]) =
            ([], [], [])
        if !hasModal, let root = tables.scene.index(of: .root) {
            collectSubtreeOverlays(
                tables, root: root, translate: .zero,
                includeTextInputs: includeTextInputs, includeSelectableText: includeSelectableText,
                inputs: &background.0, selectable: &background.1, accessibility: &background.2)
        }
        var top: ([NveTextInputDescriptor], [NveSelectableTextDescriptor], [NveSceneAccessibilityElement]) = ([], [], [])
        var capturesHits = false
        // Overlays below the topmost modal are inert like the background content.
        for i in policy.overlays.indices where !policy.isInert(i) {
            let ov = policy.overlays[i]
            capturesHits = capturesHits || ov.blocksInput || ov.lightDismiss
            guard let idx = tables.scene.index(of: ov.nodeId) else { continue }
            let base = tables.rect(idx)
            let shift = CGPoint(x: CGFloat(ov.x) - base.minX, y: CGFloat(ov.y) - base.minY)
            collectSubtreeOverlays(
                tables, root: idx, translate: shift,
                includeTextInputs: includeTextInputs, includeSelectableText: includeSelectableText,
                inputs: &top.0, selectable: &top.1, accessibility: &top.2)
        }
        return NveLayeredSceneOverlays(
            background: background, topLayer: top, overlayCount: policy.overlays.count,
            hasModalOverlay: hasModal, capturesHits: capturesHits)
    }

    /// Resolves scroll targeting within active top-layer overlays (or blocks background scroll
    /// when a modal/scrim covers `point`). Returns `nil` to fall through to background content.
    internal func topLayerScrollResolution(in t: NveRuntimeTables, at point: CGPoint) -> (handled: Bool, target: NodeId?) {
        for ov in t.scene.overlays.reversed() {
            guard let ovIdx = t.scene.index(of: ov.nodeId) else { continue }
            if ov.contains(x: Float(point.x), y: Float(point.y)) {
                let base = t.rect(ovIdx)
                let local = CGPoint(x: point.x - CGFloat(ov.x) + base.minX, y: point.y - CGFloat(ov.y) + base.minY)
                return (true, walkScrollTarget(in: t, start: ovIdx, point: local))
            }
            if ov.blocksInput { return (true, nil) }
        }
        return (false, nil)
    }
}
