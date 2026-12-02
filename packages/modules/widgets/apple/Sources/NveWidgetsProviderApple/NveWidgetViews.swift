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
/// Caps maximum thumbnail pixel dimension to `1,430 px` (staying strictly inside WidgetKit's
/// 30 MB `.appex` Jetsam cap and archived pixel-area limit) and never traps on non-finite or
/// oversized dimensions.
public enum NveWidgetImageDownsampler {
    public static let minPixelCap: CGFloat = 32
    public static let maxPixelCap: CGFloat = 1_430

    /// Computes a finite, family-bounded target point size for an image node.
    public static func resolveTargetSizePt(
        size: NveWidgetSizeConstraint,
        intrinsicWidth: Int?,
        intrinsicHeight: Int?,
        family: NveWidgetFamily
    ) -> CGSize {
        let bounds = family.defaultSizePt
        let rawW: CGFloat
        if let w = size.width, w.isFinite, w > 0 {
            rawW = CGFloat(w)
        } else if size.fillWidth {
            rawW = bounds.width
        } else if let iw = intrinsicWidth, iw > 0 {
            rawW = min(CGFloat(iw), bounds.width)
        } else {
            rawW = min(64, bounds.width)
        }

        let rawH: CGFloat
        if let h = size.height, h.isFinite, h > 0 {
            rawH = CGFloat(h)
        } else if size.fillHeight {
            rawH = bounds.height
        } else if let ih = intrinsicHeight, ih > 0 {
            rawH = min(CGFloat(ih), bounds.height)
        } else {
            rawH = min(64, bounds.height)
        }

        return CGSize(
            width: min(max(rawW, 1), bounds.width),
            height: min(max(rawH, 1), bounds.height)
        )
    }

    /// Computes the clamped thumbnail pixel cap in `32...1_430` without floating-point overflow traps.
    public static func boundedMaxPixel(targetSizePt: CGSize, scale: CGFloat) -> Int {
        let clampedScale = min(max(scale.isFinite ? scale : 1, 1), 4)
        let w = (targetSizePt.width.isFinite && targetSizePt.width > 0) ? targetSizePt.width : 0
        let h = (targetSizePt.height.isFinite && targetSizePt.height > 0) ? targetSizePt.height : 0
        let maxPt = min(max(max(w, h), minPixelCap), maxPixelCap)
        let rawPixels = ceil(maxPt * clampedScale)
        let clampedPixels = min(max(rawPixels.isFinite ? rawPixels : minPixelCap, minPixelCap), maxPixelCap)
        return Int(clampedPixels)
    }

    public static func resolveLocalFileURL(_ raw: String) -> URL? {
        if raw.hasPrefix("file://") {
            return URL(string: raw)
        }
        if raw.hasPrefix("/") {
            return URL(fileURLWithPath: raw)
        }
        return nil
    }

    #if canImport(ImageIO) && canImport(CoreGraphics)
    public static func downsample(
        fileURL: URL,
        targetSizePt: CGSize,
        scale: CGFloat
    ) -> CGImage? {
        let maxPixel = boundedMaxPixel(targetSizePt: targetSizePt, scale: scale)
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
                .applyPadding(scene.rootBackground?.padding ?? .zero)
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
/// SwiftUI view hierarchy covering the full `MAX_WIDGET_DEPTH = 8` (9 levels, plus headroom).
public protocol NveWidgetChildRenderer: Sendable {
    associatedtype ChildView: View
    @MainActor @ViewBuilder
    static func render(node: NveWidgetNode, family: NveWidgetFamily) -> ChildView
}

/// Base depth level rendering terminal leaf widget nodes (including depth-8 interactive/linked leaves).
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

/// 9 concrete container nesting levels + `NveWidgetDepthLeaf` (10 node levels total: depths 0..=9),
/// guaranteeing every valid `MAX_WIDGET_DEPTH = 8` scene renders completely without truncation.
public typealias NveWidgetRootDepth =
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

/// Concrete container + leaf view at one depth level, delegating children and overlays to `Child`.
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
        case let .vStack(alignment, spacing, children, overlays, style):
            VStack(alignment: alignment.swiftUI, spacing: CGFloat(spacing)) {
                ForEach(0..<children.count, id: \.self) { idx in
                    Child.render(node: children[idx], family: family)
                }
            }
            .overlay { overlayLayer(overlays) }
            .applyWidgetStyle(style)
            .applyWidgetInteractionAndLink(style)
        case let .hStack(alignment, spacing, children, overlays, style):
            HStack(alignment: alignment.swiftUI, spacing: CGFloat(spacing)) {
                ForEach(0..<children.count, id: \.self) { idx in
                    Child.render(node: children[idx], family: family)
                }
            }
            .overlay { overlayLayer(overlays) }
            .applyWidgetStyle(style)
            .applyWidgetInteractionAndLink(style)
        case let .zStack(alignment, children, overlays, style):
            ZStack(alignment: alignment.swiftUI) {
                ForEach(0..<children.count, id: \.self) { idx in
                    Child.render(node: children[idx], family: family)
                }
            }
            .overlay { overlayLayer(overlays) }
            .applyWidgetStyle(style)
            .applyWidgetInteractionAndLink(style)
        }
    }

    @ViewBuilder
    private func overlayLayer(_ overlays: [NveWidgetOverlayItem]) -> some View {
        ZStack {
            ForEach(0..<overlays.count, id: \.self) { idx in
                let item = overlays[idx]
                Child.render(node: item.node, family: family)
                    .applyPadding(item.insets)
                    .frame(
                        maxWidth: .infinity,
                        maxHeight: .infinity,
                        alignment: item.alignment.swiftUI
                    )
            }
        }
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
                .applyWidgetInteractionAndLink(style)
        case let .image(model, style):
            widgetImage(model: model, style: style)
                .applyWidgetStyle(style)
                .applyWidgetInteractionAndLink(style)
        case let .separator(color, thickness, vertical, style):
            separatorView(color: color, thickness: thickness, vertical: vertical)
                .applyWidgetStyle(style)
                .applyWidgetInteractionAndLink(style)
        case let .leaf(leaf, style):
            leafView(leaf, style: style)
                .applyWidgetStyle(style)
                .applyWidgetInteractionAndLink(style, skipAction: isToggleWithOwnAction(leaf))
        case .vStack, .hStack, .zStack:
            EmptyView()
        }
    }

    private func isToggleWithOwnAction(_ leaf: NveWidgetLeaf) -> Bool {
        if case .toggle(_, let action, _) = leaf {
            return action != nil
        }
        return false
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
                if action.opensApp {
                    NveToggleWidgetView(
                        model: model,
                        intent: NveWidgetOpenAppActionIntent(
                            descriptor: action,
                            toggleValue: action.toggleTargetValue ?? model.toggledTargetValue
                        ),
                        tintOverride: resolvedTint
                    )
                } else {
                    NveToggleWidgetView(
                        model: model,
                        intent: NveWidgetActionIntent(
                            descriptor: action,
                            toggleValue: action.toggleTargetValue ?? model.toggledTargetValue
                        ),
                        tintOverride: resolvedTint
                    )
                }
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
        if let thumb = model.predecodedThumbnail {
            let img = Image(decorative: thumb.cgImage, scale: CGFloat(thumb.scale))
                .resizable()
                .applyImageTint(model.tint)
            applyImageFit(img, fit: model.fit)
                .accessibilityLabel(model.alt)
        } else if let fileURL = NveWidgetImageDownsampler.resolveLocalFileURL(model.sourceUrl),
                  let cgImage = NveWidgetImageDownsampler.downsample(
                      fileURL: fileURL,
                      targetSizePt: NveWidgetImageDownsampler.resolveTargetSizePt(
                          size: style.size,
                          intrinsicWidth: model.intrinsicWidth,
                          intrinsicHeight: model.intrinsicHeight,
                          family: family
                      ),
                      scale: displayScale
                  )
        {
            let img = Image(decorative: cgImage, scale: displayScale)
                .resizable()
                .applyImageTint(model.tint)
            applyImageFit(img, fit: model.fit)
                .accessibilityLabel(model.alt)
        } else if !model.sourceUrl.isEmpty,
                  !model.sourceUrl.contains(":"),
                  !model.sourceUrl.hasPrefix("/")
        {
            let img = Image(model.sourceUrl)
                .resizable()
                .applyImageTint(model.tint)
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
}
#endif
