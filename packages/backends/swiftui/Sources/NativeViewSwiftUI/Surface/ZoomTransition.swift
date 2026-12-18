import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI

/// Whether this OS supports native SwiftUI zoom transitions (`.matchedTransitionSource(id:in:)`
/// + `.navigationTransition(.zoom(sourceID:in:))`). Advertised via `nvHostCapNativeZoomTransition`
/// so `Hero` uses native iOS 18+ zoom transitions by default and falls back to the cross-platform
/// spring solver on older iOS versions and macOS.
public enum NvZoomTransitionSupport {
    public static var isAvailable: Bool {
        #if os(iOS)
        if #available(iOS 18.0, *) { return true }
        #endif
        return false
    }
}

/// One visible source element (`nv.shared_transition`, `mode == .native`, `role == .element`)
/// anchored in surface coordinates for `.matchedTransitionSource(id:in:)`.
public struct NvZoomSourceItem: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let tag: String
    public let frame: CGRect

    public init(id: NodeId, tag: String, frame: CGRect) {
        self.id = id
        self.tag = tag
        self.frame = frame
    }
}

/// Active zoom-presented destination subtree (`nv.shared_transition`, `mode == .native`,
/// `role == .zoomDestination`) matched to a visible `NvZoomSourceItem` with the same `tag`.
public struct NvZoomDestinationItem: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let tag: String
    public let frame: CGRect
    public let overlays: [NvAnyOverlayDescriptor]
    public let selectableTexts: [NvSelectableTextDescriptor]
    public let accessibilityLayer: [NvSceneAccessibilityElement]
    public let skip: NvLayeredSceneOverlays.Skip

    public init(
        id: NodeId,
        tag: String,
        frame: CGRect,
        overlays: [NvAnyOverlayDescriptor],
        selectableTexts: [NvSelectableTextDescriptor],
        accessibilityLayer: [NvSceneAccessibilityElement]
    ) {
        self.id = id
        self.tag = tag
        self.frame = frame
        self.overlays = overlays
        self.selectableTexts = selectableTexts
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

        var rawDests: [(idx: Int, id: NodeId, tag: String)] = []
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
                rawDests.append((idx: idx, id: nodeId, tag: tag))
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
            id: dest.id, tag: dest.tag, frame: frame,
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

/// SwiftUI view rendering a presented `ZoomDestination` subtree inside an iOS 18+ zoom transition.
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
            .accessibilityElement(children: .contain)
        }
    }
}

/// Presents an active `NvZoomDestinationItem` via `.fullScreenCover` + iOS 18+
/// `.navigationTransition(.zoom(sourceID:in:))` with native interactive swipe-to-dismiss back to
/// the matching `.matchedTransitionSource`.
struct NvZoomDestinationModifier: ViewModifier {
    let controller: NvSurfaceController
    let destination: NvZoomDestinationItem?
    let namespace: Namespace.ID

    @State private var presented: NvZoomDestinationItem?
    @State private var dismissedByOsId: NodeId?

    func body(content: Content) -> some View {
        #if os(iOS)
        if #available(iOS 18.0, *) {
            content
                .onAppear { syncPresented(destination) }
                .onChange(of: destination?.id) { syncPresented(destination) }
                .onChange(of: destination?.tag) { syncPresented(destination) }
                .fullScreenCover(item: $presented, onDismiss: handleDismiss) { dest in
                    NvZoomDestinationContent(controller: controller, id: dest.id)
                        .navigationTransition(.zoom(sourceID: dest.tag, in: namespace))
                }
        } else {
            content
        }
        #else
        content
        #endif
    }

    private func syncPresented(_ next: NvZoomDestinationItem?) {
        guard let next else {
            dismissedByOsId = nil
            if presented != nil { presented = nil }
            return
        }
        if dismissedByOsId == next.id { return }
        if presented?.id != next.id || presented?.tag != next.tag {
            presented = next
        }
    }

    private func handleDismiss() {
        guard let active = destination else { return }
        // User interactively swiped/pinched the iOS 18 zoom transition closed: forward GoBack
        // through the single close-request path ([INV:close-request-single-path]).
        dismissedByOsId = active.id
        _ = controller.forwardCloseKeyPress(CloseRequestKey.goBack)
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
