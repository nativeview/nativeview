import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI

/// Distinct inherited text color applied on the root node so `ShowcaseTint.inherited`
/// (`Svg.tint = nil`) visibly resolves `currentColor` paints from `Typography.color`.
public let inheritedTextColorRgba: UInt32 = Rgba.pack(250, 204, 21)

/// Interactive vector SVG scenes selectable in the showcase toolbar.
public enum ShowcaseScene: String, CaseIterable, Identifiable, Sendable {
    case iconsTint
    case bezierFillRules
    case transformsClip
    case rtlMirroring

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .iconsTint: "Icons & Tint"
        case .bezierFillRules: "Bezier & FillRules"
        case .transformsClip: "Transforms & Clip"
        case .rtlMirroring: "RTL Mirroring"
        }
    }

    public var subtitle: String {
        switch self {
        case .iconsTint:
            "Layered icons combining currentColor fills/strokes (full & translucent) with fixed accents."
        case .bezierFillRules:
            "EvenOdd hollow ring vs NonZero filled ring, CubicTo & QuadTo ribbons, and all stroke caps/joins."
        case .transformsClip:
            "2D-rotated geometric compass diamonds, diagonal lattice, and an EvenOdd circular aperture mask."
        case .rtlMirroring:
            "Left-weighted directional chevron verifying live mirror_directional horizontal flipping under RTL."
        }
    }

    public var defaultMirrorDirectional: Bool {
        self == .rtlMirroring
    }

    public var next: Self {
        let all = Self.allCases
        let idx = all.firstIndex(of: self) ?? 0
        return all[(idx + 1) % all.count]
    }
}

/// Tint presets selectable in the showcase toolbar (`inherited` sets `Svg.tint = nil`).
public enum ShowcaseTint: String, CaseIterable, Identifiable, Sendable {
    case ocean
    case sunset
    case forest
    case inherited

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .ocean: "Ocean"
        case .sunset: "Sunset"
        case .forest: "Forest"
        case .inherited: "Inherited"
        }
    }

    public var rgba: UInt32? {
        switch self {
        case .ocean: Rgba.pack(56, 189, 248)
        case .sunset: Rgba.pack(249, 115, 22)
        case .forest: Rgba.pack(16, 185, 129)
        case .inherited: nil
        }
    }

    public var swatchColor: Color {
        switch self {
        case .ocean: Color(.sRGB, red: 56 / 255, green: 189 / 255, blue: 248 / 255, opacity: 1)
        case .sunset: Color(.sRGB, red: 249 / 255, green: 115 / 255, blue: 22 / 255, opacity: 1)
        case .forest: Color(.sRGB, red: 16 / 255, green: 185 / 255, blue: 129 / 255, opacity: 1)
        case .inherited: Color(.sRGB, red: 250 / 255, green: 204 / 255, blue: 21 / 255, opacity: 1)
        }
    }
}

/// Supported zoom presets adjusting the `viewBox` framing.
public enum ShowcaseZoom: Int, CaseIterable, Identifiable, Sendable {
    case compact = 75
    case normal = 100
    case enlarged = 125

    public var id: Int { rawValue }
    public var label: String { "\(rawValue)%" }
    public var scale: Float { Float(rawValue) / 100.0 }

    public var next: Self {
        switch self {
        case .compact: .normal
        case .normal: .enlarged
        case .enlarged: .compact
        }
    }
}

/// Stage framing presets demonstrating `viewBox` `xMidYMid meet` scaling across container aspect ratios.
public enum ShowcaseFitMode: String, CaseIterable, Identifiable, Sendable {
    case wide
    case square
    case compact

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .wide: "Wide (16:7)"
        case .square: "Square (1:1)"
        case .compact: "Letterbox (3:1)"
        }
    }

    public func svgRect(in stageSize: CGSize) -> CGRect {
        let pad: CGFloat = min(12, min(stageSize.width, stageSize.height) * 0.25)
        let availW = max(1, stageSize.width - pad * 2)
        let availH = max(1, stageSize.height - pad * 2)
        switch self {
        case .wide:
            return CGRect(x: pad, y: pad, width: availW, height: availH)
        case .square:
            let side = min(availW, availH)
            return CGRect(
                x: (stageSize.width - side) * 0.5,
                y: (stageSize.height - side) * 0.5,
                width: side,
                height: side
            )
        case .compact:
            let targetH = min(availH, availW / 3.0)
            return CGRect(
                x: pad,
                y: (stageSize.height - targetH) * 0.5,
                width: availW,
                height: targetH
            )
        }
    }
}

/// Telemetry summary extracted from an encoded flat-word `nv.res.svg_picture`.
public struct PictureMetrics: Equatable, Sendable {
    public let shapeCount: Int
    public let opCount: UInt32
    public let byteCount: Int
    public let hasCurrentColor: Bool

    public init(shapeCount: Int, opCount: UInt32, byteCount: Int, hasCurrentColor: Bool) {
        self.shapeCount = shapeCount
        self.opCount = opCount
        self.byteCount = byteCount
        self.hasCurrentColor = hasCurrentColor
    }
}

/// Immutable SVG showcase configuration.
public struct SvgShowcaseConfig: Equatable, Sendable {
    public static let defaultStageSize = CGSize(width: 640, height: 280)

    public var scene: ShowcaseScene
    public var tint: ShowcaseTint
    public var isRtl: Bool
    public var mirrorDirectional: Bool
    public var zoom: ShowcaseZoom
    public var fitMode: ShowcaseFitMode

    public init(
        scene: ShowcaseScene = .iconsTint,
        tint: ShowcaseTint = .ocean,
        isRtl: Bool = false,
        mirrorDirectional: Bool = false,
        zoom: ShowcaseZoom = .normal,
        fitMode: ShowcaseFitMode = .wide
    ) {
        self.scene = scene
        self.tint = tint
        self.isRtl = isRtl
        self.mirrorDirectional = mirrorDirectional
        self.zoom = zoom
        self.fitMode = fitMode
    }

    public mutating func selectScene(_ next: ShowcaseScene) {
        scene = next
        mirrorDirectional = next.defaultMirrorDirectional
    }
}
