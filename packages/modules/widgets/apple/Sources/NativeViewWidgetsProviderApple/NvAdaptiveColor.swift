import Foundation
import NativeViewAdaptivePaintApple
import NativeViewHost

public typealias NvSystemColor = NvAdaptivePaintTables.Values.SystemColor
#if canImport(SwiftUI)
import SwiftUI
#endif
#if canImport(UIKit)
import UIKit
#elseif canImport(AppKit)
import AppKit
#endif

/// First-class Light/Dark adaptive SwiftUI `ShapeStyle` (`resolve(in:)`, NEVER `UIColor(dynamicProvider:)`).
public struct NvAdaptiveColor: Hashable, Sendable {
    public let light: Rgba
    public let dark: Rgba

    public init(light: Rgba, dark: Rgba) {
        self.light = light
        self.dark = dark
    }

    /// Selects the raw `Rgba` for the requested appearance mode.
    public func rgba(isDark: Bool) -> Rgba {
        isDark ? dark : light
    }
}

#if canImport(SwiftUI)
public extension NvAdaptiveColor {
    /// Converts an `Rgba` byte quartet into a concrete SwiftUI `Color` in sRGB.
    static func srgbColor(_ rgba: Rgba) -> Color {
        Color(
            .sRGB,
            red: Double(rgba.r) / 255.0,
            green: Double(rgba.g) / 255.0,
            blue: Double(rgba.b) / 255.0,
            opacity: Double(rgba.a) / 255.0
        )
    }
}

@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
extension NvAdaptiveColor: ShapeStyle {
    public func resolve(in environment: EnvironmentValues) -> Color.Resolved {
        let c = rgba(isDark: environment.colorScheme == .dark)
        return Self.resolvedSrgb(c)
    }

    /// Converts an `Rgba` byte quartet into a SwiftUI `Color.Resolved` in sRGB.
    public static func resolvedSrgb(_ rgba: Rgba) -> Color.Resolved {
        Color.Resolved(
            colorSpace: .sRGB,
            red: Float(rgba.r) / 255.0,
            green: Float(rgba.g) / 255.0,
            blue: Float(rgba.b) / 255.0,
            opacity: Float(rgba.a) / 255.0
        )
    }
}
#endif

/// Resolved widget color honoring cross-platform 3-tier precedence:
/// 1. `NvSystemColor` (`!= .none_`) -> native OS adaptive SwiftUI color
/// 2. Custom Light/Dark pair -> `NvAdaptiveColor` (`ShapeStyle.resolve(in:)`)
/// 3. Fixed sRGB `Rgba`
public enum NvWidgetColor: Hashable, Sendable {
    case system(NvSystemColor)
    case adaptive(NvAdaptiveColor)
    case fixed(Rgba)

    /// Resolves a node color with exact 3-tier precedence:
    /// `SystemColor` -> custom Light/Dark pair (`dark != nil`) -> fixed RGBA.
    ///
    /// When `allowStockLightFallback` is `true` and neither `system` nor `dark` was specified,
    /// stock Light-theme RGBA tokens are mapped onto their semantic `NvSystemColor` role
    /// (matching Rust `nativeview_widgets::match_stock_light_theme_rgba`).
    /// When `isForeground` is `true`, pure white (`0xFFFF_FFFF`) is never remapped to
    /// `.surfaceBase`, preserving light-on-accent text in Dark Mode.
    public static func resolve(
        system: NvSystemColor?,
        light: Rgba?,
        dark: Rgba?,
        allowStockLightFallback: Bool = false,
        isForeground: Bool = false
    ) -> NvWidgetColor? {
        if let system, system != .none_ {
            return .system(system)
        }
        if let dark {
            return .adaptive(NvAdaptiveColor(light: light ?? dark, dark: dark))
        }
        if let light {
            if allowStockLightFallback {
                let fallback = matchStockLightThemeRgba(light)
                if fallback != .none_, !(isForeground && fallback == .surfaceBase) {
                    return .system(fallback)
                }
            }
            return .fixed(light)
        }
        return nil
    }

    /// Constant-time lookup mirroring Rust `nativeview_widgets::match_stock_light_theme_rgba` 1-to-1.
    public static func matchStockLightThemeRgba(_ rgba: Rgba) -> NvSystemColor {
        let rrggbbaa =
            (UInt32(rgba.r) << 24)
            | (UInt32(rgba.g) << 16)
            | (UInt32(rgba.b) << 8)
            | UInt32(rgba.a)
        switch rrggbbaa {
        case 0xFFFF_FFFF: return .surfaceBase
        case 0xF8FA_FCFF, 0xF9FA_FBFF, 0xF5F7_FAFF: return .surfaceCanvas
        case 0xF1F5_F9FF, 0xF3F4_F6FF, 0xF4F4_F5FF: return .surfaceSubtle
        case 0x0F17_2AFF, 0x1118_27FF, 0x1818_1BFF, 0x0000_00FF: return .labelPrimary
        case 0x4755_69FF, 0x4B55_63FF, 0x5252_5BFF: return .labelSecondary
        case 0x6474_8BFF, 0x6B72_80FF, 0x7171_7AFF: return .labelTertiary
        case 0xE2E8_F0FF, 0xE5E7_EBFF, 0xE4E4_E7FF: return .borderSubtle
        case 0x94A3_B8FF, 0xCBD5_E1FF, 0xD1D5_DBFF, 0xD4D4_D8FF: return .borderStrong
        case 0x2563_EBFF, 0x007A_FFFF, 0x3B82_F6FF: return .accent
        case 0xDBEA_FEFF: return .accentSubtle
        case 0x16A3_4AFF, 0x22C5_5EFF: return .success
        case 0xD977_06FF, 0xF59E_0BFF: return .warning
        case 0xDC26_26FF, 0xEF44_44FF: return .danger
        case 0x0284_C7FF, 0x0EA5_E9FF: return .info
        default: return .none_
        }
    }

    #if canImport(SwiftUI)
    /// Maps all 17 `NvSystemColor` roles exhaustively to real OS adaptive SwiftUI `Color`s.
    public static func systemColor(_ role: NvSystemColor) -> Color? {
        switch role {
        case .none_:
            return nil
        case .surfaceCanvas:
            #if canImport(UIKit) && !os(watchOS)
            return Color(uiColor: .systemGroupedBackground)
            #elseif canImport(AppKit)
            return Color(nsColor: .windowBackgroundColor)
            #else
            return Color.black
            #endif
        case .surfaceBase:
            #if canImport(UIKit) && !os(watchOS)
            return Color(uiColor: .systemBackground)
            #elseif canImport(AppKit)
            return Color(nsColor: .controlBackgroundColor)
            #else
            return Color.black
            #endif
        case .surfaceElevated:
            #if canImport(UIKit) && !os(watchOS)
            return Color(uiColor: .secondarySystemGroupedBackground)
            #elseif canImport(AppKit)
            return Color(nsColor: .underPageBackgroundColor)
            #else
            return Color(white: 0.14)
            #endif
        case .surfaceSubtle:
            #if canImport(UIKit) && !os(watchOS)
            return Color(uiColor: .secondarySystemBackground)
            #elseif canImport(AppKit)
            return Color(nsColor: .quaternaryLabelColor).opacity(0.25)
            #else
            return Color(white: 0.12)
            #endif
        case .labelPrimary:
            return Color.primary
        case .labelSecondary:
            return Color.secondary
        case .labelTertiary:
            #if canImport(UIKit) && !os(watchOS)
            return Color(uiColor: .tertiaryLabel)
            #elseif canImport(AppKit)
            return Color(nsColor: .tertiaryLabelColor)
            #else
            return Color.secondary.opacity(0.7)
            #endif
        case .borderSubtle:
            #if canImport(UIKit) && !os(watchOS)
            return Color(uiColor: .separator)
            #elseif canImport(AppKit)
            return Color(nsColor: .separatorColor)
            #else
            return Color.gray.opacity(0.35)
            #endif
        case .borderStrong:
            #if canImport(UIKit) && !os(watchOS)
            return Color(uiColor: .opaqueSeparator)
            #elseif canImport(AppKit)
            return Color(nsColor: .gridColor)
            #else
            return Color.gray.opacity(0.6)
            #endif
        case .accent:
            return Color.accentColor
        case .onAccent:
            return Color.white
        case .accentSubtle:
            return Color.accentColor.opacity(0.15)
        case .success:
            return Color.green
        case .warning:
            return Color.orange
        case .danger:
            return Color.red
        case .info:
            return Color.blue
        }
    }

    /// Concrete SwiftUI `Color` for modifiers requiring `Color` (e.g. `.tint(...)`) given the active `ColorScheme`.
    public func swiftUIColor(for colorScheme: ColorScheme) -> Color {
        switch self {
        case .system(let role):
            return Self.systemColor(role) ?? .clear
        case .adaptive(let pair):
            return NvAdaptiveColor.srgbColor(pair.rgba(isDark: colorScheme == .dark))
        case .fixed(let rgba):
            return NvAdaptiveColor.srgbColor(rgba)
        }
    }
    #endif
}

#if canImport(SwiftUI)
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
extension NvWidgetColor: ShapeStyle {
    public func resolve(in environment: EnvironmentValues) -> Color.Resolved {
        switch self {
        case .system(let role):
            return (Self.systemColor(role) ?? .clear).resolve(in: environment)
        case .adaptive(let pair):
            return pair.resolve(in: environment)
        case .fixed(let rgba):
            return NvAdaptiveColor.resolvedSrgb(rgba)
        }
    }
}
#endif
