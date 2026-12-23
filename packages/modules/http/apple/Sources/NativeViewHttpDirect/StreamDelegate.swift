import Foundation
import NativeViewHost

/// Unified `URLSession` delegate bridging buffered `send` requests, credit-gated streaming
/// (`openStream` / `grantReadCredits` / `writeStreamChunk` / `cancelStream`), file/background
/// transfers, redirect enforcement, TLS SPKI pinning + mTLS, auth challenges, and metrics.
internal final class SessionDelegateBridge: NSObject,
    URLSessionDelegate,
    URLSessionTaskDelegate,
    URLSessionDataDelegate,
    URLSessionDownloadDelegate,
    @unchecked Sendable
{
    struct Callbacks: Sendable {
        let onResponseHead: @Sendable (UInt64, HttpResponseHead) -> Void
        let onStreamChunk: @Sendable (UInt64, [UInt8], Bool) -> Void
        let onStreamClosed: @Sendable (UInt64, ModStatus, HttpTransactionMetrics?) -> Void
        let onAuthChallenge: @Sendable (AuthChallenge) -> Void
        let onCookiesChanged: @Sendable () -> Void
    }

    struct BufferedTaskEntry {
        let maxResponseBytes: Int
        let followRedirects: Bool
        let maxRedirects: UInt32
        let cachePolicy: HttpCachePolicy
        let makeBodyStream: (@Sendable () throws -> InputStream)?
        let completion: @Sendable (Result<HttpResponse, DirectError>) -> Void
        var redirectHops: UInt32 = 0
        var response: HTTPURLResponse?
        var bodyData: Data = Data()
        var metrics: HttpTransactionMetrics?
        var exceededLimit: Bool = false
        var redirectError: ModStatus?
        var completed: Bool = false
    }

    struct StreamEntry {
        let streamId: UInt64
        let sessionId: UInt64
        let task: URLSessionDataTask
        let followRedirects: Bool
        let maxRedirects: UInt32
        let cachePolicy: HttpCachePolicy
        let makeBodyStream: (@Sendable () throws -> InputStream)?
        let pushChannel: PushUploadChannel?
        var redirectHops: UInt32 = 0
        var remainingCredits: UInt64
        var pendingBuffer: [UInt8] = []
        var isSuspended: Bool = false
        var headEmitted: Bool = false
        var eofReceived: Bool = false
        var closed: Bool = false
        var redirectError: ModStatus?
        var metrics: HttpTransactionMetrics?
    }

    internal struct State {
        var buffered: [ObjectIdentifier: BufferedTaskEntry] = [:]
        var streamsByTask: [ObjectIdentifier: UInt64] = [:]
        var streamsById: [UInt64: StreamEntry] = [:]
        var deadlines: [ObjectIdentifier: TaskDeadline] = [:]
    }

    let sessionId: UInt64
    let config: HttpSessionConfig
    let transfers: AppleTransferTracker
    let authCoordinator: AuthChallengeCoordinator
    let callbacks: Callbacks
    internal let state = NvLockedState(State())

    init(
        sessionId: UInt64,
        config: HttpSessionConfig,
        transfers: AppleTransferTracker,
        authCoordinator: AuthChallengeCoordinator,
        callbacks: Callbacks
    ) {
        self.sessionId = sessionId
        self.config = config
        self.transfers = transfers
        self.authCoordinator = authCoordinator
        self.callbacks = callbacks
        super.init()
    }

    // MARK: - Registration

    func registerBuffered(task: URLSessionDataTask, entry: BufferedTaskEntry) {
        state.withLockUnchecked { s in
            s.buffered[ObjectIdentifier(task)] = entry
        }
    }

    func registerStream(_ entry: StreamEntry) {
        state.withLockUnchecked { s in
            s.streamsByTask[ObjectIdentifier(entry.task)] = entry.streamId
            s.streamsById[entry.streamId] = entry
        }
    }

    func hasStream(_ streamId: UInt64) -> Bool {
        state.withLockUnchecked { $0.streamsById[streamId] != nil }
    }

    func grantReadCredits(streamId: UInt64, additionalBytes: UInt32) -> Bool {
        var chunksToEmit: [[UInt8]] = []
        var terminalMetrics: HttpTransactionMetrics?
        var shouldCloseOk = false
        var taskToResume: URLSessionDataTask?

        let found: Bool = state.withLockUnchecked { s in
            guard var entry = s.streamsById[streamId], !entry.closed else { return false }
            entry.remainingCredits &+= UInt64(additionalBytes)

            if !entry.pendingBuffer.isEmpty && entry.remainingCredits > 0 {
                let take = Int(min(UInt64(entry.pendingBuffer.count), entry.remainingCredits))
                let chunk = Array(entry.pendingBuffer.prefix(take))
                entry.pendingBuffer.removeFirst(take)
                entry.remainingCredits &-= UInt64(take)
                chunksToEmit.append(chunk)
            }

            if entry.eofReceived && entry.pendingBuffer.isEmpty {
                entry.closed = true
                shouldCloseOk = true
                terminalMetrics = entry.metrics
                s.streamsById.removeValue(forKey: streamId)
                s.streamsByTask.removeValue(forKey: ObjectIdentifier(entry.task))
            } else {
                if entry.remainingCredits > 0 && entry.isSuspended && !entry.eofReceived {
                    entry.isSuspended = false
                    taskToResume = entry.task
                }
                s.streamsById[streamId] = entry
            }
            return true
        }

        guard found else { return false }
        for chunk in chunksToEmit {
            callbacks.onStreamChunk(streamId, chunk, false)
        }
        if shouldCloseOk {
            callbacks.onStreamChunk(streamId, [], true)
            callbacks.onStreamClosed(streamId, .ok, terminalMetrics)
        } else if let task = taskToResume {
            task.resume()
        }
        return true
    }

    func writeStreamChunk(streamId: UInt64, data: [UInt8], eof: Bool) throws -> Bool {
        let channel: PushUploadChannel? = state.withLockUnchecked { s in
            guard let entry = s.streamsById[streamId], !entry.closed else { return nil }
            return entry.pushChannel
        }
        guard let channel else {
            let exists = state.withLockUnchecked { $0.streamsById[streamId] != nil }
            if exists {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            return false
        }
        try channel.push(data: data, eof: eof)
        if eof, let task = state.withLockUnchecked({ $0.streamsById[streamId]?.task }) {
            restartHeadLimit(for: task)
        }
        return true
    }

    func cancelStream(streamId: UInt64) -> Bool {
        let removed: StreamEntry? = state.withLockUnchecked { s in
            guard var entry = s.streamsById.removeValue(forKey: streamId) else { return nil }
            entry.closed = true
            s.streamsByTask.removeValue(forKey: ObjectIdentifier(entry.task))
            return entry
        }
        guard let removed else { return false }
        removed.pushChannel?.cancel()
        removed.task.cancel()
        callbacks.onStreamClosed(streamId, .cancelled, removed.metrics)
        return true
    }

    func cancelAllStreams() {
        let removed: [StreamEntry] = state.withLockUnchecked { s in
            let all = Array(s.streamsById.values)
            s.streamsById.removeAll()
            s.streamsByTask.removeAll()
            return all
        }
        for entry in removed {
            entry.pushChannel?.cancel()
            entry.task.cancel()
            callbacks.onStreamClosed(entry.streamId, .cancelled, entry.metrics)
        }
    }

    // MARK: - URLSessionDelegate (TLS + Background Events)

    func urlSession(
        _ session: URLSession,
        didReceive challenge: URLAuthenticationChallenge,
        completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        handleAuthChallenge(challenge, completionHandler: completionHandler)
    }

    func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
        _ = session
        // Completion handlers are explicitly released once the app persists state via `ackBackgroundSession`.
    }

    // MARK: - URLSessionTaskDelegate

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        didReceive challenge: URLAuthenticationChallenge,
        completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        handleAuthChallenge(challenge, completionHandler: completionHandler)
    }

    func urlSession(_ session: URLSession, taskIsWaitingForConnectivity task: URLSessionTask) {
        transfers.handleWaitingForConnectivity(task: task)
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        needNewBodyStream completionHandler: @escaping (InputStream?) -> Void
    ) {
        let factory: (@Sendable () throws -> InputStream)? = state.withLockUnchecked { s in
            let key = ObjectIdentifier(task)
            if let buf = s.buffered[key] { return buf.makeBodyStream }
            if let sid = s.streamsByTask[key], let st = s.streamsById[sid] { return st.makeBodyStream }
            return nil
        }
        completionHandler(try? factory?())
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        let key = ObjectIdentifier(task)
        let decision: (follow: Bool, nextReq: URLRequest?, err: ModStatus?) = state.withLockUnchecked { s in
            if var buf = s.buffered[key] {
                guard buf.followRedirects else { return (false, nil, nil) }
                buf.redirectHops &+= 1
                if buf.redirectHops > buf.maxRedirects {
                    buf.redirectError = .ioError
                    s.buffered[key] = buf
                    return (false, nil, .ioError)
                }
                s.buffered[key] = buf
                return self.prepareRedirectRequest(from: task.currentRequest?.url, to: request)
            }
            if let sid = s.streamsByTask[key], var st = s.streamsById[sid] {
                guard st.followRedirects else { return (false, nil, nil) }
                st.redirectHops &+= 1
                if st.redirectHops > st.maxRedirects {
                    st.redirectError = .ioError
                    s.streamsById[sid] = st
                    return (false, nil, .ioError)
                }
                s.streamsById[sid] = st
                return self.prepareRedirectRequest(from: task.currentRequest?.url, to: request)
            }
            // Transfers follow redirects according to session config
            switch config.redirectPolicy {
            case .manual:
                return (false, nil, nil)
            case .follow:
                return self.prepareRedirectRequest(from: task.currentRequest?.url, to: request)
            }
        }

        if let err = decision.err {
            state.withLockUnchecked { s in
                if var buf = s.buffered[key] {
                    buf.redirectError = err
                    s.buffered[key] = buf
                } else if let sid = s.streamsByTask[key], var st = s.streamsById[sid] {
                    st.redirectError = err
                    s.streamsById[sid] = st
                }
            }
            task.cancel()
            completionHandler(nil)
            return
        }
        completionHandler(decision.follow ? decision.nextReq : nil)
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        didFinishCollecting metrics: URLSessionTaskMetrics
    ) {
        guard let mapped = MetricsMapper.extract(from: metrics) else { return }
        let key = ObjectIdentifier(task)
        state.withLockUnchecked { s in
            if var buf = s.buffered[key] {
                buf.metrics = mapped
                s.buffered[key] = buf
                return
            }
            if let sid = s.streamsByTask[key], var st = s.streamsById[sid] {
                st.metrics = mapped
                s.streamsById[sid] = st
                return
            }
        }
        transfers.recordMetrics(mapped, for: task)
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        didSendBodyData bytesSent: Int64,
        totalBytesSent: Int64,
        totalBytesExpectedToSend: Int64
    ) {
        requestSentBytes(task)
        transfers.handleProgress(
            task: task,
            bytesTransferred: totalBytesSent,
            totalBytesExpected: totalBytesExpectedToSend
        )
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        didCompleteWithError taskError: Error?
    ) {
        let key = ObjectIdentifier(task)
        let error = resolveCompletionError(taskError, for: task)

        // 1. Buffered request completion
        if let entry = state.withLockUnchecked({ $0.buffered.removeValue(forKey: key) }) {
            if entry.completed { return }
            if let redirErr = entry.redirectError {
                entry.completion(.failure(.status(redirErr.rawValue)))
                return
            }
            if entry.exceededLimit {
                entry.completion(.failure(.status(ModStatus.invalidArg.rawValue)))
                return
            }
            if let error {
                entry.completion(.failure(.status(Self.mapErrorStatus(error).rawValue)))
                return
            }
            guard let httpResp = entry.response ?? (task.response as? HTTPURLResponse) else {
                entry.completion(.failure(.status(ModStatus.ioError.rawValue)))
                return
            }
            var metrics = entry.metrics
            if var m = metrics, m.responseDecodedBytes == 0 {
                m.responseDecodedBytes = UInt64(entry.bodyData.count)
                metrics = m
            }
            let headers = MetricsMapper.extractHeaders(from: httpResp)
            let finalUrl = httpResp.url?.absoluteString ?? task.currentRequest?.url?.absoluteString ?? ""
            let proto = metrics?.`protocol` ?? .unknown
            let response = HttpResponse(
                status: UInt16(clamping: httpResp.statusCode),
                headers: headers,
                body: Array(entry.bodyData),
                finalUrl: finalUrl,
                protocol: proto,
                metrics: metrics
            )
            callbacks.onCookiesChanged()
            entry.completion(.success(response))
            return
        }

        // 2. Credit-gated stream completion
        enum StreamCompleteAction {
            case ignore
            case emitFailed(streamId: UInt64, status: ModStatus, metrics: HttpTransactionMetrics?, push: PushUploadChannel?)
            case emitEofAndClose(streamId: UInt64, metrics: HttpTransactionMetrics?, push: PushUploadChannel?)
            case waitForCreditDrain
        }

        let action: StreamCompleteAction = state.withLockUnchecked { s in
            guard let sid = s.streamsByTask[key], var entry = s.streamsById[sid] else {
                return .ignore
            }
            if entry.closed {
                s.streamsByTask.removeValue(forKey: key)
                s.streamsById.removeValue(forKey: sid)
                return .ignore
            }
            if let redirErr = entry.redirectError {
                entry.closed = true
                s.streamsByTask.removeValue(forKey: key)
                s.streamsById.removeValue(forKey: sid)
                return .emitFailed(streamId: sid, status: redirErr, metrics: entry.metrics, push: entry.pushChannel)
            }
            if let error {
                entry.closed = true
                s.streamsByTask.removeValue(forKey: key)
                s.streamsById.removeValue(forKey: sid)
                return .emitFailed(
                    streamId: sid,
                    status: Self.mapErrorStatus(error),
                    metrics: entry.metrics,
                    push: entry.pushChannel
                )
            }
            entry.eofReceived = true
            if entry.pendingBuffer.isEmpty {
                entry.closed = true
                s.streamsByTask.removeValue(forKey: key)
                s.streamsById.removeValue(forKey: sid)
                return .emitEofAndClose(streamId: sid, metrics: entry.metrics, push: entry.pushChannel)
            }
            s.streamsById[sid] = entry
            return .waitForCreditDrain
        }

        switch action {
        case .ignore:
            break
        case .emitFailed(let sid, let status, let metrics, let push):
            push?.cancel()
            callbacks.onStreamClosed(sid, status, metrics)
            return
        case .emitEofAndClose(let sid, let metrics, let push):
            push?.cancel()
            callbacks.onCookiesChanged()
            callbacks.onStreamChunk(sid, [], true)
            callbacks.onStreamClosed(sid, .ok, metrics)
            return
        case .waitForCreditDrain:
            callbacks.onCookiesChanged()
            return
        }

        // 3. File transfer completion
        transfers.handleTaskCompleted(task: task, error: error)
    }

    // MARK: - URLSessionDataDelegate (moved to DelegateCallbacks.swift)
}
