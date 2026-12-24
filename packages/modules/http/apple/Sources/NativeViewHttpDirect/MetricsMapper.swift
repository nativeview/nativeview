import Foundation

/// Extracts `HttpTransactionMetrics`, negotiated `HttpProtocol`, and response headers from
/// Apple `URLSessionTaskMetrics` and `HTTPURLResponse`.
internal enum MetricsMapper {
    static func mapProtocol(_ networkProtocolName: String?) -> HttpProtocol {
        guard let raw = networkProtocolName?.lowercased(), !raw.isEmpty else {
            return .unknown
        }
        if raw == "h3" || raw.hasPrefix("h3-") {
            return .http3
        }
        if raw == "h2" || raw == "h2c" {
            return .http2
        }
        if raw == "http/1.1" {
            return .http11
        }
        if raw == "http/1.0" {
            return .http10
        }
        return .unknown
    }

    static func durationMs(from start: Date?, to end: Date?) -> UInt32 {
        guard let start, let end else { return 0 }
        let delta = end.timeIntervalSince(start)
        guard delta > 0 else { return 0 }
        let ms = (delta * 1000.0).rounded()
        return UInt32(min(Double(UInt32.max), ms))
    }

    static func extract(
        from taskMetrics: URLSessionTaskMetrics?,
        fallbackDecodedBytes: UInt64 = 0
    ) -> HttpTransactionMetrics? {
        guard let taskMetrics, let last = taskMetrics.transactionMetrics.last else {
            return nil
        }

        let dnsMs = durationMs(from: last.domainLookupStartDate, to: last.domainLookupEndDate)
        let tcpEnd = last.secureConnectionStartDate ?? last.connectEndDate
        let connectMs = durationMs(from: last.connectStartDate, to: tcpEnd)
        let tlsMs = durationMs(from: last.secureConnectionStartDate, to: last.secureConnectionEndDate)
        let requestSendMs = durationMs(from: last.requestStartDate, to: last.requestEndDate)
        let ttfbStart = last.requestStartDate ?? last.fetchStartDate
        let ttfbMs = durationMs(from: ttfbStart, to: last.responseStartDate)
        let responseReadMs = durationMs(from: last.responseStartDate, to: last.responseEndDate)
        let totalMs = durationMs(
            from: taskMetrics.taskInterval.start,
            to: taskMetrics.taskInterval.end
        )

        let reqWire = UInt64(max(0, last.countOfRequestHeaderBytesSent))
            &+ UInt64(max(0, last.countOfRequestBodyBytesSent))
        let respWire = UInt64(max(0, last.countOfResponseHeaderBytesReceived))
            &+ UInt64(max(0, last.countOfResponseBodyBytesReceived))
        let decoded = UInt64(max(0, last.countOfResponseBodyBytesAfterDecoding))
        let finalDecoded = decoded > 0 ? decoded : fallbackDecodedBytes

        return HttpTransactionMetrics(
            dnsMs: dnsMs,
            connectMs: connectMs,
            tlsMs: tlsMs,
            requestSendMs: requestSendMs,
            ttfbMs: ttfbMs,
            responseReadMs: responseReadMs,
            totalMs: totalMs,
            protocol: mapProtocol(last.networkProtocolName),
            reusedConnection: last.isReusedConnection,
            proxyUsed: last.isProxyConnection,
            fromCache: last.resourceFetchType == .localCache,
            requestWireBytes: reqWire,
            responseWireBytes: respWire,
            responseDecodedBytes: finalDecoded,
            remoteIp: last.remoteAddress
        )
    }

    static func extractHeaders(from response: HTTPURLResponse) -> [HttpHeader] {
        var headers: [HttpHeader] = []
        headers.reserveCapacity(response.allHeaderFields.count)
        for (rawKey, rawVal) in response.allHeaderFields {
            let name = String(describing: rawKey)
            let value = String(describing: rawVal)
            headers.append(HttpHeader(name: name, value: value))
        }
        headers.sort { $0.name.lowercased() < $1.name.lowercased() }
        return headers
    }
}
