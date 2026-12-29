import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost

/// Native overlay & accessibility sets of one published frame, partitioned into background content
/// and hoisted top-layer overlays (`NativeViewHost.TopLayerPolicy`): while a modal is open the background
/// and the overlays below the modal are inert (nothing of them is mounted, so they are
/// non-targetable, non-focusable and hidden from accessibility) and never float above the scrim.
/// Built once per frame (`NvSceneStore.layeredSceneOverlays`), so view bodies only read it.
public struct NvLayeredSceneOverlays: Equatable, Sendable {
    public let backgroundOverlays: [NvAnyOverlayDescriptor]
    public let backgroundSelectableTexts: [NvSelectableTextDescriptor]
    public let backgroundAccessibility: [NvSceneAccessibilityElement]
    public let topLayerOverlays: [NvAnyOverlayDescriptor]
    public let topLayerSelectableTexts: [NvSelectableTextDescriptor]
    public let topLayerAccessibility: [NvSceneAccessibilityElement]
    /// The accessibility elements the canvases expose: those no native overlay / selectable-text view
    /// already exposes.
    public let backgroundAccessibilityLayer: [NvSceneAccessibilityElement]
    public let topLayerAccessibilityLayer: [NvSceneAccessibilityElement]
    /// Open overlays (`NvSceneView.overlays`).
    public let overlayCount: Int
    public let hasModalOverlay: Bool
    /// The top-layer canvas takes pointer input: an overlay blocks input below it (modal / scrim)
    /// or light-dismisses on an outside press.
    public let capturesHits: Bool
    /// `true` when at least one active paint component node requires a 1 Hz `TimelineView` redraw.
    public let hasTimeVaryingComponents: Bool
    /// Ids the canvases skip because a native view draws them (overlay components, selectable text)
    /// and the accessibility elements those native views already expose.
    public let backgroundSkip: Skip
    public let topLayerSkip: Skip
    /// Visible source `SharedTransition` anchors for `.matchedTransitionSource(id:in:)`.
    public let zoomSources: [NvZoomSourceItem]
    /// Active `.navigationTransition(.zoom)` destination subtree, if matched to a source.
    public let zoomDestination: NvZoomDestinationItem?
    public let zoomDestinationIds: Set<NodeId>

    public struct Skip: Equatable, Sendable {
        public let overlays: Set<NodeId>
        public let texts: Set<NodeId>
        public let accessibility: Set<NodeId>

        public static let empty = Skip([], [])

        public func union(_ other: Skip) -> Skip {
            Skip(overlays: overlays.union(other.overlays), texts: texts.union(other.texts))
        }

        private init(overlays: Set<NodeId>, texts: Set<NodeId>) {
            self.overlays = overlays
            self.texts = texts
            accessibility = overlays.union(texts)
        }

        init(_ overlays: [NvAnyOverlayDescriptor], _ texts: [NvSelectableTextDescriptor]) {
            self.overlays = Set(overlays.map(\.id))
            self.texts = Set(texts.map(\.id))
            accessibility = self.overlays.union(self.texts)
        }
    }

    public static let empty = NvLayeredSceneOverlays(
        background: ([], [], []), topLayer: ([], [], []), zoomSources: [], zoomDestination: nil,
        overlayCount: 0, hasModalOverlay: false, capturesHits: false, hasTimeVaryingComponents: false)

    init(
        background: ([NvAnyOverlayDescriptor], [NvSelectableTextDescriptor], [NvSceneAccessibilityElement]),
        topLayer: ([NvAnyOverlayDescriptor], [NvSelectableTextDescriptor], [NvSceneAccessibilityElement]),
        zoomSources: [NvZoomSourceItem] = [], zoomDestination: NvZoomDestinationItem? = nil,
        overlayCount: Int, hasModalOverlay: Bool, capturesHits: Bool, hasTimeVaryingComponents: Bool = false
    ) {
        let bgSkip = Skip(background.0, background.1), topSkip = Skip(topLayer.0, topLayer.1)
        (backgroundOverlays, backgroundSelectableTexts, backgroundAccessibility) = background
        (topLayerOverlays, topLayerSelectableTexts, topLayerAccessibility) = topLayer
        backgroundAccessibilityLayer = background.2.filter { !bgSkip.accessibility.contains($0.id) }
        topLayerAccessibilityLayer = topLayer.2.filter { !topSkip.accessibility.contains($0.id) }
        (backgroundSkip, topLayerSkip) = (bgSkip, topSkip)
        self.zoomSources = zoomSources
        self.zoomDestination = zoomDestination
        zoomDestinationIds = zoomDestination.map { [$0.id] } ?? []
        (self.overlayCount, self.hasModalOverlay, self.capturesHits, self.hasTimeVaryingComponents) =
            (overlayCount, hasModalOverlay, capturesHits, hasTimeVaryingComponents)
    }
}

/// Cache key of `NvSceneStore.layeredSceneOverlays`: one build per published frame and options.
struct NvLayeredSceneKey: Equatable {
    let epoch: UInt32
    let frame: UInt64
    let componentRevision: UInt64
    let includeOverlays: Bool
    let includeSelectableText: Bool
}

public extension NvSceneStore {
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

    /// Background and top-layer native overlays (registered interactive overlay components,
    /// selectable text, accessibility elements) of the published frame, cached per frame.
    func layeredSceneOverlays(includeOverlays: Bool = true, includeSelectableText: Bool = false) -> NvLayeredSceneOverlays {
        withTables { tables in
            let key = NvLayeredSceneKey(
                epoch: tables.scene.sceneEpoch, frame: tables.scene.frameId,
                componentRevision: components.revision,
                includeOverlays: includeOverlays, includeSelectableText: includeSelectableText)
            if let cached = layeredCache, cached.key == key { return cached.value }
            let value = buildLayered(tables, includeOverlays: includeOverlays, includeSelectableText: includeSelectableText)
            layeredCache = (key, value)
            return value
        } ?? .empty
    }

    private func buildLayered(
        _ tables: NvRuntimeTables, includeOverlays: Bool, includeSelectableText: Bool
    ) -> NvLayeredSceneOverlays {
        let policy = tables.scene.topLayer
        let modalIndex = policy.topmostModalIndex
        let hasModal = modalIndex < policy.overlays.count
        var background: ([NvAnyOverlayDescriptor], [NvSelectableTextDescriptor], [NvSceneAccessibilityElement]) =
            ([], [], [])
        if !hasModal, let root = tables.scene.index(of: .root) {
            collectSubtreeOverlays(
                tables, root: root, translate: .zero,
                includeOverlays: includeOverlays, includeSelectableText: includeSelectableText,
                overlays: &background.0, selectable: &background.1, accessibility: &background.2)
        }
        var top: ([NvAnyOverlayDescriptor], [NvSelectableTextDescriptor], [NvSceneAccessibilityElement]) = ([], [], [])
        var capturesHits = false
        for i in policy.overlays.indices {
            let ov = policy.overlays[i]
            // Overlays below the topmost modal are inert like the background content.
            guard !policy.isInert(i) else { continue }
            capturesHits = capturesHits || ov.blocksInput || ov.lightDismiss
            guard let idx = tables.scene.index(of: ov.nodeId) else { continue }
            let base = tables.rect(idx)
            let shift = CGPoint(x: CGFloat(ov.x) - base.minX, y: CGFloat(ov.y) - base.minY)
            collectSubtreeOverlays(
                tables, root: idx, translate: shift,
                includeOverlays: includeOverlays, includeSelectableText: includeSelectableText,
                overlays: &top.0, selectable: &top.1, accessibility: &top.2)
        }
        let hasTimeVarying = tables.boundComponents?.hasTimeVaryingNodes(in: tables) ?? false
        let zoom = extractZoomTransitions(tables, includeOverlays: includeOverlays, includeSelectableText: includeSelectableText)
        return NvLayeredSceneOverlays(
            background: background, topLayer: top,
            zoomSources: zoom.sources, zoomDestination: zoom.destination,
            overlayCount: policy.overlays.count, hasModalOverlay: hasModal,
            capturesHits: capturesHits, hasTimeVaryingComponents: hasTimeVarying)
    }

    /// Resolves scroll targeting within active top-layer overlays (or blocks background scroll
    /// when a modal/scrim covers `point`). Returns `nil` to fall through to background content.
    internal func topLayerScrollResolution(in t: NvRuntimeTables, at point: CGPoint) -> (handled: Bool, target: NodeId?) {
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

    // MARK: Accessibility

    func accessibilityElements() -> [NvSceneAccessibilityElement] {
        sceneOverlays(includeOverlays: false, includeSelectableText: false).accessibility
    }

    internal func collect(
        _ t: NvRuntimeTables, _ i: Int, inheritedVisible: Bool = true, translate: CGPoint, clip: CGRect?,
        insideListItem: Bool = false, into out: inout [NvSceneAccessibilityElement]
    ) {
        guard !t.isDisplayNone(i), !t.ownInert(i), let id = t.scene.nodeId(at: i) else { return }
        let a11y = t.accessibility(i)
        if a11y?.hidden == true { return }
        let nodeVisible: Bool = switch t.visibility(i) { case .visible: true; case .hidden: false; case .inherit: inheritedVisible }
        let st = t.stickyOffset(i, store: self)
        let shifted = CGPoint(x: translate.x + st.x, y: translate.y + st.y)
        let rect = t.rect(i).offsetBy(dx: shifted.x, dy: shifted.y)
        let visible = clip.map { rect.intersection($0) } ?? rect
        let isVisible = nodeVisible && !visible.isNull && visible.width > 0 && visible.height > 0
        let effPresentation = Self.isEffectivePresentation(t, i, a11y: a11y)
        let isList = a11y?.role == .list
        let isListItem = a11y?.role == .listItem
        var childInsideListItem = isList ? false : insideListItem
        if isVisible && !effPresentation {
            let overlayInfo = t.registeredOverlayComponent(at: i).flatMap { $0.component.accessibilityInfo(tables: t, table: $0.table, rowIndex: $0.row, nodeIndex: i) }
            let fallback = t.registeredPaintComponent(at: i).flatMap { $0.component.accessibilityFallback(tables: t, table: $0.table, rowIndex: $0.row, nodeIndex: i) }
            var role = Self.role(t, i, aria: effPresentation ? .presentation : (a11y?.role == .presentation ? nil : a11y?.role), overlayRole: overlayInfo?.role)
            if role == .none, a11y?.role == nil || a11y?.role == .presentation, let fb = fallback { role = fb.role }
            let interactive = role == .button || role == .link || role == .textField
            var label = a11y?.label ?? "", value = a11y?.value, hint = a11y?.hint
            if let overlayInfo {
                if label.isEmpty { label = overlayInfo.label }
                if let ovValue = overlayInfo.value, !ovValue.isEmpty { value = ovValue }
                if hint == nil, let ovHint = overlayInfo.hint, !ovHint.isEmpty, label != ovHint { hint = ovHint }
            } else if label.isEmpty {
                if interactive || isListItem { appendAccessibleText(t, i, inheritedVisible: nodeVisible, isRoot: true, into: &label); if label.isEmpty, let fb = fallback { label = fb.label } }
                else if role != .none { label = t.text(i) ?? fallback?.label ?? "" }
            }
            let hasLive = a11y?.live != nil && a11y?.live != .off
            let hasRange = a11y?.valueNow != nil && a11y?.valueMin != nil && a11y?.valueMax != nil
            let hasListPos = (a11y?.posInSet ?? 0) > 0
            let keyShortcuts = a11y?.keyShortcuts?.isEmpty == true ? nil : a11y?.keyShortcuts
            let hasRichA11y = interactive || role == .header || role == .image ||
                a11y?.current != nil || a11y?.selected != nil || a11y?.checked != nil ||
                a11y?.expanded != nil || a11y?.required == true || hasLive || hasRange || hasListPos ||
                (value?.isEmpty == false) || (hint?.isEmpty == false) || keyShortcuts != nil
            let skipPlainInListItem = insideListItem && !isList && !isListItem && !hasRichA11y
            if !skipPlainInListItem && (hasRichA11y || (!label.isEmpty && role != .none) || a11y?.label != nil) {
                out.append(NvSceneAccessibilityElement(
                    id: id, frame: visible, label: label, value: value, hint: hint?.isEmpty == true ? nil : hint,
                    role: role, isInteractive: interactive, isSecure: overlayInfo?.isSecure == true,
                    current: a11y?.current, isSelected: a11y?.selected == .true_ || a11y?.current != nil,
                    isRequired: a11y?.required == true,
                    checked: a11y?.checked, expanded: a11y?.expanded, live: a11y?.live,
                    valueNow: a11y?.valueNow, valueMin: a11y?.valueMin, valueMax: a11y?.valueMax,
                    posInSet: a11y?.posInSet ?? 0, setSize: a11y?.setSize ?? 0, keyShortcuts: keyShortcuts))
                if interactive { return }  // A control's subtree is its label.
                if isListItem { childInsideListItem = true }
            }
        }
        let clipsChildren = t.clipsChildren(i)
        var next = shifted
        if t.isScroll(i) {
            let o = scrollOffset(for: id)
            next.x -= o.x
            next.y -= o.y
        }
        for c in t.paintOrderedChildren(i) {
            collect(t, c, inheritedVisible: nodeVisible, translate: next, clip: clipsChildren ? visible : clip,
                    insideListItem: childInsideListItem, into: &out)
        }
    }

    private static func isEffectivePresentation(
        _ t: NvRuntimeTables, _ i: Int, a11y: NvRuntimeTables.AccessibilityNodeInfo?
    ) -> Bool {
        guard a11y?.role == .presentation else { return false }
        if t.scene.facts.focusableAt(UInt32(i)) != 0 { return false }
        if let l = a11y?.label, !l.isEmpty { return false }
        if let h = a11y?.hint, !h.isEmpty { return false }
        if let ks = a11y?.keyShortcuts, !ks.isEmpty { return false }
        return a11y?.current == nil && a11y?.live == nil
    }

    private static func role(
        _ t: NvRuntimeTables, _ i: Int, aria: NvAriaRole?, overlayRole: NvAccessibilityRole?
    ) -> NvAccessibilityRole {
        switch aria {
        case .presentation?: return .none; case .button?: return .button; case .link?: return .link
        case .heading?: return .header; case .image?: return .image; case .textBox?, .searchBox?: return .textField
        case .scrollArea?: return .scrollView; case .text?: return .text; default: break
        }
        if let overlayRole, overlayRole != .none { return overlayRole }
        if t.isInteractive(i) { return .button }
        if t.isScroll(i) { return .scrollView }
        if t.text(i) != nil { return t.textStyle(i).fontSize >= inferredHeadingFontSize ? .header : .text }
        return .none
    }

    private func appendAccessibleText(_ t: NvRuntimeTables, _ i: Int, inheritedVisible: Bool, isRoot: Bool = true, into out: inout String) {
        if t.isDisplayNone(i) || t.ownInert(i) { return }
        let a11y = t.accessibility(i)
        if a11y?.hidden == true { return }
        if !isRoot, a11y?.role == .list || a11y?.role == .listItem { return }
        let vis: Bool = switch t.visibility(i) { case .visible: true; case .hidden: false; case .inherit: inheritedVisible }
        if vis, let chunk = (a11y?.label?.isEmpty == false ? a11y?.label : nil) ?? (t.text(i)?.isEmpty == false ? t.text(i) : nil) {
            if !out.isEmpty { out.append(" ") }
            out.append(chunk)
            return
        }
        for c in t.paintOrderedChildren(i) { appendAccessibleText(t, c, inheritedVisible: vis, isRoot: false, into: &out) }
    }
}
