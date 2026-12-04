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
        asyncAllowed: Bool = false
    ) {
        let scale = displayScale > 0 && displayScale.isFinite ? displayScale : 1
        _ = store.withTables { tables in
            for ov in tables.scene.overlays {
                if ov.scrimColor.painted, viewportSize.width > 0, viewportSize.height > 0 {
                    context.fill(Path(CGRect(origin: .zero, size: viewportSize)), with: .color(scrimColor(ov.scrimColor)))
                }
                guard let idx = tables.scene.index(of: NodeId(raw: ov.node_id)) else { continue }
                let base = tables.rect(idx)
                var ovCtx = context
                ovCtx.translateBy(x: CGFloat(ov.x) - base.minX, y: CGFloat(ov.y) - base.minY)
                drawNode(
                    tables, idx, store: store, inheritedVisible: true,
                    skipTextInputIds: skipTextInputIds, skipTextIds: skipTextIds,
                    displayScale: scale, asyncAllowed: asyncAllowed, into: &ovCtx
                )
            }
        }
    }

    /// The item's `backdrop_color` (straight alpha) as a SwiftUI color.
    static func scrimColor(_ c: ScrimColor) -> Color {
        Color(.sRGB, red: Double(c.r) / 255, green: Double(c.g) / 255, blue: Double(c.b) / 255, opacity: Double(c.a) / 255)
    }
}
