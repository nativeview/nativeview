#if canImport(SwiftUI)
import CoreGraphics
import Foundation
import NativeViewCanvasAppleCore
import SwiftUI

/// Standalone SwiftUI 2D vector canvas view rendering flat `nv.res.draw_list` bytes directly via
/// CoreGraphics (`NativeViewCanvasAppleCore`) with zero `NvSurfaceController` or scene dependency.
public struct NvCanvas: View {
    public nonisolated let drawList: Data
    public nonisolated let cornerRadius: CGFloat

    /// Creates a standalone canvas view from flat `nv.res.draw_list` little-endian bytes.
    public nonisolated init(drawList: Data, cornerRadius: CGFloat = 0) {
        self.drawList = drawList
        self.cornerRadius = cornerRadius
    }

    /// Creates a standalone canvas view from flat `nv.res.draw_list` `UInt32` words.
    public nonisolated init(words: [UInt32], cornerRadius: CGFloat = 0) {
        var bytes = Data(capacity: words.count * 4)
        for w in words {
            var le = w.littleEndian
            withUnsafeBytes(of: &le) { bytes.append(contentsOf: $0) }
        }
        self.drawList = bytes
        self.cornerRadius = cornerRadius
    }

    public var body: some View {
        Canvas { context, size in
            guard size.width.isFinite, size.height.isFinite,
                  size.width > 0, size.height > 0,
                  !drawList.isEmpty
            else { return }
            let bounds = CGRect(origin: .zero, size: size)
            drawList.withUnsafeBytes { raw in
                guard let base = raw.baseAddress, NvDrawList.validate(raw) == nil else { return }
                context.withCGContext { cg in
                    _ = nv_apple_cg_draw_list_render_bytes(
                        cg,
                        bounds,
                        cornerRadius,
                        base.assumingMemoryBound(to: UInt8.self),
                        raw.count
                    )
                }
            }
        }
    }
}
#endif
