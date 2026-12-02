#if canImport(SwiftUI)
import Foundation
import NveHost
import SwiftUI
#if canImport(WidgetKit)
import WidgetKit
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

internal extension View {
    @ViewBuilder
    func applyRootPadding(_ insets: NveWidgetEdgeInsets) -> some View {
        if insets.isZero {
            self
        } else {
            self.padding(EdgeInsets(
                top: CGFloat(insets.top),
                leading: CGFloat(insets.leading),
                bottom: CGFloat(insets.bottom),
                trailing: CGFloat(insets.trailing)
            ))
        }
    }

    @ViewBuilder
    func applyRootBackground(_ rootBg: NveWidgetRootBackground?, inlineFallback: Bool) -> some View {
        if let rootBg, let bg = rootBg.background {
            if inlineFallback {
                self
                    .background(bg)
                    .containerBackground(bg, for: .widget)
            } else {
                self.containerBackground(bg, for: .widget)
            }
        } else {
            self.containerBackground(.clear, for: .widget)
        }
    }

    @ViewBuilder
    func applyWidgetStyle(_ style: NveWidgetNodeStyle) -> some View {
        self
            .applyPadding(style.padding)
            .applySize(style.size)
            .applyBackgroundAndBorder(style)
            .applyPadding(style.margin)
            .opacity(Double(style.opacity))
            .privacySensitive(style.privacySensitive)
            .applyWidgetAccentable(style.accentable)
            .applyOptionalAccessibilityLabel(style.accessibilityLabel)
    }

    @ViewBuilder
    func applyPadding(_ insets: NveWidgetEdgeInsets) -> some View {
        if insets.isZero {
            self
        } else {
            self.padding(EdgeInsets(
                top: CGFloat(insets.top),
                leading: CGFloat(insets.leading),
                bottom: CGFloat(insets.bottom),
                trailing: CGFloat(insets.trailing)
            ))
        }
    }

    @ViewBuilder
    func applySize(_ size: NveWidgetSizeConstraint) -> some View {
        let fixed = self.applyFixedFrame(width: size.width, height: size.height)
        let bounded = fixed.applyFlexBounds(size)
        if let ratio = size.aspectRatio {
            bounded.aspectRatio(CGFloat(ratio), contentMode: .fit)
        } else {
            bounded
        }
    }

    @ViewBuilder
    func applyFixedFrame(width: Float?, height: Float?) -> some View {
        if width != nil || height != nil {
            self.frame(
                width: width.map { CGFloat($0) },
                height: height.map { CGFloat($0) }
            )
        } else {
            self
        }
    }

    @ViewBuilder
    func applyFlexBounds(_ size: NveWidgetSizeConstraint) -> some View {
        let maxW: CGFloat? = size.fillWidth ? .infinity : size.maxWidth.map { CGFloat($0) }
        let maxH: CGFloat? = size.fillHeight ? .infinity : size.maxHeight.map { CGFloat($0) }
        if size.minWidth != nil || maxW != nil || size.minHeight != nil || maxH != nil {
            self.frame(
                minWidth: size.minWidth.map { CGFloat($0) },
                maxWidth: maxW,
                minHeight: size.minHeight.map { CGFloat($0) },
                maxHeight: maxH
            )
        } else {
            self
        }
    }

    @ViewBuilder
    func applyBackgroundAndBorder(_ style: NveWidgetNodeStyle) -> some View {
        let hasBorder = style.borderWidth > 0 && style.borderColor != nil
        if style.containerRelativeShape {
            let withBg = self.applyContainerRelativeBackground(style.background)
            if hasBorder, let borderColor = style.borderColor {
                withBg
                    .clipShape(ContainerRelativeShape())
                    .overlay(ContainerRelativeShape().stroke(borderColor, lineWidth: CGFloat(style.borderWidth)))
            } else if style.background != nil {
                withBg.clipShape(ContainerRelativeShape())
            } else {
                withBg
            }
        } else {
            let shape = RoundedRectangle(cornerRadius: CGFloat(style.cornerRadius), style: .continuous)
            let withBg = self.applyRoundedBackground(style.background, cornerRadius: style.cornerRadius)
            if hasBorder, let borderColor = style.borderColor {
                withBg
                    .clipShape(shape)
                    .overlay(shape.stroke(borderColor, lineWidth: CGFloat(style.borderWidth)))
            } else if style.cornerRadius > 0 {
                withBg.clipShape(shape)
            } else {
                withBg
            }
        }
    }

    @ViewBuilder
    func applyContainerRelativeBackground(_ bg: NveWidgetColor?) -> some View {
        if let bg {
            self.background(bg, in: ContainerRelativeShape())
        } else {
            self
        }
    }

    @ViewBuilder
    func applyRoundedBackground(_ bg: NveWidgetColor?, cornerRadius: Float) -> some View {
        if let bg {
            if cornerRadius > 0 {
                self.background(bg, in: RoundedRectangle(cornerRadius: CGFloat(cornerRadius), style: .continuous))
            } else {
                self.background(bg)
            }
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

    @ViewBuilder
    func applyOptionalAccessibilityLabel(_ label: String?) -> some View {
        if let label, !label.isEmpty {
            self.accessibilityLabel(label)
        } else {
            self
        }
    }

    @ViewBuilder
    func applyViewAccentMode(_ mode: NveImageAccentMode) -> some View {
        #if canImport(WidgetKit)
        switch mode {
        case .accented, .accentedDesaturated:
            self.widgetAccentable(true)
        case .auto, .fullColor, .desaturated:
            self
        }
        #else
        self
        #endif
    }
}

internal extension Image {
    @ViewBuilder
    func applyImageAccentMode(_ mode: NveImageAccentMode) -> some View {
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
