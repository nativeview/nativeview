#if canImport(SwiftUI)
import Foundation
import NativeViewGlassApple
import NativeViewHost
import SwiftUI
#if canImport(WidgetKit)
import WidgetKit
#endif
#if canImport(AppIntents)
import AppIntents
#endif

internal func nvWidgetFontWeight(_ weight: UInt16) -> Font.Weight {
    switch weight {
    case 0..<150: return .ultraLight
    case 150..<250: return .thin
    case 250..<350: return .light
    case 350..<450: return .regular
    case 450..<550: return .medium
    case 550..<650: return .semibold
    case 650..<750: return .bold
    case 750..<850: return .heavy
    default: return .black
    }
}

internal func nvWidgetTextAlignment(_ align: NvTextAlign) -> TextAlignment {
    switch align {
    case .center: return .center
    case .end, .right: return .trailing
    case .start, .left, .justify: return .leading
    }
}

internal extension NvWidgetAlignment {
    var swiftUI: Alignment {
        switch self {
        case .topLeading: return .topLeading
        case .top: return .top
        case .topTrailing: return .topTrailing
        case .leading: return .leading
        case .center: return .center
        case .trailing: return .trailing
        case .bottomLeading: return .bottomLeading
        case .bottom: return .bottom
        case .bottomTrailing: return .bottomTrailing
        }
    }
}

internal extension NvWidgetHorizontalAlignment {
    var swiftUI: HorizontalAlignment {
        switch self {
        case .leading: return .leading
        case .center: return .center
        case .trailing: return .trailing
        }
    }
}

internal extension NvWidgetVerticalAlignment {
    var swiftUI: VerticalAlignment {
        switch self {
        case .top: return .top
        case .center: return .center
        case .bottom: return .bottom
        case .firstTextBaseline: return .firstTextBaseline
        }
    }
}

/// Concrete, flat `ViewModifier` applying node background, clip shape, and border with `O(1)`
/// static SwiftUI generic metadata (avoiding nested `@ViewBuilder` `_ConditionalContent` fan-out).
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal struct NvWidgetSurfaceModifier: ViewModifier {
    let background: NvWidgetColor?
    let backgroundFill: NvBackgroundFillView?
    let glassSurface: NvGlassProps?
    let boxShadows: [NvBoxShadow]
    let borderColor: NvWidgetColor?
    let borderWidth: Float
    let cornerRadius: Float
    let containerRelativeShape: Bool

    private static let clearColor = NvWidgetColor.fixed(Rgba(r: 0, g: 0, b: 0, a: 0))

    func body(content: Content) -> some View {
        let hasBorder = borderWidth > 0 && borderColor != nil
        let hasFill = background != nil || backgroundFill != nil || glassSurface != nil
        let hasSurface = hasFill || hasBorder || cornerRadius > 0 || containerRelativeShape
        surfaceBody(content: content, hasSurface: hasSurface, hasFill: hasFill, hasBorder: hasBorder)
            .modifier(NvWidgetBoxShadowsModifier(
                shadows: boxShadows,
                cornerRadius: cornerRadius,
                containerRelativeShape: containerRelativeShape
            ))
    }

    @ViewBuilder
    private func surfaceBody(
        content: Content,
        hasSurface: Bool,
        hasFill: Bool,
        hasBorder: Bool
    ) -> some View {
        if !hasSurface {
            content
        } else {
            let stroke = borderColor ?? Self.clearColor
            let strokeWidth = hasBorder ? CGFloat(borderWidth) : 0
            let fillLayer = NvWidgetBackgroundFillView(
                background: background,
                backgroundFill: backgroundFill,
                glassSurface: glassSurface
            )

            if containerRelativeShape {
                content
                    .background {
                        if hasFill {
                            fillLayer.clipShape(ContainerRelativeShape())
                        }
                    }
                    .clipShape(ContainerRelativeShape())
                    .overlay(ContainerRelativeShape().stroke(stroke, lineWidth: strokeWidth))
            } else if cornerRadius > 0 {
                let shape = RoundedRectangle(cornerRadius: CGFloat(cornerRadius), style: .continuous)
                content
                    .background {
                        if hasFill {
                            fillLayer.clipShape(shape)
                        }
                    }
                    .clipShape(shape)
                    .overlay(shape.stroke(stroke, lineWidth: strokeWidth))
            } else {
                content
                    .background {
                        if hasFill {
                            fillLayer
                        }
                    }
                    .overlay(Rectangle().stroke(stroke, lineWidth: strokeWidth))
            }
        }
    }
}

/// Concrete root container background view honoring solid/gradient/blur fills and border (`CardVariant::Outlined`).
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal struct NvWidgetRootBackgroundView: View {
    let rootBg: NvWidgetRootBackground

    private static let clearColor = NvWidgetColor.fixed(Rgba(r: 0, g: 0, b: 0, a: 0))

    var body: some View {
        let hasBorder = rootBg.borderWidth > 0 && rootBg.borderColor != nil
        let stroke = rootBg.borderColor ?? Self.clearColor
        let strokeWidth = hasBorder ? CGFloat(rootBg.borderWidth) : 0
        let fillLayer = NvWidgetBackgroundFillView(
            background: rootBg.background,
            backgroundFill: rootBg.backgroundFill,
            glassSurface: rootBg.glassSurface
        )
        ZStack {
            if rootBg.containerRelativeShape {
                fillLayer.clipShape(ContainerRelativeShape())
            } else if rootBg.cornerRadius > 0 {
                fillLayer.clipShape(RoundedRectangle(cornerRadius: CGFloat(rootBg.cornerRadius), style: .continuous))
            } else {
                fillLayer
            }
            if hasBorder {
                if rootBg.containerRelativeShape || rootBg.cornerRadius <= 0 {
                    ContainerRelativeShape().strokeBorder(stroke, lineWidth: strokeWidth)
                } else {
                    RoundedRectangle(cornerRadius: CGFloat(rootBg.cornerRadius), style: .continuous)
                        .strokeBorder(stroke, lineWidth: strokeWidth)
                }
            }
        }
    }
}

/// Concrete `ViewModifier` applying node padding, sizing, surface, margin, opacity, privacy,
/// accentability, and accessibility with minimal static generic branching per depth step.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal struct NvWidgetStyleModifier: ViewModifier {
    let style: NvWidgetNodeStyle
    let animationRev: UInt64?

    func body(content: Content) -> some View {
        let size = style.size
        let fixedW = size.width.map { CGFloat($0) }
        let fixedH = size.height.map { CGFloat($0) }
        let minW = fixedW ?? size.minWidth.map { CGFloat($0) }
        let maxW = fixedW ?? (size.fillWidth ? .infinity : size.maxWidth.map { CGFloat($0) })
        let minH = fixedH ?? size.minHeight.map { CGFloat($0) }
        let maxH = fixedH ?? (size.fillHeight ? .infinity : size.maxHeight.map { CGFloat($0) })

        let base = content
            .applyPadding(style.padding)
            .frame(
                minWidth: minW,
                idealWidth: fixedW,
                maxWidth: maxW,
                minHeight: minH,
                idealHeight: fixedH,
                maxHeight: maxH
            )
            .applyOptionalAspectRatio(size.aspectRatio)
            .modifier(NvWidgetSurfaceModifier(
                background: style.background,
                backgroundFill: style.backgroundFill,
                glassSurface: style.glassSurface,
                boxShadows: style.boxShadows,
                borderColor: style.borderColor,
                borderWidth: style.borderWidth,
                cornerRadius: style.cornerRadius,
                containerRelativeShape: style.containerRelativeShape
            ))
            .applyPadding(style.margin)
            .opacity(Double(style.opacity))
            .modifier(NvWidgetTransformModifier(transform: style.transform))
            .applyOptionalMonospacedDigit(style.monospacedDigit)
            .applyOptionalPrivacySensitive(style.privacySensitive)
            .applyWidgetAccentable(style.accentable)
            .applyWidgetContentTransition(style.contentTransition)
            .applyOptionalNodeAnimation(
                durationMs: style.animDurationMs,
                curve: style.animCurve,
                rev: animationRev
            )

        if let label = style.accessibilityLabel, !label.isEmpty {
            base.accessibilityLabel(label)
        } else {
            base
        }
    }
}

/// Concrete `ViewModifier` wrapping a node in `Button(intent:)` and/or `Link(destination:)`
/// directly on its owning container or leaf node.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal struct NvWidgetInteractionModifier: ViewModifier {
    let action: NvWidgetActionDescriptor?
    let disabled: Bool
    let linkURL: URL?
    let isLiveActivity: Bool

    @ViewBuilder
    func body(content: Content) -> some View {
        #if canImport(AppIntents)
        if let action {
            if action.opensApp {
                Button(intent: NvWidgetOpenAppActionIntent(descriptor: action)) {
                    content
                }
                .buttonStyle(.plain)
                .disabled(disabled)
            } else {
                #if canImport(ActivityKit) && os(iOS)
                if isLiveActivity {
                    Button(intent: NvLiveActivityActionIntent(descriptor: action)) {
                        content
                    }
                    .buttonStyle(.plain)
                    .disabled(disabled)
                } else {
                    Button(intent: NvWidgetActionIntent(descriptor: action)) {
                        content
                    }
                    .buttonStyle(.plain)
                    .disabled(disabled)
                }
                #else
                Button(intent: NvWidgetActionIntent(descriptor: action)) {
                    content
                }
                .buttonStyle(.plain)
                .disabled(disabled)
                #endif
            }
        } else if let linkURL {
            Link(destination: linkURL) {
                content
            }
        } else {
            content
        }
        #else
        if let linkURL {
            Link(destination: linkURL) {
                content
            }
        } else {
            content
        }
        #endif
    }
}

@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal extension View {
    /// Unconditional `EdgeInsets` padding (zero `_ConditionalContent` generic fan-out).
    func applyPadding(_ insets: NvWidgetEdgeInsets) -> some View {
        self.padding(EdgeInsets(
            top: CGFloat(insets.top),
            leading: CGFloat(insets.leading),
            bottom: CGFloat(insets.bottom),
            trailing: CGFloat(insets.trailing)
        ))
    }

    @ViewBuilder
    func applyRootBackground(
        _ rootBg: NvWidgetRootBackground?,
        inlineFallback: Bool,
        isLiveActivity: Bool = false
    ) -> some View {
        if isLiveActivity {
            if inlineFallback, let rootBg,
               rootBg.hasVisibleSurface || rootBg.cornerRadius > 0 || rootBg.containerRelativeShape
            {
                self
                    .background {
                        if rootBg.hasVisibleSurface {
                            NvWidgetRootBackgroundView(rootBg: rootBg)
                        }
                    }
                    .applyRootClip(
                        cornerRadius: rootBg.cornerRadius,
                        containerRelativeShape: rootBg.containerRelativeShape
                    )
            } else {
                self
            }
        } else if let rootBg, rootBg.hasVisibleSurface {
            let bgView = NvWidgetRootBackgroundView(rootBg: rootBg)
            #if canImport(WidgetKit)
            if #available(visionOS 26.0, *) {
                if inlineFallback {
                    self
                        .background(bgView)
                        .containerBackground(for: .widget) { bgView }
                } else {
                    self.containerBackground(for: .widget) { bgView }
                }
            } else {
                self.background(bgView)
            }
            #else
            self.background(bgView)
            #endif
        } else {
            #if canImport(WidgetKit)
            if #available(visionOS 26.0, *) {
                self.containerBackground(.clear, for: .widget)
            } else {
                self
            }
            #else
            self
            #endif
        }
    }

    @ViewBuilder
    private func applyRootClip(cornerRadius: Float, containerRelativeShape: Bool) -> some View {
        if containerRelativeShape {
            self.clipShape(ContainerRelativeShape())
        } else if cornerRadius > 0 {
            self.clipShape(RoundedRectangle(cornerRadius: CGFloat(cornerRadius), style: .continuous))
        } else {
            self
        }
    }

    @ViewBuilder
    func applyOptionalWidgetURL(_ url: URL?) -> some View {
        #if canImport(WidgetKit)
        if let url {
            if #available(visionOS 26.0, *) {
                self.widgetURL(url)
            } else {
                self
            }
        } else {
            self
        }
        #else
        self
        #endif
    }

    func applyWidgetStyle(_ style: NvWidgetNodeStyle, animationRev: UInt64? = nil) -> some View {
        self.modifier(NvWidgetStyleModifier(style: style, animationRev: animationRev))
    }

    func applyWidgetInteractionAndLink(
        _ style: NvWidgetNodeStyle,
        skipAction: Bool = false,
        isLiveActivity: Bool = false
    ) -> some View {
        self.modifier(NvWidgetInteractionModifier(
            action: skipAction ? nil : style.action,
            disabled: style.disabled,
            linkURL: style.linkURL,
            isLiveActivity: isLiveActivity
        ))
    }

    @ViewBuilder
    func applyOptionalNodeKey(_ nodeKey: UInt64) -> some View {
        if nodeKey != 0 {
            self.id(nodeKey)
        } else {
            self
        }
    }

    @ViewBuilder
    func applyOptionalAnimationRev(
        _ rev: UInt64?,
        durationMs: UInt16 = 0,
        curve: NvWidgetsTables.Values.WidgetAnimCurve = .default_
    ) -> some View {
        if let rev {
            let resolved = nvWidgetResolveAnimation(durationMs: durationMs, curve: curve) ?? .smooth
            self.animation(resolved, value: rev)
        } else {
            self
        }
    }

    @ViewBuilder
    func applyOptionalAspectRatio(_ ratio: Float?) -> some View {
        if let ratio {
            self.aspectRatio(CGFloat(ratio), contentMode: .fit)
        } else {
            self
        }
    }

    @ViewBuilder
    func applyOptionalOverlay<OverlayContent: View>(
        _ overlays: [NvWidgetOverlayItem],
        @ViewBuilder content: ([NvWidgetOverlayItem]) -> OverlayContent
    ) -> some View {
        if overlays.isEmpty {
            self
        } else {
            self.overlay { content(overlays) }
        }
    }

    @ViewBuilder
    func applyOptionalPrivacySensitive(_ enabled: Bool) -> some View {
        if enabled {
            self.privacySensitive(true)
        } else {
            self
        }
    }

    @ViewBuilder
    func applyWidgetAccentable(_ enabled: Bool) -> some View {
        #if canImport(WidgetKit)
        if enabled, #available(visionOS 26.0, *) {
            self.widgetAccentable(true)
        } else {
            self
        }
        #else
        self
        #endif
    }

    @ViewBuilder
    func applyViewAccentMode(_ mode: NvWidgetsTables.Values.ImageAccentMode) -> some View {
        #if canImport(WidgetKit)
        if #available(visionOS 26.0, *) {
            switch mode {
            case .accented, .accentedDesaturated:
                self.widgetAccentable(true)
            case .auto, .fullColor, .desaturated:
                self.widgetAccentable(false)
            }
        } else {
            self
        }
        #else
        self
        #endif
    }
}

@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
internal extension Image {
    @ViewBuilder
    func applyImageTint(_ tint: NvWidgetColor?) -> some View {
        if let tint {
            self.renderingMode(.template).foregroundStyle(tint)
        } else {
            self
        }
    }

    @ViewBuilder
    func applyImageAccentMode(_ mode: NvWidgetsTables.Values.ImageAccentMode) -> some View {
        #if canImport(WidgetKit)
        if #available(iOS 18.0, macOS 15.0, watchOS 11.0, visionOS 26.0, *) {
            switch mode {
            case .auto:
                self
            case .fullColor:
                self.widgetAccentedRenderingMode(.fullColor)
            case .desaturated:
                self.widgetAccentedRenderingMode(.desaturated)
            case .accented:
                self.widgetAccentedRenderingMode(.accented)
            case .accentedDesaturated:
                self.widgetAccentedRenderingMode(.accentedDesaturated)
            }
        } else {
            self
        }
        #else
        self
        #endif
    }
}
#endif
