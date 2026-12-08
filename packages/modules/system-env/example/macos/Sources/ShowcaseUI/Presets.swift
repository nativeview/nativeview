import Foundation
import NativeViewSystemEnvApple

/// Theme preset for testing appearance, contrast, motion, accent, and scaling overrides.
public struct ThemePreset: Identifiable, Equatable, Sendable {
    public let id: String
    public let label: String
    public let summary: String
    public let snapshot: RawThemeSnapshot

    public init(id: String, label: String, summary: String, snapshot: RawThemeSnapshot) {
        self.id = id
        self.label = label
        self.summary = summary
        self.snapshot = snapshot
    }
}

/// Locale preset for testing BCP-47 tags, LTR/RTL direction, clock format, and timezones.
public struct LocalePreset: Identifiable, Equatable, Sendable {
    public let id: String
    public let label: String
    public let summary: String
    public let snapshot: LocaleSnapshot

    public init(id: String, label: String, summary: String, snapshot: LocaleSnapshot) {
        self.id = id
        self.label = label
        self.summary = summary
        self.snapshot = snapshot
    }
}

/// Shared catalog of simulation presets and formatting/clamping helpers.
public enum SystemEnvCatalog {
    public static let themePresets: [ThemePreset] = [
        ThemePreset(
            id: "theme-light",
            label: "Light Standard",
            summary: "Light • 1.00x font • 1.00x DPR",
            snapshot: RawThemeSnapshot(
                colorScheme: .light,
                contrast: .standard,
                reducedMotion: false,
                reducedTransparency: false,
                accentRgba: 0x007A_FFFF,
                fontScaleX1000: 1000,
                scaleFactorX100: 100
            )
        ),
        ThemePreset(
            id: "theme-dark",
            label: "Dark Retina 2x",
            summary: "Dark • 1.25x font • 2.00x DPR",
            snapshot: RawThemeSnapshot(
                colorScheme: .dark,
                contrast: .standard,
                reducedMotion: false,
                reducedTransparency: false,
                accentRgba: 0x5E5C_E6FF,
                fontScaleX1000: 1250,
                scaleFactorX100: 200
            )
        ),
        ThemePreset(
            id: "theme-high-contrast",
            label: "High Contrast + Reduced Motion",
            summary: "Dark High Contrast • Reduced Motion & Transparency",
            snapshot: RawThemeSnapshot(
                colorScheme: .dark,
                contrast: .high,
                reducedMotion: true,
                reducedTransparency: true,
                accentRgba: 0xFFB8_00FF,
                fontScaleX1000: 1500,
                scaleFactorX100: 200
            )
        ),
        ThemePreset(
            id: "theme-light-high-contrast",
            label: "Light High Contrast",
            summary: "Light High Contrast • Reduced Transparency",
            snapshot: RawThemeSnapshot(
                colorScheme: .light,
                contrast: .high,
                reducedMotion: false,
                reducedTransparency: true,
                accentRgba: 0x0050_D8FF,
                fontScaleX1000: 1150,
                scaleFactorX100: 200
            )
        ),
    ]

    public static let localePresets: [LocalePreset] = [
        LocalePreset(
            id: "locale-en-us",
            label: "en-US",
            summary: "LTR • 12h • America/New_York",
            snapshot: LocaleSnapshot(
                tag: "en-US",
                language: "en",
                region: "US",
                textDirection: .ltr,
                uses24hClock: false,
                timezone: "America/New_York"
            )
        ),
        LocalePreset(
            id: "locale-ar-eg",
            label: "ar-EG",
            summary: "RTL • 24h • Africa/Cairo",
            snapshot: LocaleSnapshot(
                tag: "ar-EG",
                language: "ar",
                region: "EG",
                textDirection: .rtl,
                uses24hClock: true,
                timezone: "Africa/Cairo"
            )
        ),
        LocalePreset(
            id: "locale-he-il",
            label: "he-IL",
            summary: "RTL • 24h • Asia/Jerusalem",
            snapshot: LocaleSnapshot(
                tag: "he-IL",
                language: "he",
                region: "IL",
                textDirection: .rtl,
                uses24hClock: true,
                timezone: "Asia/Jerusalem"
            )
        ),
        LocalePreset(
            id: "locale-ja-jp",
            label: "ja-JP",
            summary: "LTR • 24h • Asia/Tokyo",
            snapshot: LocaleSnapshot(
                tag: "ja-JP",
                language: "ja",
                region: "JP",
                textDirection: .ltr,
                uses24hClock: true,
                timezone: "Asia/Tokyo"
            )
        ),
    ]

    public static func colorSchemeLabel(_ scheme: RawColorScheme) -> String {
        switch scheme {
        case .unspecified: "Unspecified"
        case .light: "Light"
        case .dark: "Dark"
        }
    }

    public static func contrastLabel(_ contrast: RawContrastLevel) -> String {
        switch contrast {
        case .standard: "Standard"
        case .high: "High"
        }
    }

    public static func directionLabel(_ direction: TextDirection) -> String {
        switch direction {
        case .ltr: "LTR"
        case .rtl: "RTL"
        }
    }

    public static func accentHex(_ rgba: UInt32) -> String {
        String(format: "#%08X", rgba)
    }

    public static func rgbaComponents(_ rgba: UInt32) -> (r: Double, g: Double, b: Double, a: Double) {
        let r = Double((rgba >> 24) & 0xFF) / 255.0
        let g = Double((rgba >> 16) & 0xFF) / 255.0
        let b = Double((rgba >> 8) & 0xFF) / 255.0
        let a = Double(rgba & 0xFF) / 255.0
        return (r, g, b, a)
    }

    /// Clamps a logical font scale into `[500, 3500]` milli-units (`1000` when invalid).
    public static func clampFontScaleX1000(_ scale: Double) -> UInt16 {
        guard scale.isFinite && scale > 0 else { return 1000 }
        let rounded = Int((scale * 1000.0).rounded())
        return UInt16(min(max(rounded, 500), 3500))
    }

    /// Clamps a display scale factor (DPR) into `[50, 1000]` centi-units (`100` when invalid).
    public static func clampScaleFactorX100(_ factor: Double) -> UInt16 {
        guard factor.isFinite && factor > 0 else { return 100 }
        let rounded = Int((factor * 100.0).rounded())
        return UInt16(min(max(rounded, 50), 1000))
    }

    public static func fontScaleText(_ x1000: UInt16) -> String {
        String(format: "%.2fx (%u)", Double(x1000) / 1000.0, x1000)
    }

    public static func scaleFactorText(_ x100: UInt16) -> String {
        String(format: "%.2fx (%u)", Double(x100) / 100.0, x100)
    }

    public static func themeSummary(_ snapshot: RawThemeSnapshot) -> String {
        let scheme = colorSchemeLabel(snapshot.colorScheme)
        let contrast = contrastLabel(snapshot.contrast)
        let motion = snapshot.reducedMotion ? "reduced-motion" : "full-motion"
        let font = String(format: "%.2fx", Double(snapshot.fontScaleX1000) / 1000.0)
        let dpr = String(format: "%.2fx", Double(snapshot.scaleFactorX100) / 100.0)
        return "\(scheme) / \(contrast) / \(motion) / \(accentHex(snapshot.accentRgba)) / font \(font) / DPR \(dpr)"
    }

    public static func localeSummary(_ locale: LocaleSnapshot) -> String {
        let dir = directionLabel(locale.textDirection)
        let clock = locale.uses24hClock ? "24h" : "12h"
        let regionPart = locale.region.isEmpty ? "none" : locale.region
        return "\(locale.tag) (\(locale.language)/\(regionPart)) • \(dir) • \(clock) • \(locale.timezone)"
    }
}
