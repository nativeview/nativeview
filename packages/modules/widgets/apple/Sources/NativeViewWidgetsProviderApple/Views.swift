#if canImport(SwiftUI)
import Foundation
import NativeViewDateTextApple
import NativeViewGaugeApple
import NativeViewHost
import NativeViewMediaFit
import NativeViewProgressApple
import NativeViewSvgApple
import NativeViewToggleApple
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
public enum NvWidgetImageDownsampler {
    public static let minPixelCap: CGFloat = 32
    public static let maxPixelCap: CGFloat = 1_430

    /// Computes a finite, family-bounded target point size for an image node.
    public static func resolveTargetSizePt(
        size: NvWidgetSizeConstraint,
        intrinsicWidth: Int?,
        intrinsicHeight: Int?,
        family: NvWidgetFamily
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

/// Concrete root SwiftUI view for an eagerly lowered `NvWidgetScene`.
///
/// Hoists `.containerBackground(for: .widget)` and `.widgetURL(_:)` directly onto the concrete
/// root view to honor WidgetKit's archival requirements. When `animationRev` is supplied (such as
/// `context.state.rev` in a Live Activity), SwiftUI animates state updates across revisions while
/// preserving structural identity of keyed descendant nodes.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
public struct NvWidgetRootView: View {
    public nonisolated let scene: NvWidgetScene
    public nonisolated let renderInlineContainerBackground: Bool
    public nonisolated let animationRev: UInt64?

    public nonisolated init(
        scene: NvWidgetScene,
        renderInlineContainerBackground: Bool = false,
        animationRev: UInt64? = nil
    ) {
        self.scene = scene
        self.renderInlineContainerBackground = renderInlineContainerBackground
        self.animationRev = animationRev
    }

    public var body: some View {
        let rootStyle = scene.root.nodeStyle
        let useInlineBackground = renderInlineContainerBackground || scene.family.isDynamicIsland
        rootContent
            .applyRootBackground(
                scene.rootBackground,
                inlineFallback: useInlineBackground,
                isLiveActivity: scene.family.isLiveActivity
            )
            .applyOptionalAnimationRev(
                animationRev,
                durationMs: rootStyle?.animDurationMs ?? 0,
                curve: rootStyle?.animCurve ?? .default_
            )
            .applyOptionalWidgetURL(scene.family.isDynamicIsland ? nil : scene.widgetURL)
    }

    /// Resolves the determinate timer snapshot epoch for `NvProgressView` to avoid the iOS 27
    /// `WidgetRenderer_Default` interactive home-screen widget transition freeze, while keeping
    /// live ticking `ProgressView(timerInterval:)` countdown bars in interactive Live Activities.
    public nonisolated static func resolvedTimerProgressSnapshotEpochS(
        for scene: NvWidgetScene,
        fallbackNowEpochS: @autoclosure () -> Int64 = Int64(Date().timeIntervalSince1970)
    ) -> Int64? {
        guard !scene.family.isLiveActivity && scene.root.hasInteractiveControls else {
            return nil
        }
        return scene.effectiveEpochS ?? fallbackNowEpochS()
    }

    @ViewBuilder
    private var rootContent: some View {
        if scene.family.isAccessoryInline, let inline = scene.inlineContent {
            NvWidgetInlineView(content: inline)
        } else {
            let timerSnapshotEpochS = Self.resolvedTimerProgressSnapshotEpochS(for: scene)
            NvWidgetNodeView(
                node: scene.root,
                family: scene.family,
                timerProgressSnapshotEpochS: timerSnapshotEpochS,
                animationRev: animationRev,
                skipNodeAnimation: true,
                applyPresenceTransition: false
            )
            .applyOptionalNodeKey(scene.root.nodeKey)
            .applyWidgetPresenceTransition(scene.root.nodeStyle?.presenceTransition ?? .default_)
            .applyPadding(scene.rootBackground?.padding ?? .zero)
        }
    }
}

/// Concrete single-line view for `WidgetFamily.accessoryInline` (first icon + first text/dateText).
public struct NvWidgetInlineView: View {
    public nonisolated let content: NvWidgetInlineContent
    @Environment(\.colorScheme) private var colorScheme

    public nonisolated init(content: NvWidgetInlineContent) {
        self.content = content
    }

    public var body: some View {
        HStack(spacing: 4) {
            if let icon = content.icon {
                NvSvgPathView(
                    model: icon,
                    tintOverride: content.iconTint?.swiftUIColor(for: colorScheme)
                )
                .frame(width: 14, height: 14)
            }
            if let dateText = content.dateText {
                NvDateTextView(model: dateText)
            } else if !content.text.isEmpty {
                Text(content.text)
            }
        }
    }
}

/// Stable `ForEach` child identity preferring explicit `WidgetStyle::node_key` over a deterministic
/// structural fallback `(kind, index)` so SwiftUI preserves view identity across Live Activity updates.
public enum NvWidgetChildIdentity: Hashable, Sendable {
    case keyed(UInt64, occurrence: Int)
    case positional(kind: UInt8, index: Int)
}

internal struct NvWidgetKeyedNode: Identifiable {
    let id: NvWidgetChildIdentity
    let node: NvWidgetNode
}

internal struct NvWidgetKeyedOverlay: Identifiable {
    let id: NvWidgetChildIdentity
    let item: NvWidgetOverlayItem
}

/// Concrete recursive SwiftUI renderer for `NvWidgetNode` (zero `AnyView` type erasure).
///
/// Uses a single-level `@ViewBuilder` switch with stable `ForEach` child/overlay identities
/// (`NvWidgetChildIdentity`) while `NvWidgetRootView` applies `.id(nodeKey)` once at the root,
/// avoiding redundant nested `.id()` wrappers inside `ForEach`.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
public struct NvWidgetNodeView: View {
    public nonisolated let node: NvWidgetNode
    public nonisolated let family: NvWidgetFamily
    public nonisolated let timerProgressSnapshotEpochS: Int64?
    public nonisolated let animationRev: UInt64?
    public nonisolated let skipNodeAnimation: Bool
    public nonisolated let applyPresenceTransition: Bool

    public nonisolated init(
        node: NvWidgetNode,
        family: NvWidgetFamily = .systemMedium,
        timerProgressSnapshotEpochS: Int64? = nil,
        animationRev: UInt64? = nil,
        skipNodeAnimation: Bool = false,
        applyPresenceTransition: Bool = true
    ) {
        self.node = node
        self.family = family
        self.timerProgressSnapshotEpochS = timerProgressSnapshotEpochS
        self.animationRev = animationRev
        self.skipNodeAnimation = skipNodeAnimation
        self.applyPresenceTransition = applyPresenceTransition
    }

    public var body: some View {
        let transition = applyPresenceTransition ? (node.nodeStyle?.presenceTransition ?? .default_) : .default_
        nodeBody.applyWidgetPresenceTransition(transition)
    }

    @ViewBuilder
    private var nodeBody: some View {
        let nodeAnimRev = skipNodeAnimation ? nil : animationRev
        switch node {
        case .empty, .spacer, .text, .image, .separator, .leaf:
            NvWidgetLeafNodeView(
                node: node,
                family: family,
                timerProgressSnapshotEpochS: timerProgressSnapshotEpochS,
                animationRev: nodeAnimRev
            )
        case let .vStack(alignment, spacing, children, overlays, style):
            VStack(alignment: alignment.swiftUI, spacing: CGFloat(spacing)) {
                ForEach(Self.keyedChildren(children)) { child in
                    NvWidgetNodeView(
                        node: child.node,
                        family: family,
                        timerProgressSnapshotEpochS: timerProgressSnapshotEpochS,
                        animationRev: animationRev
                    )
                }
            }
            .applyOptionalOverlay(overlays) { overlayLayer($0) }
            .applyWidgetStyle(style, animationRev: nodeAnimRev)
            .applyWidgetInteractionAndLink(style, isLiveActivity: family.isLiveActivity)
        case let .hStack(alignment, spacing, children, overlays, style):
            HStack(alignment: alignment.swiftUI, spacing: CGFloat(spacing)) {
                ForEach(Self.keyedChildren(children)) { child in
                    NvWidgetNodeView(
                        node: child.node,
                        family: family,
                        timerProgressSnapshotEpochS: timerProgressSnapshotEpochS,
                        animationRev: animationRev
                    )
                }
            }
            .applyOptionalOverlay(overlays) { overlayLayer($0) }
            .applyWidgetStyle(style, animationRev: nodeAnimRev)
            .applyWidgetInteractionAndLink(style, isLiveActivity: family.isLiveActivity)
        case let .zStack(alignment, children, overlays, style):
            ZStack(alignment: alignment.swiftUI) {
                ForEach(Self.keyedChildren(children)) { child in
                    NvWidgetNodeView(
                        node: child.node,
                        family: family,
                        timerProgressSnapshotEpochS: timerProgressSnapshotEpochS,
                        animationRev: animationRev
                    )
                }
            }
            .applyOptionalOverlay(overlays) { overlayLayer($0) }
            .applyWidgetStyle(style, animationRev: nodeAnimRev)
            .applyWidgetInteractionAndLink(style, isLiveActivity: family.isLiveActivity)
        }
    }

    /// Computes stable, duplicate-safe identities for sibling nodes.
    public static func childIdentities(for children: [NvWidgetNode]) -> [NvWidgetChildIdentity] {
        var seen: [UInt64: Int] = [:]
        var out: [NvWidgetChildIdentity] = []
        out.reserveCapacity(children.count)
        for (idx, child) in children.enumerated() {
            let key = child.nodeKey
            if key != 0 {
                let occ = seen[key, default: 0]
                seen[key] = occ + 1
                out.append(.keyed(key, occurrence: occ))
            } else {
                out.append(.positional(kind: child.structuralKindTag, index: idx))
            }
        }
        return out
    }

    private static func keyedChildren(_ children: [NvWidgetNode]) -> [NvWidgetKeyedNode] {
        let ids = childIdentities(for: children)
        return zip(ids, children).map { NvWidgetKeyedNode(id: $0, node: $1) }
    }

    private static func keyedOverlays(_ overlays: [NvWidgetOverlayItem]) -> [NvWidgetKeyedOverlay] {
        let ids = childIdentities(for: overlays.map(\.node))
        return zip(ids, overlays).map { NvWidgetKeyedOverlay(id: $0, item: $1) }
    }

    @ViewBuilder
    private func overlayLayer(_ overlays: [NvWidgetOverlayItem]) -> some View {
        ZStack {
            ForEach(Self.keyedOverlays(overlays)) { entry in
                NvWidgetNodeView(
                    node: entry.item.node,
                    family: family,
                    timerProgressSnapshotEpochS: timerProgressSnapshotEpochS,
                    animationRev: animationRev,
                    applyPresenceTransition: false
                )
                .applyPadding(entry.item.insets)
                .frame(
                    maxWidth: .infinity,
                    maxHeight: .infinity,
                    alignment: entry.item.alignment.swiftUI
                )
                .applyWidgetPresenceTransition(entry.item.node.nodeStyle?.presenceTransition ?? .default_)
            }
        }
    }
}

/// Concrete terminal leaf renderer for non-container widget nodes.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
public struct NvWidgetLeafNodeView: View {
    public nonisolated let node: NvWidgetNode
    public nonisolated let family: NvWidgetFamily
    public nonisolated let timerProgressSnapshotEpochS: Int64?
    public nonisolated let animationRev: UInt64?

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.displayScale) private var displayScale

    public nonisolated init(
        node: NvWidgetNode,
        family: NvWidgetFamily,
        timerProgressSnapshotEpochS: Int64? = nil,
        animationRev: UInt64? = nil
    ) {
        self.node = node
        self.family = family
        self.timerProgressSnapshotEpochS = timerProgressSnapshotEpochS
        self.animationRev = animationRev
    }

    public var body: some View {
        switch node {
        case .empty:
            EmptyView()
        case .spacer(let minLength):
            Spacer(minLength: minLength.map { CGFloat($0) })
        case let .text(content, textStyle, style):
            styledText(content, textStyle: textStyle)
                .applyWidgetStyle(style, animationRev: animationRev)
                .applyWidgetInteractionAndLink(style, isLiveActivity: family.isLiveActivity)
        case let .image(model, style):
            widgetImage(model: model, style: style)
                .applyWidgetStyle(style, animationRev: animationRev)
                .applyWidgetInteractionAndLink(style, isLiveActivity: family.isLiveActivity)
        case let .separator(color, thickness, vertical, style):
            separatorView(color: color, thickness: thickness, vertical: vertical)
                .applyWidgetStyle(style, animationRev: animationRev)
                .applyWidgetInteractionAndLink(style, isLiveActivity: family.isLiveActivity)
        case let .leaf(leaf, style):
            leafView(leaf, style: style)
                .applyWidgetStyle(style, animationRev: animationRev)
                .applyWidgetInteractionAndLink(
                    style,
                    skipAction: isToggleWithOwnAction(leaf),
                    isLiveActivity: family.isLiveActivity
                )
        case .vStack, .hStack, .zStack:
            EmptyView()
        }
    }

    private func isToggleWithOwnAction(_ leaf: NvWidgetLeaf) -> Bool {
        if case .toggle(_, let action, _) = leaf {
            return action != nil
        }
        return false
    }

    @ViewBuilder
    private func styledText(
        _ content: String,
        textStyle: NvWidgetTextStyle
    ) -> some View {
        let base = Text(content)
            .font(.system(size: CGFloat(textStyle.fontSize), weight: nvWidgetFontWeight(textStyle.fontWeight)))
            .italic(textStyle.italic)
            .underline(textStyle.underline)
            .strikethrough(textStyle.strikethrough)
            .lineLimit(textStyle.maxLines)
            .multilineTextAlignment(nvWidgetTextAlignment(textStyle.textAlign))
        if let color = textStyle.color {
            base.foregroundStyle(color)
        } else {
            base
        }
    }

    @ViewBuilder
    private func separatorView(color: NvWidgetColor?, thickness: Float, vertical: Bool) -> some View {
        let shape = Rectangle().fill(color ?? .system(.borderSubtle))
        if vertical {
            shape.frame(width: CGFloat(thickness))
        } else {
            shape.frame(height: CGFloat(thickness))
        }
    }

    @ViewBuilder
    private func leafView(_ leaf: NvWidgetLeaf, style: NvWidgetNodeStyle) -> some View {
        switch leaf {
        case let .svg(model, tintOverride):
            NvSvgPathView(
                model: model,
                tintOverride: tintOverride?.swiftUIColor(for: colorScheme)
            )
            .applyViewAccentMode(style.imageAccentMode)
        case let .gauge(model, tintOverride):
            NvGaugeView(
                model: model,
                density: family.isAccessory ? .accessory : .standard,
                tintOverride: tintOverride?.swiftUIColor(for: colorScheme)
            )
        case let .progress(model, tintOverride):
            NvProgressView(
                model: model,
                tintOverride: tintOverride?.swiftUIColor(for: colorScheme),
                snapshotEpochS: timerProgressSnapshotEpochS
            )
        case let .dateText(model, textStyle):
            let base = NvDateTextView(model: model)
                .font(.system(size: CGFloat(textStyle.fontSize), weight: nvWidgetFontWeight(textStyle.fontWeight)))
                .lineLimit(textStyle.maxLines)
                .multilineTextAlignment(nvWidgetTextAlignment(textStyle.textAlign))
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
                    NvToggleWidgetView(
                        model: model,
                        intent: NvWidgetOpenAppActionIntent(
                            descriptor: action,
                            toggleValue: action.toggleTargetValue ?? model.toggledTargetValue
                        ),
                        tintOverride: resolvedTint
                    )
                } else {
                    #if canImport(ActivityKit) && os(iOS)
                    if family.isLiveActivity {
                        NvToggleWidgetView(
                            model: model,
                            intent: NvLiveActivityActionIntent(
                                descriptor: action,
                                toggleValue: action.toggleTargetValue ?? model.toggledTargetValue
                            ),
                            tintOverride: resolvedTint
                        )
                    } else {
                        NvToggleWidgetView(
                            model: model,
                            intent: NvWidgetActionIntent(
                                descriptor: action,
                                toggleValue: action.toggleTargetValue ?? model.toggledTargetValue
                            ),
                            tintOverride: resolvedTint
                        )
                    }
                    #else
                    NvToggleWidgetView(
                        model: model,
                        intent: NvWidgetActionIntent(
                            descriptor: action,
                            toggleValue: action.toggleTargetValue ?? model.toggledTargetValue
                        ),
                        tintOverride: resolvedTint
                    )
                    #endif
                }
            } else {
                NvToggleDisplayView(model: model, tintOverride: resolvedTint)
            }
            #else
            NvToggleDisplayView(model: model, tintOverride: resolvedTint)
            #endif
        }
    }

    @ViewBuilder
    private func widgetImage(model: NvWidgetImageModel, style: NvWidgetNodeStyle) -> some View {
        #if canImport(ImageIO) && canImport(CoreGraphics)
        if let thumb = model.predecodedThumbnail {
            let img = Image(decorative: thumb.cgImage, scale: CGFloat(thumb.scale))
                .resizable()
                .applyImageTint(model.tint)
            applyImageFit(img, fit: model.fit)
                .accessibilityLabel(model.alt)
        } else if let fileURL = NvWidgetImageDownsampler.resolveLocalFileURL(model.sourceUrl),
                  let cgImage = NvWidgetImageDownsampler.downsample(
                      fileURL: fileURL,
                      targetSizePt: NvWidgetImageDownsampler.resolveTargetSizePt(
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
    private func applyImageFit<V: View>(_ image: V, fit: NativeViewMediaFit.NvImageFit) -> some View {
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
