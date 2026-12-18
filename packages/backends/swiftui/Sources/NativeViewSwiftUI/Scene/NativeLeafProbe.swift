#if os(macOS)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif
import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI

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

    /// Environment the probed size depends on beyond the probe key: the Dynamic Type category on
    /// UIKit (a category change re-probes); AppKit controls have fixed metrics.
    @MainActor
    private static var environmentKey: String {
        #if canImport(UIKit) && !os(watchOS)
        UIApplication.shared.preferredContentSizeCategory.rawValue
        #else
        ""
        #endif
    }

    /// Ideal (unconstrained) size of `view` as SwiftUI lays it out, rounded up to whole points;
    /// `nil` when it has no area.
    @MainActor
    public static func idealSize<V: View>(of view: V) -> CGSize? {
        #if os(watchOS)
        return nil
        #else
        let host = ProbeHost.controller
        host.rootView = AnyView(view.fixedSize())
        let unbounded = CGSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        let size = host.sizeThatFits(in: unbounded)
        host.rootView = AnyView(EmptyView())
        guard size.width.isFinite, size.height.isFinite, size.width > 0, size.height > 0 else { return nil }
        return CGSize(width: ceil(size.width), height: ceil(size.height))
        #endif
    }
}

#if !os(watchOS)
/// One reusable hosting controller for every probe (hosting controllers are costly to create).
@MainActor
private enum ProbeHost {
    #if os(macOS)
    static let controller = NSHostingController(rootView: AnyView(EmptyView()))
    #else
    static let controller = UIHostingController(rootView: AnyView(EmptyView()))
    #endif
}
#endif
