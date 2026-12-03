#if canImport(SwiftUI)
import Foundation
import NveHost
import SwiftUI
#if canImport(WidgetKit)
import WidgetKit
#endif
#if canImport(AppIntents)
import AppIntents
#endif

internal func nveWidgetFontWeight(_ weight: UInt16) -> Font.Weight {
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

internal func nveWidgetTextAlignment(_ align: NveTextAlign) -> TextAlignment {
    switch align {
    case .center: return .center
    case .end, .right: return .trailing
    case .start, .left, .justify: return .leading
    }
}

internal extension NveWidgetAlignment {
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

internal extension NveWidgetHorizontalAlignment {
    var swiftUI: HorizontalAlignment {
        switch self {
        case .leading: return .leading
        case .center: return .center
        case .trailing: return .trailing
        }
    }
}

internal extension NveWidgetVerticalAlignment {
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
internal struct NveWidgetSurfaceModifier: ViewModifier {
    let background: NveWidgetColor?
    let borderColor: NveWidgetColor?
    let borderWidth: Float
    let cornerRadius: Float
    let containerRelativeShape: Bool

    private static let clearColor = NveWidgetColor.fixed(Rgba(r: 0, g: 0, b: 0, a: 0))

    @ViewBuilder
    func body(content: Content) -> some View {
        let hasBorder = borderWidth > 0 && borderColor != nil
        let hasSurface = background != nil || hasBorder || cornerRadius > 0 || containerRelativeShape
        if !hasSurface {
            content
        } else {
            let fill = background ?? Self.clearColor
            let stroke = borderColor ?? Self.clearColor
            let strokeWidth = hasBorder ? CGFloat(borderWidth) : 0

            if containerRelativeShape {
                content
                    .background(fill, in: ContainerRelativeShape())
                    .clipShape(ContainerRelativeShape())
                    .overlay(ContainerRelativeShape().stroke(stroke, lineWidth: strokeWidth))
            } else if cornerRadius > 0 {
                let shape = RoundedRectangle(cornerRadius: CGFloat(cornerRadius), style: .continuous)
                content
                    .background(fill, in: shape)
                    .clipShape(shape)
                    .overlay(shape.stroke(stroke, lineWidth: strokeWidth))
            } else {
                content
                    .background(fill)
                    .overlay(Rectangle().stroke(stroke, lineWidth: strokeWidth))
            }
        }
    }
}

/// Concrete root container background view honoring both fill and border (`CardVariant::Outlined`).
internal struct NveWidgetRootBackgroundView: View {
    let rootBg: NveWidgetRootBackground

    private static let clearColor = NveWidgetColor.fixed(Rgba(r: 0, g: 0, b: 0, a: 0))

    var body: some View {
        let fill = rootBg.background ?? Self.clearColor
        let hasBorder = rootBg.borderWidth > 0 && rootBg.borderColor != nil
        let stroke = rootBg.borderColor ?? Self.clearColor
        let strokeWidth = hasBorder ? CGFloat(rootBg.borderWidth) : 0
        ZStack {
            Rectangle().fill(fill)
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
internal struct NveWidgetStyleModifier: ViewModifier {
    let style: NveWidgetNodeStyle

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
            .modifier(NveWidgetSurfaceModifier(
                background: style.background,
                borderColor: style.borderColor,
                borderWidth: style.borderWidth,
                cornerRadius: style.cornerRadius,
                containerRelativeShape: style.containerRelativeShape
            ))
            .applyPadding(style.margin)
            .opacity(Double(style.opacity))
            .applyOptionalPrivacySensitive(style.privacySensitive)
            .applyWidgetAccentable(style.accentable)

        if let label = style.accessibilityLabel, !label.isEmpty {
            base.accessibilityLabel(label)
        } else {
            base
        }
    }
}

/// Concrete `ViewModifier` wrapping a node in `Button(intent:)` and/or `Link(destination:)`
/// directly on its owning container or leaf node.
internal struct NveWidgetInteractionModifier: ViewModifier {
    let action: NveWidgetActionDescriptor?
    let disabled: Bool
    let linkURL: URL?

    @ViewBuilder
    func body(content: Content) -> some View {
        #if canImport(AppIntents)
        if let action {
            if action.opensApp {
                Button(intent: NveWidgetOpenAppActionIntent(descriptor: action)) {
                    content
                }
                .buttonStyle(.plain)
                .disabled(disabled)
            } else {
                Button(intent: NveWidgetActionIntent(descriptor: action)) {
                    content
                }
                .buttonStyle(.plain)
                .disabled(disabled)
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

internal extension View {
    /// Unconditional `EdgeInsets` padding (zero `_ConditionalContent` generic fan-out).
    func applyPadding(_ insets: NveWidgetEdgeInsets) -> some View {
        self.padding(EdgeInsets(
            top: CGFloat(insets.top),
            leading: CGFloat(insets.leading),
            bottom: CGFloat(insets.bottom),
            trailing: CGFloat(insets.trailing)
        ))
    }

    @ViewBuilder
    func applyRootBackground(_ rootBg: NveWidgetRootBackground?, inlineFallback: Bool) -> some View {
        if let rootBg, rootBg.background != nil || (rootBg.borderWidth > 0 && rootBg.borderColor != nil) {
            let bgView = NveWidgetRootBackgroundView(rootBg: rootBg)
            if inlineFallback {
                self
                    .background(bgView)
                    .containerBackground(for: .widget) { bgView }
            } else {
                self.containerBackground(for: .widget) { bgView }
            }
        } else {
            self.containerBackground(.clear, for: .widget)
        }
    }

    func applyWidgetStyle(_ style: NveWidgetNodeStyle) -> some View {
        self.modifier(NveWidgetStyleModifier(style: style))
    }

    func applyWidgetInteractionAndLink(
        _ style: NveWidgetNodeStyle,
        skipAction: Bool = false
    ) -> some View {
        self.modifier(NveWidgetInteractionModifier(
            action: skipAction ? nil : style.action,
            disabled: style.disabled,
            linkURL: style.linkURL
        ))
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
        _ overlays: [NveWidgetOverlayItem],
        @ViewBuilder content: ([NveWidgetOverlayItem]) -> OverlayContent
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
        if enabled {
            self.widgetAccentable(true)
        } else {
            self
        }
        #else
        self
        #endif
    }

    func applyViewAccentMode(_ mode: NveWidgetsTables.Values.ImageAccentMode) -> some View {
        #if canImport(WidgetKit)
        switch mode {
        case .accented, .accentedDesaturated:
            return self.widgetAccentable(true)
        case .auto, .fullColor, .desaturated:
            return self.widgetAccentable(false)
        }
        #else
        return self
        #endif
    }
}

internal extension Image {
    @ViewBuilder
    func applyImageTint(_ tint: NveWidgetColor?) -> some View {
        if let tint {
            self.renderingMode(.template).foregroundStyle(tint)
        } else {
            self
        }
    }

    @ViewBuilder
    func applyImageAccentMode(_ mode: NveWidgetsTables.Values.ImageAccentMode) -> some View {
        #if canImport(WidgetKit)
        if #available(iOS 18.0, macOS 15.0, watchOS 11.0, visionOS 2.0, *) {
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
