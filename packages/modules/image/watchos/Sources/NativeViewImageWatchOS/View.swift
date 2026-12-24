import CoreGraphics
import Foundation
import NativeViewImageApple
import NativeViewMediaFit
import SwiftUI

@MainActor
private final class NvImageReloadBox: ObservableObject {
    @Published var tick: Int = 0
}

/// Standalone SwiftUI image component backed by `NvImageCache` and shared `NativeViewMediaFit`
/// placement (zero `NvSurfaceController` required).
public struct NvImage: View {
    public let source: NvImageSource
    public let alt: String
    public let framing: NativeViewMediaFit.NvFraming
    public let sampling: NativeViewMediaFit.NvImageSampling
    public let tint: Color?
    public let cornerRadius: CGFloat
    public let cache: NvImageCache
    public let asyncAllowed: Bool

    @Environment(\.displayScale) private var displayScale
    @StateObject private var reloadBox = NvImageReloadBox()

    /// Creates a standalone image from a URL (`https://`, `file://`, `asset://`, `data:`).
    public init(
        url: String,
        alt: String = "",
        fit: NativeViewMediaFit.NvImageFit = .cover,
        framing: NativeViewMediaFit.NvFraming? = nil,
        sampling: NativeViewMediaFit.NvImageSampling = .auto,
        tint: Color? = nil,
        cornerRadius: CGFloat = 0,
        cache: NvImageCache = .shared,
        asyncAllowed: Bool = true
    ) {
        self.source = .url(url)
        self.alt = alt
        self.framing = framing ?? NativeViewMediaFit.NvFraming(fit: fit)
        self.sampling = sampling
        self.tint = tint
        self.cornerRadius = cornerRadius
        self.cache = cache
        self.asyncAllowed = asyncAllowed
    }

    /// Creates a standalone image from inline encoded image bytes (PNG, JPEG, WebP, etc.).
    public init(
        bytes: [UInt8],
        alt: String = "",
        fit: NativeViewMediaFit.NvImageFit = .cover,
        framing: NativeViewMediaFit.NvFraming? = nil,
        sampling: NativeViewMediaFit.NvImageSampling = .auto,
        tint: Color? = nil,
        cornerRadius: CGFloat = 0,
        cache: NvImageCache = .shared,
        asyncAllowed: Bool = true
    ) {
        self.source = .encoded(bytes)
        self.alt = alt
        self.framing = framing ?? NativeViewMediaFit.NvFraming(fit: fit)
        self.sampling = sampling
        self.tint = tint
        self.cornerRadius = cornerRadius
        self.cache = cache
        self.asyncAllowed = asyncAllowed
    }

    /// Creates a standalone image from an `NvImageSource`.
    public init(
        source: NvImageSource,
        alt: String = "",
        framing: NativeViewMediaFit.NvFraming = NativeViewMediaFit.NvFraming(fit: .cover),
        sampling: NativeViewMediaFit.NvImageSampling = .auto,
        tint: Color? = nil,
        cornerRadius: CGFloat = 0,
        cache: NvImageCache = .shared,
        asyncAllowed: Bool = true
    ) {
        self.source = source
        self.alt = alt
        self.framing = framing
        self.sampling = sampling
        self.tint = tint
        self.cornerRadius = cornerRadius
        self.cache = cache
        self.asyncAllowed = asyncAllowed
    }

    public var body: some View {
        let tick = reloadBox.tick
        let scale = displayScale > 0 ? displayScale : 1.0
        let box = reloadBox
        let source = self.source
        let framing = self.framing
        let sampling = self.sampling
        let tint = self.tint
        let cornerRadius = self.cornerRadius
        let cache = self.cache
        let asyncAllowed = self.asyncAllowed
        let trigger: (@Sendable () -> Void)? = asyncAllowed ? { @Sendable in
            _ = Task { @MainActor in
                box.tick &+= 1
            }
        } : nil

        return Canvas { context, size in
            _ = tick
            Self.paint(
                source: source,
                framing: framing,
                sampling: sampling,
                tint: tint,
                cornerRadius: cornerRadius,
                cache: cache,
                asyncAllowed: asyncAllowed,
                into: &context,
                size: size,
                scale: scale,
                trigger: trigger
            )
        }
        .accessibilityElement(children: .ignore)
        .accessibilityAddTraits(.isImage)
        .accessibilityLabel(alt)
    }

    private nonisolated static func paint(
        source: NvImageSource,
        framing: NativeViewMediaFit.NvFraming,
        sampling: NativeViewMediaFit.NvImageSampling,
        tint: Color?,
        cornerRadius: CGFloat,
        cache: NvImageCache,
        asyncAllowed: Bool,
        into context: inout GraphicsContext,
        size: CGSize,
        scale: CGFloat,
        trigger: (@Sendable () -> Void)?
    ) {
        let rect = CGRect(origin: .zero, size: size)
        let target = framing.viewBox.decodeTarget(
            dstW: Float(size.width * scale),
            dstH: Float(size.height * scale)
        )
        let targetPx = CGSize(width: CGFloat(target.w), height: CGFloat(target.h))

        let decoded: NvDecodedImage?
        switch source {
        case let .url(url):
            decoded = cache.decodedImage(
                for: url,
                targetSizePx: targetPx,
                fit: framing.fit,
                asyncAllowed: asyncAllowed,
                onDecoded: trigger
            )
        case let .encoded(bytes):
            decoded = cache.decodedImage(
                encoded: bytes,
                key: source.cacheKey,
                targetSizePx: targetPx,
                fit: framing.fit,
                asyncAllowed: asyncAllowed,
                onDecoded: trigger
            )
        }

        if let decoded {
            NvImagePaintComponent.drawDecoded(
                decoded,
                in: rect,
                displayScale: scale,
                framing: framing,
                sampling: sampling,
                tint: tint,
                cornerRadius: cornerRadius,
                into: &context
            )
        }
    }
}
