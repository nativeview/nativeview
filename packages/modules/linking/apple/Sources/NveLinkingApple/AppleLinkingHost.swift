import CNveAbi
import Foundation
import NveHost
import NveHostAbi

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

private func trimAsciiWhitespace(_ raw: String) -> String {
    let bytes = Array(raw.utf8)
    var start = 0
    var end = bytes.count
    while start < end && (bytes[start] == 0x20 || bytes[start] == 0x09 || bytes[start] == 0x0D || bytes[start] == 0x0A) {
        start += 1
    }
    while end > start && (bytes[end - 1] == 0x20 || bytes[end - 1] == 0x09 || bytes[end - 1] == 0x0D || bytes[end - 1] == 0x0A) {
        end -= 1
    }
    return String(decoding: bytes[start..<end], as: UTF8.self)
}

private func validateLinkingUrlComponents(_ raw: String) throws -> (trimmed: String, url: URL) {
    let trimmed = trimAsciiWhitespace(raw)
    guard !trimmed.isEmpty else {
        throw DirectError.status(ModStatus.invalidArg.rawValue)
    }
    let bytes = Array(trimmed.utf8)
    for b in bytes {
        if b < 0x20 || b == 0x7F {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }
    guard let colon = bytes.firstIndex(of: UInt8(ascii: ":")), colon > 0, colon + 1 < bytes.count else {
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
    guard let url = URL(string: trimmed), let scheme = url.scheme, !scheme.isEmpty else {
        throw DirectError.status(ModStatus.invalidArg.rawValue)
    }
    return (trimmed, url)
}

private func validateLinkingUrl(_ raw: String) throws -> URL {
    try validateLinkingUrlComponents(raw).url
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
    public static let maxPendingUrls = 16

    private struct PendingEntry: Sendable {
        let surfaceId: UInt32
        let url: String
    }

    private final class State: @unchecked Sendable {
        let lock = NSLock()
        var storedInitialUrl: String?
        var pendingUrls: [PendingEntry] = []
        var eventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)
        #if os(macOS)
        var observerGen: UInt64 = 0
        var urlTarget: AppleUrlEventTarget?
        #endif

        init(initialUrl: String?) {
            if let raw = initialUrl, !raw.isEmpty,
               let validated = try? validateLinkingUrlComponents(raw).trimmed {
                self.storedInitialUrl = validated
                self.pendingUrls.append(PendingEntry(surfaceId: 0, url: validated))
            } else {
                self.storedInitialUrl = nil
            }
        }

        func enqueueLocked(_ url: String, surfaceId: UInt32) {
            if pendingUrls.count >= AppleLinkingHost.maxPendingUrls {
                pendingUrls.removeFirst()
            }
            pendingUrls.append(PendingEntry(surfaceId: surfaceId, url: url))
        }
    }

    private let state: State

    public init(initialUrl: String? = nil) {
        self.state = State(initialUrl: initialUrl)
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
        state.lock.lock()
        defer { state.lock.unlock() }
        return state.storedInitialUrl
    }

    public func takePendingUrl(surface: NveSurfaceToken) throws -> String? {
        state.lock.lock()
        defer { state.lock.unlock() }
        guard let idx = state.pendingUrls.firstIndex(where: {
            $0.surfaceId == 0 || $0.surfaceId == surface.surface_id
        }) else {
            return nil
        }
        return state.pendingUrls.remove(at: idx).url
    }

    public func setInitialUrl(_ url: String) {
        guard let validated = try? validateLinkingUrlComponents(url).trimmed else { return }
        state.lock.lock()
        state.storedInitialUrl = validated
        state.enqueueLocked(validated, surfaceId: 0)
        state.lock.unlock()
    }

    @discardableResult
    public func handleIncomingUrl(
        _ url: String,
        target: NveSurfaceToken = NveSurfaceToken(surface_id: 0, reload_gen: 0)
    ) -> Int32 {
        let validated: String
        do {
            validated = try validateLinkingUrlComponents(url).trimmed
        } catch let err as DirectError {
            if case .status(let code) = err { return code }
            return ModStatus.invalidArg.rawValue
        } catch {
            return ModStatus.invalidArg.rawValue
        }
        let canon = target.surface_id == 0 ? NveSurfaceToken(surface_id: 0, reload_gen: 0) : target
        state.lock.lock()
        if state.storedInitialUrl == nil {
            state.storedInitialUrl = validated
        }
        state.enqueueLocked(validated, surfaceId: canon.surface_id)
        let sink = state.eventSink
        state.lock.unlock()
        guard sink.emit_fn != nil else { return ModStatus.ok.rawValue }
        return LinkingHostRegistration.emitUrlReceived(sink: sink, target: canon, url: validated)
    }

    public func startObserving(sink: NveDirectEventSink) {
        let st = state
        #if os(macOS)
        let newTarget = AppleUrlEventTarget { [weak self] incoming in
            _ = self?.handleIncomingUrl(incoming)
        }
        #endif
        st.lock.lock()
        st.eventSink = sink
        #if os(macOS)
        st.observerGen &+= 1
        let gen = st.observerGen
        let activeTarget: AppleUrlEventTarget
        if let existing = st.urlTarget {
            activeTarget = existing
        } else {
            st.urlTarget = newTarget
            activeTarget = newTarget
        }
        #endif
        st.lock.unlock()

        #if os(macOS)
        let install: @Sendable () -> Void = {
            st.lock.lock()
            let current = (st.observerGen == gen && st.urlTarget === activeTarget)
            st.lock.unlock()
            guard current else { return }
            NSAppleEventManager.shared().setEventHandler(
                activeTarget,
                andSelector: #selector(AppleUrlEventTarget.handleGetUrlEvent(_:withReplyEvent:)),
                forEventClass: AEEventClass(kInternetEventClass),
                andEventID: AEEventID(kAEGetURL)
            )
        }
        if Thread.isMainThread {
            install()
        } else {
            DispatchQueue.main.async(execute: install)
        }
        #endif
    }

    public func stopObserving() {
        let st = state
        st.lock.lock()
        st.eventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)
        #if os(macOS)
        st.observerGen &+= 1
        let gen = st.observerGen
        let oldTarget = st.urlTarget
        st.urlTarget = nil
        #endif
        st.lock.unlock()

        #if os(macOS)
        if let oldTarget {
            // Retain `oldTarget` until removal completes on the main queue and check `observerGen`
            // so a delayed stop cannot wipe out a newer `startObserving()` handler (zero UAF/ABA).
            let remove: @Sendable () -> Void = {
                st.lock.lock()
                let stillStale = (st.observerGen == gen)
                st.lock.unlock()
                if stillStale {
                    NSAppleEventManager.shared().removeEventHandler(
                        forEventClass: AEEventClass(kInternetEventClass),
                        andEventID: AEEventID(kAEGetURL)
                    )
                }
                withExtendedLifetime(oldTarget) {}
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
