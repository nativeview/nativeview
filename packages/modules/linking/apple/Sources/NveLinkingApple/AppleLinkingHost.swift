import CNveAbi
import Foundation
import NveHost
import NveHostAbi

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// Maximum number of queued deep links (`nve_linking::contract::MAX_PENDING_URLS`).
let maxPendingUrls = 16
/// Maximum accepted URL length in UTF-8 bytes (`nve_linking::contract::MAX_URL_BYTES`).
let maxUrlBytes = 8 * 1024

private func isTrimByte(_ b: UInt8) -> Bool {
    b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0C || b == 0x0D
}

private func isAsciiAlpha(_ b: UInt8) -> Bool {
    (b >= 0x41 && b <= 0x5A) || (b >= 0x61 && b <= 0x7A)
}

/// Validates a deep link per `nve_linking::contract` (trim `SP HT LF FF CR`; 1...8 KiB; no byte
/// `<= 0x20` or `0x7F`; RFC 3986 scheme; non-empty target), returning the trimmed URL.
func validateLinkingUrl(_ raw: String) -> String? {
    let bytes = Array(raw.utf8)
    var start = 0
    var end = bytes.count
    while start < end && isTrimByte(bytes[start]) { start += 1 }
    while end > start && isTrimByte(bytes[end - 1]) { end -= 1 }
    let url = bytes[start..<end]
    guard !url.isEmpty, url.count <= maxUrlBytes, url.allSatisfy({ $0 > 0x20 && $0 != 0x7F }) else { return nil }
    guard let colon = url.firstIndex(of: 0x3A), colon > start, colon + 1 < end, isAsciiAlpha(url[start]) else { return nil }
    let schemeOk = url[(start + 1)..<colon].allSatisfy {
        isAsciiAlpha($0) || ($0 >= 0x30 && $0 <= 0x39) || $0 == 0x2B || $0 == 0x2D || $0 == 0x2E
    }
    return schemeOk ? String(decoding: url, as: UTF8.self) : nil
}

/// The contract's bounded FIFO of validated deep links, each addressed to one surface id or
/// broadcast (`0`, claimed by whichever surface drains it first). Not thread-safe on its own.
final class PendingUrlQueue {
    private var entries: [(target: UInt32, url: String)] = []

    var count: Int { entries.count }

    /// Validates `raw` and appends it for `target`, evicting the oldest entry when full.
    @discardableResult
    func enqueue(_ raw: String, target: UInt32) -> Bool {
        guard let url = validateLinkingUrl(raw) else { return false }
        append(url, target: target)
        return true
    }

    /// Launch-URL replay: a no-op while the identical `(target, url)` entry is still pending.
    @discardableResult
    func enqueueLaunch(_ raw: String, target: UInt32) -> Bool {
        guard let url = validateLinkingUrl(raw) else { return false }
        if !entries.contains(where: { $0.target == target && $0.url == url }) { append(url, target: target) }
        return true
    }

    private func append(_ url: String, target: UInt32) {
        if entries.count >= maxPendingUrls { entries.removeFirst() }
        entries.append((target, url))
    }

    /// Pops the oldest entry targeted at `surface` or broadcast.
    func take(surface: UInt32) -> String? {
        guard let idx = entries.firstIndex(where: { $0.target == 0 || $0.target == surface }) else { return nil }
        return entries.remove(at: idx).url
    }

    /// Drops every entry targeted at the destroyed `surface` (broadcast entries stay).
    func discard(surface: UInt32) {
        if surface != 0 { entries.removeAll { $0.target == surface } }
    }
}

private func parsedUrl(_ raw: String) throws -> URL {
    guard let valid = validateLinkingUrl(raw), let url = URL(string: valid) else {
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

/// Native Apple Direct-FFI linking leaf (`NSWorkspace` / `UIApplication`). The host forwards every
/// inbound deep link (SwiftUI `.onOpenURL`, `AppDelegate` / `SceneDelegate` callbacks) to
/// [handleIncomingUrl]: the one inbound path, which queues the URL and then wakes consumers.
public final class AppleLinkingHost: HybridLinkingHost, @unchecked Sendable {
    private let lock = NSLock()
    private let pending = PendingUrlQueue()
    private var eventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)

    public init() {}

    public func openUrl(surface _: NveSurfaceToken, url: String) throws {
        let parsed = try parsedUrl(url)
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
        let parsed = try parsedUrl(url)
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

    public func takePendingUrl(surface: NveSurfaceToken) throws -> String? {
        lock.lock()
        defer { lock.unlock() }
        return pending.take(surface: surface.surface_id)
    }

    /// Queues `url` for `target.surface_id` (`0` = broadcast), then wakes every surface with the
    /// payload-free `url_received` (routing lives in the queue; a surface without matching entries
    /// drains nothing). Returns `invalidArg` (nothing queued) for a rejected URL.
    @discardableResult
    public func handleIncomingUrl(
        _ url: String,
        target: NveSurfaceToken = NveSurfaceToken(surface_id: 0, reload_gen: 0)
    ) -> Int32 {
        lock.lock()
        let queued = pending.enqueue(url, target: target.surface_id)
        let sink = eventSink
        lock.unlock()
        guard queued else { return ModStatus.invalidArg.rawValue }
        guard sink.emit_fn != nil else { return ModStatus.ok.rawValue }
        return LinkingHostRegistration.emitUrlReceived(sink: sink, target: NveSurfaceToken(surface_id: 0, reload_gen: 0))
    }

    /// Drops a destroyed surface's (e.g. a closed window's) targeted deep links.
    public func discardSurface(_ surfaceId: UInt32) {
        lock.lock()
        pending.discard(surface: surfaceId)
        lock.unlock()
    }

    /// Attaches (or, with a null sink, detaches) the runtime's `url_received` event sink.
    public func setEventSink(_ sink: NveDirectEventSink) {
        lock.lock()
        eventSink = sink
        lock.unlock()
    }
}
