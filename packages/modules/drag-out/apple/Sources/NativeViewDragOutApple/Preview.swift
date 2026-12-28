import CoreGraphics
import Foundation
#if os(macOS)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

func nvRgbaImage(width: UInt32, height: UInt32, bytes: [UInt8]) -> CGImage? {
    guard width > 0, height > 0 else { return nil }
    let (px, o1) = Int(width).multipliedReportingOverflow(by: Int(height)), (exp, o2) = px.multipliedReportingOverflow(by: 4), (bpr, o3) = Int(width).multipliedReportingOverflow(by: 4)
    guard !o1, !o2, !o3, bytes.count == exp, let ctx = CGContext(data: nil, width: Int(width), height: Int(height), bitsPerComponent: 8, bytesPerRow: bpr, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue), let dst = ctx.data else { return nil }
    bytes.withUnsafeBytes { if let src = $0.baseAddress { dst.copyMemory(from: src, byteCount: bytes.count) } }
    return ctx.makeImage()
}
private func nvBadgeText(_ label: String, badge: UInt32, count: Int) -> String { let b = badge > 0 ? badge : (count > 1 ? UInt32(count) : 0); return b > 1 ? "\(label) (\(b))" : label }

extension AppleDragOutHost {
    #if os(macOS)
    public static func buildMacPreviewImage(preview: DragPreview?, itemCount: Int) -> NSImage? {
        if let p = preview, p.kind == .rgbaImage, let cg = nvRgbaImage(width: p.width, height: p.height, bytes: p.bytes) { let s = p.scaleFactor > 0 ? CGFloat(p.scaleFactor) : 1; return NSImage(cgImage: cg, size: NSSize(width: CGFloat(p.width) / s, height: CGFloat(p.height) / s)) }
        if let p = preview, p.kind == .encodedImage, !p.bytes.isEmpty, let img = NSImage(data: Data(p.bytes)) { return img }
        let text = nvBadgeText((preview?.label).flatMap { $0.isEmpty ? nil : $0 } ?? "Drag", badge: preview?.badgeCount ?? 0, count: itemCount)
        let img = NSImage(size: NSSize(width: max(48, CGFloat(text.count) * 8 + 24), height: 28))
        img.lockFocus(); NSColor(calibratedWhite: 0.1, alpha: 0.92).setFill(); NSBezierPath(roundedRect: NSRect(origin: .zero, size: img.size), xRadius: 14, yRadius: 14).fill()
        (text as NSString).draw(at: NSPoint(x: 12, y: 6), withAttributes: [.foregroundColor: NSColor.white, .font: NSFont.systemFont(ofSize: 13)]); img.unlockFocus(); return img
    }
    func buildMacPreviewImage(preview: DragPreview?, count: Int) -> NSImage { Self.buildMacPreviewImage(preview: preview, itemCount: count) ?? NSImage(size: NSSize(width: 32, height: 32)) }
    #elseif canImport(UIKit)
    func buildIosPreviewImage(preview p: DragPreview, count: Int) -> UIImage? {
        if p.kind == .rgbaImage, let cg = nvRgbaImage(width: p.width, height: p.height, bytes: p.bytes) { return UIImage(cgImage: cg, scale: p.scaleFactor > 0 ? CGFloat(p.scaleFactor) : 1, orientation: .up) }
        if p.kind == .encodedImage { return p.bytes.isEmpty ? nil : UIImage(data: Data(p.bytes)) }
        guard p.kind == .labelBadge, let raw = p.label, !raw.isEmpty else { return nil }
        let text = nvBadgeText(raw, badge: p.badgeCount, count: count), attrs: [NSAttributedString.Key: Any] = [.foregroundColor: UIColor.white, .font: UIFont.systemFont(ofSize: 13, weight: .medium)]
        let ts = (text as NSString).size(withAttributes: attrs), sz = CGSize(width: max(48, ceil(ts.width) + 24), height: max(28, ceil(ts.height) + 12))
        return UIGraphicsImageRenderer(size: sz).image { _ in UIColor(white: 0.1, alpha: 0.92).setFill(); UIBezierPath(roundedRect: CGRect(origin: .zero, size: sz), cornerRadius: sz.height * 0.5).fill(); (text as NSString).draw(at: CGPoint(x: (sz.width - ts.width) * 0.5, y: (sz.height - ts.height) * 0.5), withAttributes: attrs) }
    }
    #endif
}
