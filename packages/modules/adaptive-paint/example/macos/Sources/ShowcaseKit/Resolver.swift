import AppKit
import Foundation
import NativeViewAdaptivePaintApple
import NativeViewHost
import SwiftUI

public typealias NvSystemColor = NvAdaptivePaintTables.Values.SystemColor
public typealias NvSemanticTone = NvAdaptivePaintTables.Values.SemanticTone

/// Explicit macOS appearance polarity evaluated against AppKit semantic `NSColor`s.
public enum ShowcaseAppearance: String, CaseIterable, Identifiable, Sendable {
    case light
    case dark

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .light: return "Light (.aqua)"
        case .dark: return "Dark (.darkAqua)"
        }
    }

    public var colorScheme: ColorScheme {
        switch self {
        case .light: return .light
        case .dark: return .dark
        }
    }

    public var nsAppearance: NSAppearance {
        let name: NSAppearance.Name = self == .dark ? .darkAqua : .aqua
        guard let appearance = NSAppearance(named: name) else {
            preconditionFailure("AppKit appearance \(name.rawValue) unavailable")
        }
        return appearance
    }
}

/// Resolution tier selected by the cross-platform 3-tier adaptive paint precedence rule.
public enum ResolutionTier: String, CaseIterable, Identifiable, Sendable {
    case systemColor
    case explicitPair
    case fixedRgba

    public var id: String { rawValue }

    public var tierNumber: Int {
        switch self {
        case .systemColor: return 1
        case .explicitPair: return 2
        case .fixedRgba: return 3
        }
    }

    public var title: String {
        switch self {
        case .systemColor: return "Tier 1: SystemColor"
        case .explicitPair: return "Tier 2: Light/Dark Pair"
        case .fixedRgba: return "Tier 3: Fixed RGBA"
        }
    }
}

/// Concrete resolved sRGB channel color paired with the tier that produced it.
public struct ResolvedColor: Equatable, Sendable {
    public let rgba: Rgba
    public let tier: ResolutionTier
    public let systemRole: NvSystemColor

    public init(rgba: Rgba, tier: ResolutionTier, systemRole: NvSystemColor) {
        self.rgba = rgba
        self.tier = tier
        self.systemRole = systemRole
    }

    public var hexString: String {
        AdaptivePaintResolver.hexString(for: rgba)
    }

    public var swiftUIColor: Color {
        AdaptivePaintResolver.swiftUIColor(for: rgba)
    }
}

/// Resolved 3-channel surface paint (background, foreground, border) plus coarse tone hints.
public struct ResolvedSurface: Equatable, Sendable {
    public let background: ResolvedColor
    public let foreground: ResolvedColor
    public let border: ResolvedColor
    public let bgTone: NvSemanticTone
    public let fgTone: NvSemanticTone
}

/// 4-word `nv.adaptive_paint` row encoded and decoded through the generated `FieldSpec` layout.
public struct AdaptivePaintRow: Equatable, Sendable {
    public private(set) var words: [UInt32]

    public init(
        bgSystem: NvSystemColor = .none_,
        fgSystem: NvSystemColor = .none_,
        borderSystem: NvSystemColor = .none_,
        bgTone: NvSemanticTone = .default_,
        fgTone: NvSemanticTone = .default_,
        darkBg: Rgba? = nil,
        darkFg: Rgba? = nil,
        darkBorder: Rgba? = nil
    ) {
        var row = NvAdaptivePaintTables.AdaptivePaint.defaults
        Self.writeEnum(&row, NvAdaptivePaintTables.AdaptivePaint.bgSystem, raw: bgSystem.rawValue)
        Self.writeEnum(&row, NvAdaptivePaintTables.AdaptivePaint.fgSystem, raw: fgSystem.rawValue)
        Self.writeEnum(&row, NvAdaptivePaintTables.AdaptivePaint.borderSystem, raw: borderSystem.rawValue)
        Self.writeEnum(&row, NvAdaptivePaintTables.AdaptivePaint.bgTone, raw: bgTone.rawValue)
        Self.writeEnum(&row, NvAdaptivePaintTables.AdaptivePaint.fgTone, raw: fgTone.rawValue)
        Self.writeOptionalColor(&row, NvAdaptivePaintTables.AdaptivePaint.darkBg, color: darkBg)
        Self.writeOptionalColor(&row, NvAdaptivePaintTables.AdaptivePaint.darkFg, color: darkFg)
        Self.writeOptionalColor(&row, NvAdaptivePaintTables.AdaptivePaint.darkBorder, color: darkBorder)
        self.words = row
    }

    public var bgSystem: NvSystemColor {
        Self.readEnum(words, NvAdaptivePaintTables.AdaptivePaint.bgSystem) ?? .none_
    }

    public var fgSystem: NvSystemColor {
        Self.readEnum(words, NvAdaptivePaintTables.AdaptivePaint.fgSystem) ?? .none_
    }

    public var borderSystem: NvSystemColor {
        Self.readEnum(words, NvAdaptivePaintTables.AdaptivePaint.borderSystem) ?? .none_
    }

    public var bgTone: NvSemanticTone {
        Self.readEnum(words, NvAdaptivePaintTables.AdaptivePaint.bgTone) ?? .default_
    }

    public var fgTone: NvSemanticTone {
        Self.readEnum(words, NvAdaptivePaintTables.AdaptivePaint.fgTone) ?? .default_
    }

    public var darkBg: Rgba? {
        Self.readOptionalColor(words, NvAdaptivePaintTables.AdaptivePaint.darkBg)
    }

    public var darkFg: Rgba? {
        Self.readOptionalColor(words, NvAdaptivePaintTables.AdaptivePaint.darkFg)
    }

    public var darkBorder: Rgba? {
        Self.readOptionalColor(words, NvAdaptivePaintTables.AdaptivePaint.darkBorder)
    }

    public var hexWords: String {
        words.map { String(format: "0x%08X", $0) }.joined(separator: " ")
    }

    private static func writeEnum(_ row: inout [UInt32], _ spec: FieldSpec, raw: UInt32) {
        let mask: UInt32 = spec.bits >= 32 ? UInt32.max : ((UInt32(1) << UInt32(spec.bits)) - 1)
        let shiftedMask = mask << UInt32(spec.shift)
        let idx = Int(spec.word)
        row[idx] = (row[idx] & ~shiftedMask) | ((raw & mask) << UInt32(spec.shift))
    }

    private static func writeOptionalColor(_ row: inout [UInt32], _ spec: FieldSpec, color: Rgba?) {
        let flagIdx = Int(spec.word)
        let valIdx = Int(spec.valWord)
        let bit = UInt32(1) << UInt32(spec.shift)
        if let color {
            row[flagIdx] |= bit
            row[valIdx] = color.packed
        } else {
            row[flagIdx] &= ~bit
            row[valIdx] = 0
        }
    }

    private static func readEnum<E: RawRepresentable>(_ row: [UInt32], _ spec: FieldSpec) -> E? where E.RawValue == UInt32 {
        guard let raw = spec.decodeBits(word: row[Int(spec.word)]) else { return nil }
        return E(rawValue: raw)
    }

    private static func readOptionalColor(_ row: [UInt32], _ spec: FieldSpec) -> Rgba? {
        let w = row[Int(spec.word)]
        let vw = row[Int(spec.valWord)]
        guard let packed = spec.decodeBits(word: w, valWord: vw) else { return nil }
        return Rgba(packed: packed)
    }
}

/// Resolves `NvAdaptivePaintTables.Values.SystemColor` roles via native AppKit `NSColor`s
/// under explicit Light/Dark `NSAppearance`s and enforces the 3-tier precedence contract.
public enum AdaptivePaintResolver {
    /// Maps every `SystemColor` role exhaustively to a native AppKit semantic `NSColor`.
    public static func nsColor(for role: NvSystemColor) -> NSColor? {
        switch role {
        case .none_:
            return nil
        case .surfaceCanvas:
            return .windowBackgroundColor
        case .surfaceBase:
            return .controlBackgroundColor
        case .surfaceElevated:
            return .underPageBackgroundColor
        case .surfaceSubtle:
            return .unemphasizedSelectedContentBackgroundColor
        case .labelPrimary:
            return .labelColor
        case .labelSecondary:
            return .secondaryLabelColor
        case .labelTertiary:
            return .tertiaryLabelColor
        case .borderSubtle:
            return .separatorColor
        case .borderStrong:
            return .gridColor
        case .accent:
            return .controlAccentColor
        case .onAccent:
            return .alternateSelectedControlTextColor
        case .accentSubtle:
            return NSColor.controlAccentColor.withAlphaComponent(0.18)
        case .success:
            return .systemGreen
        case .warning:
            return .systemOrange
        case .danger:
            return .systemRed
        case .info:
            return .systemBlue
        }
    }

    /// Evaluates a dynamic AppKit `NSColor` into sRGB `Rgba` under an explicit `NSAppearance`.
    public static func resolveNSColor(_ color: NSColor, appearance: ShowcaseAppearance) -> Rgba {
        var resolved = Rgba(r: 0, g: 0, b: 0, a: 0)
        appearance.nsAppearance.performAsCurrentDrawingAppearance {
            if let srgb = color.usingColorSpace(.sRGB) {
                var r: CGFloat = 0
                var g: CGFloat = 0
                var b: CGFloat = 0
                var a: CGFloat = 0
                srgb.getRed(&r, green: &g, blue: &b, alpha: &a)
                resolved = Rgba(
                    r: clampByte(r),
                    g: clampByte(g),
                    b: clampByte(b),
                    a: clampByte(a)
                )
            } else if let converted = resolveCGColor(color.cgColor) {
                resolved = converted
            }
        }
        return resolved
    }

    internal static func resolveCGColor(_ cgColor: CGColor) -> Rgba? {
        guard
            let srgbSpace = CGColorSpace(name: CGColorSpace.sRGB),
            let converted = cgColor.converted(
                to: srgbSpace,
                intent: .defaultIntent,
                options: nil
            ),
            let components = converted.components,
            components.count >= 3
        else {
            return nil
        }
        let alpha = components.count >= 4 ? components[3] : converted.alpha
        return Rgba(
            r: clampByte(components[0]),
            g: clampByte(components[1]),
            b: clampByte(components[2]),
            a: clampByte(alpha)
        )
    }

    /// Resolves a `SystemColor` role to concrete sRGB `Rgba` under the given appearance (`nil` for `.none_`).
    public static func resolveSystemColor(_ role: NvSystemColor, appearance: ShowcaseAppearance) -> Rgba? {
        guard let color = nsColor(for: role) else { return nil }
        return resolveNSColor(color, appearance: appearance)
    }

    /// 3-tier precedence:
    /// 1. `systemRole != .none_` -> native AppKit `NSColor` evaluated under `appearance`
    /// 2. `darkOverride != nil` -> explicit Light/Dark pair (`darkOverride` in Dark, `lightFallback` in Light)
    /// 3. Fixed `lightFallback` RGBA (byte-identical across Light and Dark)
    public static func resolveChannel(
        systemRole: NvSystemColor,
        darkOverride: Rgba?,
        lightFallback: Rgba,
        appearance: ShowcaseAppearance
    ) -> ResolvedColor {
        if let systemRgba = resolveSystemColor(systemRole, appearance: appearance) {
            return ResolvedColor(rgba: systemRgba, tier: .systemColor, systemRole: systemRole)
        }
        if let darkOverride {
            let chosen = appearance == .dark ? darkOverride : lightFallback
            return ResolvedColor(rgba: chosen, tier: .explicitPair, systemRole: .none_)
        }
        return ResolvedColor(rgba: lightFallback, tier: .fixedRgba, systemRole: .none_)
    }

    /// Resolves all three channels of an `AdaptivePaintRow` together with Light fallback base colors.
    public static func resolveRow(
        _ row: AdaptivePaintRow,
        lightBg: Rgba,
        lightFg: Rgba,
        lightBorder: Rgba,
        appearance: ShowcaseAppearance
    ) -> ResolvedSurface {
        ResolvedSurface(
            background: resolveChannel(
                systemRole: row.bgSystem,
                darkOverride: row.darkBg,
                lightFallback: lightBg,
                appearance: appearance
            ),
            foreground: resolveChannel(
                systemRole: row.fgSystem,
                darkOverride: row.darkFg,
                lightFallback: lightFg,
                appearance: appearance
            ),
            border: resolveChannel(
                systemRole: row.borderSystem,
                darkOverride: row.darkBorder,
                lightFallback: lightBorder,
                appearance: appearance
            ),
            bgTone: row.bgTone,
            fgTone: row.fgTone
        )
    }

    public static func hexString(for rgba: Rgba) -> String {
        if rgba.a == 255 {
            return String(format: "#%02X%02X%02X", rgba.r, rgba.g, rgba.b)
        }
        return String(format: "#%02X%02X%02X%02X", rgba.r, rgba.g, rgba.b, rgba.a)
    }

    public static func swiftUIColor(for rgba: Rgba) -> Color {
        Color(
            .sRGB,
            red: Double(rgba.r) / 255.0,
            green: Double(rgba.g) / 255.0,
            blue: Double(rgba.b) / 255.0,
            opacity: Double(rgba.a) / 255.0
        )
    }

    public static func rgbDistance(_ lhs: Rgba, _ rhs: Rgba) -> Int {
        abs(Int(lhs.r) - Int(rhs.r))
            + abs(Int(lhs.g) - Int(rhs.g))
            + abs(Int(lhs.b) - Int(rhs.b))
    }

    public static func roleLabel(_ role: NvSystemColor) -> String {
        switch role {
        case .none_: return "None"
        case .surfaceCanvas: return "SurfaceCanvas"
        case .surfaceBase: return "SurfaceBase"
        case .surfaceElevated: return "SurfaceElevated"
        case .surfaceSubtle: return "SurfaceSubtle"
        case .labelPrimary: return "LabelPrimary"
        case .labelSecondary: return "LabelSecondary"
        case .labelTertiary: return "LabelTertiary"
        case .borderSubtle: return "BorderSubtle"
        case .borderStrong: return "BorderStrong"
        case .accent: return "Accent"
        case .onAccent: return "OnAccent"
        case .accentSubtle: return "AccentSubtle"
        case .success: return "Success"
        case .warning: return "Warning"
        case .danger: return "Danger"
        case .info: return "Info"
        }
    }

    public static func toneLabel(_ tone: NvSemanticTone) -> String {
        switch tone {
        case .default_: return "Default"
        case .emphasis: return "Emphasis"
        case .accent: return "Accent"
        case .good: return "Good"
        case .warning: return "Warning"
        case .attention: return "Attention"
        }
    }

    private static func clampByte(_ value: CGFloat) -> UInt8 {
        let clamped = max(0.0, min(1.0, value))
        return UInt8((clamped * 255.0).rounded())
    }
}
