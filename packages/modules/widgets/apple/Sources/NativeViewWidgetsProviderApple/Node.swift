import Foundation
import NativeViewGlassApple
import NativeViewDateTextApple
import NativeViewGaugeApple
import NativeViewHost
import NativeViewMediaFit
import NativeViewProgressApple
import NativeViewSvgApple
import NativeViewToggleApple
#if canImport(CoreGraphics)
import CoreGraphics
#endif

/// Four-edge layout insets in points (`Sendable`, detached from `SceneReader`).
public struct NvWidgetEdgeInsets: Hashable, Sendable {
    public var top: Float
    public var leading: Float
    public var bottom: Float
    public var trailing: Float

    public static let zero = NvWidgetEdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 0)

    public init(top: Float = 0, leading: Float = 0, bottom: Float = 0, trailing: Float = 0) {
        self.top = top
        self.leading = leading
        self.bottom = bottom
        self.trailing = trailing
    }

    public var isZero: Bool {
        top == 0 && leading == 0 && bottom == 0 && trailing == 0
    }
}

/// 2D alignment for `ZStack` and `.overlay(alignment:)` corner badges.
public enum NvWidgetAlignment: Hashable, Sendable {
    case topLeading
    case top
    case topTrailing
    case leading
    case center
    case trailing
    case bottomLeading
    case bottom
    case bottomTrailing
}

/// Cross-axis alignment for `VStack`.
public enum NvWidgetHorizontalAlignment: Hashable, Sendable {
    case leading
    case center
    case trailing
}

/// Cross-axis alignment for `HStack`.
public enum NvWidgetVerticalAlignment: Hashable, Sendable {
    case top
    case center
    case bottom
    case firstTextBaseline
}

/// Explicit sizing constraints lowered from `nv.layout`.
public struct NvWidgetSizeConstraint: Hashable, Sendable {
    public var width: Float?
    public var height: Float?
    public var minWidth: Float?
    public var minHeight: Float?
    public var maxWidth: Float?
    public var maxHeight: Float?
    public var fillWidth: Bool
    public var fillHeight: Bool
    public var flexGrow: Float
    public var flexBasis: Float?
    public var aspectRatio: Float?

    public static let none = NvWidgetSizeConstraint()

    public init(
        width: Float? = nil,
        height: Float? = nil,
        minWidth: Float? = nil,
        minHeight: Float? = nil,
        maxWidth: Float? = nil,
        maxHeight: Float? = nil,
        fillWidth: Bool = false,
        fillHeight: Bool = false,
        flexGrow: Float = 0,
        flexBasis: Float? = nil,
        aspectRatio: Float? = nil
    ) {
        self.width = width
        self.height = height
        self.minWidth = minWidth
        self.minHeight = minHeight
        self.maxWidth = maxWidth
        self.maxHeight = maxHeight
        self.fillWidth = fillWidth
        self.fillHeight = fillHeight
        self.flexGrow = flexGrow
        self.flexBasis = flexBasis
        self.aspectRatio = aspectRatio
    }

    public var isUnconstrained: Bool {
        width == nil && height == nil
            && minWidth == nil && minHeight == nil
            && maxWidth == nil && maxHeight == nil
            && !fillWidth && !fillHeight
            && flexGrow == 0 && flexBasis == nil && aspectRatio == nil
    }
}

/// Decoded `nv.widget.action` descriptor ready to pass to `NvWidgetActionIntent`.
public struct NvWidgetActionDescriptor: Hashable, Sendable {
    public var actionId: UInt64
    public var schemaHash: UInt64
    public var flags: UInt32
    public var codec: NvWidgetsTables.Values.WidgetActionCodec
    public var route: String
    /// Canonical Base64 encoding of the unpadded `WidgetActionPayload` bytes.
    public var payloadB64: String
    /// Pre-computed target boolean (`!checked`) when attached to a `nv.toggle` node.
    public var toggleTargetValue: Bool?

    public init(
        actionId: UInt64,
        schemaHash: UInt64,
        flags: UInt32 = 0,
        codec: NvWidgetsTables.Values.WidgetActionCodec = .nvCodec,
        route: String = "",
        payloadB64: String = "",
        toggleTargetValue: Bool? = nil
    ) {
        self.actionId = actionId
        self.schemaHash = schemaHash
        self.flags = flags
        self.codec = codec
        self.route = route
        self.payloadB64 = payloadB64
        self.toggleTargetValue = toggleTargetValue
    }

    public var takesToggleBool: Bool { (flags & NvWidgetActionFlags.takesToggleBool) != 0 }
    public var opensApp: Bool { (flags & NvWidgetActionFlags.opensApp) != 0 }
}

/// Box, visual, interaction, and `nv.widget.style` properties attached to a lowered widget node.
public struct NvWidgetNodeStyle: Hashable, Sendable {
    public var background: NvWidgetColor?
    public var backgroundFill: NvBackgroundFillView?
    /// Painted as they are: finite lengths and a blur of at least 0, as `NvBoxShadowsView.decode` yields.
    public var boxShadows: [NvBoxShadow]
    public var transform: NvTransform2D?
    public var glassSurface: NvGlassProps?
    public var borderColor: NvWidgetColor?
    public var borderWidth: Float
    public var cornerRadius: Float
    public var opacity: Float
    public var padding: NvWidgetEdgeInsets
    public var margin: NvWidgetEdgeInsets
    public var size: NvWidgetSizeConstraint
    public var accentable: Bool
    public var privacySensitive: Bool
    public var containerRelativeShape: Bool
    public var monospacedDigit: Bool
    public var imageAccentMode: NvWidgetsTables.Values.ImageAccentMode
    public var contentTransition: NvWidgetsTables.Values.WidgetContentTransition
    public var presenceTransition: NvWidgetsTables.Values.WidgetPresenceTransition
    public var animDurationMs: UInt16
    public var animCurve: NvWidgetsTables.Values.WidgetAnimCurve
    public var nodeKey: UInt64
    public var accessibilityLabel: String?
    public var action: NvWidgetActionDescriptor?
    public var disabled: Bool
    public var linkURL: URL?

    public static let empty = NvWidgetNodeStyle()

    public init(
        background: NvWidgetColor? = nil,
        backgroundFill: NvBackgroundFillView? = nil,
        boxShadows: [NvBoxShadow] = [],
        transform: NvTransform2D? = nil,
        glassSurface: NvGlassProps? = nil,
        borderColor: NvWidgetColor? = nil,
        borderWidth: Float = 0,
        cornerRadius: Float = 0,
        opacity: Float = 1,
        padding: NvWidgetEdgeInsets = .zero,
        margin: NvWidgetEdgeInsets = .zero,
        size: NvWidgetSizeConstraint = .none,
        accentable: Bool = false,
        privacySensitive: Bool = false,
        containerRelativeShape: Bool = false,
        monospacedDigit: Bool = false,
        imageAccentMode: NvWidgetsTables.Values.ImageAccentMode = .auto,
        contentTransition: NvWidgetsTables.Values.WidgetContentTransition = .default_,
        presenceTransition: NvWidgetsTables.Values.WidgetPresenceTransition = .default_,
        animDurationMs: UInt16 = 0,
        animCurve: NvWidgetsTables.Values.WidgetAnimCurve = .default_,
        nodeKey: UInt64 = 0,
        accessibilityLabel: String? = nil,
        action: NvWidgetActionDescriptor? = nil,
        disabled: Bool = false,
        linkURL: URL? = nil
    ) {
        self.background = background
        self.backgroundFill = backgroundFill
        self.boxShadows = boxShadows
        self.transform = transform
        self.glassSurface = glassSurface
        self.borderColor = borderColor
        self.borderWidth = borderWidth
        self.cornerRadius = cornerRadius
        self.opacity = opacity
        self.padding = padding
        self.margin = margin
        self.size = size
        self.accentable = accentable
        self.privacySensitive = privacySensitive
        self.containerRelativeShape = containerRelativeShape
        self.monospacedDigit = monospacedDigit
        self.imageAccentMode = imageAccentMode
        self.contentTransition = contentTransition
        self.presenceTransition = presenceTransition
        self.animDurationMs = min(animDurationMs, NvWidgetStyleFlags.maxAnimDurationMs)
        self.animCurve = animCurve
        self.nodeKey = nodeKey
        self.accessibilityLabel = accessibilityLabel
        self.action = action
        self.disabled = disabled
        self.linkURL = linkURL
    }

    /// `true` when this node contributes no visual, spacing, sizing, interaction, identity, or
    /// widget-style decoration and can be safely elided if it wraps a single child.
    public var isTransparentWrapper: Bool {
        background == nil
            && backgroundFill == nil
            && boxShadows.isEmpty
            && transform == nil
            && glassSurface == nil
            && (borderWidth <= 0 || borderColor == nil)
            && cornerRadius <= 0
            && opacity >= 0.999
            && padding.isZero
            && margin.isZero
            && size.isUnconstrained
            && !accentable
            && !privacySensitive
            && !containerRelativeShape
            && !monospacedDigit
            && contentTransition == .default_
            && presenceTransition == .default_
            && animDurationMs == 0
            && animCurve == .default_
            && nodeKey == 0
            && accessibilityLabel == nil
            && action == nil
            && !disabled
            && linkURL == nil
    }
}

/// Resolved typography styling for `Text` and `DateText` leaves.
public struct NvWidgetTextStyle: Hashable, Sendable {
    public var color: NvWidgetColor?
    public var fontSize: Float
    public var fontWeight: UInt16
    public var italic: Bool
    public var maxLines: Int?
    public var textAlign: NvTextAlign
    public var underline: Bool
    public var strikethrough: Bool

    public static let `default` = NvWidgetTextStyle()

    public init(
        color: NvWidgetColor? = nil,
        fontSize: Float = 14,
        fontWeight: UInt16 = 400,
        italic: Bool = false,
        maxLines: Int? = nil,
        textAlign: NvTextAlign = .start,
        underline: Bool = false,
        strikethrough: Bool = false
    ) {
        self.color = color
        self.fontSize = fontSize
        self.fontWeight = fontWeight
        self.italic = italic
        self.maxLines = maxLines
        self.textAlign = textAlign
        self.underline = underline
        self.strikethrough = strikethrough
    }
}

/// Bounded thumbnail pre-decoded during timeline lowering so `View.body` performs zero disk I/O.
public struct NvWidgetDecodedThumbnail: Hashable, Sendable {
    #if canImport(CoreGraphics)
    public let cgImage: CGImage
    public let pixelWidth: Int
    public let pixelHeight: Int
    #endif
    public let scale: Double
    public let maxPixel: Int

    #if canImport(CoreGraphics)
    public init(cgImage: CGImage, scale: Double, maxPixel: Int) {
        self.cgImage = cgImage
        self.pixelWidth = cgImage.width
        self.pixelHeight = cgImage.height
        self.scale = scale
        self.maxPixel = maxPixel
    }

    public static func == (lhs: NvWidgetDecodedThumbnail, rhs: NvWidgetDecodedThumbnail) -> Bool {
        lhs.pixelWidth == rhs.pixelWidth
            && lhs.pixelHeight == rhs.pixelHeight
            && lhs.scale == rhs.scale
            && lhs.maxPixel == rhs.maxPixel
    }

    public func hash(into hasher: inout Hasher) {
        hasher.combine(pixelWidth)
        hasher.combine(pixelHeight)
        hasher.combine(scale)
        hasher.combine(maxPixel)
    }
    #endif
}

/// Decoded `nv.image` model (file/App Group URL or asset reference; zero inline raster bitmaps).
public struct NvWidgetImageModel: Hashable, Sendable {
    public var sourceUrl: String
    public var alt: String
    public var fit: NativeViewMediaFit.NvImageFit
    public var tint: NvWidgetColor?
    public var intrinsicWidth: Int?
    public var intrinsicHeight: Int?
    public var predecodedThumbnail: NvWidgetDecodedThumbnail?

    public init(
        sourceUrl: String,
        alt: String = "",
        fit: NativeViewMediaFit.NvImageFit = .cover,
        tint: NvWidgetColor? = nil,
        intrinsicWidth: Int? = nil,
        intrinsicHeight: Int? = nil,
        predecodedThumbnail: NvWidgetDecodedThumbnail? = nil
    ) {
        self.sourceUrl = sourceUrl
        self.alt = alt
        self.fit = fit
        self.tint = tint
        self.intrinsicWidth = intrinsicWidth
        self.intrinsicHeight = intrinsicHeight
        self.predecodedThumbnail = predecodedThumbnail
    }
}

/// Decoded primitive module leaf produced by an adapter in `NvWidgetSceneLowerer.adapters`.
public enum NvWidgetLeaf: Hashable, Sendable {
    case svg(NvSvgModel, tintOverride: NvWidgetColor?)
    case gauge(NvGaugeModel, tintOverride: NvWidgetColor?)
    case progress(NvProgressModel, tintOverride: NvWidgetColor?)
    case dateText(NvDateTextModel, textStyle: NvWidgetTextStyle)
    case toggle(NvToggleModel, action: NvWidgetActionDescriptor?, tintOverride: NvWidgetColor?)
}

/// One `Position::Absolute` corner badge layered via `.overlay(alignment:)` on a mixed flow container.
public struct NvWidgetOverlayItem: Equatable, Sendable {
    public var alignment: NvWidgetAlignment
    public var insets: NvWidgetEdgeInsets
    public var node: NvWidgetNode

    public init(
        alignment: NvWidgetAlignment,
        insets: NvWidgetEdgeInsets = .zero,
        node: NvWidgetNode
    ) {
        self.alignment = alignment
        self.insets = insets
        self.node = node
    }
}

/// Eagerly lowered, `Sendable` widget view tree completely detached from `SceneReader`.
///
/// Overlays, interactive `Button` actions, and `Link` destinations live directly on container/leaf
/// payloads so arbitrarily nested `NodeStore` trees render cleanly without truncation.
public indirect enum NvWidgetNode: Equatable, Sendable {
    case empty
    case spacer(minLength: Float?)
    case vStack(
        alignment: NvWidgetHorizontalAlignment,
        spacing: Float,
        children: [NvWidgetNode],
        overlays: [NvWidgetOverlayItem],
        style: NvWidgetNodeStyle
    )
    case hStack(
        alignment: NvWidgetVerticalAlignment,
        spacing: Float,
        children: [NvWidgetNode],
        overlays: [NvWidgetOverlayItem],
        style: NvWidgetNodeStyle
    )
    case zStack(
        alignment: NvWidgetAlignment,
        children: [NvWidgetNode],
        overlays: [NvWidgetOverlayItem],
        style: NvWidgetNodeStyle
    )
    case text(String, textStyle: NvWidgetTextStyle, style: NvWidgetNodeStyle)
    case image(NvWidgetImageModel, style: NvWidgetNodeStyle)
    case separator(color: NvWidgetColor?, thickness: Float, vertical: Bool, style: NvWidgetNodeStyle)
    case leaf(NvWidgetLeaf, style: NvWidgetNodeStyle)

    /// Attached node style, or `nil` for `.empty` / `.spacer`.
    public var nodeStyle: NvWidgetNodeStyle? {
        switch self {
        case .empty, .spacer:
            return nil
        case let .vStack(_, _, _, _, style),
             let .hStack(_, _, _, _, style),
             let .zStack(_, _, _, style),
             let .text(_, _, style),
             let .image(_, style),
             let .separator(_, _, _, style),
             let .leaf(_, style):
            return style
        }
    }

    /// Explicit stable structural identity key from `WidgetStyle::node_key` (`0` when unset).
    public var nodeKey: UInt64 {
        nodeStyle?.nodeKey ?? 0
    }

    /// Deterministic structural tag distinguishing node variants for fallback `ForEach` identity.
    internal var structuralKindTag: UInt8 {
        switch self {
        case .empty: return 0
        case .spacer: return 1
        case .vStack: return 2
        case .hStack: return 3
        case .zStack: return 4
        case .text: return 5
        case .image: return 6
        case .separator: return 7
        case .leaf: return 8
        }
    }

    /// `true` when this node or any descendant/overlay carries an interactive `AppIntent` action.
    public var hasInteractiveControls: Bool {
        switch self {
        case .empty, .spacer:
            return false
        case let .vStack(_, _, children, overlays, style),
             let .hStack(_, _, children, overlays, style),
             let .zStack(_, children, overlays, style):
            return style.action != nil
                || children.contains(where: \.hasInteractiveControls)
                || overlays.contains { $0.node.hasInteractiveControls }
        case let .text(_, _, style),
             let .image(_, style),
             let .separator(_, _, _, style):
            return style.action != nil
        case let .leaf(leaf, style):
            if style.action != nil {
                return true
            }
            if case let .toggle(_, action, _) = leaf {
                return action != nil
            }
            return false
        }
    }
}

/// Root `Card` background & padding hoisted out to `.containerBackground(for: .widget)`.
public struct NvWidgetRootBackground: Hashable, Sendable {
    public var background: NvWidgetColor?
    public var backgroundFill: NvBackgroundFillView?
    public var glassSurface: NvGlassProps?
    public var padding: NvWidgetEdgeInsets
    public var borderColor: NvWidgetColor?
    public var borderWidth: Float
    public var cornerRadius: Float
    public var containerRelativeShape: Bool

    public init(
        background: NvWidgetColor? = nil,
        backgroundFill: NvBackgroundFillView? = nil,
        glassSurface: NvGlassProps? = nil,
        padding: NvWidgetEdgeInsets = .zero,
        borderColor: NvWidgetColor? = nil,
        borderWidth: Float = 0,
        cornerRadius: Float = 0,
        containerRelativeShape: Bool = false
    ) {
        self.background = background
        self.backgroundFill = backgroundFill
        self.glassSurface = glassSurface
        self.padding = padding
        self.borderColor = borderColor
        self.borderWidth = borderWidth
        self.cornerRadius = cornerRadius
        self.containerRelativeShape = containerRelativeShape
    }

    /// `true` when this root background paints a fill, gradient, blur material, or border.
    public var hasVisibleSurface: Bool {
        background != nil
            || backgroundFill != nil
            || glassSurface != nil
            || (borderWidth > 0 && borderColor != nil)
    }
}

/// Extracted single-line icon + text content for `WidgetFamily.accessoryInline`.
public struct NvWidgetInlineContent: Hashable, Sendable {
    public var icon: NvSvgModel?
    public var iconTint: NvWidgetColor?
    public var text: String
    public var dateText: NvDateTextModel?

    public init(
        icon: NvSvgModel? = nil,
        iconTint: NvWidgetColor? = nil,
        text: String = "",
        dateText: NvDateTextModel? = nil
    ) {
        self.icon = icon
        self.iconTint = iconTint
        self.text = text
        self.dateText = dateText
    }
}

/// Complete eagerly lowered widget entry ready for SwiftUI archival (zero pointers into Rust).
public struct NvWidgetScene: Equatable, Sendable {
    public var family: NvWidgetFamily
    public var rootBackground: NvWidgetRootBackground?
    public var widgetURL: URL?
    public var inlineContent: NvWidgetInlineContent?
    public var root: NvWidgetNode
    public var effectiveEpochS: Int64?

    public init(
        family: NvWidgetFamily,
        rootBackground: NvWidgetRootBackground? = nil,
        widgetURL: URL? = nil,
        inlineContent: NvWidgetInlineContent? = nil,
        root: NvWidgetNode = .empty,
        effectiveEpochS: Int64? = nil
    ) {
        self.family = family
        self.rootBackground = rootBackground
        self.widgetURL = widgetURL
        self.inlineContent = inlineContent
        self.root = root
        self.effectiveEpochS = effectiveEpochS
    }
}
