import CoreGraphics
import NativeViewHost
import SwiftUI

/// Shared geometry and foreground-content helpers for `NvSwiftUIOverlayComponent` leaves.
public enum NvOverlayGeometry {
    /// Clamps `raw` corner radius into `[0, min(w, h) / 2]`, returning `0` on non-positive/non-finite bounds.
    public static func clampedCornerRadius(_ raw: CGFloat, in size: CGSize) -> CGFloat {
        let minSide = min(size.width, size.height)
        guard raw.isFinite, raw > 0, minSide.isFinite, minSide > 0 else { return 0 }
        return min(raw, minSide * 0.5)
    }

    /// Returns `true` when `nodeIndex` has children or a visible border that must paint above its native overlay.
    public static func hasForegroundContent(tables: NvRuntimeTables, nodeIndex: Int) -> Bool {
        !tables.paintOrderedChildren(nodeIndex).isEmpty || tables.borderWidth(nodeIndex) > 0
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

/// Reusable clipped host container for native overlay views (`blur`, `webview`, `video`): sizes
/// `content` to the full unclipped `frame`, offsets inside `visibleClip` so scroll-clipped edges
/// stay square while true border-box corners round cleanly, and paints foreground children/border above.
public struct NvClippedOverlayHost<Content: View>: View {
    private let nodeId: NodeId, frame: CGRect, visibleClip: CGRect?, cornerRadius: CGFloat
    private let store: NvSceneStore, hasForegroundContent: Bool, foregroundOpacity: Double, allowsHitTesting: Bool
    private let content: Content

    public init(
        nodeId: NodeId, frame: CGRect, visibleClip: CGRect?, cornerRadius: CGFloat, store: NvSceneStore,
        hasForegroundContent: Bool, foregroundOpacity: Double = 1.0, allowsHitTesting: Bool = true,
        @ViewBuilder content: () -> Content
    ) {
        self.nodeId = nodeId; self.frame = frame; self.visibleClip = visibleClip; self.cornerRadius = cornerRadius
        self.store = store; self.hasForegroundContent = hasForegroundContent
        self.foregroundOpacity = foregroundOpacity; self.allowsHitTesting = allowsHitTesting; self.content = content()
    }

    public var body: some View {
        let outer = visibleClip.map { frame.intersection($0) } ?? frame
        Color.clear.frame(width: outer.width, height: outer.height)
            .overlay(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    content.frame(width: frame.width, height: frame.height).clipShape(RoundedRectangle(cornerRadius: cornerRadius))
                    if hasForegroundContent {
                        NvOverlayForegroundCanvas(store: store, nodeId: nodeId).frame(width: frame.width, height: frame.height).opacity(foregroundOpacity)
                    }
                }.offset(x: frame.minX - outer.minX, y: frame.minY - outer.minY)
            }.clipped().allowsHitTesting(allowsHitTesting).id(nodeId)
    }
}
