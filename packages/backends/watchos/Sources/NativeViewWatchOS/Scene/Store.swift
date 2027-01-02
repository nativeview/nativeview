import CNvAbi
import Combine
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi

/// Accessibility role exposed for a scene node.
public enum NvAccessibilityRole: Equatable, Hashable, Sendable {
    case none, button, link, text, header, image, textField, scrollView
}

/// One VoiceOver element derived from the published scene (`nv.accessibility`, `nv.text`, …).
public struct NvSceneAccessibilityElement: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let label: String
    public let value: String?
    public let hint: String?
    public let keyShortcuts: String?
    public let role: NvAccessibilityRole
    public let isInteractive: Bool
    public let isSecure: Bool
    public let current: NvAriaCurrent?
    public let isSelected: Bool
    public let isRequired: Bool
    public let checked: NvAriaTriState?
    public let expanded: NvAriaTriState?
    public let live: NvAriaLive?
    public let valueNow: Float?
    public let valueMin: Float?
    public let valueMax: Float?
    public let posInSet: Int
    public let setSize: Int

    public init(
        id: NodeId, frame: CGRect, label: String, value: String?, hint: String?, role: NvAccessibilityRole,
        isInteractive: Bool, isSecure: Bool, current: NvAriaCurrent?, isSelected: Bool, isRequired: Bool,
        checked: NvAriaTriState? = nil, expanded: NvAriaTriState? = nil, live: NvAriaLive? = nil,
        valueNow: Float? = nil, valueMin: Float? = nil, valueMax: Float? = nil,
        posInSet: Int = 0, setSize: Int = 0, keyShortcuts: String? = nil
    ) {
        self.id = id; self.frame = frame; self.label = label; self.value = value; self.hint = hint
        self.keyShortcuts = keyShortcuts
        self.role = role; self.isInteractive = isInteractive; self.isSecure = isSecure
        self.current = current; self.isSelected = isSelected; self.isRequired = isRequired
        self.checked = checked; self.expanded = expanded; self.live = live
        self.valueNow = valueNow; self.valueMin = valueMin; self.valueMax = valueMax
        self.posInSet = posInSet; self.setSize = setSize
    }

    public var isHeading: Bool { role == .header }
    public var isTextField: Bool { role == .textField }
    public var isImage: Bool { role == .image }
}

/// Host-side view state over a runtime surface's zero-copy scene: publishes frame changes to
/// SwiftUI, tracks scroll offsets (owned by the runtime, mirrored per frame), and caches flat
/// module resources. Scene slabs are never copied: every read borrows the scene.
public final class NvSceneStore: ObservableObject {
    /// Font size from which an un-annotated leaf text is announced as a heading.
    public static let inferredHeadingFontSize: CGFloat = 20
    /// Bounded cache ceiling for `flatResources` (matching `NvAppleSceneReconciler`).
    internal static let maxCachedResources = 256

    @Published public private(set) var frameId: UInt64 = 0
    @Published public private(set) var componentRevision: UInt64 = 0
    @Published public private(set) var paintRevision: UInt64 = 0
    /// `layeredSceneOverlays` of the last frame it was built for (one build per frame, not per body).
    var layeredCache: (key: NvLayeredSceneKey, value: NvLayeredSceneOverlays)?
    private let componentWakeBox = WakeBox(.components), paintWakeBox = WakeBox(.paint)
    private let boundSlotsLock = NSLock()
    private var boundSlots: BoundComponentSlots?
    private var componentObserverId: UInt64 = 0
    public private(set) var scrollOffsets: [NodeId: CGPoint] = [:]
    public private(set) var lastDirtyCount = 0
    public private(set) var lastRemovedCount = 0

    public let session: NvRuntimeSession
    /// Slot-indexed `PaintComponent` & `OverlayComponent` registry (`NvSvgPaintComponent`, `NvTextInputOverlayComponent`, …).
    public let components: NvSwiftUIComponentRegistry
    /// Flat module resources (`nv.res.draw_list`, `nv.res.svg_picture`, …) by id, with their kind.
    private var flatResources: [UInt32: (kind: Key64, bytes: [UInt8])] = [:]
    internal var cachedFlatResourceCount: Int { flatResources.count }
    private var resourcesEpoch: UInt32 = 0
    /// Frame the resource cache is valid for (`nil`: none synced yet).
    private var resourcesFrame: UInt64?

    public init(
        session: NvRuntimeSession,
        components: NvSwiftUIComponentRegistry = NvSwiftUIComponentRegistry()
    ) {
        self.session = session
        self.components = components
        self.componentWakeBox.store = self; self.paintWakeBox.store = self
        let compBox = self.componentWakeBox
        self.componentObserverId = components.addObserver { compBox.trigger(syncIfMain: true) }
    }

    deinit { components.removeObserver(componentObserverId) }

    private func resolveBoundSlots(for scene: NvScene) -> BoundComponentSlots {
        let rev = components.revision
        boundSlotsLock.lock()
        if let cached = boundSlots, cached.matches(scene: scene, revision: rev) { boundSlotsLock.unlock(); return cached }
        boundSlotsLock.unlock()
        let fresh = components.bind(scene: scene)
        boundSlotsLock.lock(); boundSlots = fresh; boundSlotsLock.unlock()
        return fresh
    }

    /// Runs `body` over the published scene; `nil` when no scene is published yet.
    public func withTables<R>(_ body: (NvRuntimeTables) -> R) -> R? {
        let result: R?? = try? session.withScene { scene in
            guard scene.nodeCapacity > 1 else { return nil }
            return body(NvRuntimeTables(scene: scene, boundComponents: resolveBoundSlots(for: scene)) { [weak self] id, kind, s in
                self?.flatResource(id, kind: kind, in: s)
            })
        }
        return result ?? nil
    }

    /// Absorbs a newly published frame (call after `tick` reported a change).
    public func sync() {
        _ = try? session.withScene { scene in
            // Resource ids keep their bytes unless listed in `dirtyResources`; a new scene epoch
            // (ids reused by another app / pairing) or a skipped frame invalidates every entry. A
            // repeated sync of the same frame changes nothing.
            let sameEpoch = scene.sceneEpoch == resourcesEpoch
            if sameEpoch, scene.frameId == resourcesFrame {
            } else if sameEpoch, let last = resourcesFrame, scene.frameId == last &+ 1 {
                for id in scene.dirtyResources { flatResources.removeValue(forKey: id) }
            } else {
                flatResources.removeAll(keepingCapacity: true)
            }
            resourcesEpoch = scene.sceneEpoch
            resourcesFrame = scene.frameId
            // The runtime owns scroll offsets (incl. programmatic `requested_scroll_*`) and publishes
            // every container's visual child shift with the frame.
            scrollOffsets.removeAll(keepingCapacity: true)
            for s in scene.scrollOffsets { scrollOffsets[NodeId(raw: s.node_id)] = CGPoint(x: CGFloat(s.x), y: CGFloat(s.y)) }
            lastDirtyCount = scene.dirtyIndices.count
            lastRemovedCount = scene.removedIds.count
            frameId = scene.frameId
        }
    }

    public func scrollOffset(for id: NodeId) -> CGPoint { scrollOffsets[id] ?? .zero }

    /// Scrolls `id` by `delta` (clamped by the runtime) and returns the runtime's new scroll
    /// position. The drawn offsets (``scrollOffset(for:)``) change only with the next published
    /// frame, so they never run ahead of the scene they shift.
    @discardableResult
    public func scroll(_ id: NodeId, by delta: CGVector) -> CGPoint? { try? session.scroll(id, dx: delta.dx, dy: delta.dy) }

    /// Brings `id` to `place`, as ``scroll(_:by:)`` does for a delta.
    @discardableResult
    public func scroll(_ id: NodeId, to place: CGPoint) -> CGPoint? { try? session.scroll(id, to: place) }

    /// Innermost scroll container under `point` (honors hoisted top-layer overlays and modal
    /// blocking): the target of wheel-like input (the watchOS Digital Crown).
    public func scrollTarget(at point: CGPoint) -> NodeId? {
        withTables { t -> NodeId? in
            let top = topLayerScrollResolution(in: t, at: point)
            if top.handled { return top.target }
            guard let root = t.scene.index(of: .root) else { return nil }
            return walkScrollTarget(in: t, start: root, point: point)
        } ?? nil
    }

    /// `true` when no active `nv.res.box_shape` resource `shapeRes` is attached to `index` or
    /// `point` lies inside it.
    private func boxShapeContains(_ shapeRes: UInt32, _ t: NvRuntimeTables, _ index: Int, at point: CGPoint) -> Bool {
        guard shapeRes != 0, NvBoxShape.isAvailable else { return true }
        let rect = t.rect(index)
        return withFlatResource(shapeRes, kind: NvBoxShape.resourceKind, in: t.scene) { raw in
            guard NvBoxShape.isActive(raw) else { return true }
            return NvBoxShape.containsPoint(
                bytes: raw,
                x: Float(point.x - rect.minX), y: Float(point.y - rect.minY),
                width: Float(rect.width), height: Float(rect.height)
            )
        } ?? true
    }

    /// Returns `true` when `point` passes both `clip_path` and `border_shape` hit-testing for `index`.
    public func nodeShapeContains(_ t: NvRuntimeTables, _ index: Int, at point: CGPoint) -> Bool {
        boxShapeContains(t.clipPathResourceId(index), t, index, at: point)
            && boxShapeContains(t.borderShapeResourceId(index), t, index, at: point)
    }

    internal func walkScrollTarget(in t: NvRuntimeTables, start: Int, point: CGPoint) -> NodeId? {
        var target: NodeId?
        var p = point
        var index: Int? = start
        while let i = index, !t.isDisplayNone(i), let id = t.scene.nodeId(at: i), nodeShapeContains(t, i, at: p) {
            if t.isScroll(i) { target = id; let o = scrollOffset(for: id); p.x += o.x; p.y += o.y }
            let nextIdx = t.paintOrderedChildren(i).last { child in
                guard !t.isDisplayNone(child) else { return false }
                let st = t.stickyOffset(child, store: self)
                let localP = CGPoint(x: p.x - st.x, y: p.y - st.y)
                return t.rect(child).contains(localP) && nodeShapeContains(t, child, at: localP)
            }
            if let next = nextIdx {
                let st = t.stickyOffset(next, store: self)
                p.x -= st.x; p.y -= st.y
            }
            index = nextIdx
        }
        return target
    }

    /// Schedules a coalesced main-thread canvas repaint without invalidating overlays or bound slots.
    public func requestComponentRepaint() { paintWakeBox.trigger() }

    /// Returns a `@Sendable` callback scheduling a coalesced main-thread paint-only repaint.
    public func makeComponentRepaintTrigger() -> @Sendable () -> Void { let box = paintWakeBox; return { box.trigger() } }

    fileprivate func bumpPaintRevision() { paintRevision &+= 1 }

    internal func notifyComponentsChanged() {
        layeredCache = nil
        boundSlotsLock.lock(); boundSlots = nil; boundSlotsLock.unlock()
        componentRevision &+= 1
    }

    private final class WakeBox: @unchecked Sendable {
        enum Kind: Sendable { case components, paint }
        weak var store: NvSceneStore?
        private let kind: Kind, lock = NSLock()
        private var pending = false
        init(_ kind: Kind) { self.kind = kind }
        func trigger(syncIfMain: Bool = false) {
            if syncIfMain && Thread.isMainThread { fire(); return }
            lock.lock(); if pending { lock.unlock(); return }; pending = true; lock.unlock()
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.lock.lock(); self.pending = false; self.lock.unlock()
                self.fire()
            }
        }
        private func fire() { kind == .paint ? store?.bumpPaintRevision() : store?.notifyComponentsChanged() }
    }

    /// Zero-copy kind-checked borrow of a flat resource directly from the runtime's scene buffer
    /// (never allocates `[UInt8]` or populates `flatResources`).
    public func withFlatResource<R>(
        _ id: UInt32,
        kind: Key64,
        in scene: NvScene? = nil,
        _ body: (UnsafeRawBufferPointer) -> R
    ) -> R? {
        guard id != 0 else { return nil }
        if let cached = flatResources[id] {
            guard cached.kind == kind, !cached.bytes.isEmpty else { return nil }
            return cached.bytes.withUnsafeBytes { body($0) }
        }
        if let scene {
            return (try? session.withResource(id, kind: kind, in: scene) { raw -> R? in
                raw.isEmpty ? nil : body(raw)
            }) ?? nil
        }
        return (try? session.withScene { s -> R? in
            (try? session.withResource(id, kind: kind, in: s) { raw -> R? in
                raw.isEmpty ? nil : body(raw)
            }) ?? nil
        }) ?? nil
    }

    /// Kind-checked, bounded-cache lookup for flat module resource bytes (e.g. `nv.res.draw_list`,
    /// `nv.res.svg_picture`), invalidated automatically on `dirtyResources` / epoch changes.
    public func flatResource(_ id: UInt32, kind: Key64, in scene: NvScene? = nil) -> [UInt8]? {
        if let cached = flatResources[id] { return cached.kind == kind ? cached.bytes : nil }
        guard let res = fetchResource(id, in: scene), res.kind == kind, !res.bytes.isEmpty else { return nil }
        if flatResources.count >= Self.maxCachedResources { flatResources.removeAll(keepingCapacity: true) }
        flatResources[id] = res
        return res.bytes
    }

    private func fetchResource(_ id: UInt32, in scene: NvScene?) -> (kind: Key64, bytes: [UInt8])? {
        scene.flatMap { try? session.resource(id, in: $0) } ?? (try? session.withScene { try session.resource(id, in: $0) })
    }

    // MARK: Mounted Interactive Overlays & Selectable Text

    internal func collectSubtreeOverlays(
        _ tables: NvRuntimeTables, root: Int, translate: CGPoint,
        includeOverlays: Bool, includeSelectableText: Bool,
        overlays: inout [NvAnyOverlayDescriptor], selectable: inout [NvSelectableTextDescriptor],
        accessibility: inout [NvSceneAccessibilityElement]
    ) {
        let wantOverlays = includeOverlays && (tables.boundComponents?.hasOverlaySlots == true)
        if wantOverlays || includeSelectableText {
            let rootMat = (translate == .zero) ? NvMat4.identity : NvMat4.translation(Float(translate.x), Float(translate.y), 0)
            collectOverlays(
                tables, root, inheritedVisible: true, opacity: 1, parentMat: rootMat, parentHas3D: false,
                clip: nil, includeOverlays: wantOverlays, includeSelectable: includeSelectableText,
                overlays: &overlays, selectable: &selectable
            )
        }
        collect(tables, root, translate: translate, clip: nil, into: &accessibility)
    }

    /// Collects mounted interactive overlay components, selectable read-only text nodes
    /// (`user-select: text|all`), and VoiceOver accessibility elements in a single pass.
    public func sceneOverlays(includeOverlays: Bool = true, includeSelectableText: Bool = false) -> (
        overlays: [NvAnyOverlayDescriptor], selectableTexts: [NvSelectableTextDescriptor], accessibility: [NvSceneAccessibilityElement]
    ) {
        let l = layeredSceneOverlays(includeOverlays: includeOverlays, includeSelectableText: includeSelectableText)
        return (l.backgroundOverlays + l.topLayerOverlays, l.backgroundSelectableTexts + l.topLayerSelectableTexts, l.backgroundAccessibility + l.topLayerAccessibility)
    }

    private static func isPureTranslation(_ mat: NvMat4) -> Bool {
        let m = mat.m
        return abs(m.0 - 1) <= 1e-6 && abs(m.1) <= 1e-6 && abs(m.4) <= 1e-6 && abs(m.5 - 1) <= 1e-6
            && abs(m.3) <= 1e-6 && abs(m.7) <= 1e-6 && abs(m.15 - 1) <= 1e-6
    }

    private static func projectedBounds(of rect: CGRect, by mat: NvMat4) -> CGRect {
        let m = mat.m
        var minX = CGFloat.infinity, minY = CGFloat.infinity
        var maxX = -CGFloat.infinity, maxY = -CGFloat.infinity
        for pt in [
            CGPoint(x: rect.minX, y: rect.minY), CGPoint(x: rect.maxX, y: rect.minY),
            CGPoint(x: rect.minX, y: rect.maxY), CGPoint(x: rect.maxX, y: rect.maxY),
        ] {
            let x = Float(pt.x), y = Float(pt.y)
            let w = m.3 * x + m.7 * y + m.15
            guard w.isFinite && w > 1e-6 else { return .null }
            let px = CGFloat((m.0 * x + m.4 * y + m.12) / w)
            let py = CGFloat((m.1 * x + m.5 * y + m.13) / w)
            guard px.isFinite && py.isFinite else { return .null }
            minX = min(minX, px); minY = min(minY, py)
            maxX = max(maxX, px); maxY = max(maxY, py)
        }
        return CGRect(x: minX, y: minY, width: max(0, maxX - minX), height: max(0, maxY - minY))
    }

    private func collectOverlays(
        _ t: NvRuntimeTables, _ i: Int, inheritedVisible: Bool, opacity inheritedOpacity: Double,
        parentMat: NvMat4, parentHas3D: Bool, clip: CGRect?, includeOverlays: Bool, includeSelectable: Bool,
        overlays outOverlays: inout [NvAnyOverlayDescriptor], selectable outSelectable: inout [NvSelectableTextDescriptor]
    ) {
        guard !t.isDisplayNone(i) else { return }
        let opacity = inheritedOpacity * t.opacity(i)
        guard opacity > 0, let id = t.scene.nodeId(at: i) else { return }
        let visible: Bool = switch t.visibility(i) { case .visible: true; case .hidden: false; case .inherit: inheritedVisible }
        // Mirror `NvSceneRenderer.drawNode` matrix accumulation so non-text native overlays track
        // full 2D/3D ancestor transforms, while rotated/scaled selectable text stays Canvas-painted.
        let layoutRect = t.rect(i)
        let sticky = t.stickyOffset(i, store: self)
        let transform = t.transform2D(i)
        let scopeHas3D = parentHas3D || transform.has3D
        let baseMat = sticky != .zero
            ? parentMat * NvMat4.translation(Float(sticky.x), Float(sticky.y), 0)
            : parentMat
        let ownLocal: NvMat4 = if transform.hasTransformOps {
            transform.has3D
                ? transform.matrix3D(x: Float(layoutRect.minX), y: Float(layoutRect.minY),
                                     width: Float(layoutRect.width), height: Float(layoutRect.height))
                : NvMat4.fromAffine2D(transform.matrix(x: Float(layoutRect.minX), y: Float(layoutRect.minY),
                                                       width: Float(layoutRect.width), height: Float(layoutRect.height)))
        } else {
            .identity
        }
        let ownMat = baseMat * ownLocal
        let isPreserve3D = transform.transformStyle == .preserve3d
        let ownBackfaceCulled = transform.backfaceVisibility == .hidden
            && ownMat.isBackface(cx: Float(layoutRect.midX), cy: Float(layoutRect.midY))
        if ownBackfaceCulled && !isPreserve3D { return }
        if !ownMat.isInvertible2D && !isPreserve3D { return }

        let pureTranslate = Self.isPureTranslation(ownMat)
        let rect = pureTranslate
            ? layoutRect.offsetBy(dx: CGFloat(ownMat.m.12), dy: CGFloat(ownMat.m.13))
            : layoutRect
        let bounds = pureTranslate ? rect : Self.projectedBounds(of: layoutRect, by: ownMat)
        let overlayTransform: NvMat4? = pureTranslate
            ? nil
            : (NvMat4.translation(Float(-layoutRect.minX), Float(-layoutRect.minY), 0)
                * ownMat
                * NvMat4.translation(Float(layoutRect.minX), Float(layoutRect.minY), 0))
        let nextIncludeSelectable = includeSelectable && pureTranslate
        let clipped = clip.map { bounds.intersection($0) } ?? bounds
        if visible && !ownBackfaceCulled && !clipped.isNull && clipped.width > 0 && clipped.height > 0 {
            if let ov = t.registeredOverlayComponent(at: i) {
                if includeOverlays, ov.component.mountsNativeOverlays,
                   let desc = ov.component.makeDescriptor(
                       tables: t, table: ov.table, rowIndex: ov.row, nodeIndex: i,
                       nodeId: id, borderBox: rect, visibleClip: clip, opacity: opacity
                   )
                {
                    outOverlays.append(overlayTransform != nil ? desc.withTransform(overlayTransform) : desc)
                }
            } else if nextIncludeSelectable, !t.hasRegisteredPaintComponent(i) {
                let style = t.textStyle(i)
                if style.userSelect == .text || style.userSelect == .all {
                    let a11y = t.accessibility(i)
                    let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
                    if let span = t.scene.paragraphSpan(forNode: i), span.text_len > 0,
                       let paraText = t.scene.paragraphTextString(for: span), !paraText.isEmpty
                    {
                        var resolved = style
                        if span.max_lines > 0 { resolved.maxLines = Int(span.max_lines) }
                        if let align = NvTextAlign(rawValue: UInt32(span.text_align)) { resolved.align = align }
                        if let ws = NvWhiteSpace(rawValue: UInt32(span.white_space)) { resolved.whiteSpace = ws }
                        if let wb = NvWordBreak(rawValue: UInt32(span.word_break)) { resolved.wordBreak = wb }
                        if let ow = NvOverflowWrap(rawValue: UInt32(span.overflow_wrap)) { resolved.overflowWrap = ow }
                        var mappedRuns: [NvSelectableTextRun] = []
                        if let runs = t.scene.paragraphRuns(for: span), !runs.isEmpty {
                            mappedRuns.reserveCapacity(runs.count)
                            for run in runs {
                                guard let piece = t.scene.runTextString(for: run, in: span), !piece.isEmpty else { continue }
                                let runFamily = t.textRes(run.font_family)
                                let lhUnit: LengthValue.Unit = switch UInt32(run.line_height_unit) {
                                case NV_LINE_HEIGHT_POINTS: .points; case NV_LINE_HEIGHT_PERCENT: .percent; default: .auto
                                }
                                mappedRuns.append(NvSelectableTextRun(
                                    text: piece, color: NvColor(Rgba(packed: run.color)), background: NvColor(Rgba(packed: run.background)),
                                    fontFamily: runFamily.isEmpty ? resolved.fontFamily : runFamily,
                                    fontSize: CGFloat(run.font_size > 0 && run.font_size.isFinite ? run.font_size : Float(resolved.fontSize)),
                                    fontWeight: run.font_weight, italic: UInt32(run.font_style) != NV_FONT_STYLE_NORMAL,
                                    letterSpacing: run.letter_spacing.isFinite ? CGFloat(run.letter_spacing) : 0,
                                    lineHeight: LengthValue(unit: lhUnit, value: run.line_height.isFinite ? run.line_height : 0),
                                    decoration: UInt32(run.text_decoration),
                                    decorationStyle: NvTextDecorationStyle(rawValue: UInt32(run.text_decoration_style)) ?? resolved.decorationStyle,
                                    decorationLine: NvTextDecorationLine(run: run),
                                    hidden: (UInt32(run.run_flags) & NV_TEXT_RUN_FLAG_HIDDEN) != 0))
                            }
                        }
                        outSelectable.append(NvSelectableTextDescriptor(
                            id: id, frame: rect, visibleClip: clip, text: paraText, style: resolved,
                            opacity: opacity, accessibilityLabel: a11yLabel ?? t.text(i) ?? paraText, baseDirection: span.base_direction, runs: mappedRuns))
                    } else if let text = t.text(i), !text.isEmpty {
                        let transformed = style.applyTextTransform(text)
                        outSelectable.append(NvSelectableTextDescriptor(
                            id: id, frame: rect, visibleClip: clip, text: transformed, style: style,
                            opacity: opacity, accessibilityLabel: a11yLabel ?? text))
                    }
                }
            }
        }
        let clipsChildren = t.clipsChildren(i)
        var childMat = isPreserve3D ? ownMat : (scopeHas3D ? ownMat.flattenZ() : ownMat)
        if let persp = transform.childPerspectiveMatrix(
            x: Float(layoutRect.minX), y: Float(layoutRect.minY),
            width: Float(layoutRect.width), height: Float(layoutRect.height)
        ) {
            childMat = childMat * persp
        }
        if t.isScroll(i) {
            let o = scrollOffset(for: id)
            if o != .zero { childMat = childMat * NvMat4.translation(Float(-o.x), Float(-o.y), 0) }
        }
        for c in t.paintOrderedChildren(i) {
            collectOverlays(t, c, inheritedVisible: visible, opacity: opacity, parentMat: childMat,
                            parentHas3D: scopeHas3D, clip: clipsChildren ? clipped : clip,
                            includeOverlays: includeOverlays, includeSelectable: nextIncludeSelectable,
                            overlays: &outOverlays, selectable: &outSelectable)
        }
    }
}

