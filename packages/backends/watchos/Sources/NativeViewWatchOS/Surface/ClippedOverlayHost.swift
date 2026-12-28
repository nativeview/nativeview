import CoreGraphics
import NativeViewHost
import SwiftUI

/// Generic typed descriptor for mounted native overlay views (`webview`, `video`, etc.).
public struct NvTypedOverlayDescriptor<Props: Equatable & Sendable>: Identifiable, Equatable, Sendable {
    public let id: NodeId, frame: CGRect, visibleClip: CGRect?, cornerRadius: CGFloat
    public let props: Props, opacity: Double, hasForegroundContent: Bool
    public init(id: NodeId, frame: CGRect, visibleClip: CGRect?, cornerRadius: CGFloat, props: Props, opacity: Double, hasForegroundContent: Bool = false) {
        self.id = id; self.frame = frame; self.visibleClip = visibleClip
        self.cornerRadius = NvOverlayGeometry.clampedCornerRadius(cornerRadius, in: frame.size)
        self.props = props; self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.hasForegroundContent = hasForegroundContent
    }
}

/// Shared geometry and foreground-content helpers for `NvSwiftUIOverlayComponent` leaves.
public enum NvOverlayGeometry {
    public static func clampedCornerRadius(_ raw: CGFloat, in size: CGSize) -> CGFloat {
        let minSide = min(size.width, size.height)
        guard raw.isFinite, raw > 0, minSide.isFinite, minSide > 0 else { return 0 }
        return min(raw, minSide * 0.5)
    }
    public static func hasForegroundContent(tables: NvRuntimeTables, nodeIndex: Int) -> Bool {
        !tables.paintOrderedChildren(nodeIndex).isEmpty || tables.borderWidth(nodeIndex) > 0
    }
    @MainActor
    public static func foregroundChildRects(of nodeId: NodeId, in frame: CGRect, store: NvSceneStore) -> [(NodeId, CGRect)] {
        store.withTables { t in
            guard let i = t.scene.index(of: nodeId), !t.isDisplayNone(i), t.opacity(i) > 0 else { return [] }
            let s = t.isScroll(i) ? store.scrollOffset(for: nodeId) : .zero
            return t.paintOrderedChildren(i).compactMap { c in
                guard !t.isDisplayNone(c), t.opacity(c) > 0, let cid = t.scene.nodeId(at: c) else { return nil }
                let st = t.stickyOffset(c, store: store)
                let r = t.rect(c).offsetBy(dx: -frame.minX - s.x + st.x, dy: -frame.minY - s.y + st.y)
                return r.width > 0 && r.height > 0 ? (cid, r) : nil
            }
        } ?? []
    }
}

private struct NvOverlayForegroundCanvas: View {
    @ObservedObject var store: NvSceneStore
    let nodeId: NodeId
    @Environment(\.displayScale) private var displayScale
    var body: some View {
        let rev = (store.frameId, store.componentRevision, store.paintRevision), scale = displayScale
        Canvas { ctx, _ in _ = rev; NvSceneRenderer.drawOverlayChildren(of: nodeId, store: store, displayScale: scale, asyncAllowed: true, into: &ctx) }
            .accessibilityHidden(true).allowsHitTesting(false)
    }
}

/// Reusable clipped host container for native overlay views (`blur`, `webview`, `video`).
public struct NvClippedOverlayHost<Content: View>: View {
    private let nodeId: NodeId, frame: CGRect, visibleClip: CGRect?, cornerRadius: CGFloat, cornerStyle: RoundedCornerStyle
    private let store: NvSceneStore, controller: NvSurfaceController?
    private let hasForegroundContent: Bool, foregroundOpacity: Double, allowsHitTesting: Bool, content: Content
    public init(
        nodeId: NodeId, frame: CGRect, visibleClip: CGRect?, cornerRadius: CGFloat, store: NvSceneStore,
        hasForegroundContent: Bool, foregroundOpacity: Double = 1.0, allowsHitTesting: Bool = true,
        controller: NvSurfaceController? = nil, cornerStyle: RoundedCornerStyle = .circular, @ViewBuilder content: () -> Content
    ) {
        self.nodeId = nodeId; self.frame = frame; self.visibleClip = visibleClip; self.cornerRadius = cornerRadius; self.cornerStyle = cornerStyle
        self.store = store; self.controller = controller; self.hasForegroundContent = hasForegroundContent
        self.foregroundOpacity = foregroundOpacity; self.allowsHitTesting = allowsHitTesting; self.content = content()
    }
    public var body: some View {
        let outer = visibleClip.map { frame.intersection($0) } ?? frame
        let hits = allowsHitTesting && hasForegroundContent && controller != nil ? NvOverlayGeometry.foregroundChildRects(of: nodeId, in: frame, store: store) : []
        Color.clear.frame(width: outer.width, height: outer.height).overlay(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                content.frame(width: frame.width, height: frame.height).clipShape(RoundedRectangle(cornerRadius: cornerRadius, style: cornerStyle))
                if hasForegroundContent {
                    NvOverlayForegroundCanvas(store: store, nodeId: nodeId).frame(width: frame.width, height: frame.height).opacity(foregroundOpacity)
                }
                if let ctrl = controller, !hits.isEmpty {
                    ForEach(hits, id: \.0) { _, r in
                        Color.clear.contentShape(Rectangle()).frame(width: r.width, height: r.height)
                            .nvScenePointerInput(ctrl.scenePointers, origin: CGPoint(x: frame.minX + r.minX, y: frame.minY + r.minY)).offset(x: r.minX, y: r.minY)
                    }
                }
            }.offset(x: frame.minX - outer.minX, y: frame.minY - outer.minY)
        }.clipped().allowsHitTesting(allowsHitTesting).id(nodeId)
    }
}
