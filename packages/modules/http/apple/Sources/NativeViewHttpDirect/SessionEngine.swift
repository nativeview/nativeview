import Foundation
import NativeViewHost

/// Native Apple 5-OS (`macOS`, `iOS`, `tvOS`, `watchOS`, `visionOS`) `URLSession` engine
/// implementing the full `nativeview-http` v2 `HybridHttpSpec` surface and `NvServiceTransport`.
public final class AppleUrlSessionEngine: HybridHttpSpec, @unchecked Sendable {
    private struct State {
        var nextSessionId: UInt64 = 1
        var nextStreamId: UInt64 = 1
        /// Callers count from 1.
        var nextInternalReqId: UInt64 = 1 << 63
        var sessions: [UInt64: ManagedSession] = [:]
        var streamToSession: [UInt64: UInt64] = [:]
        var activeRequests: [UInt64: URLSessionTask] = [:]
        /// Completion handlers of the system by the name of the background session it woke the app for.
        var wakeHandlers: [String: @Sendable () -> Void] = [:]
        var shutdown = false
    }

    internal let eventHub = NvLocalEventHub()
    internal let transfers = TransferBook()
    internal let transferEvents: TransferEvents
    private let stateDirectory: URL
    internal let authCoordinator = AuthChallengeCoordinator()
    private let state = NvLockedState(State())

    /// Default initial streaming read credit window from single-source `NvHttpPolicy`.
    public static var defaultStreamReadCredits: UInt32 {
        UInt32(NvHttpPolicy.defaultStreamReadCredits)
    }

    /// `stateDirectory`: where records of background transfers are kept instead of the app's private
    /// storage.
    public init(defaultConfig: HttpSessionConfig? = nil, stateDirectory: URL? = nil) {
        let hub = self.eventHub
        self.stateDirectory = stateDirectory ?? TransferJournal.defaultRoot
        self.transferEvents = TransferEvents(
            progress: { progress in
                Self.emitEvent(
                    hub: hub,
                    eventId: HttpDirectConstants.eventTransferProgress,
                    encode: { w in try HttpTransferProgressEvent(progress: progress).encodeWire(into: &w) }
                )
            },
            state: { event in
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

    /// Cancels all requests, streams, and foreground transfers. Background transfers go on; the next
    /// session with their identifier finds them.
    public func shutdown() {
        let sessions: [ManagedSession] = state.withLockUnchecked { s in
            if s.shutdown { return [] }
            s.shutdown = true
            defer {
                s.sessions.removeAll()
                s.streamToSession.removeAll()
                s.activeRequests.removeAll()
            }
            return Array(s.sessions.values)
        }
        authCoordinator.cancelAll()
        for session in sessions {
            close(session)
            session.background?.park()
        }
    }

    /// Ends a session that is no longer registered, but not its background transfers.
    private func close(_ session: ManagedSession) {
        session.gate.close()
        // Everything that emits stream events runs on this queue, so nothing follows the end of a stream.
        session.delegateQueue.addOperation { session.delegate.cancelAllStreams() }
        transfers.release(sessionId: session.id)
        for transfer in session.delegate.transfers.all { transfer.discard() }
        session.invalidate()
    }

    // MARK: - Apple OS Background URLSession Wakeup Hook

    /// Forward `application(_:handleEventsForBackgroundURLSession:completionHandler:)` here, whatever
    /// the identifier. The handler is called once the app invokes `ackBackgroundSession(_:)`. Create the
    /// session with its `backgroundSessionId` to receive the events.
    public func handleEventsForBackgroundURLSession(
        identifier: String,
        completionHandler: @escaping @Sendable () -> Void
    ) {
        let (previous, sessions) = state.withLockUnchecked { s in
            (s.wakeHandlers.updateValue(completionHandler, forKey: identifier), Array(s.sessions.values))
        }
        for session in sessions { session.background?.wake(for: identifier) }
        // The system waits for every handler it gave out.
        if let previous { DispatchQueue.main.async { previous() } }
    }

    internal func takeWakeHandlers(for backgroundSessionId: String) -> [@Sendable () -> Void] {
        state.withLockUnchecked { s in
            BackgroundTransfers.names(of: backgroundSessionId).compactMap { s.wakeHandlers.removeValue(forKey: $0) }
        }
    }

    internal func findBackground(_ backgroundSessionId: String) -> ManagedSession? {
        state.withLockUnchecked { $0.sessions.values.first { $0.background?.identifier == backgroundSessionId } }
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
        if let background = managed.background { transfers.adopt(background.transfers.all) }
        state.withLockUnchecked { s in
            s.sessions[sessionId] = managed
        }
        return sessionId
    }

    public func closeSession(sessionId: UInt64) throws {
        guard sessionId != 0 else {
            throw failure(.invalidArg)
        }
        guard let session: ManagedSession = state.withLockUnchecked({ s in
            guard let removed = s.sessions.removeValue(forKey: sessionId) else { return nil }
            s.streamToSession = s.streamToSession.filter { $0.value != sessionId }
            return removed
        }) else {
            throw failure(.notFound)
        }
        authCoordinator.cancelAll(forSession: sessionId)
        session.background?.close()
        close(session)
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
        do {
            try start(req, requestId: requestId, in: lookupSession(sessionId), priority: nil, completion: completion)
        } catch {
            completion(.failure(error as? DirectError ?? failure(.internalError)))
        }
    }

    private func start(
        _ req: HttpRequest,
        requestId: UInt64,
        in session: ManagedSession,
        priority: Float?,
        completion: @escaping @Sendable (Result<HttpResponse, DirectError>) -> Void
    ) throws {
        let call = try PreparedCall(req, config: session.config) { _ in .buffered }
        guard call.body.pushChannel == nil else { throw failure(.invalidArg) }
        try session.gate.enter {
            let task = session.urlSession.dataTask(with: call.request)
            if let priority { task.priority = priority }
            let id = requestId == 0 ? allocInternalReqId() : requestId
            let isTaken = state.withLockUnchecked { s in
                if s.activeRequests[id] != nil { return true }
                s.activeRequests[id] = task
                return false
            }
            guard !isTaken else {
                task.cancel()
                throw failure(.invalidArg)
            }
            let limit = NvHttpPolicy.maxResponseBytes
            let entry = SessionDelegateBridge.BufferedTaskEntry(
                call: call,
                maxResponseBytes: req.maxResponseBytes == 0 ? limit : min(Int(req.maxResponseBytes), limit),
                completion: { [weak self] result in
                    self?.state.withLockUnchecked { _ = $0.activeRequests.removeValue(forKey: id) }
                    completion(result)
                }
            )
            session.delegate.registerBuffered(task: task, entry: entry)
            session.delegate.enforce(call.limits, on: task)
            task.resume()
        }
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
        let call = try PreparedCall(req, config: session.config) { .stream(pushed: $0.pushChannel != nil) }
        return try session.gate.enter {
            let streamId: UInt64 = state.withLock { s in
                let id = s.nextStreamId
                s.nextStreamId &+= 1
                if s.nextStreamId == 0 { s.nextStreamId = 1 }
                s.streamToSession[id] = sessionId
                return id
            }
            let task = session.urlSession.dataTask(with: call.request)
            session.delegate.registerStream(SessionDelegateBridge.StreamEntry(
                streamId: streamId,
                call: call,
                task: task,
                credits: UInt64(initialReadCredits),
                maxResponseBytes: req.maxResponseBytes == 0 ? nil : UInt64(req.maxResponseBytes)
            ))
            session.delegate.enforce(call.limits, on: task)
            task.resume()
            return streamId
        }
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
            session.delegate.writeStreamChunk(streamId: streamId, data: data.copyWireBytes(), eof: eof, completion: completion)
        } catch {
            completion(.failure(error as? DirectError ?? failure(.internalError)))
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
        let size: Int
        switch req.bodySource {
        case nil: size = req.body.count
        case .empty: size = 0
        case .bytes(let bytes): size = bytes.count
        default: throw failure(.invalidArg)
        }
        guard size <= NvHttpPolicy.maxBeaconBytes else { throw failure(.invalidArg) }
        try start(req, requestId: 0, in: session, priority: URLSessionTask.lowPriority) { _ in }
        return true
    }

    // MARK: - Internal Helpers

    internal func allocInternalReqId() -> UInt64 {
        state.withLock { s in
            let id = s.nextInternalReqId
            s.nextInternalReqId = (s.nextInternalReqId &+ 1) | 1 << 63
            return id
        }
    }

    internal func lookupSession(_ sessionId: UInt64) throws -> ManagedSession {
        guard let session = state.withLockUnchecked({ $0.sessions[sessionId] }) else {
            throw failure(.notFound)
        }
        return session
    }

    /// `nil` for a stream that has ended: a caller cannot know that yet when it grants credits for the
    /// last chunk or cancels, so neither is an error.
    private func lookupSessionUnlessEnded(_ streamId: UInt64) throws -> ManagedSession? {
        let (sessionId, wasOpened) = state.withLock {
            ($0.streamToSession[streamId], streamId > 0 && streamId < $0.nextStreamId)
        }
        guard wasOpened else { throw failure(.notFound) }
        return sessionId.flatMap { id in state.withLock { $0.sessions[id] } }
    }

    internal func lookupSessionForStream(_ streamId: UInt64) throws -> ManagedSession {
        let sessionId: UInt64? = state.withLock { $0.streamToSession[streamId] }
        guard let sid = sessionId else {
            throw failure(.notFound)
        }
        return try lookupSession(sid)
    }

    private func makeManagedSession(id: UInt64, config: HttpSessionConfig) throws -> ManagedSession {
        let (urlConfig, cache, cookies) = try SessionConfigBuilder.buildForegroundConfiguration(from: config)
        let queue = OperationQueue()
        queue.name = "com.nativeview.http.session.\(id)"
        queue.maxConcurrentOperationCount = 1

        let hub = self.eventHub
        let responder = try ChallengeResponder(
            config: config, sessionId: id, coordinator: authCoordinator,
            ask: { challenge in
                Self.emitEvent(
                    hub: hub,
                    eventId: HttpDirectConstants.eventAuthChallenge,
                    encode: { w in try HttpAuthChallengeEvent(challenge: challenge).encodeWire(into: &w) }
                )
            }
        )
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
            onCookiesChanged: { [weak cookies] in
                SessionCookies.persistCookiesIfNeeded(cookies, config: cookieCfg)
            }
        )

        let delegate = SessionDelegateBridge(config: config, responder: responder, callbacks: callbacks)
        // Last, because it takes the identifier for this session.
        let background = try config.backgroundSessionId.map {
            try BackgroundTransfers.open(
                $0, config: config, sessionId: id, responder: responder, root: stateDirectory, events: transferEvents
            )
        }
        return ManagedSession(
            id: id,
            config: config,
            delegate: delegate,
            urlSession: URLSession(configuration: urlConfig, delegate: delegate, delegateQueue: queue),
            urlCache: cache,
            cookieStorage: cookies,
            background: background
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
