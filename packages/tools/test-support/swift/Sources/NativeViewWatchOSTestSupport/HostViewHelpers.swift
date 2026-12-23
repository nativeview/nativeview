import Foundation

#if os(macOS)
import AppKit

/// Recursively collects every view matching `type` in `root`'s subview hierarchy.
@MainActor
public func nvFindViews<T: NSView>(_ type: T.Type, in root: NSView) -> [T] {
    var out: [T] = []
    if let hit = root as? T { out.append(hit) }
    for sub in root.subviews { out.append(contentsOf: nvFindViews(type, in: sub)) }
    return out
}

/// Pumps the main RunLoop briefly so SwiftUI `NSHostingView` layout and overlay updates settle.
@MainActor
public func nvPumpRunLoop(_ seconds: TimeInterval = 0.05) {
    RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds))
}

/// Renders `view` into an offscreen RGBA8 `NSBitmapImageRep` for live AppKit pixel assertions.
@MainActor
public func nvRenderOffscreen(_ view: NSView) -> NSBitmapImageRep? {
    let size = view.bounds.size
    guard let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: Int(size.width),
        pixelsHigh: Int(size.height),
        bitsPerSample: 8,
        samplesPerPixel: 4,
        hasAlpha: true,
        isPlanar: false,
        colorSpaceName: .deviceRGB,
        bytesPerRow: 0,
        bitsPerPixel: 0
    ) else { return nil }
    rep.size = size
    view.cacheDisplay(in: view.bounds, to: rep)
    return rep
}

/// Reads an sRGB `NSColor` pixel at `(x, y)` from `rep`.
@MainActor
public func nvSrgbColor(_ rep: NSBitmapImageRep, x: Int, y: Int) -> NSColor? {
    rep.colorAt(x: x, y: y)?.usingColorSpace(.sRGB)
}
#endif
