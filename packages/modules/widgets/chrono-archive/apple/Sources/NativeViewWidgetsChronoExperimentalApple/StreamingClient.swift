#if NV_WIDGETS_CHRONO_EXPERIMENTAL
import Foundation

/// Synchronous HTTP client used inside the `.appex` staging-fd close hook to stream pre-compiled
/// `0xD1561A71` `.chrono-timeline` archives from a remote or localhost Rust compiler server.
public struct NvChronoStreamingClient: Sendable {
    public let baseURL: URL
    public let timeoutSeconds: TimeInterval

    public init(baseURL: URL, timeoutSeconds: TimeInterval = 4.0) {
        self.baseURL = baseURL
        self.timeoutSeconds = timeoutSeconds
    }

    /// Posts the dummy staging archive to `<baseURL>/compile` and returns the spliced `.chrono-timeline`.
    public func spliceOverHTTP(
        _ request: NvChronoSpliceRequest,
        extraHeaders: [String: String] = [:]
    ) -> Data? {
        let endpoint = baseURL.appendingPathComponent("compile")
        var urlReq = URLRequest(url: endpoint, timeoutInterval: timeoutSeconds)
        urlReq.httpMethod = "POST"
        urlReq.httpBody = request.dummyArchive
        urlReq.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")
        urlReq.setValue(request.isPlaceholder ? "1" : "0", forHTTPHeaderField: "X-NV-Placeholder")
        urlReq.setValue(String(request.widgetFamily), forHTTPHeaderField: "X-NV-Widget-Family")
        if let kind = request.widgetKind {
            urlReq.setValue(kind, forHTTPHeaderField: "X-NV-Widget-Kind")
        }
        for (k, v) in extraHeaders {
            urlReq.setValue(v, forHTTPHeaderField: k)
        }

        let box = SyncDataBox()
        let sem = DispatchSemaphore(value: 0)
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = timeoutSeconds
        config.timeoutIntervalForResource = timeoutSeconds
        let session = URLSession(configuration: config)
        let task = session.dataTask(with: urlReq) { data, response, _ in
            if let http = response as? HTTPURLResponse,
               (200...299).contains(http.statusCode),
               let data,
               data.count >= 8
            {
                box.set(data)
            }
            sem.signal()
        }
        task.resume()
        _ = sem.wait(timeout: .now() + timeoutSeconds + 0.5)
        session.finishTasksAndInvalidate()
        return box.get()
    }

    /// Sends a discrete widget tap action to `<baseURL>/action` in server-driven mode.
    @discardableResult
    public func dispatchActionOverHTTP(actionId: String, payload: String) async -> Bool {
        let endpoint = baseURL.appendingPathComponent("action")
        var urlReq = URLRequest(url: endpoint, timeoutInterval: timeoutSeconds)
        urlReq.httpMethod = "POST"
        urlReq.setValue("text/plain; charset=utf-8", forHTTPHeaderField: "Content-Type")
        urlReq.setValue(actionId, forHTTPHeaderField: "X-NV-Action-Id")
        urlReq.httpBody = Data(payload.utf8)
        do {
            let (_, resp) = try await URLSession.shared.data(for: urlReq)
            if let http = resp as? HTTPURLResponse {
                return (200...299).contains(http.statusCode)
            }
        } catch {}
        return false
    }
}

private final class SyncDataBox: @unchecked Sendable {
    private let lock = NSLock()
    private var data: Data?

    func set(_ value: Data) {
        lock.lock()
        data = value
        lock.unlock()
    }

    func get() -> Data? {
        lock.lock()
        let out = data
        lock.unlock()
        return out
    }
}
#endif
