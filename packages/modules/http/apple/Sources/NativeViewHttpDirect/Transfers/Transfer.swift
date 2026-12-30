import Foundation
import NativeViewHost

/// Where transfers report to. Called with the transfer's lock held, so that events stay in order.
internal struct TransferEvents: Sendable {
    let progress: @Sendable (TransferProgress) -> Void
    let state: @Sendable (TransferStateEvent) -> Void
}

/// Rules of a session that a transfer's requests have to keep.
internal struct TransferRules: Sendable {
    let schemePolicy: HttpSchemePolicy
    /// Redirects a download may follow; `nil` for none. Uploads never follow any.
    let redirectLimit: UInt32?
}

/// One download or upload: its state, the system's task that carries it, and its record.
internal final class Transfer: @unchecked Sendable {
    typealias PauseCompletion = @Sendable (Result<[UInt8]?, DirectError>) -> Void

    private enum Stop { case pause, timeout }

    private struct State {
        var record: TransferRecord
        var sessionId: UInt64
        var events: TransferEvents?
        var task: URLSessionTask?
        var stop: Stop?
        /// What the system answered to a pause: outer `nil` until it did.
        var pauseData: Data??
        /// The task of a pause has ended.
        var pauseEnded = false
        var pauses: [PauseCompletion] = []
        var refusal: String?
        /// Bytes arrived since the current task began.
        var hasMoved = false
        var redirects: UInt32 = 0
        var metrics: HttpTransactionMetrics?
        var timer: DispatchWorkItem?
        var reportedAt: TimeInterval = 0
        var reportedBytes: UInt64 = 0
    }

    private static let maxRestarts = 5
    private static let forbidden = "a redirect led to an address that is not allowed"

    let key: String
    let id: String
    let isUpload: Bool
    private let journal: TransferJournal?
    private weak var table: TransferTable?
    private let delivery: Delivery?
    private let state: NvLockedState<State>

    init(
        _ record: TransferRecord,
        sessionId: UInt64,
        in table: TransferTable,
        journal: TransferJournal?,
        events: TransferEvents?
    ) {
        self.table = table
        (key, id, isUpload) = (record.key, record.transferId, record.isUpload)
        self.journal = journal
        delivery = record.dest.map { Delivery(dest: $0.path, key: record.key, exclusive: record.exclusive) }
        state = NvLockedState(State(record: record, sessionId: sessionId, events: events))
    }

    var record: TransferRecord { state.withLock { $0.record } }
    var info: TransferInfo { state.withLock { $0.record.info(sessionId: $0.sessionId) } }
    var isFinished: Bool { state.withLock { $0.record.state.isFinished } }
    var isPaused: Bool { state.withLock { $0.record.state == .paused } }
    /// Whether a task of the system should be carrying it.
    var wantsTask: Bool { state.withLock { Self.wantsTask($0) } }
    var hasTask: Bool { state.withLockUnchecked { $0.task != nil } }

    private static func wantsTask(_ s: State) -> Bool { !s.record.state.isFinished && s.record.state != .paused }

    /// Changes who hears about the transfer.
    func report(to events: TransferEvents, sessionId: UInt64) {
        state.withLock { ($0.events, $0.sessionId) = (events, sessionId) }
    }

    /// The engine is gone, so nobody listens until the next one takes over.
    func silence() { state.withLock { $0.events = nil } }

    // MARK: - Control

    /// Registers and announces the transfer. Fails when a background transfer cannot be recorded: without its record
    /// the next run could not finish it.
    func accept() throws {
        try state.withLock { s in
            try journal?.write(s.record, durably: true)
            table?.insert(self)
            emitState(s)
        }
    }

    /// Lets `task` carry the transfer from now on.
    func run(_ task: URLSessionTask) {
        let pausing: Bool? = state.withLockUnchecked { s in
            guard Self.wantsTask(s), s.task == nil else { return nil }
            s.task = task
            s.hasMoved = false
            if s.record.state != .running, (task.earliestBeginDate ?? .distantPast) <= Date() { enter(.running, &s) }
            arm(&s)
            return s.stop == .pause
        }
        guard let pausing else { return task.cancel() }
        if task.state == .suspended { task.resume() }
        if pausing { stopForPause(task) }
    }

    func pause(_ completion: @escaping PauseCompletion) {
        if isUpload { return completion(.failure(failure(.unsupported))) }
        let (answer, task): ([UInt8]??, URLSessionTask?) = state.withLockUnchecked { s in
            guard Self.wantsTask(s) else { return (.some(token(s)), nil) }
            s.pauses.append(completion)
            guard s.stop == nil else { return (nil, nil) }
            s.stop = .pause
            return (nil, s.task)
        }
        if let answer { completion(.success(answer)) }
        // Without a task it is a restored transfer that gets one in a moment, or never.
        if let task { stopForPause(task) }
    }

    private func stopForPause(_ task: URLSessionTask) {
        guard let download = task as? URLSessionDownloadTask else { return }
        download.cancel { data in
            self.settle { s in
                s.pauseData = .some(data)
                self.finishPause(&s)
            }
        }
    }

    /// A pause is complete once the system has both ended the task and handed out its data.
    private func finishPause(_ s: inout State) {
        guard s.pauseEnded, let data = s.pauseData, Self.wantsTask(s) else { return }
        s.record.resumeData = data
        s.task = nil
        enter(.paused, &s)
    }

    /// Ends the transfer, whatever it is doing, and deletes its partial file.
    func discard() {
        var task: URLSessionTask?
        var partial: Data?
        settle { s in
            guard !s.record.state.isFinished else { return }
            (task, partial) = (s.task, s.record.resumeData)
            self.enter(.cancelled, &s)
        }
        task?.cancel()
        partial.map(Self.dropPartialFile)
    }

    /// Only the system knows the file behind its resume data.
    static func dropPartialFile(of resumeData: Data) {
        URLSession.shared.downloadTask(withResumeData: resumeData).cancel()
    }

    /// The system no longer has a task for this transfer.
    func lose() {
        settle { s in
            guard Self.wantsTask(s), s.task == nil else { return }
            self.enter(.failed, &s, message: "the system no longer has this transfer")
        }
    }

    func forget() {
        table?.remove(self)
        journal?.remove(key)
    }

    // MARK: - What the system reports

    /// Lets the current task end the transfer as failed.
    func refuse(_ reason: String) {
        state.withLock { $0.refusal = $0.refusal ?? reason }
    }

    func waits() {
        state.withLock { s in
            if Self.wantsTask(s) { enter(.waitingForConnectivity, &s) }
        }
    }

    /// `byResuming`: the bytes come from the partial file, not from the server.
    func moved(to bytes: Int64, of total: Int64, byResuming: Bool = false) {
        state.withLock { s in
            guard Self.wantsTask(s) else { return }
            let bytes = UInt64(max(0, bytes))
            if !byResuming { (s.hasMoved, s.record.restarts) = (true, 0) }
            s.record.bytes = bytes
            if total >= 0 { s.record.total = UInt64(total) }
            if s.record.state != .running { enter(.running, &s) }
            let now = ProcessInfo.processInfo.systemUptime
            let isDue = now - s.reportedAt >= Double(NvHttpPolicy.progressMinIntervalMs) / 1000
                || bytes >= s.reportedBytes + UInt64(NvHttpPolicy.progressMinBytesDelta)
                || bytes < s.reportedBytes || bytes == s.record.total
            guard isDue else { return }
            (s.reportedAt, s.reportedBytes) = (now, bytes)
            emitProgress(s)
        }
    }

    /// The request to follow a redirect with, or `nil` to end with the redirect itself.
    func redirect(from current: URLRequest?, to next: URLRequest, status: Int, rules: TransferRules) -> URLRequest? {
        state.withLockUnchecked { s in
            guard !isUpload, let limit = rules.redirectLimit else { return nil }
            s.redirects &+= 1
            guard s.redirects <= limit else {
                s.refusal = "HTTP redirect limit (\(limit)) exceeded"
                return nil
            }
            do {
                return try RequestRules.redirected(current, to: next, status: status, policy: rules.schemePolicy)
            } catch {
                s.refusal = Self.forbidden
                return nil
            }
        }
    }

    /// Takes over the downloaded file, which the system deletes once this returns.
    func received(_ location: URL, response: URLResponse?, rules: TransferRules) {
        let expected: Data?? = state.withLock { s in
            guard Self.wantsTask(s), s.refusal == nil else { return nil }
            s.refusal = Self.refusal(for: response)
            if let url = response?.url, (try? RequestRules.check(url, policy: rules.schemePolicy)) == nil {
                s.refusal = Self.forbidden
            }
            return s.refusal == nil ? .some(s.record.expectedSha256) : nil
        }
        guard let expected, let delivery else { return }
        // Not under the lock: reading a large file takes a while.
        let staged = Result { try delivery.stage(location, sha256: expected) }
        state.withLock { s in
            guard Self.wantsTask(s) else { return delivery.discard() }
            switch staged {
            case .success(let bytes):
                (s.record.bytes, s.record.total, s.record.received) = (bytes, bytes, true)
                try? journal?.write(s.record, durably: true)
            case .failure(let error):
                s.refusal = Self.message(of: error)
            }
        }
    }

    func collected(_ metrics: URLSessionTaskMetrics, rules: TransferRules) {
        state.withLock { s in
            s.metrics = MetricsMapper.extract(from: metrics)
            // In a background session the system follows redirects without asking.
            let followed = metrics.transactionMetrics.dropFirst().compactMap(\.request.url)
            guard metrics.redirectCount > Int(s.redirects), s.refusal == nil else { return }
            let limit = isUpload ? 0 : rules.redirectLimit ?? 0
            if metrics.redirectCount > Int(limit) {
                s.refusal = isUpload ? "the server redirected the upload" : "HTTP redirect limit (\(limit)) exceeded"
            } else if followed.contains(where: { (try? RequestRules.check($0, policy: rules.schemePolicy)) == nil }) {
                s.refusal = Self.forbidden
            }
        }
    }

    /// The task is over. Continues with another one of `session` where the system gave up for reasons
    /// that have nothing to do with the transfer.
    func ended(_ task: URLSessionTask, error: Error?, in session: URLSession) {
        var next: URLSessionTask?
        settle { s in
            guard Self.wantsTask(s), s.task === task || s.task == nil else { return }
            s.task = nil
            s.record.status = (task.response as? HTTPURLResponse).map { UInt16(clamping: $0.statusCode) }
            if let refusal = s.refusal {
                self.enter(.failed, &s, message: refusal)
            } else if s.stop == .timeout {
                self.enter(.failed, &s, message: URLError(.timedOut).localizedDescription)
            } else if let error {
                if s.stop == .pause {
                    s.pauseEnded = true
                    self.finishPause(&s)
                } else if let successor = self.successor(of: task, after: error, in: session, &s) {
                    next = successor
                    self.journalize(s)
                } else {
                    self.enter(.failed, &s, message: error.localizedDescription)
                }
            } else {
                self.complete(&s, task.response)
            }
        }
        if let next { run(next) }
    }

    private func complete(_ s: inout State, _ response: URLResponse?) {
        do {
            if let refusal = Self.refusal(for: response) { throw Delivery.Refusal(message: refusal) }
            if let delivery {
                guard s.record.received else { throw Delivery.Refusal(message: "the download has no file") }
                try delivery.move()
            } else {
                s.record.bytes = s.record.total ?? s.record.bytes
            }
            emitProgress(s)
            enter(.completed, &s)
        } catch {
            enter(.failed, &s, message: Self.message(of: error))
        }
    }

    /// Ends a move to the destination that an earlier run began.
    func recover() {
        settle { s in
            guard Self.wantsTask(s), s.record.received, let delivery = self.delivery else { return }
            do {
                if try delivery.recover(bytes: s.record.bytes) {
                    self.enter(.completed, &s)
                } else {
                    self.enter(.failed, &s, message: "the downloaded file is gone")
                }
            } catch {
                self.enter(.failed, &s, message: Self.message(of: error))
            }
        }
    }

    private func successor(
        of task: URLSessionTask, after error: Error, in session: URLSession, _ s: inout State
    ) -> URLSessionTask? {
        let error = error as NSError
        // For example because the user closed the app in the app switcher.
        let wasEvicted = error.userInfo[NSURLErrorBackgroundTaskCancelledReasonKey] != nil
        // The partial file is gone, for example because the system emptied the temporary directory.
        let isStale = s.record.continues && !s.hasMoved
            && (error.domain != NSURLErrorDomain || error.code <= NSURLErrorCannotCreateFile || error.code == NSURLErrorUnknown)
        guard wasEvicted || isStale, s.record.restarts < Self.maxRestarts, let request = task.originalRequest else {
            return nil
        }
        s.record.restarts += 1
        let next: URLSessionTask
        if let source = s.record.source {
            // The server may have applied the request before it was cut off.
            guard s.record.isRepeatable else { return nil }
            next = session.uploadTask(with: request, fromFile: URL(fileURLWithPath: source.path))
        } else {
            let data = wasEvicted ? error.userInfo[NSURLSessionDownloadTaskResumeData] as? Data : nil
            next = data.map(session.downloadTask(withResumeData:)) ?? session.downloadTask(with: request)
            if data == nil { s.record.bytes = 0 }
            s.record.continues = data != nil
        }
        next.taskDescription = key
        return next
    }

    // MARK: - State

    /// Runs `body` with the lock held and then answers the pauses it settled.
    private func settle(_ body: (inout State) -> Void) {
        let (answers, token) = state.withLockUnchecked { s -> ([PauseCompletion], [UInt8]?) in
            body(&s)
            guard !Self.wantsTask(s) else { return ([], nil) }
            defer { s.pauses = [] }
            return (s.pauses, self.token(s))
        }
        answers.forEach { $0(.success(token)) }
    }

    private func enter(_ next: HttpTransferState, _ s: inout State, message: String? = nil) {
        s.record.state = next
        s.record.message = message
        if next.isFinished || next == .paused {
            s.timer?.cancel()
            (s.timer, s.stop) = (nil, nil)
        }
        if next.isFinished {
            s.task = nil
            // Nothing continues it, so nothing of the request has to stay.
            (s.record.resumeData, s.record.fingerprint) = (nil, nil)
            if s.record.ownsSource, let source = s.record.source { unlink(source.path) }
            if next != .completed { delivery?.discard() }
        }
        if next == .cancelled { journal?.remove(key) } else { journalize(s) }
        emitState(s)
    }

    private func journalize(_ s: State) {
        // A full disk must not end the transfer.
        try? journal?.write(s.record)
    }

    private func emitState(_ s: State) {
        s.events?.state(TransferStateEvent(
            transferId: id, state: s.record.state, statusCode: s.record.status,
            errorMessage: s.record.message, metrics: s.record.state.isFinished ? s.metrics : nil
        ))
    }

    private func emitProgress(_ s: State) {
        s.events?.progress(TransferProgress(transferId: id, bytesTransferred: s.record.bytes, totalBytes: s.record.total))
    }

    private func token(_ s: State) -> [UInt8]? {
        guard s.record.state == .paused, let dest = s.record.dest else { return nil }
        return ResumeToken(
            partial: s.record.partial, url: s.record.url, dest: dest, bytes: s.record.bytes, total: s.record.total,
            fingerprint: s.record.fingerprint, resumeData: s.record.resumeData
        ).encoded()
    }

    private func arm(_ s: inout State) {
        guard let deadline = s.record.deadline, s.timer == nil else { return }
        let timer = DispatchWorkItem { [weak self] in
            let task: URLSessionTask? = self?.state.withLockUnchecked { s in
                guard Self.wantsTask(s), s.stop == nil else { return nil }
                s.stop = .timeout
                return s.task
            }
            task?.cancel()
        }
        s.timer = timer
        DispatchQueue.global(qos: .utility).asyncAfter(wallDeadline: .now() + max(0, deadline.timeIntervalSinceNow), execute: timer)
    }

    private static func refusal(for response: URLResponse?) -> String? {
        guard let status = (response as? HTTPURLResponse)?.statusCode else { return "the server sent no HTTP response" }
        return (200..<300).contains(status) ? nil : "HTTP \(status)"
    }

    private static func message(of error: Error) -> String {
        (error as? Delivery.Refusal)?.message ?? error.localizedDescription
    }
}
