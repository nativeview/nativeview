import Foundation
import NativeViewHost

#if os(macOS)
import AppKit
public typealias NvNativeComponentPlatformView = NSView
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
public typealias NvNativeComponentPlatformView = UIView
#endif

/// Thread-safe callback emitting a named custom event with verbatim `NvBinValue` payload bytes
/// back to the hosting NativeView surface (`false` when the host is gone or `name` is empty).
public typealias NvNativeComponentEmit = @Sendable (_ name: String, _ payload: Data) -> Bool

#if !os(watchOS)
/// Swift factory creating, updating, and releasing platform-native views (`NSView` / `UIView`)
/// for one registered `nv.native_component` name.
@MainActor
public protocol NvNativeComponentFactory: AnyObject {
    /// Creates a native view initialized from `props` (`NvBinValue` bytes); `emit` stays valid
    /// until `releaseView(_:)` is called on unmount or component rename.
    func createView(props: Data, emit: @escaping NvNativeComponentEmit) -> NvNativeComponentPlatformView

    /// Updates an already-mounted view when its decoded `props` bytes change.
    func updateView(_ view: NvNativeComponentPlatformView, props: Data)

    /// Releases any per-view state before the host detaches and discards `view`.
    func releaseView(_ view: NvNativeComponentPlatformView)
}

public extension NvNativeComponentFactory {
    func releaseView(_ view: NvNativeComponentPlatformView) {}
}

/// Thread-safe name -> factory registry for `nv.native_component` on SwiftUI / Apple hosts.
public final class NvNativeComponentRegistry: Sendable {
    /// Process-wide default registry used by `NvNativeComponentOverlayComponent()`.
    public static let shared = NvNativeComponentRegistry()

    private static let maxWarnedNames = 1024

    private struct State {
        var factories: [String: any NvNativeComponentFactory] = [:]
        var warnedNames: Set<String> = []
    }

    private let state = NvLockedState(State())

    public init() {}

    /// Registers (or replaces) the factory for `name`. Empty or oversized names are ignored.
    public func register(_ factory: any NvNativeComponentFactory, forName name: String) {
        let byteLen = name.utf8.count
        guard byteLen > 0, byteLen <= NvNativeComponentPlaceholderStyle.maxNameBytes else { return }
        state.withLock { $0.factories[name] = factory }
    }

    /// Removes any factory registered for `name`.
    public func unregister(name: String) {
        state.withLock { _ = $0.factories.removeValue(forKey: name) }
    }

    /// Looks up the registered factory for `name` (`nil` when unregistered, empty, or oversized).
    public func factory(forName name: String) -> (any NvNativeComponentFactory)? {
        let byteLen = name.utf8.count
        guard byteLen > 0, byteLen <= NvNativeComponentPlaceholderStyle.maxNameBytes else { return nil }
        return state.withLockUnchecked { $0.factories[name] }
    }

    /// Records a bounded key for `name` as warned; returns `true` only on the first call for that
    /// key (up to `maxWarnedNames` distinct keys to prevent unbounded growth on invalid inputs).
    @discardableResult
    public func markWarnedOnce(name: String) -> Bool {
        let key = NvNativeComponentPlaceholderStyle.warningKey(for: name)
        return state.withLock { s in
            if s.warnedNames.contains(key) || s.warnedNames.count >= Self.maxWarnedNames {
                return false
            }
            return s.warnedNames.insert(key).inserted
        }
    }

    /// Removes all registered factories and resets warned-name tracking (intended for tests).
    public func removeAll() {
        state.withLock { s in
            s.factories.removeAll()
            s.warnedNames.removeAll()
        }
    }
}
#endif
