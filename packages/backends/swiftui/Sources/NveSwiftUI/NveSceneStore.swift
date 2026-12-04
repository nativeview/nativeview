import CNveAbi
import Combine
import CoreGraphics
import Foundation
import NveHost

/// Accessibility role exposed for a scene node.
public enum NveAccessibilityRole: Equatable, Hashable, Sendable {
    case none, button, link, text, header, image, textField, scrollView
}

/// One VoiceOver element derived from the published scene (`nve.accessibility`, `nve.text`, …).
public struct NveSceneAccessibilityElement: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let label: String
    public let value: String?
    public let hint: String?
    public let role: NveAccessibilityRole
    public let isInteractive: Bool
    public let isSecure: Bool

    public var isHeading: Bool { role == .header }
    public var isTextField: Bool { role == .textField }
    public var isImage: Bool { role == .image }
}

/// Mounted overlay descriptor for one live visible `nve.text_input` node in surface coordinates.
public struct NveTextInputDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let props: NveTextInputProps
    public let style: NveTextStyle
    public let opacity: Double
    public let accessibilityLabel: String
    public let accessibilityHint: String?
}

/// Host-side view state over a runtime surface's zero-copy scene: publishes frame changes to
/// SwiftUI, tracks scroll offsets (owned by the runtime, mirrored per frame), and caches flat
/// module resources. Scene slabs are never copied: every read borrows the scene.
public final class NveSceneStore: ObservableObject {
    /// Font size from which an un-annotated leaf text is announced as a heading.
    public static let inferredHeadingFontSize: CGFloat = 20
    /// Bounded cache ceiling for `flatResources` (matching `NveAppleSceneReconciler`).
    internal static let maxCachedResources = 256

    @Published public private(set) var frameId: UInt64 = 0
    @Published public private(set) var componentRevision: UInt64 = 0
    @Published public private(set) var paintRevision: UInt64 = 0
    /// `layeredSceneOverlays` of the last frame it was built for (one build per frame, not per body).
    var layeredCache: (key: NveLayeredSceneKey, value: NveLayeredSceneOverlays)?
    private let componentWakeBox = WakeBox(.components), paintWakeBox = WakeBox(.paint)
    private let boundSlotsLock = NSLock()
    private var boundSlots: BoundComponentSlots?
    private var componentObserverId: UInt64 = 0
    public private(set) var scrollOffsets: [NodeId: CGPoint] = [:]
    public private(set) var lastDirtyCount = 0
    public private(set) var lastRemovedCount = 0

    public let session: NveRuntimeSession
    /// Slot-indexed `PaintComponent` registry (`NveSvgPaintComponent`, `NveCanvasPaintComponent`, …).
    public let components: NveSwiftUIComponentRegistry
    /// Flat module resources (`nve.res.draw_list`, `nve.res.svg_picture`, …) by id, with their kind.
    private var flatResources: [UInt32: (kind: Key64, bytes: [UInt8])] = [:]
    internal var cachedFlatResourceCount: Int { flatResources.count }
    private var resourcesEpoch: UInt32 = 0
    /// Frame the resource cache is valid for (`nil`: none synced yet).
    private var resourcesFrame: UInt64?

    public init(
        session: NveRuntimeSession,
        components: NveSwiftUIComponentRegistry = NveSwiftUIComponentRegistry()
    ) {
        self.session = session
        self.components = components
        self.componentWakeBox.store = self; self.paintWakeBox.store = self
        let compBox = self.componentWakeBox
        self.componentObserverId = components.addObserver { compBox.trigger(syncIfMain: true) }
    }

    deinit { components.removeObserver(componentObserverId) }

    private func resolveBoundSlots(for scene: NveScene) -> BoundComponentSlots {
        let rev = components.revision
        boundSlotsLock.lock()
        if let cached = boundSlots, cached.matches(scene: scene, revision: rev) { boundSlotsLock.unlock(); return cached }
        boundSlotsLock.unlock()
        let fresh = components.bind(scene: scene)
        boundSlotsLock.lock(); boundSlots = fresh; boundSlotsLock.unlock()
        return fresh
    }

    /// Runs `body` over the published scene; `nil` when no scene is published yet.
    public func withTables<R>(_ body: (NveRuntimeTables) -> R) -> R? {
        let result: R?? = try? session.withScene { scene in
            guard scene.nodeCapacity > 1 else { return nil }
            return body(NveRuntimeTables(scene: scene, boundComponents: resolveBoundSlots(for: scene)))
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
    public func scroll(_ id: NodeId, by delta: CGVector) -> CGPoint? { try? session.scroll(id, by: delta) }

    /// Topmost interactive node at `point` (runtime hit test, scroll-aware).
    public func hitTest(at point: CGPoint) -> NodeId? {
        guard let id = try? session.hitTest(point), !id.isNull else { return nil }
        return id
    }

    /// Innermost scroll container under `point` (honors hoisted top-layer overlays and modal blocking).
    public func scrollTarget(at point: CGPoint) -> NodeId? {
        withTables { t -> NodeId? in
            let top = topLayerScrollResolution(in: t, at: point)
            if top.handled { return top.target }
            guard let root = t.scene.index(of: .root) else { return nil }
            return walkScrollTarget(in: t, start: root, point: point)
        } ?? nil
    }

    internal func walkScrollTarget(in t: NveRuntimeTables, start: Int, point: CGPoint) -> NodeId? {
        var target: NodeId?
        var p = point
        var index: Int? = start
        while let i = index, !t.isDisplayNone(i), let id = t.scene.nodeId(at: i) {
            if t.isScroll(i) { target = id; let o = scrollOffset(for: id); p.x += o.x; p.y += o.y }
            index = t.paintOrderedChildren(i).last { !t.isDisplayNone($0) && t.rect($0).contains(p) }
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
        weak var store: NveSceneStore?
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

    /// Kind-checked, bounded-cache lookup for flat module resource bytes (e.g. `nve.res.draw_list`,
    /// `nve.res.svg_picture`), invalidated automatically on `dirtyResources` / epoch changes.
    public func flatResource(_ id: UInt32, kind: Key64, in scene: NveScene? = nil) -> [UInt8]? {
        if let cached = flatResources[id] { return cached.kind == kind ? cached.bytes : nil }
        guard let res = fetchResource(id, in: scene), res.kind == kind, !res.bytes.isEmpty else { return nil }
        if flatResources.count >= Self.maxCachedResources { flatResources.removeAll(keepingCapacity: true) }
        flatResources[id] = res
        return res.bytes
    }

    private func fetchResource(_ id: UInt32, in scene: NveScene?) -> (kind: Key64, bytes: [UInt8])? {
        scene.flatMap { try? session.resource(id, in: $0) } ?? (try? session.withScene { try session.resource(id, in: $0) })
    }

    // MARK: Mounted Editable Text Inputs

    /// Collects mounted text input overlays and VoiceOver accessibility elements in a single
    /// `SceneReader.open()` pass so SwiftUI body updates avoid redundant scene borrows.
    public func sceneOverlays(includeTextInputs: Bool) -> (inputs: [NveTextInputDescriptor], accessibility: [NveSceneAccessibilityElement]) {
        let full = sceneOverlays(includeTextInputs: includeTextInputs, includeSelectableText: false)
        return (full.inputs, full.accessibility)
    }

    internal func collectSubtreeOverlays(
        _ tables: NveRuntimeTables, root: Int, translate: CGPoint,
        includeTextInputs: Bool, includeSelectableText: Bool,
        inputs: inout [NveTextInputDescriptor], selectable: inout [NveSelectableTextDescriptor],
        accessibility: inout [NveSceneAccessibilityElement]
    ) {
        if includeTextInputs || includeSelectableText {
            collectOverlays(tables, root, inheritedVisible: true, opacity: 1, translate: translate, clip: nil,
                            includeInputs: includeTextInputs, includeSelectable: includeSelectableText,
                            inputs: &inputs, selectable: &selectable)
        }
        collect(tables, root, translate: translate, clip: nil, into: &accessibility)
    }

    /// Collects mounted editable text inputs, selectable read-only text nodes (`user-select: text|all`),
    /// and VoiceOver accessibility elements in a single `SceneReader.open()` pass.
    public func sceneOverlays(includeTextInputs: Bool, includeSelectableText: Bool) -> (
        inputs: [NveTextInputDescriptor], selectableTexts: [NveSelectableTextDescriptor], accessibility: [NveSceneAccessibilityElement]
    ) {
        let l = layeredSceneOverlays(includeTextInputs: includeTextInputs, includeSelectableText: includeSelectableText)
        return (l.backgroundInputs + l.topLayerInputs, l.backgroundSelectableTexts + l.topLayerSelectableTexts, l.backgroundAccessibility + l.topLayerAccessibility)
    }

    /// Returns every live visible `nve.text_input` node in paint order with surface-space bounds.
    public func textInputs() -> [NveTextInputDescriptor] {
        sceneOverlays(includeTextInputs: true, includeSelectableText: false).inputs
    }

    /// Reads the latest app-published `nve.text_input.value` for `nodeId` (if still live).
    public func textInputValue(for nodeId: NodeId) -> String? {
        withTables { tables -> String? in
            guard let index = tables.scene.index(of: nodeId) else { return nil }
            return tables.textInput(index)?.value
        } ?? nil
    }

    private func collectOverlays(
        _ t: NveRuntimeTables, _ i: Int, inheritedVisible: Bool, opacity inheritedOpacity: Double,
        translate: CGPoint, clip: CGRect?, includeInputs: Bool, includeSelectable: Bool,
        inputs outInputs: inout [NveTextInputDescriptor], selectable outSelectable: inout [NveSelectableTextDescriptor]
    ) {
        guard !t.isDisplayNone(i) else { return }
        let opacity = inheritedOpacity * t.opacity(i)
        guard opacity > 0, let id = t.scene.nodeId(at: i) else { return }
        let visible: Bool = switch t.visibility(i) { case .visible: true; case .hidden: false; case .inherit: inheritedVisible }
        let rect = t.rect(i).offsetBy(dx: translate.x, dy: translate.y)
        let clipped = clip.map { rect.intersection($0) } ?? rect
        if visible && !clipped.isNull && clipped.width > 0 && clipped.height > 0 {
            let a11y = t.accessibility(i)
            let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
            if let input = t.textInput(i) {
                if includeInputs {
                    let contentFrame = t.contentRect(i, borderBox: rect)
                    let contentClipped = clip.map { contentFrame.intersection($0) } ?? contentFrame
                    if !contentClipped.isNull, contentClipped.width > 0, contentClipped.height > 0 {
                        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
                        outInputs.append(NveTextInputDescriptor(
                            id: id, frame: contentFrame, visibleClip: clip, props: input, style: t.textStyle(i),
                            opacity: opacity, accessibilityLabel: a11yLabel ?? input.placeholder, accessibilityHint: hint))
                    }
                }
            } else if includeSelectable, !t.hasRegisteredPaintComponent(i) {
                let style = t.textStyle(i)
                if style.userSelect == .text || style.userSelect == .all {
                    if let span = t.scene.paragraphSpan(forNode: i), span.text_len > 0,
                       let paraText = t.scene.paragraphTextString(for: span), !paraText.isEmpty
                    {
                        var resolved = style
                        if span.max_lines > 0 { resolved.maxLines = Int(span.max_lines) }
                        if let align = NveTextAlign(rawValue: UInt32(span.text_align)) { resolved.align = align }
                        if let ws = NveWhiteSpace(rawValue: UInt32(span.white_space)) { resolved.whiteSpace = ws }
                        if let wb = NveWordBreak(rawValue: UInt32(span.word_break)) { resolved.wordBreak = wb }
                        if let ow = NveOverflowWrap(rawValue: UInt32(span.overflow_wrap)) { resolved.overflowWrap = ow }
                        var mappedRuns: [NveSelectableTextRun] = []
                        if let runs = t.scene.paragraphRuns(for: span), !runs.isEmpty {
                            mappedRuns.reserveCapacity(runs.count)
                            for run in runs {
                                guard let piece = t.scene.runTextString(for: run, in: span), !piece.isEmpty else { continue }
                                let runFamily = t.scene.runFontFamily(for: run) ?? ""
                                let lhUnit: LengthValue.Unit = switch UInt32(run.line_height_unit) {
                                case NVE_LINE_HEIGHT_POINTS: .points; case NVE_LINE_HEIGHT_PERCENT: .percent; default: .auto
                                }
                                mappedRuns.append(NveSelectableTextRun(
                                    text: piece, color: NveColor(Rgba(packed: run.color)), background: NveColor(Rgba(packed: run.background)),
                                    fontFamily: runFamily.isEmpty ? resolved.fontFamily : runFamily,
                                    fontSize: CGFloat(run.font_size > 0 && run.font_size.isFinite ? run.font_size : Float(resolved.fontSize)),
                                    fontWeight: run.font_weight, italic: UInt32(run.font_style) != NVE_FONT_STYLE_NORMAL,
                                    letterSpacing: run.letter_spacing.isFinite ? CGFloat(run.letter_spacing) : 0,
                                    lineHeight: LengthValue(unit: lhUnit, value: run.line_height.isFinite ? run.line_height : 0),
                                    decoration: UInt32(run.text_decoration), hidden: (UInt32(run.run_flags) & NVE_TEXT_RUN_FLAG_HIDDEN) != 0))
                            }
                        }
                        outSelectable.append(NveSelectableTextDescriptor(
                            id: id, frame: rect, visibleClip: clip, text: paraText, style: resolved,
                            opacity: opacity, accessibilityLabel: a11yLabel ?? paraText, baseDirection: span.base_direction, runs: mappedRuns))
                    } else if let text = t.text(i), !text.isEmpty {
                        outSelectable.append(NveSelectableTextDescriptor(
                            id: id, frame: rect, visibleClip: clip, text: text, style: style,
                            opacity: opacity, accessibilityLabel: a11yLabel ?? text))
                    }
                }
            }
        }
        let clipsChildren = t.clipsChildren(i)
        var next = translate
        if t.isScroll(i) { let o = scrollOffset(for: id); next.x -= o.x; next.y -= o.y }
        for c in t.paintOrderedChildren(i) {
            collectOverlays(t, c, inheritedVisible: visible, opacity: opacity, translate: next,
                            clip: clipsChildren ? clipped : clip, includeInputs: includeInputs,
                            includeSelectable: includeSelectable, inputs: &outInputs, selectable: &outSelectable)
        }
    }
}

