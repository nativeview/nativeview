import CNveAbi
import Foundation
import NveHost
import SwiftUI

extension NveSceneRenderer {
    /// Pass 2: paints active modal backdrop scrims and hoisted top-layer overlays in back-to-front
    /// order at root unclipped surface coordinates (`NveSceneView.overlays`).
    public static func drawTopLayers(
        store: NveSceneStore,
        into context: inout GraphicsContext,
        viewportSize: CGSize,
        skipTextInputIds: Set<NodeId> = [],
        skipTextIds: Set<NodeId> = [],
        displayScale: CGFloat = 1,
        asyncImages: Bool = false
    ) {
        let scale = displayScale > 0 && displayScale.isFinite ? displayScale : 1
        let scrimColor = Color(.sRGB, red: 15.0 / 255.0, green: 23.0 / 255.0, blue: 42.0 / 255.0, opacity: 0.55)
        _ = store.withTables { tables in
            for ov in tables.scene.overlays {
                if (ov.flags & UInt16(NVE_OVERLAY_FLAG_BACKDROP_SCRIM)) != 0,
                   viewportSize.width > 0, viewportSize.height > 0
                {
                    context.fill(Path(CGRect(origin: .zero, size: viewportSize)), with: .color(scrimColor))
                }
                guard let idx = tables.scene.index(of: NodeId(raw: ov.node_id)) else { continue }
                let base = tables.rect(idx)
                var ovCtx = context
                ovCtx.translateBy(x: CGFloat(ov.x) - base.minX, y: CGFloat(ov.y) - base.minY)
                drawNode(
                    tables, idx, store: store, inheritedVisible: true,
                    skipTextInputIds: skipTextInputIds, skipTextIds: skipTextIds,
                    displayScale: scale, asyncImages: asyncImages, into: &ovCtx
                )
            }
        }
    }
}
