import Foundation

/// Preferred element layout size hint (`UIMenuElementSize` parity).
public enum NvMenuElementSize: UInt8, Hashable, Sendable {
    case `default` = 0
    case small = 1
    case medium = 2
    case large = 3

    public init?(wire: UInt32) {
        switch Int(wire) {
        case NvContextMenuWirePolicy.contextMenuElementSizeDefault: self = .default
        case NvContextMenuWirePolicy.contextMenuElementSizeSmall: self = .small
        case NvContextMenuWirePolicy.contextMenuElementSizeMedium: self = .medium
        case NvContextMenuWirePolicy.contextMenuElementSizeLarge: self = .large
        default: return nil
        }
    }

    public var wire: UInt32 {
        switch self {
        case .default: UInt32(NvContextMenuWirePolicy.contextMenuElementSizeDefault)
        case .small: UInt32(NvContextMenuWirePolicy.contextMenuElementSizeSmall)
        case .medium: UInt32(NvContextMenuWirePolicy.contextMenuElementSizeMedium)
        case .large: UInt32(NvContextMenuWirePolicy.contextMenuElementSizeLarge)
        }
    }
}

/// Symbol/icon rendering mode for a menu item icon.
public enum NvMenuIconRenderingMode: UInt8, Hashable, Sendable {
    case automatic = 0
    case monochrome = 1
    case hierarchical = 2
    case multicolor = 3

    public init?(wire: UInt32) {
        switch Int(wire) {
        case NvContextMenuWirePolicy.contextMenuIconRenderingAutomatic: self = .automatic
        case NvContextMenuWirePolicy.contextMenuIconRenderingMonochrome: self = .monochrome
        case NvContextMenuWirePolicy.contextMenuIconRenderingHierarchical: self = .hierarchical
        case NvContextMenuWirePolicy.contextMenuIconRenderingMulticolor: self = .multicolor
        default: return nil
        }
    }

    public var wire: UInt32 {
        switch self {
        case .automatic: UInt32(NvContextMenuWirePolicy.contextMenuIconRenderingAutomatic)
        case .monochrome: UInt32(NvContextMenuWirePolicy.contextMenuIconRenderingMonochrome)
        case .hierarchical: UInt32(NvContextMenuWirePolicy.contextMenuIconRenderingHierarchical)
        case .multicolor: UInt32(NvContextMenuWirePolicy.contextMenuIconRenderingMulticolor)
        }
    }
}

/// Sizing behavior for a lifted context-menu preview platter.
public enum NvContextMenuPreviewSize: UInt8, Hashable, Sendable {
    case inherit = 0
    case stretch = 1

    public init?(wire: UInt32) {
        switch Int(wire) {
        case NvContextMenuWirePolicy.contextMenuPreviewSizeInherit: self = .inherit
        case NvContextMenuWirePolicy.contextMenuPreviewSizeStretch: self = .stretch
        default: return nil
        }
    }

    public var wire: UInt32 {
        switch self {
        case .inherit: UInt32(NvContextMenuWirePolicy.contextMenuPreviewSizeInherit)
        case .stretch: UInt32(NvContextMenuWirePolicy.contextMenuPreviewSizeStretch)
        }
    }
}

/// Anchor target surface for an `NvContextMenuAccessory`.
public enum NvContextMenuAccessoryLocation: UInt8, Hashable, Sendable {
    case preview = 0
    case menu = 1

    public init?(wire: UInt32) {
        switch Int(wire) {
        case NvContextMenuWirePolicy.contextMenuAccessoryLocationPreview: self = .preview
        case NvContextMenuWirePolicy.contextMenuAccessoryLocationMenu: self = .menu
        default: return nil
        }
    }

    public var wire: UInt32 {
        switch self {
        case .preview: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryLocationPreview)
        case .menu: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryLocationMenu)
        }
    }
}

/// Attachment edge for an `NvContextMenuAccessory`.
public enum NvContextMenuAccessoryEdge: UInt8, Hashable, Sendable {
    case top = 0
    case bottom = 1
    case leading = 2
    case trailing = 3
    case auto = 4

    public init?(wire: UInt32) {
        switch Int(wire) {
        case NvContextMenuWirePolicy.contextMenuAccessoryEdgeTop: self = .top
        case NvContextMenuWirePolicy.contextMenuAccessoryEdgeBottom: self = .bottom
        case NvContextMenuWirePolicy.contextMenuAccessoryEdgeLeading: self = .leading
        case NvContextMenuWirePolicy.contextMenuAccessoryEdgeTrailing: self = .trailing
        case NvContextMenuWirePolicy.contextMenuAccessoryEdgeAuto: self = .auto
        default: return nil
        }
    }

    public var wire: UInt32 {
        switch self {
        case .top: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryEdgeTop)
        case .bottom: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryEdgeBottom)
        case .leading: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryEdgeLeading)
        case .trailing: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryEdgeTrailing)
        case .auto: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryEdgeAuto)
        }
    }
}

/// Cross-axis alignment for an `NvContextMenuAccessory`.
public enum NvContextMenuAccessoryAlignment: UInt8, Hashable, Sendable {
    case start = 0
    case center = 1
    case end = 2
    case stretchTarget = 3
    case stretchScreen = 4

    public init?(wire: UInt32) {
        switch Int(wire) {
        case NvContextMenuWirePolicy.contextMenuAccessoryAlignmentStart: self = .start
        case NvContextMenuWirePolicy.contextMenuAccessoryAlignmentCenter: self = .center
        case NvContextMenuWirePolicy.contextMenuAccessoryAlignmentEnd: self = .end
        case NvContextMenuWirePolicy.contextMenuAccessoryAlignmentStretchTarget: self = .stretchTarget
        case NvContextMenuWirePolicy.contextMenuAccessoryAlignmentStretchScreen: self = .stretchScreen
        default: return nil
        }
    }

    public var wire: UInt32 {
        switch self {
        case .start: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentStart)
        case .center: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentCenter)
        case .end: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentEnd)
        case .stretchTarget: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentStretchTarget)
        case .stretchScreen: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentStretchScreen)
        }
    }
}

/// Entrance/exit transition style for an `NvContextMenuAccessory`.
public enum NvContextMenuAccessoryTransition: UInt8, Hashable, Sendable {
    case fadeScale = 0
    case none = 1
    case fade = 2
    case slide = 3

    public init?(wire: UInt32) {
        switch Int(wire) {
        case NvContextMenuWirePolicy.contextMenuAccessoryTransitionFadeScale: self = .fadeScale
        case NvContextMenuWirePolicy.contextMenuAccessoryTransitionNone: self = .none
        case NvContextMenuWirePolicy.contextMenuAccessoryTransitionFade: self = .fade
        case NvContextMenuWirePolicy.contextMenuAccessoryTransitionSlide: self = .slide
        default: return nil
        }
    }

    public var wire: UInt32 {
        switch self {
        case .fadeScale: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryTransitionFadeScale)
        case .none: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryTransitionNone)
        case .fade: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryTransitionFade)
        case .slide: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryTransitionSlide)
        }
    }
}

/// Preview commit animation style (`UIContextMenuInteractionCommitStyle`).
public enum NvContextMenuPreviewCommitStyle: UInt8, Hashable, Sendable {
    case dismiss = 0
    case pop = 1

    public init?(wire: UInt32) {
        switch Int(wire) {
        case NvContextMenuWirePolicy.contextMenuPreviewCommitDismiss: self = .dismiss
        case NvContextMenuWirePolicy.contextMenuPreviewCommitPop: self = .pop
        default: return nil
        }
    }

    public var wire: UInt32 {
        switch self {
        case .dismiss: UInt32(NvContextMenuWirePolicy.contextMenuPreviewCommitDismiss)
        case .pop: UInt32(NvContextMenuWirePolicy.contextMenuPreviewCommitPop)
        }
    }
}

/// Preview configuration for iOS `UIContextMenuInteraction` / SwiftUI `.contextMenu(preview:)`.
public struct NvContextMenuPreviewConfig: Hashable, Sendable {
    public let customNodeId: UInt32
    public let targetNodeId: UInt32
    public let width: Float
    public let height: Float
    public let borderRadius: Float
    public let backgroundColor: UInt32?
    public let commitStyle: NvContextMenuPreviewCommitStyle
    public let sizeMode: NvContextMenuPreviewSize

    public init(
        customNodeId: UInt32 = 0,
        targetNodeId: UInt32 = 0,
        width: Float = 0,
        height: Float = 0,
        borderRadius: Float = -1,
        backgroundColor: UInt32? = nil,
        commitStyle: NvContextMenuPreviewCommitStyle = .dismiss,
        sizeMode: NvContextMenuPreviewSize = .inherit
    ) {
        self.customNodeId = customNodeId
        self.targetNodeId = targetNodeId
        self.width = width
        self.height = height
        self.borderRadius = borderRadius
        self.backgroundColor = backgroundColor
        self.commitStyle = commitStyle
        self.sizeMode = sizeMode
    }
}

/// Companion overlay view descriptor attached to a context menu.
public struct NvContextMenuAccessory: Hashable, Sendable {
    public let nodeId: UInt32
    public let location: NvContextMenuAccessoryLocation
    public let edge: NvContextMenuAccessoryEdge
    public let alignment: NvContextMenuAccessoryAlignment
    public let offsetX: Float
    public let offsetY: Float
    public let interactive: Bool
    public let transition: NvContextMenuAccessoryTransition
    public let transitionDelayMs: UInt16

    public init(
        nodeId: UInt32,
        location: NvContextMenuAccessoryLocation = .preview,
        edge: NvContextMenuAccessoryEdge = .top,
        alignment: NvContextMenuAccessoryAlignment = .center,
        offsetX: Float = 0,
        offsetY: Float = 0,
        interactive: Bool = true,
        transition: NvContextMenuAccessoryTransition = .fadeScale,
        transitionDelayMs: UInt16 = 0
    ) {
        self.nodeId = nodeId
        self.location = location
        self.edge = edge
        self.alignment = alignment
        self.offsetX = offsetX
        self.offsetY = offsetY
        self.interactive = interactive
        self.transition = transition
        self.transitionDelayMs = transitionDelayMs
    }
}
