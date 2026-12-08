import Foundation
import NativeViewAdaptivePaintApple
import NativeViewHost

/// One swatch entry in the interactive `SystemColor` gallery.
public struct SwatchEntry: Identifiable, Equatable, Sendable {
    public let role: NvSystemColor
    public let light: Rgba
    public let dark: Rgba
    public let active: Rgba

    public var id: UInt32 { role.rawValue }

    public var deltaRgb: Int {
        AdaptivePaintResolver.rgbDistance(light, dark)
    }

    public var lightHex: String {
        AdaptivePaintResolver.hexString(for: light)
    }

    public var darkHex: String {
        AdaptivePaintResolver.hexString(for: dark)
    }

    public var activeHex: String {
        AdaptivePaintResolver.hexString(for: active)
    }
}

@MainActor
public final class ShowcaseModel: ObservableObject {
    @Published public var appearance: ShowcaseAppearance = .light
    @Published public var tierMode: ResolutionTier = .systemColor

    // Tier 1 SystemColor selections
    @Published public var bgSystemRole: NvSystemColor = .surfaceBase
    @Published public var fgSystemRole: NvSystemColor = .labelPrimary
    @Published public var borderSystemRole: NvSystemColor = .borderSubtle

    // Tier 2 SemanticTone selections
    @Published public var bgTone: NvSemanticTone = .emphasis
    @Published public var fgTone: NvSemanticTone = .default_

    // Base Light fallbacks (Tier 3) and explicit Dark pair overrides (Tier 2)
    public let lightBg = Rgba(r: 245, g: 247, b: 255, a: 255)
    public let darkBg = Rgba(r: 22, g: 26, b: 42, a: 255)
    public let lightFg = Rgba(r: 20, g: 30, b: 54, a: 255)
    public let darkFg = Rgba(r: 235, g: 241, b: 255, a: 255)
    public let lightBorder = Rgba(r: 148, g: 163, b: 184, a: 255)
    public let darkBorder = Rgba(r: 99, g: 102, b: 241, a: 255)

    public nonisolated static let activeSystemRoles: [NvSystemColor] =
        NvSystemColor.allCases.filter { $0 != .none_ }

    public init() {}

    /// Builds a 4-word `nv.adaptive_paint` row matching the selected precedence tier.
    public var encodedRow: AdaptivePaintRow {
        switch tierMode {
        case .systemColor:
            // Populate dark overrides too so resolution proves Tier 1 beats Tier 2 & Tier 3.
            return AdaptivePaintRow(
                bgSystem: bgSystemRole,
                fgSystem: fgSystemRole,
                borderSystem: borderSystemRole,
                bgTone: bgTone,
                fgTone: fgTone,
                darkBg: darkBg,
                darkFg: darkFg,
                darkBorder: darkBorder
            )
        case .explicitPair:
            return AdaptivePaintRow(
                bgSystem: .none_,
                fgSystem: .none_,
                borderSystem: .none_,
                bgTone: bgTone,
                fgTone: fgTone,
                darkBg: darkBg,
                darkFg: darkFg,
                darkBorder: darkBorder
            )
        case .fixedRgba:
            return AdaptivePaintRow(
                bgSystem: .none_,
                fgSystem: .none_,
                borderSystem: .none_,
                bgTone: .default_,
                fgTone: .default_,
                darkBg: nil,
                darkFg: nil,
                darkBorder: nil
            )
        }
    }

    public var resolvedSurface: ResolvedSurface {
        AdaptivePaintResolver.resolveRow(
            encodedRow,
            lightBg: lightBg,
            lightFg: lightFg,
            lightBorder: lightBorder,
            appearance: appearance
        )
    }

    /// Evaluates every non-none `SystemColor` role under both `.aqua` and `.darkAqua`.
    public var swatches: [SwatchEntry] {
        Self.activeSystemRoles.compactMap { role in
            guard
                let light = AdaptivePaintResolver.resolveSystemColor(role, appearance: .light),
                let dark = AdaptivePaintResolver.resolveSystemColor(role, appearance: .dark)
            else {
                return nil
            }
            return SwatchEntry(
                role: role,
                light: light,
                dark: dark,
                active: appearance == .dark ? dark : light
            )
        }
    }

    /// Selects a `SystemColor` swatch into Tier 1 on the appropriate channel.
    public func selectSwatch(_ role: NvSystemColor) {
        guard role != .none_ else { return }
        tierMode = .systemColor
        switch role {
        case .labelPrimary, .labelSecondary, .labelTertiary, .onAccent:
            fgSystemRole = role
        case .borderSubtle, .borderStrong:
            borderSystemRole = role
        default:
            bgSystemRole = role
        }
    }
}
