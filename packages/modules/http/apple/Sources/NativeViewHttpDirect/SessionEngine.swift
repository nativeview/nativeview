import Foundation
import NativeViewHost

/// Native Apple 5-OS (`macOS`, `iOS`, `tvOS`, `watchOS`, `visionOS`) `URLSession` engine
/// implementing the full `nativeview-http` v2 `HybridHttpSpec` surface and `NvServiceTransport`.
public final class AppleUrlSessionEngine: HybridHttpSpec, @unchecked Sendable {
    internal final class ManagedSession: @unchecked Sendable {
        let id: UInt64
        let config: HttpSessionConfig
        let delegateQueue: OperationQueue
        let delegate: SessionDelegateBridge
        let urlSession: URLSession
        let urlCache: URLCache?
        let cookieStorage: HTTPCookieStorage?
        var backgroundSession: URLSession?
        var backgroundSessionIdentifier: String?

        init(
            id: UInt64,
            config: HttpSessionConfig,
            delegateQueue: OperationQueue,
            delegate: SessionDelegateBridge,
            urlSession: URLSession,
            urlCache: URLCache?,
            cookieStorage: HTTPCookieStorage?
        ) {
            self.id = id
            self.config = config
            self.delegateQueue = delegateQueue
            self.delegate = delegate
            self.urlSession = urlSession
            self.urlCache = urlCache
            self.cookieStorage = cookieStorage
        }
    }

    private struct State {
        var nextSessionId: UInt64 = 1
        var nextStreamId: UInt64 = 1
        var nextInternalReqId: UInt64 = 1
        var sessions: [UInt64: ManagedSession] = [:]
        var streamToSession: [UInt64: UInt64] = [:]
        var activeRequests: [UInt64: URLSessionTask] = [:]
        var shutdown = false
    }

    internal let eventHub = NvLocalEventHub()
    internal let transfers: AppleTransferTracker
    internal let authCoordinator = AuthChallengeCoordinator()
    private let state = NvLockedState(State())

    /// Default initial streaming read credit window from single-source `NvHttpPolicy`.
    public static var defaultStreamReadCredits: UInt32 {
        UInt32(NvHttpPolicy.defaultStreamReadCredits)
    }

    public init(defaultConfig: HttpSessionConfig? = nil) {
        let hub = self.eventHub
        self.transfers = AppleTransferTracker(
            emitProgress: { progress in
                Self.emitEvent(
                    hub: hub,
                    eventId: HttpDirectConstants.eventTransferProgress,
                    encode: { w in try HttpTransferProgressEvent(progress: progress).encodeWire(into: &w) }
                )
            },
            emitState: { event in
                Self.emitEvent(
                    hub: hub,
                    eventId: HttpDirectConstants.eventTransferState,
                    encode: { w in try HttpTransferStateEvent(event: event).encodeWire(into: &w) }
                )
            }
        )

        let cfg = defaultConfig ?? SessionConfigBuilder.defaultSessionConfig()
        if let managed = try? makeManagedSession(id: 0, config: cfg) {
            state.withLockUnchecked { s in
                s.sessions[0] = managed
            }
        }
    }

    deinit {
        shutdown()
    }

    /// Cancels all active requests, streams, transfers, and auth challenges, and invalidates all
    /// underlying `URLSession` instances.
    public func shutdown() {
        let sessionsToClose: [ManagedSession] = state.withLockUnchecked { s in
            if s.shutdown { return [] }
            s.shutdown = true
            let all = Array(s.sessions.values)
            s.sessions.removeAll()
            s.streamToSession.removeAll()
            let tasks = Array(s.activeRequests.values)
            s.activeRequests.removeAll()
            for t in tasks { t.cancel() }
            return all
        }
        authCoordinator.cancelAll()
        for session in sessionsToClose {
            session.delegate.cancelAllStreams()
            transfers.cancelSession(session.id)
            session.urlSession.invalidateAndCancel()
            session.backgroundSession?.invalidateAndCancel()
        }
    }

    // MARK: - Apple OS Background URLSession Wakeup Hook

    /// Forward `application(_:handleEventsForBackgroundURLSession:completionHandler:)` here so
    /// Apple's completion handler is retained until the app invokes `ackBackgroundSession(_:)`.
    public func handleEventsForBackgroundURLSession(
        identifier: String,
        completionHandler: @escaping @Sendable () -> Void
    ) {
        transfers.registerBackgroundCompletionHandler(
            identifier: identifier,
            completionHandler: completionHandler
        )
    }

    // MARK: - Capabilities & Sessions

    public func capabilities() throws -> HttpCapabilities {
        HttpCapabilities(
            http2: true,
            http3: true,
            streamingResponse: true,
            streamingRequest: true,
            multipartFileStream: true,
            backgroundDownload: true,
            backgroundUpload: true,
            pauseResume: true,
            certPinning: true,
            mtlsOsKeystore: true,
            systemProxy: true,
            authChallenges: true,
            httpCache: true,
            cookieJar: true,
            webviewCookieSync: true,
            transactionMetrics: true,
            keepaliveBeacon: true,
            hardenedSsrf: false
        )
    }

    public func createSession(config: HttpSessionConfig) throws -> UInt64 {
        try SessionConfigBuilder.validateSessionConfig(config)
        let sessionId: UInt64 = state.withLock { s in
            let id = s.nextSessionId
            s.nextSessionId &+= 1
            if s.nextSessionId == 0 { s.nextSessionId = 1 }
            return id
        }
        let managed = try makeManagedSession(id: sessionId, config: config)
        if let bgId = config.backgroundSessionId, !bgId.isEmpty {
            let bgCfg = try SessionConfigBuilder.buildBackgroundConfiguration(
                identifier: bgId,
                sessionConfig: config,
                options: BackgroundTransferOptions(),
                constraintsOverride: nil
            )
            managed.backgroundSession = URLSession(
                configuration: bgCfg,
                delegate: managed.delegate,
                delegateQueue: managed.delegateQueue
            )
            managed.backgroundSessionIdentifier = bgId
        }
        state.withLockUnchecked { s in
            s.sessions[sessionId] = managed
        }
        return sessionId
    }

    public func closeSession(sessionId: UInt64) throws {
        guard sessionId != 0 else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        guard let session: ManagedSession = state.withLockUnchecked({ s in
            guard let removed = s.sessions.removeValue(forKey: sessionId) else { return nil }
            s.streamToSession = s.streamToSession.filter { $0.value != sessionId }
            return removed
        }) else {
            throw DirectError.status(ModStatus.notFound.rawValue)
        }
        authCoordinator.cancelAll(forSession: sessionId)
        session.delegate.cancelAllStreams()
        transfers.cancelSession(sessionId)
        session.urlSession.invalidateAndCancel()
        session.backgroundSession?.invalidateAndCancel()
    }

    // MARK: - Buffered Requests

    public func send(
        requestId: UInt64,
        req: HttpRequest,
        completion: @escaping @Sendable (Result<HttpResponse, DirectError>) -> Void
    ) {
        sendWithSession(requestId: requestId, sessionId: req.sessionId, req: req, completion: completion)
    }

    public func sendWithSession(
        requestId: UInt64,
        sessionId: UInt64,
        req: HttpRequest,
        completion: @escaping @Sendable (Result<HttpResponse, DirectError>) -> Void
    ) {
        let session: ManagedSession
        do {
            session = try lookupSession(sessionId)
        } catch let err as DirectError {
            completion(.failure(err))
            return
        } catch {
            completion(.failure(.status(ModStatus.internalError.rawValue)))
            return
        }

        let existingContentType = req.headers
            .first(where: { $0.name.lowercased() == "content-type" })?.value
        let limits = TimeLimits(
            timeoutMs: req.timeoutMs,
            readTimeoutMs: req.readTimeoutMs,
            kind: .buffered
        )
        let preparedBody: BodyStreamFactory.PreparedBody
        let urlReq: URLRequest
        let cachePolicy: HttpCachePolicy
        do {
            preparedBody = try BodyStreamFactory.validateAndPrepare(
                inlineBody: req.body,
                bodySource: req.bodySource,
                existingContentType: existingContentType
            )
            if preparedBody.pushChannel != nil {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            (urlReq, cachePolicy) = try SessionConfigBuilder.buildUrlRequest(
                req: req,
                sessionConfig: session.config,
                preparedBody: preparedBody,
                limits: limits
            )
        } catch let err as DirectError {
            completion(.failure(err))
            return
        } catch {
            completion(.failure(.status(ModStatus.internalError.rawValue)))
            return
        }

        let (followRedirects, maxRedirects) = SessionConfigBuilder.resolveRedirectPolicy(
            req: req,
            sessionConfig: session.config
        )
        let maxBytes = SessionConfigBuilder.effectiveMaxResponseBytes(req.maxResponseBytes)

        let task = session.urlSession.dataTask(with: urlReq)
        let trackedReqId = requestId == 0 ? allocInternalReqId() : requestId
        state.withLockUnchecked { s in
            s.activeRequests[trackedReqId] = task
        }

        let entry = SessionDelegateBridge.BufferedTaskEntry(
            maxResponseBytes: maxBytes,
            followRedirects: followRedirects,
            maxRedirects: maxRedirects,
            cachePolicy: cachePolicy,
            makeBodyStream: preparedBody.makeInputStream,
            completion: { [weak self] result in
                self?.state.withLockUnchecked { _ = $0.activeRequests.removeValue(forKey: trackedReqId) }
                completion(result)
            }
        )
        session.delegate.registerBuffered(task: task, entry: entry)
        session.delegate.enforce(limits, on: task)
        task.resume()
    }

    public func cancelRequest(requestId: UInt64) {
        let task: URLSessionTask? = state.withLockUnchecked { $0.activeRequests.removeValue(forKey: requestId) }
        task?.cancel()
    }

    // MARK: - Credit-Gated Streaming

    public func openStream(
        sessionId: UInt64,
        req: HttpRequest,
        initialReadCredits: UInt32
    ) throws -> UInt64 {
        let session = try lookupSession(sessionId)
        let existingContentType = req.headers
            .first(where: { $0.name.lowercased() == "content-type" })?.value
        let preparedBody = try BodyStreamFactory.validateAndPrepare(
            inlineBody: req.body,
            bodySource: req.bodySource,
            existingContentType: existingContentType
        )
        let limits = TimeLimits(
            timeoutMs: req.timeoutMs,
            readTimeoutMs: req.readTimeoutMs,
            kind: .stream(pushed: preparedBody.pushChannel != nil)
        )
        let (urlReq, cachePolicy) = try SessionConfigBuilder.buildUrlRequest(
            req: req,
            sessionConfig: session.config,
            preparedBody: preparedBody,
            limits: limits
        )
        let (followRedirects, maxRedirects) = SessionConfigBuilder.resolveRedirectPolicy(
            req: req,
            sessionConfig: session.config
        )

        let streamId: UInt64 = state.withLock { s in
            let id = s.nextStreamId
            s.nextStreamId &+= 1
            if s.nextStreamId == 0 { s.nextStreamId = 1 }
            s.streamToSession[id] = sessionId
            return id
        }

        let task = session.urlSession.dataTask(with: urlReq)
        let entry = SessionDelegateBridge.StreamEntry(
            streamId: streamId,
            sessionId: sessionId,
            task: task,
            followRedirects: followRedirects,
            maxRedirects: maxRedirects,
            cachePolicy: cachePolicy,
            makeBodyStream: preparedBody.makeInputStream,
            pushChannel: preparedBody.pushChannel,
            remainingCredits: UInt64(initialReadCredits)
        )
        session.delegate.registerStream(entry)
        session.delegate.enforce(limits, on: task)
        task.resume()
        return streamId
    }

    public func grantReadCredits(streamId: UInt64, additionalBytes: UInt32) throws {
        guard let session = try lookupSessionUnlessEnded(streamId) else { return }
        // Data arrives on this queue. Granting anywhere else could overtake a chunk, or resume the task
        // before the delegate suspends it.
        session.delegateQueue.addOperation {
            session.delegate.grantReadCredits(streamId: streamId, additionalBytes: additionalBytes)
        }
    }

    public func writeStreamChunk(
        requestId: UInt64,
        streamId: UInt64,
        data: some WireBytes,
        eof: Bool,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        _ = requestId
        do {
            let session = try lookupSessionForStream(streamId)
            // Sent later, so the queue needs its own bytes; an array is shared, not copied.
            let ok = try session.delegate.writeStreamChunk(
                streamId: streamId,
                data: data.copyWireBytes(),
                eof: eof
            )
            if ok {
                completion(.success(()))
            } else {
                completion(.failure(.status(ModStatus.notFound.rawValue)))
            }
        } catch let err as DirectError {
            completion(.failure(err))
        } catch {
            completion(.failure(.status(ModStatus.internalError.rawValue)))
        }
    }

    public func cancelStream(streamId: UInt64) throws {
        guard let session = try lookupSessionUnlessEnded(streamId) else { return }
        _ = state.withLock { $0.streamToSession.removeValue(forKey: streamId) }
        session.delegateQueue.addOperation { session.delegate.cancelStream(streamId: streamId) }
    }

    // MARK: - Beacon

    public func sendBeacon(sessionId: UInt64, req: HttpRequest) throws -> Bool {
        let session = try lookupSession(sessionId)
        let payloadBytes: [UInt8]
        if let src = req.bodySource {
            guard req.body.isEmpty else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            switch src {
            case .empty:
                payloadBytes = []
            case .bytes(let b):
                payloadBytes = b
            default:
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
        } else {
            payloadBytes = req.body
        }
        guard payloadBytes.count <= NvHttpPolicy.maxBeaconBytes else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }

        let prepared = try BodyStreamFactory.validateAndPrepare(
            inlineBody: payloadBytes,
            bodySource: nil,
            existingContentType: req.headers.first(where: { $0.name.lowercased() == "content-type" })?.value
        )
        let limits = TimeLimits(
            timeoutMs: req.timeoutMs,
            readTimeoutMs: req.readTimeoutMs,
            kind: .buffered
        )
        let (urlReq, _) = try SessionConfigBuilder.buildUrlRequest(
            req: req,
            sessionConfig: session.config,
            preparedBody: prepared,
            limits: limits
        )
        let task = session.urlSession.dataTask(with: urlReq)
        task.priority = URLSessionTask.lowPriority
        session.delegate.enforce(limits, on: task)
        task.resume()
        return true
    }

    // MARK: - Internal Helpers

    internal func allocInternalReqId() -> UInt64 {
        state.withLock { s in
            let id = s.nextInternalReqId
            s.nextInternalReqId &+= 1
            if s.nextInternalReqId == 0 { s.nextInternalReqId = 1 }
            return id
        }
    }

    internal func lookupSession(_ sessionId: UInt64) throws -> ManagedSession {
        guard let session = state.withLockUnchecked({ $0.sessions[sessionId] }) else {
            throw DirectError.status(ModStatus.notFound.rawValue)
        }
        return session
    }

    /// `nil` for a stream that has ended: a caller cannot know that yet when it grants credits for the
    /// last chunk or cancels, so neither is an error.
    private func lookupSessionUnlessEnded(_ streamId: UInt64) throws -> ManagedSession? {
        let (sessionId, wasOpened) = state.withLock {
            ($0.streamToSession[streamId], streamId > 0 && streamId < $0.nextStreamId)
        }
        guard wasOpened else { throw DirectError.status(ModStatus.notFound.rawValue) }
        return sessionId.flatMap { id in state.withLock { $0.sessions[id] } }
    }

    internal func lookupSessionForStream(_ streamId: UInt64) throws -> ManagedSession {
        let sessionId: UInt64? = state.withLock { $0.streamToSession[streamId] }
        guard let sid = sessionId else {
            throw DirectError.status(ModStatus.notFound.rawValue)
        }
        return try lookupSession(sid)
    }

    internal func resolveTransferSession(
        for session: ManagedSession,
        mode: HttpTransferMode,
        constraints: HttpNetworkConstraints?
    ) throws -> URLSession {
        switch mode {
        case .foreground:
            return session.urlSession
        case .background(let opts):
            if let existing = session.backgroundSession {
                return existing
            }
            let bgId = session.config.backgroundSessionId
                ?? "com.nativeview.http.bg.\(session.id).\(UUID().uuidString)"
            let bgCfg = try SessionConfigBuilder.buildBackgroundConfiguration(
                identifier: bgId,
                sessionConfig: session.config,
                options: opts,
                constraintsOverride: constraints
            )
            let created = URLSession(
                configuration: bgCfg,
                delegate: session.delegate,
                delegateQueue: session.delegateQueue
            )
            state.withLockUnchecked { _ in
                if session.backgroundSession == nil {
                    session.backgroundSession = created
                    session.backgroundSessionIdentifier = bgId
                }
            }
            return session.backgroundSession ?? created
        }
    }

    private func makeManagedSession(id: UInt64, config: HttpSessionConfig) throws -> ManagedSession {
        let (urlConfig, cache, cookies) = try SessionConfigBuilder.buildForegroundConfiguration(from: config)
        let queue = OperationQueue()
        queue.name = "com.nativeview.http.session.\(id)"
        queue.maxConcurrentOperationCount = 1

        let hub = self.eventHub
        let cookieCfg = config.cookies
        let callbacks = SessionDelegateBridge.Callbacks(
            onResponseHead: { streamId, head in
                Self.emitEvent(
                    hub: hub,
                    eventId: HttpDirectConstants.eventResponseHead,
                    encode: { w in try HttpResponseHeadEvent(streamId: streamId, head: head).encodeWire(into: &w) }
                )
            },
            onStreamChunk: { streamId, chunk, eof in
                Self.emitEvent(
                    hub: hub,
                    eventId: HttpDirectConstants.eventStreamChunk,
                    encode: { w in try HttpStreamChunkEvent(streamId: streamId, chunk: chunk, eof: eof).encodeWire(into: &w) }
                )
            },
            onStreamClosed: { [weak self] streamId, status, metrics in
                self?.state.withLock { _ = $0.streamToSession.removeValue(forKey: streamId) }
                Self.emitEvent(
                    hub: hub,
                    eventId: HttpDirectConstants.eventStreamClosed,
                    encode: { w in try HttpStreamClosedEvent(streamId: streamId, status: status, metrics: metrics).encodeWire(into: &w) }
                )
            },
            onAuthChallenge: { challenge in
                Self.emitEvent(
                    hub: hub,
                    eventId: HttpDirectConstants.eventAuthChallenge,
                    encode: { w in try HttpAuthChallengeEvent(challenge: challenge).encodeWire(into: &w) }
                )
            },
            onCookiesChanged: { [weak cookies] in
                SessionConfigBuilder.persistCookiesIfNeeded(cookies, config: cookieCfg)
            }
        )

        let delegate = SessionDelegateBridge(
            sessionId: id,
            config: config,
            transfers: transfers,
            authCoordinator: authCoordinator,
            callbacks: callbacks
        )
        let urlSession = URLSession(configuration: urlConfig, delegate: delegate, delegateQueue: queue)
        return ManagedSession(
            id: id,
            config: config,
            delegateQueue: queue,
            delegate: delegate,
            urlSession: urlSession,
            urlCache: cache,
            cookieStorage: cookies
        )
    }

    internal static func emitEvent(
        hub: NvLocalEventHub,
        eventId: UInt32,
        encode: (inout WireWriter) throws -> Void
    ) {
        var writer = WireWriter()
        guard (try? encode(&writer)) != nil else { return }
        hub.emit(
            serviceId: HttpDirectConstants.serviceId,
            eventId: eventId,
            flags: 0,
            payload: writer.bytes
        )
    }
}
