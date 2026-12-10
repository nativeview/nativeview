import Foundation
import NativeViewBlurApple
import NativeViewHost
#if canImport(CoreGraphics)
import CoreGraphics
#endif
#if canImport(SwiftUI)
import SwiftUI
#endif

// MARK: - Rich Visual & Motion Table Decoding

extension NvWidgetSceneLowerer {
    /// Decodes `Visual::backgroundFill`, `Visual::boxShadows`, `nv.transform`, `nv.blur_surface`,
    /// and the WidgetKit transition/animation fields of `nv.widget.style` using shared
    /// `NativeViewHost` and `NativeViewBlurApple` decoders (zero duplicated codecs).
    internal func decodeRichVisualsAndMotion<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        tables: ResolvedTables,
        resources: NvWidgetResourceLookup,
        into style: inout NvWidgetNodeStyle
    ) {
        if let visual = tables.visual, let row = reader.tableRow(visual, forNode: node) {
            if let fillRes = visual.u32(row, NvTables.Visual.backgroundFill), fillRes != 0 {
                style.backgroundFill = resources.withPayload(
                    resourceId: fillRes,
                    expectedKind: NvBackgroundFillView.resourceKind
                ) { _, raw in
                    NvBackgroundFillView.decode(Array(raw))
                }
            }
            if let shadowRes = visual.u32(row, NvTables.Visual.boxShadows), shadowRes != 0 {
                style.boxShadows = resources.withPayload(
                    resourceId: shadowRes,
                    expectedKind: NvBoxShadowsView.resourceKind
                ) { _, raw in
                    NvBoxShadowsView.decode(Array(raw))
                } ?? []
            }
        }

        if let transformTable = tables.transform,
           let row = reader.tableRow(transformTable, forNode: node)
        {
            let t = NvTransform2D(transformTable, row: row)
            if !t.isIdentity {
                style.transform = t
            }
        }

        if let blurTable = tables.blurSurface,
           let row = reader.tableRow(blurTable, forNode: node)
        {
            style.blurSurface = NvBlurSurfaceProps.decode(table: blurTable, row: row)
        }

        if let ws = tables.widgetStyle, let row = reader.tableRow(ws, forNode: node) {
            let flags = ws.u32(row, NvWidgetsTables.WidgetStyle.styleFlags) ?? 0
            style.monospacedDigit = (flags & NvWidgetStyleFlags.monospacedDigit) != 0
            if let rawCT = ws.enumValue(row, NvWidgetsTables.WidgetStyle.contentTransition),
               let ct = NvWidgetsTables.Values.WidgetContentTransition(rawValue: rawCT)
            {
                style.contentTransition = ct
            }
            if let rawPT = ws.enumValue(row, NvWidgetsTables.WidgetStyle.presenceTransition),
               let pt = NvWidgetsTables.Values.WidgetPresenceTransition(rawValue: rawPT)
            {
                style.presenceTransition = pt
            }
            let rawDur = ws.u32(row, NvWidgetsTables.WidgetStyle.animDurationMs) ?? 0
            style.animDurationMs = UInt16(min(rawDur, UInt32(NvWidgetStyleFlags.maxAnimDurationMs)))
            if let rawCurve = ws.enumValue(row, NvWidgetsTables.WidgetStyle.animCurve),
               let curve = NvWidgetsTables.Values.WidgetAnimCurve(rawValue: rawCurve)
            {
                style.animCurve = curve
            }
        }
    }
}

/// Pure helper clamping WidgetKit animation durations to Apple's 2.0-second cap.
public func nvWidgetEffectiveAnimationDurationSec(durationMs: UInt16) -> Double {
    let clamped = min(durationMs, NvWidgetStyleFlags.maxAnimDurationMs)
    return clamped == 0 ? 0.35 : Double(clamped) / 1000.0
}

#if canImport(SwiftUI)
/// Converts a packed sRGB `Rgba` to a SwiftUI `Color`.
internal func nvWidgetRgbaColor(_ rgba: Rgba) -> Color {
    Color(
        .sRGB,
        red: Double(rgba.r) / 255.0,
        green: Double(rgba.g) / 255.0,
        blue: Double(rgba.b) / 255.0,
        opacity: Double(rgba.a) / 255.0
    )
}

/// Converts a wide-gamut `NvWideColor` to a SwiftUI `Color` (matching `NvSceneRenderer.wideColor`).
internal func nvWidgetWideColor(_ c: NvWideColor) -> Color? {
    guard c.isVisible else { return nil }
    switch c.space {
    case .srgb:
        return Color(.sRGB, red: Double(c.r), green: Double(c.g), blue: Double(c.b), opacity: Double(c.a))
    case .displayP3:
        return Color(.displayP3, red: Double(c.r), green: Double(c.g), blue: Double(c.b), opacity: Double(c.a))
    case .linearSrgb:
        return Color(.sRGBLinear, red: Double(c.r), green: Double(c.g), blue: Double(c.b), opacity: Double(c.a))
    case .rec2020, .linearDisplayP3:
        #if canImport(CoreGraphics)
        let spaceName: CFString = c.space == .rec2020 ? CGColorSpace.itur_2020 : CGColorSpace.extendedLinearDisplayP3
        if let cs = CGColorSpace(name: spaceName),
           let cg = CGColor(colorSpace: cs, components: [CGFloat(c.r), CGFloat(c.g), CGFloat(c.b), CGFloat(c.a)])
        {
            return Color(cgColor: cg)
        }
        #endif
        return Color(.displayP3, red: Double(c.r), green: Double(c.g), blue: Double(c.b), opacity: Double(c.a))
    }
}

/// Resolves CSS gradient `angleDeg` (0 deg = bottom->top, 90 deg = left->right, matching
/// `NvShapePaint.resolveBackgroundShading`) into SwiftUI `UnitPoint` start/end coordinates.
public func nvWidgetLinearGradientUnitPoints(angleDeg: Float) -> (start: UnitPoint, end: UnitPoint) {
    let rad = Double(angleDeg) * .pi / 180.0
    let dx = CGFloat(sin(rad))
    let dy = CGFloat(-cos(rad))
    let start = UnitPoint(x: 0.5 - dx * 0.5, y: 0.5 - dy * 0.5)
    let end = UnitPoint(x: 0.5 + dx * 0.5, y: 0.5 + dy * 0.5)
    return (start, end)
}

/// Maps `NvBlurMaterial` to its canonical SwiftUI `Material` tier.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal func nvWidgetBlurMaterial(_ material: NvBlurMaterial) -> Material {
    switch material {
    case .ultraThin: return .ultraThinMaterial
    case .thin: return .thinMaterial
    case .regular: return .regularMaterial
    case .thick: return .thickMaterial
    case .chrome: return .bar
    case .systemMaterial: return .regularMaterial
    }
}

/// Resolves a WidgetKit-capped (`<= 2.0s`) SwiftUI `Animation` for `WidgetStyle` timing fields.
/// Returns `nil` when both `durationMs == 0` and `curve == .default` so the node inherits the
/// enclosing root animation.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
public func nvWidgetResolveAnimation(
    durationMs: UInt16,
    curve: NvWidgetsTables.Values.WidgetAnimCurve
) -> Animation? {
    if durationMs == 0 && curve == .default_ {
        return nil
    }
    let duration = nvWidgetEffectiveAnimationDurationSec(durationMs: durationMs)
    switch curve {
    case .default_:
        return .smooth(duration: duration)
    case .linear:
        return .linear(duration: duration)
    case .easeIn:
        return .easeIn(duration: duration)
    case .easeOut:
        return .easeOut(duration: duration)
    case .easeInOut:
        return .easeInOut(duration: duration)
    case .springSnappy:
        return .snappy(duration: duration)
    case .springGentle:
        return .smooth(duration: duration)
    case .springBouncy:
        return .bouncy(duration: duration)
    }
}

/// Extracts a representative tint color from an `NvBackgroundFillView` for `.activityBackgroundTint`.
internal func nvWidgetPrimaryColor(for fill: NvBackgroundFillView) -> Color? {
    switch fill {
    case let .solid(rgba):
        return rgba.a > 0 ? nvWidgetRgbaColor(rgba) : nil
    case let .wideSolid(wc):
        return nvWidgetWideColor(wc)
    case let .linear(_, stops), let .radial(_, _, _, stops):
        guard let first = stops.first, first.color.a > 0 else { return nil }
        return nvWidgetRgbaColor(first.color)
    }
}

/// Unified surface background layer supporting `nv.blur_surface` (`Material` + optional tint),
/// `Visual::backgroundFill` (`LinearGradient`, `RadialGradient`, `WideSolid`, `Solid`), and
/// adaptive solid `NvWidgetColor` fallback. Shared by both root container and child surfaces.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal struct NvWidgetBackgroundFillView: View {
    let background: NvWidgetColor?
    let backgroundFill: NvBackgroundFillView?
    let blurSurface: NvBlurSurfaceProps?

    @ViewBuilder
    var body: some View {
        ZStack {
            if let blur = blurSurface {
                Rectangle().fill(nvWidgetBlurMaterial(blur.material))
                if let tint = blur.tint, tint.a > 0, blur.intensity > 0 {
                    nvWidgetRgbaColor(tint).opacity(Double(blur.intensity))
                }
            }
            fillLayer
        }
    }

    @ViewBuilder
    private var fillLayer: some View {
        if let fill = backgroundFill {
            switch fill {
            case let .solid(rgba):
                if rgba.a > 0 {
                    nvWidgetRgbaColor(rgba)
                }
            case let .wideSolid(wc):
                if let color = nvWidgetWideColor(wc) {
                    color
                }
            case let .linear(angleDeg, stops):
                if !stops.isEmpty {
                    let gradStops = stops.map { stop in
                        Gradient.Stop(
                            color: nvWidgetRgbaColor(stop.color),
                            location: CGFloat(min(max(stop.offset, 0), 1))
                        )
                    }
                    let pts = nvWidgetLinearGradientUnitPoints(angleDeg: angleDeg)
                    LinearGradient(stops: gradStops, startPoint: pts.start, endPoint: pts.end)
                } else if let fallback = background {
                    Rectangle().fill(fallback)
                }
            case let .radial(centerX, centerY, radius, stops):
                if !stops.isEmpty {
                    let gradStops = stops.map { stop in
                        Gradient.Stop(
                            color: nvWidgetRgbaColor(stop.color),
                            location: CGFloat(min(max(stop.offset, 0), 1))
                        )
                    }
                    let center = UnitPoint(x: CGFloat(centerX), y: CGFloat(centerY))
                    GeometryReader { proxy in
                        let endRadius = max(0, CGFloat(radius) * max(proxy.size.width, proxy.size.height) * 0.5)
                        RadialGradient(
                            stops: gradStops,
                            center: center,
                            startRadius: 0,
                            endRadius: endRadius
                        )
                    }
                } else if let fallback = background {
                    Rectangle().fill(fallback)
                }
            }
        } else if let fallback = background {
            Rectangle().fill(fallback)
        }
    }
}

/// Applies outer `NvBoxShadow` entries decoded from `Visual::boxShadows` via SwiftUI `.shadow(...)`.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal struct NvWidgetBoxShadowsModifier: ViewModifier {
    let shadows: [NvBoxShadow]

    @ViewBuilder
    func body(content: Content) -> some View {
        let outer = shadows.filter { !$0.inset && $0.color.a > 0 }
        switch outer.count {
        case 0:
            content
        case 1:
            applyShadow(content, outer[0])
        case 2:
            applyShadow(applyShadow(content, outer[1]), outer[0])
        default:
            applyShadow(applyShadow(applyShadow(content, outer[2]), outer[1]), outer[0])
        }
    }

    private func applyShadow<V: View>(_ view: V, _ s: NvBoxShadow) -> some View {
        view.shadow(
            color: nvWidgetRgbaColor(s.color),
            radius: CGFloat(max(0, s.blurRadius * NvBoxShadowsView.sigmaPerBlur)),
            x: CGFloat(s.offsetX),
            y: CGFloat(s.offsetY)
        )
    }
}

/// Applies a non-identity `NvTransform2D` (`nv.transform`) in canonical order:
/// rotation -> scale around `(originX, originY)` -> translation offset.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal struct NvWidgetTransformModifier: ViewModifier {
    let transform: NvTransform2D?

    @ViewBuilder
    func body(content: Content) -> some View {
        if let t = transform, !t.isIdentity {
            let anchor = UnitPoint(x: CGFloat(t.originX), y: CGFloat(t.originY))
            content
                .rotationEffect(.degrees(Double(t.rotateDeg)), anchor: anchor)
                .scaleEffect(x: CGFloat(t.scaleX), y: CGFloat(t.scaleY), anchor: anchor)
                .offset(x: CGFloat(t.translateX), y: CGFloat(t.translateY))
        } else {
            content
        }
    }
}

@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal extension View {
    @ViewBuilder
    func applyOptionalMonospacedDigit(_ enabled: Bool) -> some View {
        if enabled {
            self.monospacedDigit()
        } else {
            self
        }
    }

    @ViewBuilder
    func applyWidgetContentTransition(
        _ transition: NvWidgetsTables.Values.WidgetContentTransition
    ) -> some View {
        switch transition {
        case .default_:
            self
        case .identity:
            self.contentTransition(.identity)
        case .interpolate:
            self.contentTransition(.interpolate)
        case .numericText:
            self.contentTransition(.numericText(countsDown: false))
        case .numericTextCountdown:
            self.contentTransition(.numericText(countsDown: true))
        case .opacity:
            self.contentTransition(.opacity)
        }
    }

    @ViewBuilder
    func applyWidgetPresenceTransition(
        _ transition: NvWidgetsTables.Values.WidgetPresenceTransition
    ) -> some View {
        switch transition {
        case .default_:
            self
        case .identity:
            self.transition(.identity)
        case .opacity:
            self.transition(.opacity)
        case .scale:
            self.transition(.scale)
        case .moveLeading:
            self.transition(.move(edge: .leading))
        case .moveTrailing:
            self.transition(.move(edge: .trailing))
        case .moveTop:
            self.transition(.move(edge: .top))
        case .moveBottom:
            self.transition(.move(edge: .bottom))
        case .pushLeading:
            self.transition(.push(from: .leading))
        case .pushTrailing:
            self.transition(.push(from: .trailing))
        case .blurReplace:
            self.transition(.blurReplace)
        }
    }

    @ViewBuilder
    func applyOptionalNodeAnimation(
        durationMs: UInt16,
        curve: NvWidgetsTables.Values.WidgetAnimCurve,
        rev: UInt64?
    ) -> some View {
        if let rev, let anim = nvWidgetResolveAnimation(durationMs: durationMs, curve: curve) {
            self.animation(anim, value: rev)
        } else {
            self
        }
    }
}
#endif
