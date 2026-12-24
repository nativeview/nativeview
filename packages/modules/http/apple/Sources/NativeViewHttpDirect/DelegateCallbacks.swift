import Foundation
import NativeViewHost

/// `URLSessionDataDelegate`, `URLSessionDownloadDelegate`, TLS/auth challenge routing, and
/// redirect/error helpers for `SessionDelegateBridge`.
extension SessionDelegateBridge {
    // MARK: - URLSessionDataDelegate

    func urlSession(
        _ session: URLSession,
        dataTask: URLSessionDataTask,
        didReceive response: URLResponse,
        completionHandler: @escaping (URLSession.ResponseDisposition) -> Void
    ) {
        responseHeadArrived(for: dataTask)
        let key = ObjectIdentifier(dataTask)
        let httpResp = response as? HTTPURLResponse

        let isBuffered: Bool = state.withLockUnchecked { s in
            guard var buf = s.buffered[key] else { return false }
            buf.response = httpResp
            if let cl = httpResp?.expectedContentLength, cl > Int64(buf.maxResponseBytes) {
                buf.exceededLimit = true
                s.buffered[key] = buf
                return true
            }
            s.buffered[key] = buf
            return true
        }
        if isBuffered {
            let exceeded = state.withLockUnchecked { $0.buffered[key]?.exceededLimit ?? false }
            completionHandler(exceeded ? .cancel : .allow)
            return
        }

        let streamHead: (streamId: UInt64, head: HttpResponseHead, shouldSuspend: Bool)? =
            state.withLockUnchecked { s in
                guard let sid = s.streamsByTask[key], var entry = s.streamsById[sid], !entry.closed else {
                    return nil
                }
                entry.headEmitted = true
                let suspend = (entry.remainingCredits == 0)
                if suspend {
                    entry.isSuspended = true
                }
                s.streamsById[sid] = entry

                let head = HttpResponseHead(
                    status: UInt16(clamping: httpResp?.statusCode ?? 0),
                    headers: httpResp.map { MetricsMapper.extractHeaders(from: $0) } ?? [],
                    finalUrl: httpResp?.url?.absoluteString ?? dataTask.currentRequest?.url?.absoluteString ?? "",
                    protocol: entry.metrics?.`protocol` ?? .unknown
                )
                return (sid, head, suspend)
            }

        if let info = streamHead {
            callbacks.onResponseHead(info.streamId, info.head)
            completionHandler(.allow)
            if info.shouldSuspend {
                dataTask.suspend()
            }
            return
        }

        completionHandler(.allow)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        let key = ObjectIdentifier(dataTask)

        let bufferedLimitHit: Bool? = state.withLockUnchecked { s in
            guard var buf = s.buffered[key] else { return nil }
            if buf.bodyData.count + data.count > buf.maxResponseBytes {
                buf.exceededLimit = true
                s.buffered[key] = buf
                return true
            }
            buf.bodyData.append(data)
            s.buffered[key] = buf
            return false
        }
        if let hit = bufferedLimitHit {
            if hit { dataTask.cancel() }
            return
        }

        let delivery: (streamId: UInt64, chunk: [UInt8]?, shouldSuspend: Bool)? =
            state.withLockUnchecked { s in
                guard let sid = s.streamsByTask[key], var entry = s.streamsById[sid], !entry.closed else {
                    return nil
                }
                if !data.isEmpty {
                    entry.pendingBuffer.append(contentsOf: data)
                }
                var outChunk: [UInt8]? = nil
                if !entry.pendingBuffer.isEmpty && entry.remainingCredits > 0 {
                    let take = Int(min(UInt64(entry.pendingBuffer.count), entry.remainingCredits))
                    outChunk = Array(entry.pendingBuffer.prefix(take))
                    entry.pendingBuffer.removeFirst(take)
                    entry.remainingCredits &-= UInt64(take)
                }
                var suspendNow = false
                if entry.remainingCredits == 0 && !entry.isSuspended {
                    entry.isSuspended = true
                    suspendNow = true
                }
                s.streamsById[sid] = entry
                return (sid, outChunk, suspendNow)
            }

        if let delivery {
            if delivery.shouldSuspend {
                dataTask.suspend()
            }
            if let chunk = delivery.chunk, !chunk.isEmpty {
                callbacks.onStreamChunk(delivery.streamId, chunk, false)
            }
        }
    }

    func urlSession(
        _ session: URLSession,
        dataTask: URLSessionDataTask,
        willCacheResponse proposedResponse: CachedURLResponse,
        completionHandler: @escaping (CachedURLResponse?) -> Void
    ) {
        let key = ObjectIdentifier(dataTask)
        let policy: HttpCachePolicy = state.withLockUnchecked { s in
            if let buf = s.buffered[key] { return buf.cachePolicy }
            if let sid = s.streamsByTask[key], let st = s.streamsById[sid] { return st.cachePolicy }
            return config.cache.policy
        }
        completionHandler(policy == .noStore ? nil : proposedResponse)
    }

    // MARK: - URLSessionDownloadDelegate

    func urlSession(
        _ session: URLSession,
        downloadTask: URLSessionDownloadTask,
        didWriteData bytesWritten: Int64,
        totalBytesWritten: Int64,
        totalBytesExpectedToWrite: Int64
    ) {
        transfers.handleProgress(
            task: downloadTask,
            bytesTransferred: totalBytesWritten,
            totalBytesExpected: totalBytesExpectedToWrite
        )
    }

    func urlSession(
        _ session: URLSession,
        downloadTask: URLSessionDownloadTask,
        didFinishDownloadingTo location: URL
    ) {
        transfers.handleDownloadFinished(task: downloadTask, location: location)
    }

    // MARK: - Auth, Redirect & Error Helpers

    internal func handleAuthChallenge(
        _ challenge: URLAuthenticationChallenge,
        completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        let space = challenge.protectionSpace

        if space.authenticationMethod == NSURLAuthenticationMethodServerTrust {
            let needsCustomTrust = !config.tls.spkiSha256Pins.isEmpty || !config.tls.extraCaPem.isEmpty
            guard needsCustomTrust else {
                completionHandler(.performDefaultHandling, nil)
                return
            }
            guard let trust = space.serverTrust else {
                completionHandler(.cancelAuthenticationChallenge, nil)
                return
            }
            if AppleTlsTrust.verifyServerTrust(trust, host: space.host, tlsConfig: config.tls) {
                completionHandler(.useCredential, URLCredential(trust: trust))
            } else {
                completionHandler(.cancelAuthenticationChallenge, nil)
            }
            return
        }

        if space.authenticationMethod == NSURLAuthenticationMethodClientCertificate,
           let sessionIdentity = config.tls.clientIdentity,
           let cred = AppleTlsTrust.loadClientCredential(from: sessionIdentity) {
            completionHandler(.useCredential, cred)
            return
        }

        if space.isProxy(), challenge.previousFailureCount == 0,
           let proxy = try? ManualProxy(config.proxy), let user = proxy.user {
            let cred = URLCredential(user: user, password: proxy.password, persistence: .forSession)
            completionHandler(.useCredential, cred)
            return
        }

        let sendableBox = UncheckedCompletionBox(completionHandler)
        if let event = authCoordinator.register(
            sessionId: sessionId,
            challenge: challenge,
            completionHandler: { disp, cred in sendableBox.fn(disp, cred) }
        ) {
            callbacks.onAuthChallenge(event)
            return
        }

        completionHandler(.performDefaultHandling, nil)
    }

    internal func prepareRedirectRequest(
        from oldUrl: URL?,
        to newRequest: URLRequest
    ) -> (follow: Bool, nextReq: URLRequest?, err: ModStatus?) {
        guard let nextUrl = newRequest.url,
              let scheme = nextUrl.scheme?.lowercased(),
              let host = nextUrl.host, !host.isEmpty
        else {
            return (false, nil, .invalidArg)
        }
        do {
            try SessionConfigBuilder.validateSchemeForHost(
                scheme: scheme,
                host: host,
                policy: config.schemePolicy
            )
        } catch let err as DirectError {
            return (false, nil, ModStatus.fromCode(err.statusCode))
        } catch {
            return (false, nil, .permissionDenied)
        }

        let finalReq = SessionConfigBuilder.isCrossOrigin(from: oldUrl, to: nextUrl)
            ? SessionConfigBuilder.stripSensitiveHeaders(from: newRequest)
            : newRequest
        return (true, finalReq, nil)
    }

    internal static func mapErrorStatus(_ error: Error) -> ModStatus {
        let ns = error as NSError
        if ns.domain == NSURLErrorDomain {
            switch ns.code {
            case NSURLErrorCancelled:
                return .cancelled
            case NSURLErrorBadURL, NSURLErrorUnsupportedURL:
                return .invalidArg
            case NSURLErrorServerCertificateUntrusted,
                 NSURLErrorServerCertificateHasBadDate,
                 NSURLErrorServerCertificateNotYetValid,
                 NSURLErrorServerCertificateHasUnknownRoot,
                 NSURLErrorClientCertificateRejected,
                 NSURLErrorClientCertificateRequired,
                 NSURLErrorSecureConnectionFailed:
                return .permissionDenied
            default:
                return .ioError
            }
        }
        return .ioError
    }
}

private struct UncheckedCompletionBox: @unchecked Sendable {
    let fn: (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    init(_ fn: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        self.fn = fn
    }
}
