import Foundation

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

    public init?(wire: UInt32) {
        switch Int(wire) {
        case NvContextMenuWirePolicy.contextMenuAccessoryEdgeTop: self = .top
        case NvContextMenuWirePolicy.contextMenuAccessoryEdgeBottom: self = .bottom
        case NvContextMenuWirePolicy.contextMenuAccessoryEdgeLeading: self = .leading
        case NvContextMenuWirePolicy.contextMenuAccessoryEdgeTrailing: self = .trailing
        default: return nil
        }
    }

    public var wire: UInt32 {
        switch self {
        case .top: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryEdgeTop)
        case .bottom: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryEdgeBottom)
        case .leading: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryEdgeLeading)
        case .trailing: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryEdgeTrailing)
        }
    }
}

/// Cross-axis alignment for an `NvContextMenuAccessory`.
public enum NvContextMenuAccessoryAlignment: UInt8, Hashable, Sendable {
    case start = 0
    case center = 1
    case end = 2

    public init?(wire: UInt32) {
        switch Int(wire) {
        case NvContextMenuWirePolicy.contextMenuAccessoryAlignmentStart: self = .start
        case NvContextMenuWirePolicy.contextMenuAccessoryAlignmentCenter: self = .center
        case NvContextMenuWirePolicy.contextMenuAccessoryAlignmentEnd: self = .end
        default: return nil
        }
    }

    public var wire: UInt32 {
        switch self {
        case .start: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentStart)
        case .center: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentCenter)
        case .end: UInt32(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentEnd)
        }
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

    public init(
        nodeId: UInt32,
        location: NvContextMenuAccessoryLocation = .preview,
        edge: NvContextMenuAccessoryEdge = .top,
        alignment: NvContextMenuAccessoryAlignment = .center,
        offsetX: Float = 0,
        offsetY: Float = 0,
        interactive: Bool = true
    ) {
        self.nodeId = nodeId
        self.location = location
        self.edge = edge
        self.alignment = alignment
        self.offsetX = offsetX
        self.offsetY = offsetY
        self.interactive = interactive
    }
}
