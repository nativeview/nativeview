/// Where an app's `nv_get_interface` comes from: an explicit pointer, a statically linked archive, or
/// the process image.

import CNvAbi
import Foundation
import NativeViewHost

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// The address of `name` in any image loaded into this process, statically linked ones included.
func nvProcessSymbol(_ name: String) -> UnsafeMutableRawPointer? {
    #if canImport(Darwin)
    let everyImage = UnsafeMutableRawPointer(bitPattern: -2)  // `RTLD_DEFAULT`, a macro Swift cannot import
    #else
    let everyImage: UnsafeMutableRawPointer? = nil
    #endif
    return dlsym(everyImage, name)
}

/// Origin of a resolved `nv_get_interface` entry point.
public enum NvInterfaceResolutionSource: Equatable, Sendable {
    /// The caller passed the C function pointer.
    case explicit
    /// Registered in an `NvStaticInterfaceTable` (static `lib*.a` archives in App Store apps).
    case staticTable
    /// A `.dylib` the runtime loads (`NvRuntimeSession.loadAppModule`).
    case dynamicLibrary
    /// Found in the process image.
    case processSymbol
}

/// Thread-safe registry of statically linked apps, so an App Store app needs no `dlopen` and two
/// archives can register their entry points under different names.
///
/// ```swift
/// @_silgen_name("nv_get_interface")
/// func my_nv_get_interface(_ interfaceId: UInt32) -> UnsafeRawPointer?
///
/// NvStaticInterfaceTable.shared.register(symbol: "nv_get_interface", getInterface: my_nv_get_interface)
/// ```
public final class NvStaticInterfaceTable: Sendable {
    public static let shared = NvStaticInterfaceTable()

    private let entries = NvLockedState<[String: NvGetInterfaceFn]>([:])

    public init() {}

    /// Registers `getInterface` under `symbol`, replacing an earlier entry. Surrounding whitespace is
    /// ignored here and in every lookup; an empty name registers nothing.
    public func register(symbol: String, getInterface: @escaping NvGetInterfaceFn) {
        let key = Self.key(symbol)
        guard !key.isEmpty else { return }
        entries.withLock { $0[key] = getInterface }
    }

    /// Removes `symbol`; returns whether it was registered.
    @discardableResult
    public func unregister(symbol: String) -> Bool {
        entries.withLock { $0.removeValue(forKey: Self.key(symbol)) != nil }
    }

    public func resolve(symbol: String) -> NvGetInterfaceFn? { entries.withLock { $0[Self.key(symbol)] } }

    public func clear() { entries.withLock { $0.removeAll() } }

    /// Registered names, sorted.
    public var registeredSymbols: [String] { entries.withLock { $0.keys.sorted() } }

    fileprivate static func key(_ symbol: String) -> String { symbol.trimmingCharacters(in: .whitespacesAndNewlines) }
}

/// An app entry point for `NvRuntimeSession.attachApp` and where it came from.
public struct NvResolvedInterface {
    public let getInterface: NvGetInterfaceFn
    public let source: NvInterfaceResolutionSource

    public init(getInterface: @escaping NvGetInterfaceFn, source: NvInterfaceResolutionSource) {
        self.getInterface = getInterface
        self.source = source
    }
}

/// Resolves an in-process app. App `.dylib`s are not resolved here: the runtime loads them
/// (`NvRuntimeSession.loadAppModule`), so a host never `dlopen`s app code.
public enum NvInterfaceResolver {
    /// `getInterface` when given, else `symbol` from `staticTable`, else from the process image.
    /// Whitespace around `symbol` is ignored.
    public static func resolve(
        symbol: String,
        getInterface: NvGetInterfaceFn? = nil,
        staticTable: NvStaticInterfaceTable = .shared
    ) -> NvResolvedInterface? {
        if let getInterface { return NvResolvedInterface(getInterface: getInterface, source: .explicit) }
        let symbol = NvStaticInterfaceTable.key(symbol)
        guard !symbol.isEmpty else { return nil }
        if let entry = staticTable.resolve(symbol: symbol) {
            return NvResolvedInterface(getInterface: entry, source: .staticTable)
        }
        guard let address = nvProcessSymbol(symbol) else { return nil }
        return NvResolvedInterface(getInterface: unsafeBitCast(address, to: NvGetInterfaceFn.self), source: .processSymbol)
    }
}
