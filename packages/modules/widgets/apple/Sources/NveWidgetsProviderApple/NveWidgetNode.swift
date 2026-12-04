import Foundation
import NveDateTextApple
import NveGaugeApple
import NveHost
import NveMediaFit
import NveProgressApple
import NveSvgApple
import NveToggleApple
#if canImport(CoreGraphics)
import CoreGraphics
#endif

/// Four-edge layout insets in points (`Sendable`, detached from `SceneReader`).
public struct NveWidgetEdgeInsets: Hashable, Sendable {
    public var top: Float
    public var leading: Float
    public var bottom: Float
    public var trailing: Float

    public static let zero = NveWidgetEdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 0)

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
public enum NveWidgetAlignment: Hashable, Sendable {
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
public enum NveWidgetHorizontalAlignment: Hashable, Sendable {
    case leading
    case center
    case trailing
}

/// Cross-axis alignment for `HStack`.
public enum NveWidgetVerticalAlignment: Hashable, Sendable {
    case top
    case center
    case bottom
    case firstTextBaseline
}

/// Explicit sizing constraints lowered from `nve.layout`.
public struct NveWidgetSizeConstraint: Hashable, Sendable {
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

    public static let none = NveWidgetSizeConstraint()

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

/// Decoded `nve.widget.action` descriptor ready to pass to `NveWidgetActionIntent`.
public struct NveWidgetActionDescriptor: Hashable, Sendable {
    public var actionId: UInt64
    public var schemaHash: UInt64
    public var flags: UInt32
    public var codec: NveWidgetsTables.Values.WidgetActionCodec
    public var route: String
    /// Canonical Base64 encoding of the unpadded `WidgetActionPayload` bytes.
    public var payloadB64: String
    /// Pre-computed target boolean (`!checked`) when attached to a `nve.toggle` node.
    public var toggleTargetValue: Bool?

    public init(
        actionId: UInt64,
        schemaHash: UInt64,
        flags: UInt32 = 0,
        codec: NveWidgetsTables.Values.WidgetActionCodec = .nveCodec,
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

    public var takesToggleBool: Bool { (flags & NveWidgetActionFlags.takesToggleBool) != 0 }
    public var opensApp: Bool { (flags & NveWidgetActionFlags.opensApp) != 0 }
}

/// Box, visual, interaction, and `nve.widget.style` properties attached to a lowered widget node.
public struct NveWidgetNodeStyle: Hashable, Sendable {
    public var background: NveWidgetColor?
    public var borderColor: NveWidgetColor?
    public var borderWidth: Float
    public var cornerRadius: Float
    public var opacity: Float
    public var padding: NveWidgetEdgeInsets
    public var margin: NveWidgetEdgeInsets
    public var size: NveWidgetSizeConstraint
    public var accentable: Bool
    public var privacySensitive: Bool
    public var containerRelativeShape: Bool
    public var imageAccentMode: NveWidgetsTables.Values.ImageAccentMode
    public var accessibilityLabel: String?
    public var action: NveWidgetActionDescriptor?
    public var disabled: Bool
    public var linkURL: URL?

    public static let empty = NveWidgetNodeStyle()

    public init(
        background: NveWidgetColor? = nil,
        borderColor: NveWidgetColor? = nil,
        borderWidth: Float = 0,
        cornerRadius: Float = 0,
        opacity: Float = 1,
        padding: NveWidgetEdgeInsets = .zero,
        margin: NveWidgetEdgeInsets = .zero,
        size: NveWidgetSizeConstraint = .none,
        accentable: Bool = false,
        privacySensitive: Bool = false,
        containerRelativeShape: Bool = false,
        imageAccentMode: NveWidgetsTables.Values.ImageAccentMode = .auto,
        accessibilityLabel: String? = nil,
        action: NveWidgetActionDescriptor? = nil,
        disabled: Bool = false,
        linkURL: URL? = nil
    ) {
        self.background = background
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
        self.imageAccentMode = imageAccentMode
        self.accessibilityLabel = accessibilityLabel
        self.action = action
        self.disabled = disabled
        self.linkURL = linkURL
    }

    /// `true` when this node contributes no visual, spacing, sizing, interaction, or widget-style
    /// decoration and can be safely elided if it wraps a single child.
    public var isTransparentWrapper: Bool {
        background == nil
            && (borderWidth <= 0 || borderColor == nil)
            && cornerRadius <= 0
            && opacity >= 0.999
            && padding.isZero
            && margin.isZero
            && size.isUnconstrained
            && !accentable
            && !privacySensitive
            && !containerRelativeShape
            && accessibilityLabel == nil
            && action == nil
            && !disabled
            && linkURL == nil
    }
}

/// Resolved typography styling for `Text` and `DateText` leaves.
public struct NveWidgetTextStyle: Hashable, Sendable {
    public var color: NveWidgetColor?
    public var fontSize: Float
    public var fontWeight: UInt16
    public var italic: Bool
    public var maxLines: Int?
    public var textAlign: NveTextAlign
    public var underline: Bool
    public var strikethrough: Bool

    public static let `default` = NveWidgetTextStyle()

    public init(
        color: NveWidgetColor? = nil,
        fontSize: Float = 14,
        fontWeight: UInt16 = 400,
        italic: Bool = false,
        maxLines: Int? = nil,
        textAlign: NveTextAlign = .start,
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
public struct NveWidgetDecodedThumbnail: Hashable, Sendable {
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

    public static func == (lhs: NveWidgetDecodedThumbnail, rhs: NveWidgetDecodedThumbnail) -> Bool {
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

/// Decoded `nve.image` model (file/App Group URL or asset reference; zero inline raster bitmaps).
public struct NveWidgetImageModel: Hashable, Sendable {
    public var sourceUrl: String
    public var alt: String
    public var fit: NveMediaFit.NveImageFit
    public var tint: NveWidgetColor?
    public var intrinsicWidth: Int?
    public var intrinsicHeight: Int?
    public var predecodedThumbnail: NveWidgetDecodedThumbnail?

    public init(
        sourceUrl: String,
        alt: String = "",
        fit: NveMediaFit.NveImageFit = .cover,
        tint: NveWidgetColor? = nil,
        intrinsicWidth: Int? = nil,
        intrinsicHeight: Int? = nil,
        predecodedThumbnail: NveWidgetDecodedThumbnail? = nil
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

/// Decoded primitive module leaf produced by an adapter in `NveWidgetSceneLowerer.adapters`.
public enum NveWidgetLeaf: Hashable, Sendable {
    case svg(NveSvgModel, tintOverride: NveWidgetColor?)
    case gauge(NveGaugeModel, tintOverride: NveWidgetColor?)
    case progress(NveProgressModel, tintOverride: NveWidgetColor?)
    case dateText(NveDateTextModel, textStyle: NveWidgetTextStyle)
    case toggle(NveToggleModel, action: NveWidgetActionDescriptor?, tintOverride: NveWidgetColor?)
}

/// One `Position::Absolute` corner badge layered via `.overlay(alignment:)` on a mixed flow container.
public struct NveWidgetOverlayItem: Equatable, Sendable {
    public var alignment: NveWidgetAlignment
    public var insets: NveWidgetEdgeInsets
    public var node: NveWidgetNode

    public init(
        alignment: NveWidgetAlignment,
        insets: NveWidgetEdgeInsets = .zero,
        node: NveWidgetNode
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
public indirect enum NveWidgetNode: Equatable, Sendable {
    case empty
    case spacer(minLength: Float?)
    case vStack(
        alignment: NveWidgetHorizontalAlignment,
        spacing: Float,
        children: [NveWidgetNode],
        overlays: [NveWidgetOverlayItem],
        style: NveWidgetNodeStyle
    )
    case hStack(
        alignment: NveWidgetVerticalAlignment,
        spacing: Float,
        children: [NveWidgetNode],
        overlays: [NveWidgetOverlayItem],
        style: NveWidgetNodeStyle
    )
    case zStack(
        alignment: NveWidgetAlignment,
        children: [NveWidgetNode],
        overlays: [NveWidgetOverlayItem],
        style: NveWidgetNodeStyle
    )
    case text(String, textStyle: NveWidgetTextStyle, style: NveWidgetNodeStyle)
    case image(NveWidgetImageModel, style: NveWidgetNodeStyle)
    case separator(color: NveWidgetColor?, thickness: Float, vertical: Bool, style: NveWidgetNodeStyle)
    case leaf(NveWidgetLeaf, style: NveWidgetNodeStyle)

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
public struct NveWidgetRootBackground: Hashable, Sendable {
    public var background: NveWidgetColor?
    public var padding: NveWidgetEdgeInsets
    public var borderColor: NveWidgetColor?
    public var borderWidth: Float
    public var cornerRadius: Float
    public var containerRelativeShape: Bool

    public init(
        background: NveWidgetColor? = nil,
        padding: NveWidgetEdgeInsets = .zero,
        borderColor: NveWidgetColor? = nil,
        borderWidth: Float = 0,
        cornerRadius: Float = 0,
        containerRelativeShape: Bool = false
    ) {
        self.background = background
        self.padding = padding
        self.borderColor = borderColor
        self.borderWidth = borderWidth
        self.cornerRadius = cornerRadius
        self.containerRelativeShape = containerRelativeShape
    }
}

/// Extracted single-line icon + text content for `WidgetFamily.accessoryInline`.
public struct NveWidgetInlineContent: Hashable, Sendable {
    public var icon: NveSvgModel?
    public var iconTint: NveWidgetColor?
    public var text: String
    public var dateText: NveDateTextModel?

    public init(
        icon: NveSvgModel? = nil,
        iconTint: NveWidgetColor? = nil,
        text: String = "",
        dateText: NveDateTextModel? = nil
    ) {
        self.icon = icon
        self.iconTint = iconTint
        self.text = text
        self.dateText = dateText
    }
}

/// Complete eagerly lowered widget entry ready for SwiftUI archival (zero pointers into Rust).
public struct NveWidgetScene: Equatable, Sendable {
    public var family: NveWidgetFamily
    public var rootBackground: NveWidgetRootBackground?
    public var widgetURL: URL?
    public var inlineContent: NveWidgetInlineContent?
    public var root: NveWidgetNode
    public var effectiveEpochS: Int64?

    public init(
        family: NveWidgetFamily,
        rootBackground: NveWidgetRootBackground? = nil,
        widgetURL: URL? = nil,
        inlineContent: NveWidgetInlineContent? = nil,
        root: NveWidgetNode = .empty,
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
