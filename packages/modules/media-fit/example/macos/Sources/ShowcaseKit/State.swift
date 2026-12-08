import Foundation
import NativeViewMediaFit

public enum SourcePreset: String, CaseIterable, Identifiable, Sendable {
    case landscape16x9
    case portrait9x16
    case smallTile

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .landscape16x9: return "16:9 (640x360)"
        case .portrait9x16: return "9:16 (360x640)"
        case .smallTile: return "Small (96x96)"
        }
    }

    public var size: (width: UInt32, height: UInt32) {
        switch self {
        case .landscape16x9: return (640, 360)
        case .portrait9x16: return (360, 640)
        case .smallTile: return (96, 96)
        }
    }
}

public enum ContainerPreset: String, CaseIterable, Identifiable, Sendable {
    case wide
    case square
    case tall

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .wide: return "Wide (340x192)"
        case .square: return "Square (220x220)"
        case .tall: return "Tall (180x260)"
        }
    }

    public var size: (width: Float, height: Float) {
        switch self {
        case .wide: return (340, 192)
        case .square: return (220, 220)
        case .tall: return (180, 260)
        }
    }
}

public struct FitReport: Sendable, Equatable {
    public let decodedWidth: UInt32
    public let decodedHeight: UInt32
    public let placement: NvImagePlacement?
    public let unclipped: (x: Float, y: Float, w: Float, h: Float)?
    public let sampling: NvResolvedSampling
    public let isMinifying: Bool

    public static func == (lhs: FitReport, rhs: FitReport) -> Bool {
        lhs.decodedWidth == rhs.decodedWidth
            && lhs.decodedHeight == rhs.decodedHeight
            && lhs.placement == rhs.placement
            && lhs.sampling == rhs.sampling
            && lhs.isMinifying == rhs.isMinifying
            && lhs.unclipped?.x == rhs.unclipped?.x
            && lhs.unclipped?.y == rhs.unclipped?.y
            && lhs.unclipped?.w == rhs.unclipped?.w
            && lhs.unclipped?.h == rhs.unclipped?.h
    }
}

@MainActor
public final class ShowcaseModel: ObservableObject {
    @Published public var fit: NvImageFit = .cover
    @Published public var sampling: NvImageSampling = .auto
    @Published public var source: SourcePreset = .landscape16x9
    @Published public var container: ContainerPreset = .wide
    @Published public var maxEdge: UInt32 = 0

    public init() {}

    public var report: FitReport {
        let nat = source.size
        let box = container.size
        let decoded = computeScaledDimensions(natW: nat.width, natH: nat.height, maxEdge: maxEdge)
        let placement = NvImagePlacement.computeScaled(
            dstX: 0,
            dstY: 0,
            dstW: box.width,
            dstH: box.height,
            natW: nat.width,
            natH: nat.height,
            decW: decoded.width,
            decH: decoded.height,
            fit: fit
        )
        let unclipped = NvImagePlacement.unclippedDestRect(
            dstW: box.width,
            dstH: box.height,
            natW: Float(nat.width),
            natH: Float(nat.height),
            fit: fit
        )
        let isExact: Bool
        let isMinifying: Bool
        if let p = placement {
            isExact = abs(p.srcW - p.dstW) < 0.5 && abs(p.srcH - p.dstH) < 0.5
            isMinifying = p.dstW < p.srcW || p.dstH < p.srcH
        } else {
            isExact = false
            isMinifying = false
        }
        let resolved = resolveSamplingMode(sampling, isExact: isExact, isMinifying: isMinifying)
        return FitReport(
            decodedWidth: decoded.width,
            decodedHeight: decoded.height,
            placement: placement,
            unclipped: unclipped,
            sampling: resolved,
            isMinifying: isMinifying
        )
    }

    public static func fitLabel(_ fit: NvImageFit) -> String {
        switch fit {
        case .cover: return "Cover"
        case .contain: return "Contain"
        case .fill: return "Fill"
        case .none_: return "None"
        case .scaleDown: return "ScaleDown"
        }
    }

    public static func samplingLabel(_ s: NvImageSampling) -> String {
        switch s {
        case .auto: return "Auto"
        case .nearest: return "Nearest"
        case .linear: return "Linear"
        case .high: return "High"
        }
    }
}
