import CNvAbi
import Foundation
import NativeViewHost
import SwiftUI

extension NvSceneRenderer {
    /// Pass 2: paints active modal backdrop scrims and hoisted top-layer overlays in back-to-front
    /// order at root unclipped surface coordinates (`NvSceneView.overlays`), except the native
    /// popovers in `skipPopoverIds` (their OS popover paints them, `drawTopLayer`).
    public static func drawTopLayers(
        store: NvSceneStore,
        into context: inout GraphicsContext,
        viewportSize: CGSize,
        skipOverlayIds: Set<NodeId> = [],
        skipTextIds: Set<NodeId> = [],
        skipPopoverIds: Set<NodeId> = [],
        displayScale: CGFloat = 1,
        asyncAllowed: Bool = false
    ) {
        let scale = displayScale > 0 && displayScale.isFinite ? displayScale : 1
        _ = store.withTables { tables in
            for ov in tables.scene.overlays where !skipPopoverIds.contains(ov.nodeId) {
                if ov.scrimColor.painted, viewportSize.width > 0, viewportSize.height > 0 {
                    context.fill(Path(CGRect(origin: .zero, size: viewportSize)), with: .color(scrimColor(ov.scrimColor)))
                }
                drawOverlay(tables, ov, store: store, skipOverlayIds: skipOverlayIds, skipTextIds: skipTextIds,
                            displayScale: scale, asyncAllowed: asyncAllowed, into: &context)
            }
        }
    }

    /// Paints the open overlay `id` (no scrim) at its surface position.
    public static func drawTopLayer(
        _ id: NodeId,
        store: NvSceneStore,
        into context: inout GraphicsContext,
        skipOverlayIds: Set<NodeId> = [],
        skipTextIds: Set<NodeId> = [],
        displayScale: CGFloat = 1,
        asyncAllowed: Bool = false
    ) {
        let scale = displayScale > 0 && displayScale.isFinite ? displayScale : 1
        _ = store.withTables { tables in
            guard let ov = tables.scene.topLayer.find(id) else { return }
            drawOverlay(tables, ov, store: store, skipOverlayIds: skipOverlayIds, skipTextIds: skipTextIds,
                        displayScale: scale, asyncAllowed: asyncAllowed, into: &context)
        }
    }

    private static func drawOverlay<Item: OverlayItemABI>(
        _ tables: NvRuntimeTables, _ ov: Item, store: NvSceneStore, skipOverlayIds: Set<NodeId>,
        skipTextIds: Set<NodeId>, displayScale: CGFloat, asyncAllowed: Bool, into context: inout GraphicsContext
    ) {
        guard let idx = tables.scene.index(of: ov.nodeId) else { return }
        let base = tables.rect(idx)
        var ovCtx = context
        ovCtx.translateBy(x: CGFloat(ov.x) - base.minX, y: CGFloat(ov.y) - base.minY)
        drawNode(
            tables, idx, store: store, inheritedVisible: true,
            skipOverlayIds: skipOverlayIds, skipTextIds: skipTextIds,
            displayScale: displayScale, asyncAllowed: asyncAllowed, into: &ovCtx
        )
    }

    /// Paints the subtree rooted at `id` at its surface position (used by iOS 18+ zoom destinations).
    public static func drawSubtree(
        _ id: NodeId,
        store: NvSceneStore,
        into context: inout GraphicsContext,
        skipOverlayIds: Set<NodeId> = [],
        skipTextIds: Set<NodeId> = [],
        displayScale: CGFloat = 1,
        asyncAllowed: Bool = false
    ) {
        let scale = displayScale > 0 && displayScale.isFinite ? displayScale : 1
        _ = store.withTables { tables in
            guard let idx = tables.scene.index(of: id) else { return }
            drawNode(
                tables, idx, store: store, inheritedVisible: true,
                skipOverlayIds: skipOverlayIds, skipTextIds: skipTextIds,
                displayScale: scale, asyncAllowed: asyncAllowed, into: &context
            )
        }
    }

    /// The item's `backdrop_color` (straight alpha) as a SwiftUI color.
    static func scrimColor(_ c: ScrimColor) -> Color {
        Color(.sRGB, red: Double(c.r) / 255, green: Double(c.g) / 255, blue: Double(c.b) / 255, opacity: Double(c.a) / 255)
    }
}
