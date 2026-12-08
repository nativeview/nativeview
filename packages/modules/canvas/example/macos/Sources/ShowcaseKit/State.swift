import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI

/// Interactive vector scenes selectable in the Canvas showcase.
public enum ShowcaseScene: String, CaseIterable, Identifiable, Sendable {
    case primitives
    case telemetry
    case clipStack
    case parity96

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .primitives: "Primitives"
        case .telemetry: "Telemetry"
        case .clipStack: "Clip Stack"
        case .parity96: "Parity 96x96"
        }
    }

    public var subtitle: String {
        switch self {
        case .primitives:
            "Shapes, stepped gradient bands, translucent alpha layers, rotated polyline, and spotlight clip."
        case .telemetry:
            "Phase-animated 24-sample sparkline waveform with reference rails, peak highlight bar, and dots."
        case .clipStack:
            "Nested concentric clipRect / restoreClip apertures verifying strict unwind and corner badges."
        case .parity96:
            "Exact 12-op 96x96 cross-host parity fixture paired with a phase-driven companion bar chart."
        }
    }

    public var next: Self {
        let all = Self.allCases
        let idx = all.firstIndex(of: self) ?? 0
        return all[(idx + 1) % all.count]
    }
}

/// Resolved packed RGBA colors for one palette preset.
public struct PaletteColors: Equatable, Sendable {
    public let backdrop: UInt32
    public let surface: UInt32
    public let grid: UInt32
    public let primary: UInt32
    public let secondary: UInt32
    public let accent: UInt32
    public let washBaseRgb: (UInt8, UInt8, UInt8)
    public let gradientStart: (UInt8, UInt8, UInt8)
    public let gradientEnd: (UInt8, UInt8, UInt8)

    public static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.backdrop == rhs.backdrop
            && lhs.surface == rhs.surface
            && lhs.grid == rhs.grid
            && lhs.primary == rhs.primary
            && lhs.secondary == rhs.secondary
            && lhs.accent == rhs.accent
            && lhs.washBaseRgb == rhs.washBaseRgb
            && lhs.gradientStart == rhs.gradientStart
            && lhs.gradientEnd == rhs.gradientEnd
    }

    public func wash(opacity: Float) -> UInt32 {
        let clamped = max(0.0, min(1.0, opacity.isFinite ? opacity : 0.35))
        let alpha = UInt8((clamped * 255.0).rounded())
        return Rgba.pack(washBaseRgb.0, washBaseRgb.1, washBaseRgb.2, alpha)
    }
}

/// Color palettes selectable in the showcase toolbar.
public enum ShowcasePalette: String, CaseIterable, Identifiable, Sendable {
    case ocean
    case sunset
    case forest

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .ocean: "Ocean"
        case .sunset: "Sunset"
        case .forest: "Forest"
        }
    }

    public var swatchColor: Color {
        switch self {
        case .ocean: Color(.sRGB, red: 56 / 255, green: 189 / 255, blue: 248 / 255, opacity: 1)
        case .sunset: Color(.sRGB, red: 249 / 255, green: 115 / 255, blue: 22 / 255, opacity: 1)
        case .forest: Color(.sRGB, red: 16 / 255, green: 185 / 255, blue: 129 / 255, opacity: 1)
        }
    }

    public var colors: PaletteColors {
        switch self {
        case .ocean:
            PaletteColors(
                backdrop: Rgba.pack(13, 21, 36),
                surface: Rgba.pack(22, 34, 56),
                grid: Rgba.pack(148, 163, 184, 56),
                primary: Rgba.pack(56, 189, 248),
                secondary: Rgba.pack(99, 102, 241),
                accent: Rgba.pack(250, 204, 21),
                washBaseRgb: (56, 189, 248),
                gradientStart: (14, 165, 233),
                gradientEnd: (99, 102, 241)
            )
        case .sunset:
            PaletteColors(
                backdrop: Rgba.pack(28, 15, 29),
                surface: Rgba.pack(49, 23, 46),
                grid: Rgba.pack(251, 146, 60, 56),
                primary: Rgba.pack(249, 115, 22),
                secondary: Rgba.pack(236, 72, 153),
                accent: Rgba.pack(253, 224, 71),
                washBaseRgb: (236, 72, 153),
                gradientStart: (249, 115, 22),
                gradientEnd: (219, 39, 119)
            )
        case .forest:
            PaletteColors(
                backdrop: Rgba.pack(11, 27, 23),
                surface: Rgba.pack(19, 46, 38),
                grid: Rgba.pack(110, 231, 183, 52),
                primary: Rgba.pack(16, 185, 129),
                secondary: Rgba.pack(45, 212, 191),
                accent: Rgba.pack(163, 230, 53),
                washBaseRgb: (16, 185, 129),
                gradientStart: (16, 185, 129),
                gradientEnd: (20, 184, 166)
            )
        }
    }
}

/// Supported zoom presets matching `packages/modules/canvas/example/src/state.rs`.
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

/// Summary metrics for an encoded flat-word `nv.res.draw_list` buffer.
public struct DrawListMetrics: Equatable, Sendable {
    public let opCount: UInt32
    public let wordCount: Int
    public let byteCount: Int

    public init(opCount: UInt32, wordCount: Int, byteCount: Int) {
        self.opCount = opCount
        self.wordCount = wordCount
        self.byteCount = byteCount
    }
}

/// Immutable showcase configuration driving the Canvas scene generator and live renderer.
public struct CanvasShowcaseConfig: Equatable, Sendable {
    public static let defaultStageSize = CGSize(width: 640, height: 280)

    public var scene: ShowcaseScene
    public var palette: ShowcasePalette
    public var clipEnabled: Bool
    public var zoom: ShowcaseZoom
    public var washOpacity: Float
    public var phaseStep: UInt32
    public var animating: Bool

    public init(
        scene: ShowcaseScene = .primitives,
        palette: ShowcasePalette = .ocean,
        clipEnabled: Bool = false,
        zoom: ShowcaseZoom = .normal,
        washOpacity: Float = 0.35,
        phaseStep: UInt32 = 0,
        animating: Bool = false
    ) {
        self.scene = scene
        self.palette = palette
        self.clipEnabled = clipEnabled
        self.zoom = zoom
        self.washOpacity = washOpacity
        self.phaseStep = phaseStep
        self.animating = animating
    }

    public var clampedWashOpacity: Float {
        washOpacity.isFinite ? max(0.05, min(0.95, washOpacity)) : 0.35
    }

    public mutating func stepFrame() {
        phaseStep &+= 1
    }

    public mutating func cycleZoom() {
        zoom = zoom.next
    }

    public mutating func cycleScene() {
        scene = scene.next
    }
}
