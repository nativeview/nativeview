import CNvAbi
import NativeViewHost
import Darwin
import Foundation

// MARK: - Static + Dynamic `nv_get_interface` Resolver

/// Origin of a resolved `nv_get_interface` entry point.
public enum NvInterfaceResolutionSource: Equatable, Sendable {
    /// Caller supplied an explicit `NvGetInterfaceFn` C function pointer.
    case explicit
    /// Resolved from `NvStaticInterfaceTable` (App Store static `lib*.a` archives on iOS/tvOS/watchOS/visionOS).
    case staticTable
    /// A `.dylib` path the runtime loads (`load_app_module`), for dev hot reload / macOS.
    case dynamicLibrary
    /// Dynamically resolved from the current process image via `dlopen(nil, RTLD_NOW)` / `dlsym`.
    case processSymbol
}

/// Thread-safe static interface registry enabling App Store iOS, tvOS, watchOS, and visionOS apps
/// to link Rust `lib*.a` archives statically without `dlopen` of unsigned dynamic libraries.
///
/// Example for a statically linked Rust crate exporting `nv_get_interface`:
/// ```swift
/// @_silgen_name("nv_get_interface")
/// func my_nv_get_interface(_ interfaceId: UInt32) -> UnsafeRawPointer?
///
/// NvStaticInterfaceTable.shared.register(
///     symbol: "nv_get_interface",
///     getInterface: my_nv_get_interface
/// )
/// ```
public final class NvStaticInterfaceTable: @unchecked Sendable {
    public static let shared = NvStaticInterfaceTable()

    private let lock = NSLock()
    private var entries: [String: NvGetInterfaceFn] = [:]

    public init() {}

    /// Registers a statically linked C `NvGetInterfaceFn` under `symbol`.
    public func register(symbol: String, getInterface: @escaping NvGetInterfaceFn) {
        let key = symbol.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !key.isEmpty else { return }
        lock.lock()
        entries[key] = getInterface
        lock.unlock()
    }

    /// Removes any static registration for `symbol`.
    @discardableResult
    public func unregister(symbol: String) -> Bool {
        lock.lock()
        let removed = entries.removeValue(forKey: symbol) != nil
        lock.unlock()
        return removed
    }

    /// Looks up the statically registered entry point for `symbol`.
    public func resolve(symbol: String) -> NvGetInterfaceFn? {
        lock.lock()
        let entry = entries[symbol]
        lock.unlock()
        return entry
    }

    /// Removes all static interface registrations.
    public func clear() {
        lock.lock()
        entries.removeAll()
        lock.unlock()
    }

    /// Sorted list of currently registered symbol names.
    public var registeredSymbols: [String] {
        lock.lock()
        let keys = entries.keys.sorted()
        lock.unlock()
        return keys
    }
}

/// Resolved app entry point (handed to `NvRuntimeApi.attach_app_interface`) paired with its
/// optional owned `dlopen` handle and provenance.
public struct NvResolvedInterface {
    public let getInterface: NvGetInterfaceFn
    public let source: NvInterfaceResolutionSource

    public init(getInterface: @escaping NvGetInterfaceFn, source: NvInterfaceResolutionSource) {
        self.getInterface = getInterface
        self.source = source
    }
}

/// Resolves an in-process app's `nv_get_interface`: explicit, a static archive
/// (`NvStaticInterfaceTable`), or the process image. App `.dylib`s are not resolved here: the
/// runtime loads them (`NvRuntimeSession.loadAppModule`), so the host never `dlopen`s app code.
public enum NvInterfaceResolver {
    /// Resolves `symbol` using precedence:
    /// 1. Explicit `getInterface` C function pointer.
    /// 2. `staticTable` registration.
    /// 3. The process image (`dlopen(nil)` / `dlsym`: an app linked into the host binary).
    public static func resolve(
        symbol: String,
        getInterface: NvGetInterfaceFn? = nil,
        staticTable: NvStaticInterfaceTable = .shared
    ) -> NvResolvedInterface? {
        if let getInterface {
            return NvResolvedInterface(getInterface: getInterface, source: .explicit)
        }
        if let registered = staticTable.resolve(symbol: symbol) {
            return NvResolvedInterface(getInterface: registered, source: .staticTable)
        }
        guard let processHandle = dlopen(nil, RTLD_NOW),
              let sym = dlsym(processHandle, symbol)
        else {
            return nil
        }
        return NvResolvedInterface(getInterface: unsafeBitCast(sym, to: NvGetInterfaceFn.self), source: .processSymbol)
    }
}
