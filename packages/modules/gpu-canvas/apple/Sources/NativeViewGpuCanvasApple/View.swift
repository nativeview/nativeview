#if canImport(SwiftUI)
import CoreGraphics
import Foundation
import SwiftUI

/// Standalone SwiftUI GPU canvas surface view.
///
/// Renders a `CGImage` frame (or caller-supplied backing) with `ImageFit::Contain` aspect-fit
/// directly inside any SwiftUI hierarchy—no `NvSurfaceController` or `NvSceneView` required.
public struct NvGpuCanvas: View {
    public let surfaceId: UInt32
    public let frameRev: UInt32
    public let image: CGImage?
    public let cornerRadius: CGFloat

    public init(
        surfaceId: UInt32 = 0,
        frameRev: UInt32 = 0,
        image: CGImage? = nil,
        cornerRadius: CGFloat = 0
    ) {
        self.surfaceId = surfaceId
        self.frameRev = frameRev
        self.image = image
        self.cornerRadius = cornerRadius
    }

    public var body: some View {
        ZStack {
            if let image {
                Image(decorative: image, scale: 1.0)
                    .resizable()
                    .interpolation(.medium)
                    .aspectRatio(contentMode: .fit)
            } else {
                Color.clear
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: cornerRadius))
    }
}
#endif
