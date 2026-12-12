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
        visualRow: Int?,
        widgetStyleRow: Int?,
        resources: NvWidgetResourceLookup,
        into style: inout NvWidgetNodeStyle
    ) {
        if let visual = tables.visual, let row = visualRow {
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

        if let ws = tables.widgetStyle, let row = widgetStyleRow {
            let flags = ws.u32(row, NvWidgetsTables.WidgetStyle.styleFlags) ?? 0
            style.accentable = (flags & NvWidgetStyleFlags.accentable) != 0
            style.privacySensitive = (flags & NvWidgetStyleFlags.privacySensitive) != 0
            style.containerRelativeShape = (flags & NvWidgetStyleFlags.containerRelativeShape) != 0
            style.monospacedDigit = (flags & NvWidgetStyleFlags.monospacedDigit) != 0
            if let rawMode = ws.enumValue(row, NvWidgetsTables.WidgetStyle.imageAccentMode),
               let mode = NvWidgetsTables.Values.ImageAccentMode(rawValue: rawMode)
            {
                style.imageAccentMode = mode
            }
            style.nodeKey = ws.u64(row, NvWidgetsTables.WidgetStyle.nodeKey) ?? 0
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

/// Resolves CSS Images 3/4 linear gradient `angleDeg` (0 deg = bottom->top, 90 deg = left->right;
/// non-finite -> 180 deg) into SwiftUI `UnitPoint` start/end coordinates for box `size`,
/// matching `core/tables/src/paint.rs` (`halfLen = 0.5 * (abs(dx)*w + abs(dy)*h)`).
public func nvWidgetLinearGradientUnitPoints(
    angleDeg: Float,
    size: CGSize = CGSize(width: 1, height: 1)
) -> (start: UnitPoint, end: UnitPoint) {
    let sanitizedAngle = angleDeg.isFinite ? Double(angleDeg) : 180.0
    let rad = sanitizedAngle * .pi / 180.0
    let dx = CGFloat(sin(rad))
    let dy = CGFloat(-cos(rad))
    let w = size.width.isFinite && size.width > 0 ? size.width : 1
    let h = size.height.isFinite && size.height > 0 ? size.height : 1
    let halfLen = 0.5 * (abs(dx) * w + abs(dy) * h)
    let cx = w * 0.5
    let cy = h * 0.5
    let start = UnitPoint(x: (cx - dx * halfLen) / w, y: (cy - dy * halfLen) / h)
    let end = UnitPoint(x: (cx + dx * halfLen) / w, y: (cy + dy * halfLen) / h)
    return (start, end)
}

/// Elliptical radial gradient geometry matching `core/tables/src/paint.rs`
/// (`rx = radius * w * 0.5`, `ry = radius * h * 0.5`) mapped onto a scaled square `RadialGradient`.
public struct NvWidgetRadialGradientGeometry: Equatable, Sendable {
    public let unitCenter: UnitPoint
    public let rx: CGFloat
    public let ry: CGFloat
    public let squareSide: CGFloat
    public let squareEndRadius: CGFloat
    public let scaleX: CGFloat
    public let scaleY: CGFloat
}

/// Computes elliptical radial gradient geometry matching `core/tables/src/paint.rs`.
public func nvWidgetRadialGradientGeometry(
    centerX: Float,
    centerY: Float,
    radius: Float,
    size: CGSize
) -> NvWidgetRadialGradientGeometry {
    let cxNorm = centerX.isFinite ? CGFloat(centerX) : 0.5
    let cyNorm = centerY.isFinite ? CGFloat(centerY) : 0.5
    let r = radius.isFinite ? max(0, CGFloat(radius)) : 1.0
    let w = size.width.isFinite && size.width > 0 ? size.width : 0
    let h = size.height.isFinite && size.height > 0 ? size.height : 0
    let side = max(w, h)
    let rx = r * w * 0.5
    let ry = r * h * 0.5
    let scaleX = side > 0 ? w / side : 1
    let scaleY = side > 0 ? h / side : 1
    return NvWidgetRadialGradientGeometry(
        unitCenter: UnitPoint(x: cxNorm, y: cyNorm),
        rx: rx,
        ry: ry,
        squareSide: side,
        squareEndRadius: r * side * 0.5,
        scaleX: scaleX,
        scaleY: scaleY
    )
}

/// Maps `NvBlurMaterial` to its canonical SwiftUI `Material` tier.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal func nvWidgetBlurMaterial(_ material: NvBlurMaterial) -> Material {
    switch material {
    case .ultraThin: return .ultraThinMaterial
    case .thin: return .thinMaterial
    case .regular: return .regularMaterial
    case .thick: return .thickMaterial
    case .chrome:
        #if os(tvOS) || os(watchOS)
        return .regularMaterial
        #else
        return .bar
        #endif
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
                if blur.intensity > 0 {
                    Rectangle()
                        .fill(nvWidgetBlurMaterial(blur.material))
                        .opacity(Double(blur.intensity))
                }
                if let tint = blur.tint, tint.a > 0 {
                    nvWidgetRgbaColor(tint)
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
                    GeometryReader { proxy in
                        let pts = nvWidgetLinearGradientUnitPoints(angleDeg: angleDeg, size: proxy.size)
                        LinearGradient(stops: gradStops, startPoint: pts.start, endPoint: pts.end)
                    }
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
                    GeometryReader { proxy in
                        let geom = nvWidgetRadialGradientGeometry(
                            centerX: centerX,
                            centerY: centerY,
                            radius: radius,
                            size: proxy.size
                        )
                        if geom.squareSide > 0 {
                            RadialGradient(
                                stops: gradStops,
                                center: geom.unitCenter,
                                startRadius: 0,
                                endRadius: geom.squareEndRadius
                            )
                            .frame(width: geom.squareSide, height: geom.squareSide)
                            .scaleEffect(x: geom.scaleX, y: geom.scaleY, anchor: .center)
                            .frame(width: proxy.size.width, height: proxy.size.height)
                        }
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

/// Returns visible outer shadows in paint order (bottom-most first, CSS index 0 on top).
public func nvWidgetOrderedOuterShadows(_ shadows: [NvBoxShadow]) -> [NvBoxShadow] {
    shadows.filter { !$0.inset && $0.color.a > 0 }.reversed()
}

/// Applies outer `NvBoxShadow` entries decoded from `Visual::boxShadows` in a `.background` `ZStack`
/// in reverse order (CSS index 0 paints on top), honoring `spreadRadius`, blur sigma, and offset
/// without truncating shadow count or double-shadowing chained layers.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal struct NvWidgetBoxShadowsModifier: ViewModifier {
    let shadows: [NvBoxShadow]
    let cornerRadius: Float
    let containerRelativeShape: Bool

    func body(content: Content) -> some View {
        let outer = nvWidgetOrderedOuterShadows(shadows)
        content.background {
            if !outer.isEmpty {
                ZStack {
                    ForEach(Array(outer.enumerated()), id: \.offset) { _, s in
                        shadowLayer(s)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func shadowLayer(_ s: NvBoxShadow) -> some View {
        let spread = s.spreadRadius.isFinite ? CGFloat(s.spreadRadius) : 0
        let sigma = s.blurRadius.isFinite ? CGFloat(max(0, s.blurRadius * NvBoxShadowsView.sigmaPerBlur)) : 0
        let dx = s.offsetX.isFinite ? CGFloat(s.offsetX) : 0
        let dy = s.offsetY.isFinite ? CGFloat(s.offsetY) : 0
        shadowShape(color: nvWidgetRgbaColor(s.color), spread: spread)
            .padding(-spread)
            .blur(radius: sigma)
            .offset(x: dx, y: dy)
    }

    @ViewBuilder
    private func shadowShape(color: Color, spread: CGFloat) -> some View {
        if containerRelativeShape {
            ContainerRelativeShape().fill(color)
        } else if cornerRadius > 0 {
            let r = max(0, CGFloat(cornerRadius) + spread)
            RoundedRectangle(cornerRadius: r, style: .continuous).fill(color)
        } else {
            Rectangle().fill(color)
        }
    }
}

/// Applies `NvTransform2D` (`nv.transform`) unconditionally with identity defaults so animating
/// between resting and transformed states preserves SwiftUI structural view identity.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal struct NvWidgetTransformModifier: ViewModifier {
    let transform: NvTransform2D?

    func body(content: Content) -> some View {
        let rotateDeg = Double(transform?.rotateDeg ?? 0)
        let scaleX = CGFloat(transform?.scaleX ?? 1)
        let scaleY = CGFloat(transform?.scaleY ?? 1)
        let translateX = CGFloat(transform?.translateX ?? 0)
        let translateY = CGFloat(transform?.translateY ?? 0)
        let anchor = transform.map { UnitPoint(x: CGFloat($0.originX), y: CGFloat($0.originY)) } ?? .center
        content
            .rotationEffect(.degrees(rotateDeg), anchor: anchor)
            .scaleEffect(x: scaleX, y: scaleY, anchor: anchor)
            .offset(x: translateX, y: translateY)
    }
}

/// Resolves a `WidgetContentTransition` into a single concrete `ContentTransition` (`.identity` default).
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
public func nvWidgetContentTransition(
    _ transition: NvWidgetsTables.Values.WidgetContentTransition
) -> ContentTransition {
    switch transition {
    case .default_, .identity:
        return .identity
    case .interpolate:
        return .interpolate
    case .numericText:
        return .numericText(countsDown: false)
    case .numericTextCountdown:
        return .numericText(countsDown: true)
    case .opacity:
        return .opacity
    }
}

/// Resolves a `WidgetPresenceTransition` into a single concrete `AnyTransition` (`.identity` default).
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
@MainActor
public func nvWidgetPresenceTransition(
    _ transition: NvWidgetsTables.Values.WidgetPresenceTransition
) -> AnyTransition {
    switch transition {
    case .default_, .identity:
        return .identity
    case .opacity:
        return .opacity
    case .scale:
        return .scale
    case .moveLeading:
        return .move(edge: .leading)
    case .moveTrailing:
        return .move(edge: .trailing)
    case .moveTop:
        return .move(edge: .top)
    case .moveBottom:
        return .move(edge: .bottom)
    case .pushLeading:
        return .push(from: .leading)
    case .pushTrailing:
        return .push(from: .trailing)
    case .blurReplace:
        return AnyTransition(.blurReplace)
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

    func applyWidgetContentTransition(
        _ transition: NvWidgetsTables.Values.WidgetContentTransition
    ) -> some View {
        self.contentTransition(nvWidgetContentTransition(transition))
    }

    func applyWidgetPresenceTransition(
        _ transition: NvWidgetsTables.Values.WidgetPresenceTransition
    ) -> some View {
        self.transition(nvWidgetPresenceTransition(transition))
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
