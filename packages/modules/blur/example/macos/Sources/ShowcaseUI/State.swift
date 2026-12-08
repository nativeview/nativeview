import CoreGraphics
import Foundation
import NativeViewBlurApple
import NativeViewBlurSwiftUI
import NativeViewHost
import SwiftUI

/// Ordered list of all six `NvBlurMaterial` variants matching `packages/modules/blur/src/lib.rs`.
public enum ShowcaseMaterials {
    public static let all: [NvBlurMaterial] = [
        .ultraThin,
        .thin,
        .regular,
        .thick,
        .chrome,
        .systemMaterial,
    ]

    public static func label(for material: NvBlurMaterial) -> String {
        switch material {
        case .ultraThin: "Ultra Thin"
        case .thin: "Thin"
        case .regular: "Regular"
        case .thick: "Thick"
        case .chrome: "Chrome"
        case .systemMaterial: "System"
        }
    }

    /// Approximate base blur radius in logical px matching `BlurMaterial::css_blur_px()`.
    public static func baseBlurPx(for material: NvBlurMaterial) -> Float {
        switch material {
        case .ultraThin: 6.0
        case .thin: 10.0
        case .regular: 16.0
        case .thick: 24.0
        case .chrome: 20.0
        case .systemMaterial: 18.0
        }
    }

    public static func next(after material: NvBlurMaterial) -> NvBlurMaterial {
        switch material {
        case .ultraThin: .thin
        case .thin: .regular
        case .regular: .thick
        case .thick: .chrome
        case .chrome: .systemMaterial
        case .systemMaterial: .ultraThin
        }
    }
}

/// Tint overlay presets matching `packages/modules/blur/example/src/state.rs`.
public enum ShowcaseTint: String, CaseIterable, Identifiable, Sendable {
    case clear
    case frostedLight
    case deepIndigo
    case warmAmber

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .clear: "None"
        case .frostedLight: "Frosted Light"
        case .deepIndigo: "Deep Indigo"
        case .warmAmber: "Warm Amber"
        }
    }

    public var rgba: Rgba? {
        switch self {
        case .clear: nil
        case .frostedLight: Rgba(packed: Rgba.pack(241, 245, 249, 46))
        case .deepIndigo: Rgba(packed: Rgba.pack(49, 46, 129, 112))
        case .warmAmber: Rgba(packed: Rgba.pack(217, 119, 6, 84))
        }
    }

    public var swatchColor: Color {
        switch self {
        case .clear: Color.clear
        case .frostedLight: Color(.sRGB, red: 241 / 255, green: 245 / 255, blue: 249 / 255, opacity: 0.65)
        case .deepIndigo: Color(.sRGB, red: 49 / 255, green: 46 / 255, blue: 129 / 255, opacity: 0.85)
        case .warmAmber: Color(.sRGB, red: 217 / 255, green: 119 / 255, blue: 6 / 255, opacity: 0.85)
        }
    }

    /// True translucent overlay color matching `rgba` for preview tiles and stage parity.
    public var overlayColor: Color? {
        guard let rgba else { return nil }
        let p = rgba.packed
        return Color(
            .sRGB,
            red: Double(p & 0xFF) / 255.0,
            green: Double((p >> 8) & 0xFF) / 255.0,
            blue: Double((p >> 16) & 0xFF) / 255.0,
            opacity: Double((p >> 24) & 0xFF) / 255.0
        )
    }
}

/// Corner curve option matching `Visual.cornerCurve` (`NvCornerCurve`).
public enum ShowcaseCornerCurve: String, CaseIterable, Identifiable, Sendable {
    case circular
    case continuous

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .circular: "Circular"
        case .continuous: "Continuous"
        }
    }

    public var wireValue: NvCornerCurve {
        switch self {
        case .circular: .circular
        case .continuous: .continuous
        }
    }

    public var swiftUIStyle: RoundedCornerStyle {
        switch self {
        case .circular: .circular
        case .continuous: .continuous
        }
    }
}

/// Vivid geometric backdrop shape placed behind the blur card.
public struct BackdropShapeSpec: Equatable, Sendable {
    public let frame: CGRect
    public let radius: CGFloat
    public let color: UInt32

    public init(frame: CGRect, radius: CGFloat, color: UInt32) {
        self.frame = frame
        self.radius = radius
        self.color = color
    }
}

/// Multi-color layered backdrop shapes matching `packages/modules/blur/example/src/state.rs`.
public enum ShowcaseBackdrop {
    public static let stageSize = CGSize(width: 680, height: 240)
    public static let cardFrame = CGRect(x: 150, y: 36, width: 380, height: 168)
    public static let stageBackgroundRgba: UInt32 = Rgba.pack(15, 23, 42, 255)

    public static let shapes: [BackdropShapeSpec] = [
        BackdropShapeSpec(frame: CGRect(x: 24, y: 20, width: 170, height: 170), radius: 85, color: Rgba.pack(6, 182, 212)),
        BackdropShapeSpec(frame: CGRect(x: 178, y: 66, width: 200, height: 132), radius: 28, color: Rgba.pack(236, 72, 153)),
        BackdropShapeSpec(frame: CGRect(x: 350, y: 16, width: 180, height: 180), radius: 90, color: Rgba.pack(245, 158, 11)),
        BackdropShapeSpec(frame: CGRect(x: 484, y: 84, width: 172, height: 124), radius: 32, color: Rgba.pack(99, 102, 241)),
        BackdropShapeSpec(frame: CGRect(x: 108, y: 162, width: 464, height: 38), radius: 19, color: Rgba.pack(16, 185, 129)),
    ]
}

/// Interactive configuration driving the Apple SwiftUI blur showcase.
public struct BlurShowcaseConfig: Equatable, Sendable {
    public var material: NvBlurMaterial
    public var intensity: Float
    public var tint: ShowcaseTint
    public var cornerCurve: ShowcaseCornerCurve
    public var cornerRadius: CGFloat

    public init(
        material: NvBlurMaterial = .regular,
        intensity: Float = 1.0,
        tint: ShowcaseTint = .frostedLight,
        cornerCurve: ShowcaseCornerCurve = .continuous,
        cornerRadius: CGFloat = 24.0
    ) {
        self.material = material
        self.intensity = intensity
        self.tint = tint
        self.cornerCurve = cornerCurve
        self.cornerRadius = cornerRadius
    }

    /// Sanitized blur properties matching `NvBlurSurfaceProps` and Rust `sanitize_blur_intensity`.
    public var sanitizedProps: NvBlurSurfaceProps {
        NvBlurSurfaceProps(material: material, intensity: intensity, tint: tint.rgba)
    }

    /// Effective blur radius in logical px matching `BlurMaterial::blur_radius_px()`.
    public var effectiveBlurPx: Float {
        max(0.0, ShowcaseMaterials.baseBlurPx(for: material) * sanitizedProps.intensity)
    }

    /// Clamped corner radius for the active stage card frame.
    public func clampedCornerRadius(in size: CGSize = ShowcaseBackdrop.cardFrame.size) -> CGFloat {
        NvBlurMaterial.clampCornerRadius(cornerRadius, in: size)
    }

    /// Builds a direct `NvBlurSurfaceDescriptor` for inspection and testing.
    public func descriptor(
        nodeId: NodeId = NodeId(index: 7, generation: 0),
        frame: CGRect = ShowcaseBackdrop.cardFrame,
        visibleClip: CGRect? = nil,
        baseOpacity: Double = 1.0,
        hasForegroundContent: Bool = true
    ) -> NvBlurSurfaceDescriptor {
        NvBlurSurfaceDescriptor(
            id: nodeId,
            frame: frame,
            visibleClip: visibleClip,
            cornerRadius: cornerRadius,
            props: sanitizedProps,
            baseOpacity: baseOpacity,
            hasForegroundContent: hasForegroundContent,
            continuousCorners: cornerCurve == .continuous
        )
    }
}
