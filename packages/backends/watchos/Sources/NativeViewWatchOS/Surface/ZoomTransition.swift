import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI
#if os(iOS)
import UIKit
#endif

/// Whether this OS supports native SwiftUI zoom transitions (`.matchedTransitionSource(id:in:)`
/// + `.navigationTransition(.zoom(sourceID:in:))`).
public enum NvZoomTransitionSupport {
    public static var isAvailable: Bool {
        #if os(iOS)
        if #available(iOS 18.0, *) { return true }
        #endif
        return false
    }
}

/// One visible native `SharedTransition` source element in surface coordinates.
public struct NvZoomSourceItem: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let tag: String
    public let frame: CGRect
    public init(id: NodeId, tag: String, frame: CGRect) { self.id = id; self.tag = tag; self.frame = frame }
}

/// Active native zoom destination subtree matched to a visible `NvZoomSourceItem`.
public struct NvZoomDestinationItem: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let tag: String
    public let frame: CGRect
    public let preventDismiss: Bool
    public let overlays: [NvAnyOverlayDescriptor]
    public let selectableTexts: [NvSelectableTextDescriptor]
    public let accessibilityLayer: [NvSceneAccessibilityElement]
    public let skip: NvLayeredSceneOverlays.Skip

    public init(
        id: NodeId, tag: String, frame: CGRect, preventDismiss: Bool = false,
        overlays: [NvAnyOverlayDescriptor], selectableTexts: [NvSelectableTextDescriptor],
        accessibilityLayer: [NvSceneAccessibilityElement]
    ) {
        self.id = id; self.tag = tag; self.frame = frame; self.preventDismiss = preventDismiss
        self.overlays = overlays; self.selectableTexts = selectableTexts
        let skip = NvLayeredSceneOverlays.Skip(overlays, selectableTexts)
        self.skip = skip
        self.accessibilityLayer = accessibilityLayer.filter { !skip.accessibility.contains($0.id) }
    }
}

extension NvSceneStore {
    /// Extracts visible native `SharedTransition` sources and any active matched `ZoomDestination`
    /// from the published frame. Returns empty arrays / `nil` in O(1) when the table is absent.
    internal func extractZoomTransitions(
        _ tables: NvRuntimeTables,
        includeOverlays: Bool,
        includeSelectableText: Bool
    ) -> (sources: [NvZoomSourceItem], destination: NvZoomDestinationItem?) {
        guard let stTable = tables.scene.table(key: NvTables.SharedTransition.key),
              stTable.rowCount > 0
        else { return ([], nil) }

        var rawDests: [(idx: Int, id: NodeId, tag: String, preventDismiss: Bool)] = []
        var rawSources: [(idx: Int, id: NodeId, tag: String)] = []

        for row in 0..<stTable.rowCount {
            guard let ownerRaw = stTable.owner(row),
                  ownerRaw != 0,
                  let idx = tables.scene.index(of: NodeId(raw: ownerRaw)),
                  !isSubtreeHidden(tables, idx),
                  stTable.bits(row, NvTables.SharedTransition.mode) == NvHeroTransitionMode.native.rawValue,
                  let tagSpan = stTable.str(row, NvTables.SharedTransition.tag),
                  let tag = tables.scene.text(tagSpan),
                  !tag.isEmpty
            else { continue }

            let role = stTable.bits(row, NvTables.SharedTransition.role) ?? 0
            let nodeId = NodeId(raw: ownerRaw)
            if role == NvSharedTransitionRole.zoomDestination.rawValue {
                let preventDismiss = (stTable.bits(row, NvTables.SharedTransition.preventDismiss) ?? 0) != 0
                rawDests.append((idx: idx, id: nodeId, tag: tag, preventDismiss: preventDismiss))
            } else if role == NvSharedTransitionRole.element.rawValue {
                rawSources.append((idx: idx, id: nodeId, tag: tag))
            }
        }

        let destCandidate = rawDests.last
        let destId = destCandidate?.id

        var sources: [NvZoomSourceItem] = []
        var seenTags = Set<String>()
        for src in rawSources {
            if let destId, isDescendant(tables, idx: src.idx, of: destId) { continue }
            guard seenTags.insert(src.tag).inserted else { continue }
            let frame = visualRectInSurface(tables, idx: src.idx)
            guard frame.width > 0, frame.height > 0 else { continue }
            sources.append(NvZoomSourceItem(id: src.id, tag: src.tag, frame: frame))
        }

        guard NvZoomTransitionSupport.isAvailable,
              let dest = destCandidate,
              sources.contains(where: { $0.tag == dest.tag })
        else {
            return (sources, nil)
        }

        let frame = visualRectInSurface(tables, idx: dest.idx)
        var overlays: [NvAnyOverlayDescriptor] = []
        var selectable: [NvSelectableTextDescriptor] = []
        var a11y: [NvSceneAccessibilityElement] = []
        collectSubtreeOverlays(
            tables, root: dest.idx, translate: .zero,
            includeOverlays: includeOverlays, includeSelectableText: includeSelectableText,
            overlays: &overlays, selectable: &selectable, accessibility: &a11y
        )
        let item = NvZoomDestinationItem(
            id: dest.id, tag: dest.tag, frame: frame, preventDismiss: dest.preventDismiss,
            overlays: overlays, selectableTexts: selectable, accessibilityLayer: a11y
        )
        return (sources, item)
    }

    private func isSubtreeHidden(_ t: NvRuntimeTables, _ startIdx: Int) -> Bool {
        var idx = startIdx
        for _ in 0...t.scene.nodeCapacity {
            if t.isDisplayNone(idx) { return true }
            guard let row = t.scene.row(idx),
                  row.parent != 0,
                  let parentIdx = t.scene.index(of: NodeId(raw: row.parent)),
                  parentIdx != idx
            else { break }
            idx = parentIdx
        }
        return false
    }

    private func isDescendant(_ t: NvRuntimeTables, idx startIdx: Int, of ancestor: NodeId) -> Bool {
        var idx = startIdx
        for _ in 0...t.scene.nodeCapacity {
            if t.scene.nodeId(at: idx) == ancestor { return true }
            guard let row = t.scene.row(idx),
                  row.parent != 0,
                  let parentIdx = t.scene.index(of: NodeId(raw: row.parent)),
                  parentIdx != idx
            else { break }
            idx = parentIdx
        }
        return false
    }

    private func visualRectInSurface(_ t: NvRuntimeTables, idx startIdx: Int) -> CGRect {
        var rect = t.rect(startIdx)
        var idx = startIdx
        for _ in 0...t.scene.nodeCapacity {
            guard let row = t.scene.row(idx),
                  row.parent != 0,
                  let parentIdx = t.scene.index(of: NodeId(raw: row.parent)),
                  parentIdx != idx
            else { break }
            if t.isScroll(parentIdx), let pid = t.scene.nodeId(at: parentIdx) {
                let o = scrollOffset(for: pid)
                rect = rect.offsetBy(dx: -o.x, dy: -o.y)
            }
            idx = parentIdx
        }
        return rect
    }
}

/// Invisible frame anchors declaring `.matchedTransitionSource(id:in:)` for each visible source
/// `Hero` element in surface coordinates (iOS 18+; no-op elsewhere).
struct NvZoomSourceLayer: View {
    let sources: [NvZoomSourceItem]
    let namespace: Namespace.ID

    var body: some View {
        #if os(iOS)
        if #available(iOS 18.0, *) {
            ForEach(sources) { src in
                Color.clear
                    .frame(width: src.frame.width, height: src.frame.height)
                    .matchedTransitionSource(id: src.tag, in: namespace)
                    .position(x: src.frame.midX, y: src.frame.midY)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
        }
        #endif
    }
}

#if os(iOS)
/// UIKit presentation delegate bridge inside `.fullScreenCover` so blocked interactive dismiss
/// attempts (`preventDismiss == true`) forward `CloseRequestKey.goBack` into `use_leave_guard`
/// instead of being silently swallowed by SwiftUI's `.interactiveDismissDisabled(true)`.
@available(iOS 18.0, *)
private struct NvUiKitZoomDismissBridge: UIViewControllerRepresentable {
    let controller: NvSurfaceController
    let preventDismiss: Bool
    let hasModalOverlay: Bool

    final class BridgeViewController: UIViewController {
        var onParentChange: ((UIViewController?) -> Void)?
        override func didMove(toParent parent: UIViewController?) {
            super.didMove(toParent: parent)
            onParentChange?(parent)
        }
    }

    final class Coordinator: NSObject, UIAdaptivePresentationControllerDelegate {
        weak var controller: NvSurfaceController?
        weak var attachedPresentation: UIPresentationController?
        weak var forwardedDelegate: UIAdaptivePresentationControllerDelegate?
        var preventDismiss = false
        var hasModalOverlay = false
        var attemptNotified = false
        var lastAttemptTime: CFTimeInterval = 0

        func sync(to hostVc: UIViewController?, preventDismiss: Bool, hasModalOverlay: Bool) {
            let modalClosed = self.hasModalOverlay && !hasModalOverlay
            let guardChanged = self.preventDismiss != preventDismiss
            if modalClosed || guardChanged { attemptNotified = false }
            self.preventDismiss = preventDismiss
            self.hasModalOverlay = hasModalOverlay
            guard let host = hostVc else { return }
            host.isModalInPresentation = preventDismiss
            if let pc = host.presentationController, pc.delegate !== self {
                if let existing = pc.delegate { forwardedDelegate = existing }
                pc.delegate = self
                attachedPresentation = pc
            }
        }

        func detach() {
            if let pc = attachedPresentation, pc.delegate === self {
                pc.delegate = forwardedDelegate
            }
            attachedPresentation = nil
            forwardedDelegate = nil
        }

        func presentationControllerShouldDismiss(_ pc: UIPresentationController) -> Bool {
            if preventDismiss { return false }
            return forwardedDelegate?.presentationControllerShouldDismiss?(pc) ?? true
        }

        func presentationControllerDidAttemptToDismiss(_ pc: UIPresentationController) {
            guard preventDismiss else {
                forwardedDelegate?.presentationControllerDidAttemptToDismiss?(pc)
                return
            }
            let now = CACurrentMediaTime()
            if attemptNotified && (hasModalOverlay || (now - lastAttemptTime) <= 0.6) { return }
            attemptNotified = true
            lastAttemptTime = now
            DispatchQueue.main.async { [weak self] in
                guard let self, self.preventDismiss else { return }
                _ = self.controller?.forwardCloseKeyPress(CloseRequestKey.goBack)
            }
        }

        func presentationControllerWillDismiss(_ pc: UIPresentationController) {
            forwardedDelegate?.presentationControllerWillDismiss?(pc)
        }
        func presentationControllerDidDismiss(_ pc: UIPresentationController) {
            forwardedDelegate?.presentationControllerDidDismiss?(pc)
        }
        func adaptivePresentationStyle(for pc: UIPresentationController, traitCollection: UITraitCollection) -> UIModalPresentationStyle {
            forwardedDelegate?.adaptivePresentationStyle?(for: pc, traitCollection: traitCollection) ?? pc.presentationStyle
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIViewController(context: Context) -> BridgeViewController {
        let vc = BridgeViewController()
        vc.view.backgroundColor = .clear
        vc.view.isUserInteractionEnabled = false
        let coord = context.coordinator
        coord.controller = controller
        vc.onParentChange = { [weak coord] parent in
            guard let coord else { return }
            coord.sync(to: parent, preventDismiss: coord.preventDismiss, hasModalOverlay: coord.hasModalOverlay)
        }
        return vc
    }

    func updateUIViewController(_ vc: BridgeViewController, context: Context) {
        context.coordinator.controller = controller
        context.coordinator.sync(to: vc.parent, preventDismiss: preventDismiss, hasModalOverlay: hasModalOverlay)
    }

    static func dismantleUIViewController(_ vc: BridgeViewController, coordinator: Coordinator) {
        vc.onParentChange = nil
        coordinator.detach()
    }
}
#endif

/// SwiftUI view rendering a presented `ZoomDestination` subtree inside an iOS 18+ zoom transition,
/// hoisting active root top-layer modal overlays (e.g. leave-guard dialogs) above the cover.
struct NvZoomDestinationContent: View {
    @ObservedObject var controller: NvSurfaceController
    @ObservedObject var store: NvSceneStore
    let id: NodeId
    @Environment(\.displayScale) private var displayScale

    init(controller: NvSurfaceController, id: NodeId) {
        self.controller = controller
        store = controller.store
        self.id = id
    }

    var body: some View {
        let layered = store.layeredSceneOverlays(
            includeOverlays: true,
            includeSelectableText: NvSelectableTextSupport.usesNativeOverlays
        )
        ZStack(alignment: .topLeading) {
            if let item = layered.zoomDestination, item.id == id {
                let origin = item.frame.origin
                let skip = item.skip
                let rev = (store.componentRevision, store.paintRevision)
                let scale = displayScale
                ZStack(alignment: .topLeading) {
                    Canvas { context, _ in
                        _ = rev
                        context.translateBy(x: -origin.x, y: -origin.y)
                        NvSceneRenderer.drawSubtree(
                            id, store: store, into: &context,
                            skipOverlayIds: skip.overlays, skipTextIds: skip.texts,
                            displayScale: scale, asyncAllowed: true
                        )
                    }
                    .accessibilityHidden(true)
                    .contentShape(Rectangle())
                    .nvScenePointerInput(controller.scenePointers, origin: origin)
                    ZStack(alignment: .topLeading) {
                        NvSceneAccessibilityLayer(controller: controller, elements: item.accessibilityLayer)
                        if !item.selectableTexts.isEmpty { NvSelectableTextOverlayLayer(items: item.selectableTexts) }
                        if !item.overlays.isEmpty {
                            NvOverlayComponentLayer(controller: controller, descriptors: item.overlays, components: store.components)
                        }
                    }
                    .offset(x: -origin.x, y: -origin.y)
                }
                .frame(width: item.frame.width, height: item.frame.height, alignment: .topLeading)
                .padding(.top, 12)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                .allowsHitTesting(!layered.hasModalOverlay)
                .accessibilityHidden(layered.hasModalOverlay)
                .accessibilityElement(children: .contain)
                #if os(iOS)
                if #available(iOS 18.0, *) {
                    NvUiKitZoomDismissBridge(
                        controller: controller,
                        preventDismiss: item.preventDismiss,
                        hasModalOverlay: layered.hasModalOverlay
                    )
                    .frame(width: 0, height: 0)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
                }
                #endif
            }
            if layered.overlayCount > 0 {
                let rev = (store.componentRevision, store.paintRevision), scale = displayScale
                let canvas = Canvas { context, size in
                    _ = rev
                    NvSceneRenderer.drawTopLayers(
                        store: store, into: &context, viewportSize: size,
                        skipOverlayIds: layered.topLayerSkip.overlays,
                        skipTextIds: layered.topLayerSkip.texts,
                        displayScale: scale, asyncAllowed: true
                    )
                }.accessibilityHidden(true)
                if layered.capturesHits {
                    canvas.contentShape(Rectangle()).nvScenePointerInput(controller.scenePointers)
                } else {
                    canvas.allowsHitTesting(false)
                }
                NvSceneAccessibilityLayer(controller: controller, elements: layered.topLayerAccessibilityLayer)
                if !layered.topLayerSelectableTexts.isEmpty {
                    NvSelectableTextOverlayLayer(items: layered.topLayerSelectableTexts)
                }
                if !layered.topLayerOverlays.isEmpty {
                    NvOverlayComponentLayer(controller: controller, descriptors: layered.topLayerOverlays, components: store.components)
                }
            }
        }
    }
}

/// Generation-stamped token wrapping one `.fullScreenCover` presentation instance so reopening
/// the same `NodeId` before a programmatic dismiss's `onDismiss` callback fires never swallows a
/// subsequent genuine user swipe-to-dismiss.
internal struct NvZoomPresentedToken: Identifiable, Equatable, Sendable {
    internal let generation: UInt64
    internal var item: NvZoomDestinationItem
    internal var id: UInt64 { generation }
}

/// Pure coordinator tracking presented zoom destination instances, programmatic replacement
/// suppression, and leave-guard dismiss holds.
internal struct NvZoomDismissCoordinator: Equatable {
    internal var presented: NvZoomPresentedToken?
    internal var dismissedByOsId: NodeId?
    internal var nextGeneration: UInt64 = 0
    internal var lastPresentedGeneration: UInt64?
    internal var lastPresentedId: NodeId?
    internal var programmaticDismissGenerations: Set<UInt64> = []

    internal mutating func sync(_ next: NvZoomDestinationItem?) {
        guard let next else {
            if let prev = presented { programmaticDismissGenerations.insert(prev.generation) }
            dismissedByOsId = nil
            presented = nil
            return
        }
        if dismissedByOsId == next.id {
            if !next.preventDismiss { return }
            dismissedByOsId = nil
        }
        if var cur = presented, cur.item.id == next.id {
            if cur.item.tag != next.tag || cur.item.preventDismiss != next.preventDismiss {
                cur.item = next
                presented = cur
            }
            return
        }
        if let prev = presented {
            programmaticDismissGenerations.insert(prev.generation)
        }
        nextGeneration &+= 1
        let token = NvZoomPresentedToken(generation: nextGeneration, item: next)
        presented = token
        lastPresentedGeneration = token.generation
        lastPresentedId = next.id
    }

    /// Returns the dismissed `NodeId` if `onDismiss` was user-driven, or `nil` when caused by
    /// Rust-driven dismissal or programmatic destination replacement (`destA -> destB` or rapid
    /// close-and-reopen of `destA`).
    internal mutating func beginOsDismiss() -> NodeId? {
        if let active = presented {
            programmaticDismissGenerations = programmaticDismissGenerations.filter { $0 == active.generation }
            return nil
        }
        guard let gen = lastPresentedGeneration, let id = lastPresentedId else { return nil }
        lastPresentedGeneration = nil
        lastPresentedId = nil
        if programmaticDismissGenerations.remove(gen) != nil { return nil }
        return id
    }

    /// Processes an OS dismiss completion after forwarding `GoBack`. Returns the live destination
    /// to re-present when a leave guard held it alive, or `nil` when dismissed cleanly.
    internal mutating func finishOsDismiss(
        dismissedId: NodeId,
        liveDestination: NvZoomDestinationItem?,
        isPaired: Bool
    ) -> NvZoomDestinationItem? {
        if let live = liveDestination, live.id == dismissedId, live.preventDismiss || !isPaired {
            dismissedByOsId = nil
            presented = nil
            return live
        }
        dismissedByOsId = dismissedId
        presented = nil
        return nil
    }
}

/// Presents an active `NvZoomDestinationItem` via `.fullScreenCover` + iOS 18+
/// `.navigationTransition(.zoom(sourceID:in:))` with native interactive swipe-to-dismiss back to
/// the matching `.matchedTransitionSource`.
struct NvZoomDestinationModifier: ViewModifier {
    let controller: NvSurfaceController
    let destination: NvZoomDestinationItem?
    let namespace: Namespace.ID

    @State private var coordinator = NvZoomDismissCoordinator()

    func body(content: Content) -> some View {
        #if os(iOS)
        if #available(iOS 18.0, *) {
            content
                .onAppear { coordinator.sync(destination) }
                .onChange(of: destination?.id) { coordinator.sync(destination) }
                .onChange(of: destination?.tag) { coordinator.sync(destination) }
                .onChange(of: destination?.preventDismiss) { coordinator.sync(destination) }
                .fullScreenCover(item: $coordinator.presented, onDismiss: handleDismiss) { token in
                    NvZoomDestinationContent(controller: controller, id: token.item.id)
                        .interactiveDismissDisabled(destination?.preventDismiss ?? token.item.preventDismiss)
                        .navigationTransition(.zoom(sourceID: token.item.tag, in: namespace))
                }
        } else {
            content
        }
        #else
        content
        #endif
    }

    private func handleDismiss() {
        guard let dismissedId = coordinator.beginOsDismiss() else { return }
        _ = controller.forwardCloseKeyPress(CloseRequestKey.goBack)
        let isPaired = controller.isPaired
        let live = controller.store.layeredSceneOverlays().zoomDestination
        if coordinator.finishOsDismiss(
            dismissedId: dismissedId,
            liveDestination: live,
            isPaired: isPaired
        ) != nil {
            DispatchQueue.main.async {
                let fresh = controller.store.layeredSceneOverlays().zoomDestination
                if let fresh, fresh.id == dismissedId, fresh.preventDismiss || !controller.isPaired {
                    coordinator.sync(fresh)
                }
            }
        }
    }
}

extension View {
    func nvZoomDestination(
        controller: NvSurfaceController,
        destination: NvZoomDestinationItem?,
        namespace: Namespace.ID
    ) -> some View {
        modifier(NvZoomDestinationModifier(controller: controller, destination: destination, namespace: namespace))
    }
}
