import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI

#if os(macOS)
import AppKit
private typealias NvPlatformFontType = NSFont
private typealias NvPlatformColorType = NSColor
#elseif canImport(UIKit) && !os(watchOS) && !os(tvOS)
import UIKit
private typealias NvPlatformFontType = UIFont
private typealias NvPlatformColorType = UIColor
#endif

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
    static var usesNativeOverlays: Bool {
        #if os(macOS) || (canImport(UIKit) && !os(watchOS) && !os(tvOS))
        return true
        #else
        return false
        #endif
    }
}

/// Mounts native selectable read-only text overlays (`UITextView` on iOS/visionOS for native drag
/// handles, loupe, and Copy/Look Up/Translate menu; clipped non-editable `NSTextView` on macOS)
/// only for nodes explicitly opting into `user-select: text | all`.
internal struct NvSelectableTextOverlayLayer: View {
    let items: [NvSelectableTextDescriptor]

    var body: some View {
        ForEach(items) { desc in
            if let rects = NvSelectableTextGeometry.clippedRects(frame: desc.frame, visibleClip: desc.visibleClip) {
                NvPlatformSelectableText(descriptor: desc)
                    .frame(width: rects.outer.width, height: rects.outer.height)
                    .position(x: rects.outer.midX, y: rects.outer.midY)
                    .opacity(desc.opacity)
            }
        }
    }
}

private struct NvPlatformSelectableText: View {
    let descriptor: NvSelectableTextDescriptor

    var body: some View {
        #if canImport(UIKit) && !os(watchOS) && !os(tvOS)
        NvUIKitSelectableTextRepresentable(descriptor: descriptor)
        #elseif os(macOS)
        NvMacSelectableTextRepresentable(descriptor: descriptor)
        #else
        EmptyView()
        #endif
    }
}

#if os(macOS) || (canImport(UIKit) && !os(watchOS) && !os(tvOS))

/// Builds a rich `NSAttributedString` preserving multi-run paragraph styling, `letterSpacing`,
/// `lineHeight`, `decoration` (underline / strikethrough), alignment, and base direction across
/// both AppKit (`NSTextView`) and UIKit (`UITextView`) selectable text overlays.
public enum NvSelectableTextBuilder {
    public static func alignment(_ align: NvTextAlign) -> NSTextAlignment {
        switch align {
        case .center: .center
        case .right, .end: .right
        case .justify: .justified
        case .left: .left
        case .start: .natural
        }
    }

    private static func writingDirection(_ baseDir: UInt8) -> NSWritingDirection {
        switch UInt32(baseDir) {
        case NV_BASE_DIR_RTL: .rightToLeft
        case NV_BASE_DIR_LTR: .leftToRight
        default: .natural
        }
    }

    private static func platformFont(size: CGFloat, weight: UInt16, italic: Bool, family: String) -> NvPlatformFontType {
        if let ct = NvTypographyEngine.shared.font(size: size, weight: weight, italic: italic, family: family) {
            return ct as NvPlatformFontType
        }
        return NvPlatformFontType.systemFont(ofSize: size)
    }

    private static func platformColor(_ c: NvColor?, fallbackDefault: Bool = true) -> NvPlatformColorType? {
        guard let c else {
            #if os(macOS)
            return fallbackDefault ? .labelColor : nil
            #else
            return fallbackDefault ? .label : nil
            #endif
        }
        #if os(macOS)
        return NSColor(srgbRed: c.red, green: c.green, blue: c.blue, alpha: c.alpha)
        #else
        return UIColor(red: c.red, green: c.green, blue: c.blue, alpha: c.alpha)
        #endif
    }

    private static func resolvedLineHeightPx(fontSize: CGFloat, lineHeight: LengthValue) -> CGFloat {
        guard lineHeight.value.isFinite, lineHeight.value > 0 else { return 0 }
        switch lineHeight.unit {
        case .points: return CGFloat(lineHeight.value)
        case .percent: return fontSize * CGFloat(lineHeight.value) / 100.0
        default: return 0
        }
    }

    private static func makeParagraphStyle(
        style: NvTextStyle,
        baseDirection: UInt8,
        lineHeightPx: CGFloat
    ) -> NSParagraphStyle {
        let p = NSMutableParagraphStyle()
        p.alignment = alignment(style.align)
        p.baseWritingDirection = writingDirection(baseDirection)
        p.lineBreakMode = style.whiteSpace == .noWrap ? .byTruncatingTail : .byWordWrapping
        if lineHeightPx > 0 {
            p.minimumLineHeight = lineHeightPx
            p.maximumLineHeight = lineHeightPx
        }
        return p
    }

    private static func attributes(
        fontSize: CGFloat,
        fontWeight: UInt16,
        italic: Bool,
        fontFamily: String,
        color: NvColor?,
        background: NvColor?,
        letterSpacing: CGFloat,
        decoration: UInt32,
        decorationStyle: NvTextDecorationStyle,
        hidden: Bool,
        paragraphStyle: NSParagraphStyle
    ) -> [NSAttributedString.Key: Any] {
        var attrs: [NSAttributedString.Key: Any] = [
            .font: platformFont(size: fontSize, weight: fontWeight, italic: italic, family: fontFamily),
            .paragraphStyle: paragraphStyle,
        ]
        if hidden {
            attrs[.foregroundColor] = NvPlatformColorType.clear
        } else if let fg = platformColor(color, fallbackDefault: true) {
            attrs[.foregroundColor] = fg
        }
        if !hidden, let bg = platformColor(background, fallbackDefault: false) {
            attrs[.backgroundColor] = bg
        }
        if letterSpacing.isFinite, letterSpacing != 0 {
            attrs[.kern] = NSNumber(value: Double(letterSpacing))
        }
        let uStyle: NSUnderlineStyle = switch decorationStyle {
        case .double: .double
        case .dotted: [.single, .patternDot]
        case .dashed: [.single, .patternDash]
        case .wavy: [.single, .patternDashDot]
        case .solid: .single
        }
        if (decoration & NvTextDecoration.underline) != 0 {
            attrs[.underlineStyle] = uStyle.rawValue
        }
        if (decoration & NvTextDecoration.lineThrough) != 0 {
            attrs[.strikethroughStyle] = uStyle.rawValue
        }
        return attrs
    }

    public static func makeNSAttributedString(for descriptor: NvSelectableTextDescriptor) -> NSAttributedString {
        let style = descriptor.style
        if descriptor.runs.isEmpty {
            let lh = resolvedLineHeightPx(fontSize: style.fontSize, lineHeight: style.lineHeight)
            let para = makeParagraphStyle(style: style, baseDirection: descriptor.baseDirection, lineHeightPx: lh)
            let attrs = attributes(
                fontSize: style.fontSize,
                fontWeight: style.fontWeight,
                italic: style.italic,
                fontFamily: style.fontFamily,
                color: style.color,
                background: nil,
                letterSpacing: style.letterSpacing,
                decoration: style.decoration,
                decorationStyle: style.decorationStyle,
                hidden: false,
                paragraphStyle: para
            )
            return NSAttributedString(string: descriptor.text, attributes: attrs)
        }

        let out = NSMutableAttributedString()
        for run in descriptor.runs {
            guard !run.text.isEmpty else { continue }
            let lh = resolvedLineHeightPx(fontSize: run.fontSize, lineHeight: run.lineHeight)
            let fallbackLh = lh > 0 ? lh : resolvedLineHeightPx(fontSize: style.fontSize, lineHeight: style.lineHeight)
            let para = makeParagraphStyle(style: style, baseDirection: descriptor.baseDirection, lineHeightPx: fallbackLh)
            let attrs = attributes(
                fontSize: run.fontSize,
                fontWeight: run.fontWeight,
                italic: run.italic,
                fontFamily: run.fontFamily,
                color: run.color ?? style.color,
                background: run.background,
                letterSpacing: run.letterSpacing,
                decoration: run.decoration,
                decorationStyle: run.decorationStyle,
                hidden: run.hidden,
                paragraphStyle: para
            )
            out.append(NSAttributedString(string: run.text, attributes: attrs))
        }
        return out
    }
}

#endif

@MainActor
private protocol NvContentRectHost: AnyObject {
    var contentRect: CGRect { get set }
}

@MainActor
private func applyContentRect<Host: NvContentRectHost>(_ descriptor: NvSelectableTextDescriptor, to host: Host) {
    if let rects = NvSelectableTextGeometry.clippedRects(frame: descriptor.frame, visibleClip: descriptor.visibleClip) {
        host.contentRect = rects.contentRect
    }
}

#if os(macOS)

/// Flipped AppKit host container enforcing true visual AND hit-test clipping to scroll/overflow
/// viewports while positioning a full-size native overlay control at its scrolled offset.
@MainActor
public final class NvMacClippedOverlayHostView: NSView, NvContentRectHost {
    public let contentView: NSView
    public var contentRect: CGRect = .zero {
        didSet {
            if contentView.frame != contentRect { contentView.frame = contentRect }
        }
    }

    public init(contentView: NSView) {
        self.contentView = contentView
        super.init(frame: .zero)
        wantsLayer = true
        layer?.masksToBounds = true
        addSubview(contentView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    public override var isFlipped: Bool { true }

    public override func hitTest(_ point: NSPoint) -> NSView? {
        let local = convert(point, from: superview)
        guard bounds.contains(local) else { return nil }
        return super.hitTest(point)
    }

    public override func layout() {
        super.layout()
        if contentView.frame != contentRect { contentView.frame = contentRect }
    }
}

private struct NvMacSelectableTextRepresentable: NSViewRepresentable {
    let descriptor: NvSelectableTextDescriptor

    func makeNSView(context: Context) -> NvMacClippedOverlayHostView {
        let tv = NSTextView(frame: .zero)
        tv.isEditable = false
        tv.isSelectable = true
        tv.drawsBackground = false
        tv.backgroundColor = .clear
        tv.textContainerInset = .zero
        tv.textContainer?.lineFragmentPadding = 0
        tv.textContainer?.widthTracksTextView = true
        tv.textContainer?.heightTracksTextView = false
        tv.isVerticallyResizable = false
        tv.isHorizontallyResizable = false
        apply(to: tv)
        let host = NvMacClippedOverlayHostView(contentView: tv)
        applyContentRect(descriptor, to: host)
        return host
    }

    func updateNSView(_ nsView: NvMacClippedOverlayHostView, context: Context) {
        applyContentRect(descriptor, to: nsView)
        if let tv = nsView.contentView as? NSTextView {
            apply(to: tv)
        }
    }

    private func apply(to tv: NSTextView) {
        let built = NvSelectableTextBuilder.makeNSAttributedString(for: descriptor)
        if let storage = tv.textStorage, !storage.isEqual(to: built) {
            storage.setAttributedString(built)
        }
        tv.textContainer?.maximumNumberOfLines =
            descriptor.style.whiteSpace == .noWrap ? 1 : descriptor.style.maxLines
        tv.textContainer?.lineBreakMode =
            descriptor.style.whiteSpace == .noWrap ? .byTruncatingTail : .byWordWrapping
        tv.setAccessibilityLabel(descriptor.accessibilityLabel)
    }
}

#endif

#if canImport(UIKit) && !os(watchOS) && !os(tvOS)

/// UIKit host container enforcing true visual AND hit-test clipping (`clipsToBounds`) to
/// scroll/overflow viewports while positioning a full-size native overlay control at its scrolled offset.
@MainActor
public final class NvUIKitClippedOverlayHostView: UIView, NvContentRectHost {
    public let contentView: UIView
    public var contentRect: CGRect = .zero {
        didSet {
            if contentView.frame != contentRect { contentView.frame = contentRect }
        }
    }

    public init(contentView: UIView) {
        self.contentView = contentView
        super.init(frame: .zero)
        clipsToBounds = true
        backgroundColor = .clear
        addSubview(contentView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    public override func layoutSubviews() {
        super.layoutSubviews()
        if contentView.frame != contentRect { contentView.frame = contentRect }
    }
}

private struct NvUIKitSelectableTextRepresentable: UIViewRepresentable {
    let descriptor: NvSelectableTextDescriptor

    func makeUIView(context: Context) -> NvUIKitClippedOverlayHostView {
        let tv = UITextView(frame: .zero)
        tv.isEditable = false
        tv.isSelectable = true
        tv.isScrollEnabled = false
        tv.backgroundColor = .clear
        tv.textContainerInset = .zero
        tv.textContainer.lineFragmentPadding = 0
        tv.contentInset = .zero
        tv.showsVerticalScrollIndicator = false
        tv.showsHorizontalScrollIndicator = false
        tv.dataDetectorTypes = []
        apply(to: tv)
        let host = NvUIKitClippedOverlayHostView(contentView: tv)
        applyContentRect(descriptor, to: host)
        return host
    }

    func updateUIView(_ uiView: NvUIKitClippedOverlayHostView, context: Context) {
        applyContentRect(descriptor, to: uiView)
        if let tv = uiView.contentView as? UITextView {
            apply(to: tv)
        }
    }

    private func apply(to tv: UITextView) {
        let built = NvSelectableTextBuilder.makeNSAttributedString(for: descriptor)
        if !(tv.attributedText?.isEqual(to: built) ?? false) {
            tv.attributedText = built
        }
        tv.textContainer.maximumNumberOfLines =
            descriptor.style.whiteSpace == .noWrap ? 1 : descriptor.style.maxLines
        tv.textContainer.lineBreakMode =
            descriptor.style.whiteSpace == .noWrap ? .byTruncatingTail : .byWordWrapping
        tv.accessibilityLabel = descriptor.accessibilityLabel
    }
}

#endif
