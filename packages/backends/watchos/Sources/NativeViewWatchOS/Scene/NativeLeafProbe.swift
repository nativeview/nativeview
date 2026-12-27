import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI
#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// Border-box size the real SwiftUI control of a leaf reports, and the narrowest border-box width
/// the leaf may shrink to under `MinContent`.
public struct NvNativeLeafBox: Equatable, Sendable {
    public var width: CGFloat
    public var height: CGFloat
    public var minWidth: CGFloat

    public init(width: CGFloat, height: CGFloat, minWidth: CGFloat) {
        self.width = width
        self.height = height
        self.minWidth = minWidth
    }
}

/// Sizes overlay leaves to the SwiftUI control they mount, so the layout box is the drawn control.
///
/// SwiftUI views lay out on the main thread only. `measure` probes there (memoized per probe key
/// and, on UIKit, per Dynamic Type category) and records the native height; on any other thread,
/// or when the control reports no size, it falls back to the module's content measure at the
/// last native height (the policy height before the first probe).
public final class NvNativeLeafProbe: Sendable {
    private struct State {
        var boxes: [String: NvNativeLeafBox] = [:]
        var lastHeight: CGFloat?
    }

    /// Distinct probe results kept before the memo starts over (one per label set in practice).
    private static let memoCapacity = 128

    private let state = NvLockedState(State())

    public init() {}

    /// Content-box size for `input`: the `probe` box (keyed by `key`, the inputs that change it)
    /// on the main thread, else `fallback(lastNativeHeight ?? defaultHeight)`. `nil` with visual
    /// children (fail closed: children size the node).
    public func measure(
        _ input: NvLeafMeasureInput,
        key: String,
        defaultHeight: CGFloat,
        probe: @MainActor () -> NvNativeLeafBox?,
        fallback: (CGFloat) -> CGSize?
    ) -> CGSize? {
        if input.hasVisualChildren { return nil }
        if Thread.isMainThread, let box = MainActor.assumeIsolated({ probeBox(key: key, probe: probe) }) {
            return input.measureClampedBox(defaultWidth: box.width, defaultHeight: box.height, minWidth: box.minWidth)
        }
        return fallback(state.withLock { $0.lastHeight } ?? defaultHeight)
    }

    @MainActor
    private func probeBox(key: String, probe: @MainActor () -> NvNativeLeafBox?) -> NvNativeLeafBox? {
        let memoKey = Self.environmentKey + "\u{1F}" + key
        if let hit = state.withLock({ $0.boxes[memoKey] }) {
            state.withLock { $0.lastHeight = hit.height }
            return hit
        }
        guard let box = probe(), box.width.isFinite, box.height.isFinite, box.width > 0, box.height > 0 else {
            return nil
        }
        state.withLock {
            if $0.boxes.count >= Self.memoCapacity { $0.boxes.removeAll(keepingCapacity: true) }
            $0.boxes[memoKey] = box
            $0.lastHeight = box.height
        }
        return box
    }

    @MainActor
    private static var environmentKey: String {
        #if canImport(UIKit) && !os(watchOS)
        UIApplication.shared.preferredContentSizeCategory.rawValue
        #else
        ""
        #endif
    }

    #if os(macOS)
    @MainActor private static let host = NSHostingController(rootView: AnyView(EmptyView()))
    #elseif canImport(UIKit) && !os(watchOS)
    @MainActor private static let host = UIHostingController(rootView: AnyView(EmptyView()))
    #endif

    /// Ask SwiftUI for the ideal size, keeping the control alive only during the probe.
    @MainActor
    public static func idealSize<V: View>(of view: V) -> CGSize? {
        #if os(watchOS)
        // SwiftUI reports layout before invoking the drawing closure. Measuring
        // needs neither a graphics context nor a rasterized image.
        var size = CGSize.zero
        ImageRenderer(content: view.fixedSize()).render { proposed, _ in size = proposed }
        #else
        host.rootView = AnyView(view.fixedSize())
        defer { host.rootView = AnyView(EmptyView()) }
        let size = host.sizeThatFits(in: CGSize(width: CGFloat.greatestFiniteMagnitude,
                                               height: CGFloat.greatestFiniteMagnitude))
        #endif
        guard size.width.isFinite, size.height.isFinite, size.width > 0, size.height > 0 else { return nil }
        return CGSize(width: ceil(size.width), height: ceil(size.height))
    }
}
