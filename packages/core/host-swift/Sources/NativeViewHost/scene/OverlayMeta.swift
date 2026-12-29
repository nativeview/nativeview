/// Shared overlay geometry/accessibility metadata and SwiftUI representable sizing helpers.

#if canImport(CoreGraphics)
import CoreGraphics

/// Common geometry, opacity, and accessibility metadata shared across mounted overlay descriptors.
public struct NvOverlayNodeMeta: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let opacity: Double
    public let accessibilityLabel: String
    public let accessibilityHint: String?
    public let accessibilityValue: String?
    public let accessibilityHidden: Bool

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        opacity: Double = 1.0,
        accessibilityLabel: String = "",
        accessibilityHint: String? = nil,
        accessibilityValue: String? = nil,
        accessibilityHidden: Bool = false
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.accessibilityLabel = accessibilityLabel
        self.accessibilityHint = accessibilityHint
        self.accessibilityValue = accessibilityValue
        self.accessibilityHidden = accessibilityHidden
    }
}

/// Passive fallback chrome defaults for a form-control overlay component.
public struct NvControlFallbackMetrics: Equatable, Sendable {
    public let cornerRadius: CGFloat
    public let padX: CGFloat
    public let fontSize: CGFloat
    public let disabledAlpha: Double

    public init(
        cornerRadius: CGFloat,
        padX: CGFloat = 0,
        fontSize: CGFloat = 14,
        disabledAlpha: Double
    ) {
        self.cornerRadius = cornerRadius
        self.padX = padX
        self.fontSize = fontSize
        self.disabledAlpha = disabledAlpha
    }
}
#endif

#if canImport(SwiftUI)
import SwiftUI

public extension ProposedViewSize {
    /// Clamps a native control's measured `fittingSize` (falling back to `defaultWidth`/`defaultHeight`
    /// when non-positive or non-finite) to this SwiftUI layout proposal.
    @inline(__always)
    func clampedNativeControlSize(
        fitting fit: CGSize,
        defaultWidth: CGFloat,
        defaultHeight: CGFloat
    ) -> CGSize {
        let naturalW = (fit.width.isFinite && fit.width > 0) ? ceil(fit.width) : defaultWidth
        let naturalH = (fit.height.isFinite && fit.height > 0) ? ceil(fit.height) : defaultHeight
        let w = width.map { min($0, naturalW) } ?? naturalW
        let h = height.map { min($0, naturalH) } ?? naturalH
        return CGSize(width: max(0, w), height: max(0, h))
    }
}
#endif
