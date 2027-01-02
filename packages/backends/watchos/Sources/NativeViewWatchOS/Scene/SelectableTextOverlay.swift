import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI

/// One styled inline run captured from a compiled `NvParagraphSpan` for selectable text overlays.
public struct NvSelectableTextRun: Equatable, Sendable {
    public let text: String
    public let color: NvColor?
    public let background: NvColor?
    public let fontFamily: String
    public let fontSize: CGFloat
    public let fontWeight: UInt16
    public let italic: Bool
    public let letterSpacing: CGFloat
    public let lineHeight: LengthValue
    public let decoration: UInt32
    public let decorationStyle: NvTextDecorationStyle
    public let decorationLine: NvTextDecorationLine
    public let hidden: Bool

    public init(
        text: String,
        color: NvColor?,
        background: NvColor?,
        fontFamily: String,
        fontSize: CGFloat,
        fontWeight: UInt16,
        italic: Bool,
        letterSpacing: CGFloat,
        lineHeight: LengthValue,
        decoration: UInt32,
        decorationStyle: NvTextDecorationStyle = .solid,
        decorationLine: NvTextDecorationLine = NvTextDecorationLine(),
        hidden: Bool
    ) {
        self.text = text
        self.color = color
        self.background = background
        self.fontFamily = fontFamily
        self.fontSize = fontSize
        self.fontWeight = fontWeight
        self.italic = italic
        self.letterSpacing = letterSpacing
        self.lineHeight = lineHeight
        self.decoration = decoration
        self.decorationStyle = decorationStyle
        self.decorationLine = decorationLine
        self.hidden = hidden
    }
}

/// Mounted read-only selectable text overlay descriptor for a live visible text node with
/// `Typography.userSelect == .text || .all`.
public struct NvSelectableTextDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let text: String
    public let style: NvTextStyle
    public let opacity: Double
    public let accessibilityLabel: String
    public let baseDirection: UInt8
    public let runs: [NvSelectableTextRun]

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        text: String,
        style: NvTextStyle,
        opacity: Double,
        accessibilityLabel: String,
        baseDirection: UInt8 = 0,
        runs: [NvSelectableTextRun] = []
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.text = text
        self.style = style
        self.opacity = opacity
        self.accessibilityLabel = accessibilityLabel
        self.baseDirection = baseDirection
        self.runs = runs
    }
}

/// Pure scroll/overflow clipping geometry shared across macOS and iOS selectable-text host views.
public enum NvSelectableTextGeometry {
    public static func clippedRects(frame: CGRect, visibleClip: CGRect?) -> (outer: CGRect, contentRect: CGRect)? {
        let outer = visibleClip.map { frame.intersection($0) } ?? frame
        guard !outer.isNull, outer.width > 0, outer.height > 0 else { return nil }
        let contentRect = CGRect(
            x: frame.minX - outer.minX,
            y: frame.minY - outer.minY,
            width: frame.width,
            height: frame.height
        )
        return (outer, contentRect)
    }
}

internal enum NvSelectableTextSupport {
    static var usesNativeOverlays: Bool { false }
}

/// No-op selectable text layer on watchOS (no AppKit/UIKit `NSTextView` / `UITextView`).
internal struct NvSelectableTextOverlayLayer: View {
    let items: [NvSelectableTextDescriptor]

    var body: some View {
        EmptyView()
    }
}
