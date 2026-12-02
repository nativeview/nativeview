#if canImport(SwiftUI)
import Foundation
import NveDateTextApple
import NveGaugeApple
import NveHost
import NveProgressApple
import NveSvgApple
import NveToggleApple
import SwiftUI
#if canImport(ImageIO) && canImport(CoreGraphics)
import CoreGraphics
import ImageIO
#endif
#if canImport(WidgetKit)
import WidgetKit
#endif

/// Bounded image downsampler for App Group / local file images using `CGImageSourceCreateThumbnailAtIndex`.
///
/// Never decodes full-resolution images into WidgetKit's 30 MB Jetsam memory budget.
public enum NveWidgetImageDownsampler {
    #if canImport(ImageIO) && canImport(CoreGraphics)
    public static func downsample(
        fileURL: URL,
        targetSizePt: CGSize,
        scale: CGFloat
    ) -> CGImage? {
        let clampedScale = max(scale.isFinite ? scale : 1, 1)
        let maxPt = max(
            targetSizePt.width.isFinite ? targetSizePt.width : 0,
            targetSizePt.height.isFinite ? targetSizePt.height : 0
        )
        let maxPixel = Int(ceil(max(maxPt, 32) * clampedScale))
        guard let source = CGImageSourceCreateWithURL(fileURL as CFURL, nil) else {
            return nil
        }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: maxPixel,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }
    #endif
}

/// Concrete root SwiftUI view for an eagerly lowered `NveWidgetScene` (zero `AnyView`).
///
/// Hoists `.containerBackground(for: .widget)` and `.widgetURL(_:)` directly onto the concrete
/// root view to honor WidgetKit's archival requirements.
public struct NveWidgetRootView: View {
    public nonisolated let scene: NveWidgetScene
    public nonisolated let renderInlineContainerBackground: Bool

    public nonisolated init(
        scene: NveWidgetScene,
        renderInlineContainerBackground: Bool = false
    ) {
        self.scene = scene
        self.renderInlineContainerBackground = renderInlineContainerBackground
    }

    public var body: some View {
        rootContent
            .applyRootBackground(
                scene.rootBackground,
                inlineFallback: renderInlineContainerBackground
            )
            .widgetURL(scene.widgetURL)
    }

    @ViewBuilder
    private var rootContent: some View {
        if scene.family.isAccessoryInline, let inline = scene.inlineContent {
            NveWidgetInlineView(content: inline)
        } else {
            NveWidgetNodeView(node: scene.root, family: scene.family)
                .applyRootPadding(scene.rootBackground?.padding ?? .zero)
        }
    }
}

/// Concrete single-line view for `WidgetFamily.accessoryInline` (first icon + first text/dateText).
public struct NveWidgetInlineView: View {
    public nonisolated let content: NveWidgetInlineContent
    @Environment(\.colorScheme) private var colorScheme

    public nonisolated init(content: NveWidgetInlineContent) {
        self.content = content
    }

    public var body: some View {
        HStack(spacing: 4) {
            if let icon = content.icon {
                NveSvgPathView(
                    model: icon,
                    tintOverride: content.iconTint?.swiftUIColor(for: colorScheme)
                )
                .frame(width: 14, height: 14)
            }
            if let dateText = content.dateText {
                NveDateTextView(model: dateText)
            } else if !content.text.isEmpty {
                Text(content.text)
            }
        }
    }
}

/// Compile-time depth-indexed child renderer enabling a strictly concrete, zero-`AnyView`
/// SwiftUI view hierarchy up to `MAX_WIDGET_DEPTH = 8` plus interactive/link wrappers.
public protocol NveWidgetChildRenderer: Sendable {
    associatedtype ChildView: View
    @MainActor @ViewBuilder
    static func render(node: NveWidgetNode, family: NveWidgetFamily) -> ChildView
}

/// Base depth level rendering terminal leaf widget nodes.
public enum NveWidgetDepthLeaf: NveWidgetChildRenderer {
    @MainActor @ViewBuilder
    public static func render(node: NveWidgetNode, family: NveWidgetFamily) -> some View {
        NveWidgetLeafNodeView(node: node, family: family)
    }
}

/// Inductive depth level delegating nested children to `Next` (nominal, non-recursive opaque type).
public enum NveWidgetDepthStep<Next: NveWidgetChildRenderer>: NveWidgetChildRenderer {
    @MainActor @ViewBuilder
    public static func render(node: NveWidgetNode, family: NveWidgetFamily) -> some View {
        NveWidgetContainerView<Next>(node: node, family: family)
    }
}

/// 10 concrete container nesting levels (covers `MAX_WIDGET_DEPTH = 8` plus `Link`/`Button` wrappers).
public typealias NveWidgetRootDepth =
    NveWidgetDepthStep<
        NveWidgetDepthStep<
            NveWidgetDepthStep<
                NveWidgetDepthStep<
                    NveWidgetDepthStep<
                        NveWidgetDepthStep<
                            NveWidgetDepthStep<
                                NveWidgetDepthStep<
                                    NveWidgetDepthStep<
                                        NveWidgetDepthStep<NveWidgetDepthLeaf>
                                    >
                                >
                            >
                        >
                    >
                >
            >
        >
    >

/// Concrete `@ViewBuilder` SwiftUI renderer for `NveWidgetNode` (zero `AnyView`).
public struct NveWidgetNodeView: View {
    public nonisolated let node: NveWidgetNode
    public nonisolated let family: NveWidgetFamily

    public nonisolated init(node: NveWidgetNode, family: NveWidgetFamily = .systemMedium) {
        self.node = node
        self.family = family
    }

    public var body: some View {
        NveWidgetRootDepth.render(node: node, family: family)
    }
}

/// Concrete container + leaf view at one depth level, delegating children to `Child`.
public struct NveWidgetContainerView<Child: NveWidgetChildRenderer>: View {
    public nonisolated let node: NveWidgetNode
    public nonisolated let family: NveWidgetFamily

    public nonisolated init(node: NveWidgetNode, family: NveWidgetFamily) {
        self.node = node
        self.family = family
    }

    public var body: some View {
        switch node {
        case .empty, .spacer, .text, .image, .separator, .leaf:
            NveWidgetLeafNodeView(node: node, family: family)
        case let .vStack(alignment, spacing, children, style):
            VStack(alignment: alignment.swiftUI, spacing: CGFloat(spacing)) {
                ForEach(0..<children.count, id: \.self) { idx in
                    Child.render(node: children[idx], family: family)
                }
            }
            .applyWidgetStyle(style)
        case let .hStack(alignment, spacing, children, style):
            HStack(alignment: alignment.swiftUI, spacing: CGFloat(spacing)) {
                ForEach(0..<children.count, id: \.self) { idx in
                    Child.render(node: children[idx], family: family)
                }
            }
            .applyWidgetStyle(style)
        case let .zStack(alignment, children, style):
            ZStack(alignment: alignment.swiftUI) {
                ForEach(0..<children.count, id: \.self) { idx in
                    Child.render(node: children[idx], family: family)
                }
            }
            .applyWidgetStyle(style)
        case let .overlay(base, overlays, style):
            Child.render(node: base, family: family)
                .overlay {
                    ZStack {
                        ForEach(0..<overlays.count, id: \.self) { idx in
                            let item = overlays[idx]
                            Child.render(node: item.node, family: family)
                                .frame(
                                    maxWidth: .infinity,
                                    maxHeight: .infinity,
                                    alignment: item.alignment.swiftUI
                                )
                        }
                    }
                }
                .applyWidgetStyle(style)
        case let .link(url, child, style):
            Link(destination: url) {
                Child.render(node: child, family: family)
            }
            .applyWidgetStyle(style)
        case let .button(action, disabled, child, style):
            buttonView(action: action, disabled: disabled, child: child)
                .applyWidgetStyle(style)
        }
    }

    @ViewBuilder
    private func buttonView(
        action: NveWidgetActionDescriptor,
        disabled: Bool,
        child: NveWidgetNode
    ) -> some View {
        #if canImport(AppIntents)
        Button(intent: NveWidgetActionIntent(descriptor: action)) {
            Child.render(node: child, family: family)
        }
        .buttonStyle(.plain)
        .disabled(disabled)
        #else
        Child.render(node: child, family: family)
        #endif
    }
}

/// Concrete terminal leaf renderer for non-container widget nodes.
public struct NveWidgetLeafNodeView: View {
    public nonisolated let node: NveWidgetNode
    public nonisolated let family: NveWidgetFamily

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.displayScale) private var displayScale

    public nonisolated init(node: NveWidgetNode, family: NveWidgetFamily) {
        self.node = node
        self.family = family
    }

    public var body: some View {
        switch node {
        case .empty:
            EmptyView()
        case .spacer(let minLength):
            Spacer(minLength: minLength.map { CGFloat($0) })
        case let .text(content, textStyle, style):
            styledText(content, textStyle: textStyle)
                .applyWidgetStyle(style)
        case let .image(model, style):
            widgetImage(model: model, style: style)
                .applyWidgetStyle(style)
        case let .separator(color, thickness, vertical, style):
            separatorView(color: color, thickness: thickness, vertical: vertical)
                .applyWidgetStyle(style)
        case let .leaf(leaf, style):
            leafView(leaf, style: style)
                .applyWidgetStyle(style)
        case .vStack, .hStack, .zStack, .overlay, .link, .button:
            EmptyView()
        }
    }

    @ViewBuilder
    private func styledText(_ content: String, textStyle: NveWidgetTextStyle) -> some View {
        let base = Text(content)
            .font(.system(size: CGFloat(textStyle.fontSize), weight: nveWidgetFontWeight(textStyle.fontWeight)))
            .italic(textStyle.italic)
            .underline(textStyle.underline)
            .strikethrough(textStyle.strikethrough)
            .lineLimit(textStyle.maxLines)
            .multilineTextAlignment(nveWidgetTextAlignment(textStyle.textAlign))
        if let color = textStyle.color {
            base.foregroundStyle(color)
        } else {
            base
        }
    }

    @ViewBuilder
    private func separatorView(color: NveWidgetColor?, thickness: Float, vertical: Bool) -> some View {
        let shape = Rectangle().fill(color ?? .system(.borderSubtle))
        if vertical {
            shape.frame(width: CGFloat(thickness))
        } else {
            shape.frame(height: CGFloat(thickness))
        }
    }

    @ViewBuilder
    private func leafView(_ leaf: NveWidgetLeaf, style: NveWidgetNodeStyle) -> some View {
        switch leaf {
        case let .svg(model, tintOverride):
            NveSvgPathView(
                model: model,
                tintOverride: tintOverride?.swiftUIColor(for: colorScheme)
            )
            .applyViewAccentMode(style.imageAccentMode)
        case let .gauge(model, tintOverride):
            NveGaugeView(
                model: model,
                density: family.isAccessory ? .accessory : .standard,
                tintOverride: tintOverride?.swiftUIColor(for: colorScheme)
            )
        case let .progress(model, tintOverride):
            NveProgressView(
                model: model,
                tintOverride: tintOverride?.swiftUIColor(for: colorScheme)
            )
        case let .dateText(model, textStyle):
            let base = NveDateTextView(model: model)
                .font(.system(size: CGFloat(textStyle.fontSize), weight: nveWidgetFontWeight(textStyle.fontWeight)))
                .lineLimit(textStyle.maxLines)
                .multilineTextAlignment(nveWidgetTextAlignment(textStyle.textAlign))
            if let color = textStyle.color {
                base.foregroundStyle(color)
            } else {
                base
            }
        case let .toggle(model, action, tintOverride):
            let resolvedTint = tintOverride?.swiftUIColor(for: colorScheme)
            #if canImport(AppIntents)
            if let action {
                NveToggleWidgetView(
                    model: model,
                    intent: NveWidgetActionIntent(
                        descriptor: action,
                        toggleValue: action.toggleTargetValue ?? model.toggledTargetValue
                    ),
                    tintOverride: resolvedTint
                )
            } else {
                NveToggleDisplayView(model: model, tintOverride: resolvedTint)
            }
            #else
            NveToggleDisplayView(model: model, tintOverride: resolvedTint)
            #endif
        }
    }

    @ViewBuilder
    private func widgetImage(model: NveWidgetImageModel, style: NveWidgetNodeStyle) -> some View {
        #if canImport(ImageIO) && canImport(CoreGraphics)
        let targetW = CGFloat(style.size.width ?? Float(model.intrinsicWidth ?? 64))
        let targetH = CGFloat(style.size.height ?? Float(model.intrinsicHeight ?? 64))
        let fileURL = resolveLocalFileURL(model.sourceUrl)
        if let fileURL,
           let cgImage = NveWidgetImageDownsampler.downsample(
               fileURL: fileURL,
               targetSizePt: CGSize(width: targetW, height: targetH),
               scale: displayScale
           )
        {
            let img = Image(decorative: cgImage, scale: displayScale)
                .resizable()
                .applyImageAccentMode(style.imageAccentMode)
            applyImageFit(img, fit: model.fit)
                .accessibilityLabel(model.alt)
        } else if !model.sourceUrl.isEmpty,
                  !model.sourceUrl.contains("://"),
                  !model.sourceUrl.hasPrefix("/")
        {
            let img = Image(model.sourceUrl)
                .resizable()
                .applyImageAccentMode(style.imageAccentMode)
            applyImageFit(img, fit: model.fit)
                .accessibilityLabel(model.alt)
        } else {
            Color.clear
                .accessibilityLabel(model.alt)
        }
        #else
        Color.clear
        #endif
    }

    @ViewBuilder
    private func applyImageFit<V: View>(_ image: V, fit: NveImageFit) -> some View {
        switch fit {
        case .cover:
            image.aspectRatio(contentMode: .fill).clipped()
        case .contain, .scaleDown:
            image.aspectRatio(contentMode: .fit)
        case .fill, .none_:
            image
        }
    }

    private func resolveLocalFileURL(_ raw: String) -> URL? {
        if raw.hasPrefix("file://") {
            return URL(string: raw)
        }
        if raw.hasPrefix("/") {
            return URL(fileURLWithPath: raw)
        }
        return nil
    }
}
#endif
