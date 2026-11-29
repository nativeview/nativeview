import CNveAbi
import Foundation
import NveHost
import NveHostAbi

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

private func validateLinkingUrl(_ raw: String) throws -> URL {
    guard !raw.isEmpty else {
        throw DirectError.status(ModStatus.invalidArg.rawValue)
    }
    let bytes = Array(raw.utf8)
    for b in bytes {
        if b <= 0x20 || b == 0x7F {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }
    guard let colon = bytes.firstIndex(of: UInt8(ascii: ":")), colon > 0 else {
        throw DirectError.status(ModStatus.invalidArg.rawValue)
    }
    let first = bytes[0]
    let isAlpha = (first >= 0x41 && first <= 0x5A) || (first >= 0x61 && first <= 0x7A)
    guard isAlpha else {
        throw DirectError.status(ModStatus.invalidArg.rawValue)
    }
    for idx in 1 ..< colon {
        let c = bytes[idx]
        let ok = (c >= 0x41 && c <= 0x5A) || (c >= 0x61 && c <= 0x7A) ||
            (c >= 0x30 && c <= 0x39) || c == 0x2B || c == 0x2D || c == 0x2E
        if !ok {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }
    guard let url = URL(string: raw), let scheme = url.scheme, !scheme.isEmpty else {
        throw DirectError.status(ModStatus.invalidArg.rawValue)
    }
    return url
}

#if canImport(UIKit) && !os(watchOS)
@MainActor
private func uiApplicationCanOpenUrl(_ url: URL) -> Bool {
    // Dynamic dispatch avoids iOS 27 SDK deprecation warnings under `-warnings-as-errors`
    // while calling the exact `-[UIApplication canOpenURL:]` OS API on iOS 16–27.
    let app = UIApplication.shared
    let sel = NSSelectorFromString("canOpenURL:")
    guard app.responds(to: sel), let imp = app.method(for: sel) else {
        return false
    }
    typealias Fn = @convention(c) (AnyObject, Selector, NSURL) -> ObjCBool
    let fn = unsafeBitCast(imp, to: Fn.self)
    return fn(app, sel, url as NSURL).boolValue
}
#endif

#if os(macOS)
private final class AppleUrlEventTarget: NSObject, @unchecked Sendable {
    private let onUrl: @Sendable (String) -> Void

    init(onUrl: @escaping @Sendable (String) -> Void) {
        self.onUrl = onUrl
    }

    @objc func handleGetUrlEvent(_ event: NSAppleEventDescriptor, withReplyEvent _: NSAppleEventDescriptor) {
        if let urlStr = event.paramDescriptor(forKeyword: AEKeyword(keyDirectObject))?.stringValue, !urlStr.isEmpty {
            onUrl(urlStr)
        }
    }
}
#endif

/// Native Apple Direct-FFI linking leaf (`NSWorkspace` / `UIApplication` + deep-link push).
public final class AppleLinkingHost: HybridLinkingHost, @unchecked Sendable {
    private let lock = NSLock()
    private var storedInitialUrl: String?
    private var eventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)
    #if os(macOS)
    private var urlTarget: AppleUrlEventTarget?
    #endif

    public init(initialUrl: String? = nil) {
        self.storedInitialUrl = initialUrl?.isEmpty == false ? initialUrl : nil
    }

    deinit {
        stopObserving()
    }

    public func openUrl(surface _: NveSurfaceToken, url: String) throws {
        let parsed = try validateLinkingUrl(url)
        #if os(macOS)
        let ok: Bool
        if Thread.isMainThread {
            ok = NSWorkspace.shared.open(parsed)
        } else {
            ok = DispatchQueue.main.sync {
                NSWorkspace.shared.open(parsed)
            }
        }
        if !ok {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        #elseif canImport(UIKit) && !os(watchOS)
        if Thread.isMainThread {
            MainActor.assumeIsolated {
                UIApplication.shared.open(parsed, options: [:], completionHandler: nil)
            }
        } else {
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    UIApplication.shared.open(parsed, options: [:], completionHandler: nil)
                }
            }
        }
        #else
        _ = parsed
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func canOpenUrl(surface _: NveSurfaceToken, url: String) throws -> Bool {
        let parsed = try validateLinkingUrl(url)
        #if os(macOS)
        return NSWorkspace.shared.urlForApplication(toOpen: parsed) != nil
        #elseif canImport(UIKit) && !os(watchOS)
        if Thread.isMainThread {
            return MainActor.assumeIsolated { uiApplicationCanOpenUrl(parsed) }
        }
        return DispatchQueue.main.sync {
            MainActor.assumeIsolated { uiApplicationCanOpenUrl(parsed) }
        }
        #else
        _ = parsed
        return false
        #endif
    }

    public func initialUrl(surface _: NveSurfaceToken) throws -> String? {
        lock.lock()
        defer { lock.unlock() }
        return storedInitialUrl
    }

    public func setInitialUrl(_ url: String) {
        guard !url.isEmpty else { return }
        lock.lock()
        storedInitialUrl = url
        lock.unlock()
    }

    @discardableResult
    public func handleIncomingUrl(
        _ url: String,
        target: NveSurfaceToken = NveSurfaceToken(surface_id: 0, reload_gen: 0)
    ) -> Int32 {
        guard !url.isEmpty else { return ModStatus.invalidArg.rawValue }
        lock.lock()
        if storedInitialUrl == nil {
            storedInitialUrl = url
        }
        let sink = eventSink
        lock.unlock()
        guard sink.emit_fn != nil else { return ModStatus.ok.rawValue }
        return LinkingHostRegistration.emitUrlReceived(sink: sink, target: target, url: url)
    }

    public func startObserving(sink: NveDirectEventSink) {
        #if os(macOS)
        let target = AppleUrlEventTarget { [weak self] incoming in
            _ = self?.handleIncomingUrl(incoming)
        }
        #endif
        lock.lock()
        eventSink = sink
        #if os(macOS)
        let hadTarget = urlTarget != nil
        if !hadTarget {
            urlTarget = target
        }
        #endif
        lock.unlock()

        #if os(macOS)
        if !hadTarget {
            let install = {
                NSAppleEventManager.shared().setEventHandler(
                    target,
                    andSelector: #selector(AppleUrlEventTarget.handleGetUrlEvent(_:withReplyEvent:)),
                    forEventClass: AEEventClass(kInternetEventClass),
                    andEventID: AEEventID(kAEGetURL)
                )
            }
            if Thread.isMainThread {
                install()
            } else {
                DispatchQueue.main.sync(execute: install)
            }
        }
        #endif
    }

    public func stopObserving() {
        lock.lock()
        eventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)
        #if os(macOS)
        let removed = urlTarget != nil
        urlTarget = nil
        #endif
        lock.unlock()

        #if os(macOS)
        if removed {
            let remove = {
                NSAppleEventManager.shared().removeEventHandler(
                    forEventClass: AEEventClass(kInternetEventClass),
                    andEventID: AEEventID(kAEGetURL)
                )
            }
            if Thread.isMainThread {
                remove()
            } else {
                DispatchQueue.main.async(execute: remove)
            }
        }
        #endif
    }
}
