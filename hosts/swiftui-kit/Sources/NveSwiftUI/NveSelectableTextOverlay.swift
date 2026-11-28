import CoreGraphics
import Foundation
import NveHost
import SwiftUI

#if canImport(UIKit) && !os(watchOS) && !os(tvOS)
import UIKit
#endif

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
/// handles, loupe, and Copy/Look Up/Translate menu; `.textSelection(.enabled)` on macOS) only for
/// nodes explicitly opting into `user-select: text | all`.
internal struct NveSelectableTextOverlayLayer: View {
    let items: [NveSelectableTextDescriptor]

    var body: some View {
        ForEach(items) { desc in
            let outer = desc.visibleClip.map { desc.frame.intersection($0) } ?? desc.frame
            if !outer.isNull, outer.width > 0, outer.height > 0 {
                NvePlatformSelectableText(descriptor: desc)
                    .frame(width: outer.width, height: outer.height)
                    .position(x: outer.midX, y: outer.midY)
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
        let outer = descriptor.visibleClip.map { descriptor.frame.intersection($0) } ?? descriptor.frame
        let dx = descriptor.frame.minX - outer.minX
        let dy = descriptor.frame.minY - outer.minY
        Text(descriptor.text)
            .font(macSwiftUIFont(descriptor.style))
            .foregroundColor(NveSceneRenderer.color(descriptor.style.color) ?? .primary)
            .multilineTextAlignment(swiftUIAlignment(descriptor.style.align))
            .lineLimit(descriptor.style.maxLines > 0 ? descriptor.style.maxLines : nil)
            .frame(width: descriptor.frame.width, height: descriptor.frame.height, alignment: frameAlignment(descriptor.style.align))
            .offset(x: dx, y: dy)
            .clipped()
            .textSelection(.enabled)
            .accessibilityLabel(Text(descriptor.accessibilityLabel))
        #else
        EmptyView()
        #endif
    }
}

#if os(macOS)
private func macSwiftUIFont(_ style: NveTextStyle) -> Font {
    if !style.fontFamily.isEmpty,
       let ct = NveTypographyEngine.shared.font(
           size: style.fontSize, weight: style.fontWeight, italic: style.italic, family: style.fontFamily)
    {
        return Font(ct)
    }
    let w: Font.Weight = switch style.fontWeight {
    case ..<250: .thin
    case ..<350: .light
    case ..<450: .regular
    case ..<550: .medium
    case ..<650: .semibold
    case ..<750: .bold
    default: .heavy
    }
    let f = Font.system(size: style.fontSize, weight: w)
    return style.italic ? f.italic() : f
}

private func swiftUIAlignment(_ align: NveTextAlign) -> TextAlignment {
    switch align {
    case .center: .center
    case .right, .end: .trailing
    default: .leading
    }
}

private func frameAlignment(_ align: NveTextAlign) -> Alignment {
    switch align {
    case .center: .top
    case .right, .end: .topTrailing
    default: .topLeading
    }
}
#endif

#if canImport(UIKit) && !os(watchOS) && !os(tvOS)

private func selectableAlignment(_ align: NveTextAlign) -> NSTextAlignment {
    switch align {
    case .center: .center
    case .right, .end: .right
    case .justify: .justified
    case .left: .left
    case .start: .natural
    }
}

private func selectableFont(_ style: NveTextStyle) -> UIFont {
    if let ct = NveTypographyEngine.shared.font(
        size: style.fontSize, weight: style.fontWeight, italic: style.italic, family: style.fontFamily)
    {
        return ct as UIFont
    }
    return UIFont.systemFont(ofSize: style.fontSize)
}

private func selectableColor(_ c: NveColor?) -> UIColor {
    guard let c else { return .label }
    return UIColor(red: c.red, green: c.green, blue: c.blue, alpha: c.alpha)
}

private struct NveUIKitSelectableTextRepresentable: UIViewRepresentable {
    let descriptor: NveSelectableTextDescriptor

    func makeUIView(context: Context) -> NveUIKitClippedInputHostView {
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
        let host = NveUIKitClippedInputHostView(contentView: tv)
        updateGeometry(host)
        return host
    }

    func updateUIView(_ uiView: NveUIKitClippedInputHostView, context: Context) {
        updateGeometry(uiView)
        if let tv = uiView.contentView as? UITextView {
            apply(to: tv)
        }
    }

    private func updateGeometry(_ host: NveUIKitClippedInputHostView) {
        let outer = descriptor.visibleClip.map { descriptor.frame.intersection($0) } ?? descriptor.frame
        let offset = CGPoint(x: descriptor.frame.minX - outer.minX, y: descriptor.frame.minY - outer.minY)
        host.contentRect = CGRect(origin: offset, size: descriptor.frame.size)
    }

    private func apply(to tv: UITextView) {
        if tv.text != descriptor.text { tv.text = descriptor.text }
        tv.font = selectableFont(descriptor.style)
        tv.textColor = selectableColor(descriptor.style.color)
        tv.textAlignment = selectableAlignment(descriptor.style.align)
        tv.textContainer.maximumNumberOfLines =
            descriptor.style.whiteSpace == .noWrap ? 1 : descriptor.style.maxLines
        tv.textContainer.lineBreakMode =
            descriptor.style.whiteSpace == .noWrap ? .byTruncatingTail : .byWordWrapping
        tv.accessibilityLabel = descriptor.accessibilityLabel
    }
}

#endif
