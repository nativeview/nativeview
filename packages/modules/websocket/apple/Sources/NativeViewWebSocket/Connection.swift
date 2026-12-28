import Foundation
import NativeViewHost
import Darwin

/// A single URLSession socket. Releases all resources on explicit close or cancellation.
@MainActor
public final class Connection {
    public enum Event: Sendable {
        case opened
        case text(String)
        case binary(Data)
        case reconnecting(UInt32, UInt32)
        case closed(Int, String)
    }

    private let options: SocketOptions
    private let notify: @MainActor (Event) -> Void
    private let request: URLRequest
    private struct Pending: Sendable {
        var socket: URLSessionWebSocketTask?
        var worker: Task<Void, Never>?
    }
    private nonisolated let pending = NvLockedState(Pending())
    private var socket: URLSessionWebSocketTask? {
        get { pending.withLock { $0.socket } }
        set { pending.withLock { $0.socket = newValue } }
    }
    private var worker: Task<Void, Never>? {
        get { pending.withLock { $0.worker } }
        set { pending.withLock { $0.worker = newValue } }
    }
    private var done = false
    private var attempt: UInt32 = 0

    public init(options: SocketOptions, notify: @escaping @MainActor (Event) -> Void) throws {
        guard let url = URL(string: options.url),
              let scheme = url.scheme?.lowercased(), ["ws", "wss"].contains(scheme),
              url.host != nil, url.user == nil, url.password == nil, url.fragment == nil,
              !options.url.unicodeScalars.contains(where: CharacterSet.whitespacesAndNewlines.contains)
        else { throw URLError(.badURL) }
        let address = Self.addressScope(url.host ?? "")
        guard address != .restricted, (address != .loopback || options.allowLoopback),
              (scheme == "wss" || options.authorization == nil || address == .loopback)
        else { throw URLError(.unsupportedURL) }
        var request = URLRequest(url: url)
        for (name, value) in [("Authorization", options.authorization), ("Origin", options.origin)] {
            if let value {
                guard !value.unicodeScalars.contains(where: CharacterSet.controlCharacters.contains)
                else { throw URLError(.badURL) }
                request.setValue(value, forHTTPHeaderField: name)
            }
        }
        if let retry = options.retry, retry.initialMs == 0 || retry.limitMs < retry.initialMs || retry.limitMs > UInt32(Int32.max) {
            throw URLError(.badURL)
        }
        self.request = request
        self.options = options
        self.notify = notify
    }

    /// Call once. An open event follows the successful HTTP upgrade.
    public func start() {
        guard worker == nil, !done else { return }
        let delegate = Delegate(self)
        let task = URLSession.shared.webSocketTask(with: request)
        task.delegate = delegate
        socket = task
        task.resume()
        worker = Task { [weak self, delegate] in
            defer { withExtendedLifetime(delegate) {} }
            do {
                while !Task.isCancelled {
                    let message = try await task.receive()
                    guard let self, self.socket === task, !self.done else { return }
                    switch message {
                    case .string(let text): self.notify(.text(text))
                    case .data(let data): self.notify(.binary(data))
                    @unknown default: break
                    }
                }
            } catch {
                self?.finished(task)
            }
        }
    }

    public func send(_ message: URLSessionWebSocketTask.Message) async throws {
        guard let socket, !done else { throw URLError(.notConnectedToInternet) }
        try await socket.send(message)
    }

    public func close(code: Int = 1000, reason: String = "") throws {
        guard !done else { return }
        guard code == 1000 || (3000...4999).contains(code), reason.utf8.count <= 123,
              let close = URLSessionWebSocketTask.CloseCode(rawValue: code)
        else { throw URLError(.badURL) }
        done = true
        worker?.cancel()
        worker = nil
        socket?.cancel(with: close, reason: Data(reason.utf8))
        socket = nil
        notify(.closed(code, reason))
    }

    private func finished(_ task: URLSessionWebSocketTask) {
        guard !done, socket === task else { return }
        socket = nil
        worker = nil
        let code = task.closeCode.rawValue
        if code == 0 || code == 1006, let retry = options.retry, attempt < retry.attempts {
            let upper = UInt32(min(UInt64(retry.limitMs), UInt64(retry.initialMs) << min(attempt, 31)))
            let delay = UInt32.random(in: ((upper + 1) / 2)...upper)
            attempt += 1
            worker = Task { [weak self] in
                do { try await Task.sleep(for: .milliseconds(Int64(delay))) } catch { return }
                self?.worker = nil
                self?.start()
            }
            notify(.reconnecting(attempt, delay))
        } else {
            done = true
            notify(.closed(code == 0 ? 1006 : code, String(decoding: task.closeReason ?? Data(), as: UTF8.self)))
        }
    }

    deinit {
        let active = pending.value
        active.worker?.cancel()
        active.socket?.cancel()
    }

    private enum Scope { case loopback, restricted, remote }

    private static func addressScope(_ raw: String) -> Scope {
        let host = raw.lowercased().trimmingCharacters(in: CharacterSet(charactersIn: "[]."))
        if host == "localhost" { return .loopback }
        func classify(_ v4: ArraySlice<UInt8>) -> Scope {
            let bytes = Array(v4)
            let (a, b) = (bytes[0], bytes[1])
            if a == 127 { return .loopback }
            if a == 0 || a == 10 || a >= 224 || (a == 172 && (16...31).contains(b)) ||
                (a == 192 && b == 168) || (a == 169 && b == 254) ||
                (a == 100 && (64...127).contains(b)) || (a == 198 && (18...19).contains(b)) {
                return .restricted
            }
            return .remote
        }
        var ipv4 = in_addr()
        if inet_aton(host, &ipv4) == 1 {
            return withUnsafeBytes(of: ipv4) { classify(Array($0)[...]) }
        }
        var ipv6 = in6_addr()
        guard host.contains(":") else { return .remote }
        guard inet_pton(AF_INET6, host, &ipv6) == 1 else { return .restricted }
        let bytes = withUnsafeBytes(of: ipv6) { Array($0) }
        if bytes.prefix(15).allSatisfy({ $0 == 0 }), bytes[15] == 1 { return .loopback }
        if bytes.prefix(10).allSatisfy({ $0 == 0 }), bytes[10] == 255, bytes[11] == 255 {
            return classify(bytes.suffix(4))
        }
        if bytes[0] & 0xfe == 0xfc || bytes[0] == 255 ||
            (bytes[0] == 254 && bytes[1] >= 128) || bytes.prefix(12).allSatisfy({ $0 == 0 }) {
            return .restricted
        }
        return .remote
    }

    private final class Delegate: NSObject, URLSessionWebSocketDelegate, Sendable {
        private nonisolated let owner: @MainActor @Sendable () -> Connection?
        nonisolated init(_ value: Connection) { owner = { [weak value] in value } }

        nonisolated func urlSession(_ session: URLSession, webSocketTask task: URLSessionWebSocketTask,
                        didOpenWithProtocol proto: String?) {
            Task { @MainActor in
                guard let current = owner(), current.socket === task else { return }
                current.notify(.opened)
            }
        }

        nonisolated func urlSession(_ session: URLSession, webSocketTask task: URLSessionWebSocketTask,
                        didCloseWith code: URLSessionWebSocketTask.CloseCode, reason: Data?) {
            Task { @MainActor in owner()?.finished(task) }
        }
    }
}
