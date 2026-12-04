import CNveAbi
import CoreGraphics
import Foundation
import NveHost
import SwiftUI

#if os(macOS)
import AppKit
private typealias NvePlatformFontType = NSFont
private typealias NvePlatformColorType = NSColor
#elseif canImport(UIKit) && !os(watchOS) && !os(tvOS)
import UIKit
private typealias NvePlatformFontType = UIFont
private typealias NvePlatformColorType = UIColor
#endif

/// One styled inline run captured from a compiled `NveParagraphSpan` for selectable text overlays.
public struct NveSelectableTextRun: Equatable, Sendable {
    public let text: String
    public let color: NveColor?
    public let background: NveColor?
    public let fontFamily: String
    public let fontSize: CGFloat
    public let fontWeight: UInt16
    public let italic: Bool
    public let letterSpacing: CGFloat
    public let lineHeight: LengthValue
    public let decoration: UInt32
    public let hidden: Bool

    public init(
        text: String,
        color: NveColor?,
        background: NveColor?,
        fontFamily: String,
        fontSize: CGFloat,
        fontWeight: UInt16,
        italic: Bool,
        letterSpacing: CGFloat,
        lineHeight: LengthValue,
        decoration: UInt32,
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
        self.hidden = hidden
    }
}

/// Mounted read-only selectable text overlay descriptor for a live visible text node with
/// `Typography.userSelect == .text || .all`.
public struct NveSelectableTextDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let text: String
    public let style: NveTextStyle
    public let opacity: Double
    public let accessibilityLabel: String
    public let baseDirection: UInt8
    public let runs: [NveSelectableTextRun]

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        text: String,
        style: NveTextStyle,
        opacity: Double,
        accessibilityLabel: String,
        baseDirection: UInt8 = 0,
        runs: [NveSelectableTextRun] = []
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
public enum NveSelectableTextGeometry {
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

internal enum NveSelectableTextSupport {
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
internal struct NveSelectableTextOverlayLayer: View {
    let items: [NveSelectableTextDescriptor]

    var body: some View {
        ForEach(items) { desc in
            if let rects = NveSelectableTextGeometry.clippedRects(frame: desc.frame, visibleClip: desc.visibleClip) {
                NvePlatformSelectableText(descriptor: desc)
                    .frame(width: rects.outer.width, height: rects.outer.height)
                    .position(x: rects.outer.midX, y: rects.outer.midY)
                    .opacity(desc.opacity)
            }
        }
    }
}

private struct NvePlatformSelectableText: View {
    let descriptor: NveSelectableTextDescriptor

    var body: some View {
        #if canImport(UIKit) && !os(watchOS) && !os(tvOS)
        NveUIKitSelectableTextRepresentable(descriptor: descriptor)
        #elseif os(macOS)
        NveMacSelectableTextRepresentable(descriptor: descriptor)
        #else
        EmptyView()
        #endif
    }
}

#if os(macOS) || (canImport(UIKit) && !os(watchOS) && !os(tvOS))

/// Builds a rich `NSAttributedString` preserving multi-run paragraph styling, `letterSpacing`,
/// `lineHeight`, `decoration` (underline / strikethrough), alignment, and base direction across
/// both AppKit (`NSTextView`) and UIKit (`UITextView`) selectable text overlays.
public enum NveSelectableTextBuilder {
    private static func alignment(_ align: NveTextAlign) -> NSTextAlignment {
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
        case NVE_BASE_DIR_RTL: .rightToLeft
        case NVE_BASE_DIR_LTR: .leftToRight
        default: .natural
        }
    }

    private static func platformFont(size: CGFloat, weight: UInt16, italic: Bool, family: String) -> NvePlatformFontType {
        if let ct = NveTypographyEngine.shared.font(size: size, weight: weight, italic: italic, family: family) {
            return ct as NvePlatformFontType
        }
        return NvePlatformFontType.systemFont(ofSize: size)
    }

    private static func platformColor(_ c: NveColor?, fallbackDefault: Bool = true) -> NvePlatformColorType? {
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
        style: NveTextStyle,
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
        color: NveColor?,
        background: NveColor?,
        letterSpacing: CGFloat,
        decoration: UInt32,
        hidden: Bool,
        paragraphStyle: NSParagraphStyle
    ) -> [NSAttributedString.Key: Any] {
        var attrs: [NSAttributedString.Key: Any] = [
            .font: platformFont(size: fontSize, weight: fontWeight, italic: italic, family: fontFamily),
            .paragraphStyle: paragraphStyle,
        ]
        if hidden {
            attrs[.foregroundColor] = NvePlatformColorType.clear
        } else if let fg = platformColor(color, fallbackDefault: true) {
            attrs[.foregroundColor] = fg
        }
        if !hidden, let bg = platformColor(background, fallbackDefault: false) {
            attrs[.backgroundColor] = bg
        }
        if letterSpacing.isFinite, letterSpacing != 0 {
            attrs[.kern] = NSNumber(value: Double(letterSpacing))
        }
        if (decoration & NveTextDecoration.underline) != 0 {
            attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue
        }
        if (decoration & NveTextDecoration.lineThrough) != 0 {
            attrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
        }
        return attrs
    }

    public static func makeNSAttributedString(for descriptor: NveSelectableTextDescriptor) -> NSAttributedString {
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
                hidden: run.hidden,
                paragraphStyle: para
            )
            out.append(NSAttributedString(string: run.text, attributes: attrs))
        }
        return out
    }
}

#endif

#if os(macOS)

/// Flipped AppKit host container enforcing true visual AND hit-test clipping to scroll/overflow
/// viewports while positioning a full-size native overlay control at its scrolled offset.
@MainActor
public final class NveMacClippedOverlayHostView: NSView {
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

private struct NveMacSelectableTextRepresentable: NSViewRepresentable {
    let descriptor: NveSelectableTextDescriptor

    func makeNSView(context: Context) -> NveMacClippedOverlayHostView {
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
        let host = NveMacClippedOverlayHostView(contentView: tv)
        updateGeometry(host)
        return host
    }

    func updateNSView(_ nsView: NveMacClippedOverlayHostView, context: Context) {
        updateGeometry(nsView)
        if let tv = nsView.contentView as? NSTextView {
            apply(to: tv)
        }
    }

    private func updateGeometry(_ host: NveMacClippedOverlayHostView) {
        if let rects = NveSelectableTextGeometry.clippedRects(frame: descriptor.frame, visibleClip: descriptor.visibleClip) {
            host.contentRect = rects.contentRect
        }
    }

    private func apply(to tv: NSTextView) {
        let built = NveSelectableTextBuilder.makeNSAttributedString(for: descriptor)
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
public final class NveUIKitClippedOverlayHostView: UIView {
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

private struct NveUIKitSelectableTextRepresentable: UIViewRepresentable {
    let descriptor: NveSelectableTextDescriptor

    func makeUIView(context: Context) -> NveUIKitClippedOverlayHostView {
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
        let host = NveUIKitClippedOverlayHostView(contentView: tv)
        updateGeometry(host)
        return host
    }

    func updateUIView(_ uiView: NveUIKitClippedOverlayHostView, context: Context) {
        updateGeometry(uiView)
        if let tv = uiView.contentView as? UITextView {
            apply(to: tv)
        }
    }

    private func updateGeometry(_ host: NveUIKitClippedOverlayHostView) {
        if let rects = NveSelectableTextGeometry.clippedRects(frame: descriptor.frame, visibleClip: descriptor.visibleClip) {
            host.contentRect = rects.contentRect
        }
    }

    private func apply(to tv: UITextView) {
        let built = NveSelectableTextBuilder.makeNSAttributedString(for: descriptor)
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
