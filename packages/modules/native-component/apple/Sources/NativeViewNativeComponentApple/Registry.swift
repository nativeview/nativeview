import Foundation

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
public final class NvNativeComponentRegistry: @unchecked Sendable {
    /// Process-wide default registry used by `NvNativeComponentOverlayComponent()`.
    public static let shared = NvNativeComponentRegistry()

    private static let maxWarnedNames = 1024

    private let lock = NSLock()
    private var factories: [String: any NvNativeComponentFactory] = [:]
    private var warnedNames: Set<String> = []

    public init() {}

    /// Registers (or replaces) the factory for `name`. Empty or oversized names are ignored.
    public func register(_ factory: any NvNativeComponentFactory, forName name: String) {
        let byteLen = name.utf8.count
        guard byteLen > 0, byteLen <= NvNativeComponentPlaceholderStyle.maxNameBytes else { return }
        lock.lock()
        factories[name] = factory
        lock.unlock()
    }

    /// Removes any factory registered for `name`.
    public func unregister(name: String) {
        lock.lock()
        factories.removeValue(forKey: name)
        lock.unlock()
    }

    /// Looks up the registered factory for `name` (`nil` when unregistered, empty, or oversized).
    public func factory(forName name: String) -> (any NvNativeComponentFactory)? {
        let byteLen = name.utf8.count
        guard byteLen > 0, byteLen <= NvNativeComponentPlaceholderStyle.maxNameBytes else { return nil }
        lock.lock()
        let found = factories[name]
        lock.unlock()
        return found
    }

    /// Records a bounded key for `name` as warned; returns `true` only on the first call for that
    /// key (up to `maxWarnedNames` distinct keys to prevent unbounded growth on invalid inputs).
    @discardableResult
    public func markWarnedOnce(name: String) -> Bool {
        let key = NvNativeComponentPlaceholderStyle.warningKey(for: name)
        lock.lock()
        defer { lock.unlock() }
        if warnedNames.contains(key) || warnedNames.count >= Self.maxWarnedNames {
            return false
        }
        return warnedNames.insert(key).inserted
    }

    /// Removes all registered factories and resets warned-name tracking (intended for tests).
    public func removeAll() {
        lock.lock()
        factories.removeAll()
        warnedNames.removeAll()
        lock.unlock()
    }
}
#endif
