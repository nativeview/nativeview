import Foundation
import NativeViewHost

/// Delegate of a session's own `URLSession`: buffered requests and credit-gated streams, on top of the
/// transfers and challenges every session has.
internal final class SessionDelegateBridge: TransferDelegate, @unchecked Sendable {
    struct Callbacks: Sendable {
        let onResponseHead: @Sendable (UInt64, HttpResponseHead) -> Void
        let onStreamChunk: @Sendable (UInt64, [UInt8], Bool) -> Void
        let onStreamClosed: @Sendable (UInt64, ModStatus, HttpTransactionMetrics?) -> Void
        let onCookiesChanged: @Sendable () -> Void
    }

    /// What requests and streams have in common. Used only with the lock of `state` held.
    class TaskEntry {
        let call: PreparedCall
        var redirects: UInt32 = 0
        var metrics: HttpTransactionMetrics?
        /// Why the engine ended the task itself.
        var refusal: ModStatus?

        init(call: PreparedCall) { self.call = call }
    }

    final class BufferedTaskEntry: TaskEntry {
        let maxResponseBytes: Int
        let completion: @Sendable (Result<HttpResponse, DirectError>) -> Void
        var response: HTTPURLResponse?
        var body = Data()

        init(
            call: PreparedCall,
            maxResponseBytes: Int,
            completion: @escaping @Sendable (Result<HttpResponse, DirectError>) -> Void
        ) {
            self.maxResponseBytes = maxResponseBytes
            self.completion = completion
            super.init(call: call)
        }
    }

    final class StreamEntry: TaskEntry {
        let streamId: UInt64
        let task: URLSessionDataTask
        let maxResponseBytes: UInt64?
        var credits: UInt64
        var received: UInt64 = 0
        var pending = PendingBytes()
        var isSuspended = false
        /// More arrived than allowed. What fits is still delivered before the stream fails.
        var isTooLarge = false
        /// How the stream closes once everything received was delivered.
        var end: ModStatus?

        init(streamId: UInt64, call: PreparedCall, task: URLSessionDataTask, credits: UInt64, maxResponseBytes: UInt64?) {
            self.streamId = streamId
            self.task = task
            self.credits = credits
            self.maxResponseBytes = maxResponseBytes
            super.init(call: call)
        }

        /// The next bytes the reader has granted.
        func takeGranted() -> [UInt8] {
            let chunk = pending.take(credits)
            credits -= UInt64(chunk.count)
            return chunk
        }
    }

    internal struct State {
        var buffered: [ObjectIdentifier: BufferedTaskEntry] = [:]
        var streamsByTask: [ObjectIdentifier: StreamEntry] = [:]
        var streamsById: [UInt64: StreamEntry] = [:]
        var deadlines: [ObjectIdentifier: TaskDeadline] = [:]

        func entry(for task: URLSessionTask) -> TaskEntry? {
            let key = ObjectIdentifier(task)
            return buffered[key] ?? streamsByTask[key]
        }

        mutating func remove(_ stream: StreamEntry) {
            streamsById.removeValue(forKey: stream.streamId)
            streamsByTask.removeValue(forKey: ObjectIdentifier(stream.task))
        }
    }

    let callbacks: Callbacks
    internal let state = NvLockedState(State())

    init(config: HttpSessionConfig, responder: ChallengeResponder, callbacks: Callbacks) {
        self.callbacks = callbacks
        super.init(config: config, responder: responder)
    }

    // MARK: - Registration

    func registerBuffered(task: URLSessionDataTask, entry: BufferedTaskEntry) {
        state.withLockUnchecked { $0.buffered[ObjectIdentifier(task)] = entry }
    }

    func registerStream(_ entry: StreamEntry) {
        state.withLockUnchecked { s in
            s.streamsByTask[ObjectIdentifier(entry.task)] = entry
            s.streamsById[entry.streamId] = entry
        }
    }

    // MARK: - Streams

    /// Runs on the delegate queue, like everything else that emits stream events.
    func grantReadCredits(streamId: UInt64, additionalBytes: UInt32) {
        let stream: StreamEntry? = state.withLockUnchecked { s in
            let entry = s.streamsById[streamId]
            entry.map { $0.credits &+= UInt64(additionalBytes) }
            return entry
        }
        if let stream { deliver(stream) }
    }

    /// Emits what the reader has granted, closes a stream that has nothing left, and keeps the task
    /// running only while there are credits.
    private func deliver(_ stream: StreamEntry) {
        let (chunk, end, metrics): ([UInt8], ModStatus?, HttpTransactionMetrics?) = state.withLockUnchecked { s in
            let chunk = stream.takeGranted()
            if stream.end != nil {
                guard stream.pending.isEmpty else { return (chunk, nil, nil) }
                s.remove(stream)
                return (chunk, stream.end, stream.metrics)
            }
            let mustWait = stream.credits == 0
            if mustWait != stream.isSuspended {
                stream.isSuspended = mustWait
                if mustWait { stream.task.suspend() } else { stream.task.resume() }
            }
            return (chunk, nil, nil)
        }
        if !chunk.isEmpty { callbacks.onStreamChunk(stream.streamId, chunk, false) }
        guard let end else { return }
        if end == .ok { callbacks.onStreamChunk(stream.streamId, [], true) }
        callbacks.onStreamClosed(stream.streamId, end, metrics)
    }

    func writeStreamChunk(
        streamId: UInt64,
        data: [UInt8],
        eof: Bool,
        completion: @escaping PushUploadChannel.Completion
    ) {
        guard let stream = state.withLockUnchecked({ $0.streamsById[streamId] }) else {
            return completion(.failure(failure(.notFound)))
        }
        guard let channel = stream.call.body.pushChannel else {
            return completion(.failure(failure(.invalidArg)))
        }
        let task = stream.task
        channel.write(data, eof: eof) { [weak self] result in
            if eof, case .success = result { self?.restartHeadLimit(for: task) }
            completion(result)
        }
    }

    func cancelStream(streamId: UInt64) {
        guard let stream = state.withLockUnchecked({ $0.streamsById[streamId] }) else { return }
        close(stream, .cancelled)
    }

    func cancelAllStreams() {
        for stream in state.withLockUnchecked({ Array($0.streamsById.values) }) { close(stream, .cancelled) }
    }

    /// Ends a stream now, dropping what was not delivered.
    private func close(_ stream: StreamEntry, _ status: ModStatus) {
        let metrics = state.withLockUnchecked { s in
            s.remove(stream)
            return stream.metrics
        }
        stream.call.body.pushChannel?.cancel()
        stream.task.cancel()
        callbacks.onStreamClosed(stream.streamId, status, metrics)
    }

    // MARK: - URLSessionTaskDelegate

    override func refuseTrust(for task: URLSessionTask) {
        let isOurs = state.withLockUnchecked { s in
            let entry = s.entry(for: task)
            entry?.refusal = .ioError
            return entry != nil
        }
        if !isOurs { super.refuseTrust(for: task) }
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        needNewBodyStream completionHandler: @escaping (InputStream?) -> Void
    ) {
        let body = state.withLockUnchecked { $0.entry(for: task)?.call.body }
        // What the caller has pushed is gone.
        completionHandler(body?.pushChannel == nil ? try? body?.makeInputStream?() : nil)
    }

    override func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        let current = task.currentRequest
        guard let entry = state.withLockUnchecked({ $0.entry(for: task) }) else {
            return super.urlSession(
                session, task: task, willPerformHTTPRedirection: response, newRequest: request,
                completionHandler: completionHandler
            )
        }
        let next: Result<URLRequest?, Error> = state.withLockUnchecked { _ in
            guard let limit = entry.call.redirectLimit else { return .success(nil) }
            entry.redirects &+= 1
            guard entry.redirects <= limit else {
                entry.refusal = .ioError
                return .failure(failure(.ioError))
            }
            return Result { () throws -> URLRequest? in
                do {
                    return try RequestRules.redirected(
                        current, to: request, status: response.statusCode, policy: rules.schemePolicy
                    )
                } catch {
                    entry.refusal = (error as? DirectError).map { ModStatus.fromCode($0.statusCode) } ?? .ioError
                    throw error
                }
            }
        }
        if case .failure = next { task.cancel() }
        completionHandler(try? next.get())
    }

    override func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        didFinishCollecting metrics: URLSessionTaskMetrics
    ) {
        let isOurs = state.withLockUnchecked { s in
            guard let entry = s.entry(for: task) else { return false }
            entry.metrics = MetricsMapper.extract(from: metrics)
            return true
        }
        if !isOurs { super.urlSession(session, task: task, didFinishCollecting: metrics) }
    }

    override func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        didSendBodyData bytesSent: Int64,
        totalBytesSent: Int64,
        totalBytesExpectedToSend: Int64
    ) {
        requestSentBytes(task)
        super.urlSession(
            session, task: task, didSendBodyData: bytesSent, totalBytesSent: totalBytesSent,
            totalBytesExpectedToSend: totalBytesExpectedToSend
        )
    }

    override func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError taskError: Error?) {
        let error = resolveCompletionError(taskError, for: task)
        let key = ObjectIdentifier(task)
        if let entry = state.withLockUnchecked({ $0.buffered.removeValue(forKey: key) }) {
            entry.completion(finish(entry, task, error))
        } else if let stream = state.withLockUnchecked({ $0.streamsByTask[key] }) {
            finish(stream, error)
        } else {
            super.urlSession(session, task: task, didCompleteWithError: error)
        }
    }

    private func finish(
        _ entry: BufferedTaskEntry,
        _ task: URLSessionTask,
        _ error: Error?
    ) -> Result<HttpResponse, DirectError> {
        if let status = entry.refusal ?? error.map({ Self.status(of: $0, entry.call.cachePolicy) }) {
            return .failure(failure(status))
        }
        guard let response = entry.response ?? (task.response as? HTTPURLResponse) else {
            return .failure(failure(.ioError))
        }
        if entry.metrics?.responseDecodedBytes == 0 {
            entry.metrics?.responseDecodedBytes = UInt64(entry.body.count)
        }
        callbacks.onCookiesChanged()
        return .success(HttpResponse(
            status: UInt16(clamping: response.statusCode),
            headers: MetricsMapper.extractHeaders(from: response),
            body: Array(entry.body),
            finalUrl: response.url?.absoluteString ?? task.currentRequest?.url?.absoluteString ?? "",
            protocol: entry.metrics?.`protocol` ?? .unknown,
            metrics: entry.metrics
        ))
    }

    private func finish(_ stream: StreamEntry, _ error: Error?) {
        // Nobody reads the request any more; producers still waiting for room are told.
        stream.call.body.pushChannel?.cancel()
        let failed: ModStatus? = state.withLockUnchecked { _ in
            stream.end = stream.isTooLarge ? .ioError : .ok
            if stream.isTooLarge { return nil }
            return stream.refusal ?? error.map { Self.status(of: $0, stream.call.cachePolicy) }
        }
        if let failed { return close(stream, failed) }
        callbacks.onCookiesChanged()
        deliver(stream)
    }

    static func status(of error: Error, _ cachePolicy: HttpCachePolicy) -> ModStatus {
        let error = error as NSError
        guard error.domain == NSURLErrorDomain else { return .ioError }
        switch error.code {
        case NSURLErrorCancelled:
            return .cancelled
        case NSURLErrorBadURL, NSURLErrorUnsupportedURL:
            return .invalidArg
        case NSURLErrorCannotDecodeRawData, NSURLErrorCannotDecodeContentData, NSURLErrorCannotParseResponse,
             NSURLErrorBadServerResponse:
            return .codec
        case NSURLErrorResourceUnavailable where cachePolicy == .returnCacheDontLoad:
            // Nothing was stored, and the request may not ask the server.
            return .unsupported
        default:
            return .ioError
        }
    }

    // MARK: - URLSessionDataDelegate

    func urlSession(
        _ session: URLSession,
        dataTask: URLSessionDataTask,
        didReceive response: URLResponse,
        completionHandler: @escaping (URLSession.ResponseDisposition) -> Void
    ) {
        responseHeadArrived(for: dataTask)
        let response = response as? HTTPURLResponse
        let key = ObjectIdentifier(dataTask)
        let (mayContinue, stream): (Bool, StreamEntry?) = state.withLockUnchecked { s in
            if let entry = s.buffered[key] {
                entry.response = response
                if response?.expectedContentLength ?? 0 > Int64(entry.maxResponseBytes) { entry.refusal = .ioError }
                return (entry.refusal == nil, nil)
            }
            return (true, s.streamsByTask[key])
        }
        if let stream {
            callbacks.onResponseHead(stream.streamId, HttpResponseHead(
                status: UInt16(clamping: response?.statusCode ?? 0),
                headers: response.map(MetricsMapper.extractHeaders) ?? [],
                finalUrl: response?.url?.absoluteString ?? dataTask.currentRequest?.url?.absoluteString ?? "",
                protocol: stream.metrics?.`protocol` ?? .unknown
            ))
        }
        completionHandler(mayContinue ? .allow : .cancel)
        if let stream { deliver(stream) }
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        let key = ObjectIdentifier(dataTask)
        let (isOver, stream): (Bool, StreamEntry?) = state.withLockUnchecked { s in
            if let entry = s.buffered[key] {
                if entry.body.count + data.count > entry.maxResponseBytes {
                    entry.refusal = .ioError
                } else {
                    entry.body.append(data)
                }
                return (entry.refusal != nil, nil)
            }
            guard let stream = s.streamsByTask[key], !stream.isTooLarge else { return (false, nil) }
            let room = stream.maxResponseBytes.map { $0 - stream.received } ?? .max
            let accepted = data.prefix(Int(min(room, UInt64(data.count))))
            stream.received += UInt64(accepted.count)
            stream.pending.append(accepted)
            stream.isTooLarge = accepted.count < data.count
            return (stream.isTooLarge, stream)
        }
        if let stream { deliver(stream) }
        if isOver { dataTask.cancel() }
    }

    func urlSession(
        _ session: URLSession,
        dataTask: URLSessionDataTask,
        willCacheResponse proposedResponse: CachedURLResponse,
        completionHandler: @escaping (CachedURLResponse?) -> Void
    ) {
        let policy = state.withLockUnchecked { $0.entry(for: dataTask)?.call.cachePolicy }
        completionHandler(policy == .noStore ? nil : proposedResponse)
    }
}
