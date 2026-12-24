import Foundation
import NativeViewHost

/// Refuses work once closed, and lets no closing overlap with work that has begun. Creating a task in
/// an invalidated `URLSession` would end the app.
internal final class Gate: Sendable {
    private let isOpen = NvLockedState(true)

    func enter<Value>(_ body: () throws -> Value) throws -> Value {
        try isOpen.withLockUnchecked {
            guard $0 else { throw failure(.notFound) }
            return try body()
        }
    }

    func close() { isOpen.withLock { $0 = false } }
}

/// The background transfers of one `backgroundSessionId`, which a process of the system carries.
///
/// It outlives the engine that opened it: a process may have only one `URLSession` for an identifier,
/// and that session needs its delegate for as long as it has tasks. A later session with the same
/// identifier takes it over.
internal final class BackgroundTransfers: TransferDelegate, @unchecked Sendable {
    /// Settings that `URLSession` fixes when it is created.
    private struct Fixed: Equatable {
        let root: URL
        let proxy: HttpProxyConfig
        let versions: [HttpTlsVersion]
        let sharesCookies: Bool

        init(_ config: HttpSessionConfig, root: URL) {
            self.root = root
            proxy = config.proxy
            versions = [config.tls.minVersion, config.tls.maxVersion]
            sharesCookies = SessionCookies.isShared(config.cookies)
        }
    }

    private enum Phase { case attached, parked, closing }

    private final class Registry: @unchecked Sendable {
        let condition = NSCondition()
        var open: [String: (link: BackgroundTransfers, phase: Phase)] = [:]

        func locked<Value>(_ body: () throws -> Value) rethrows -> Value {
            condition.lock()
            defer { condition.unlock() }
            return try body()
        }
    }

    private static let registry = Registry()
    private static let closingLimit: TimeInterval = 10
    private static let settlingTime: TimeInterval = 5
    private static let discretionarySuffix = ".discretionary"

    let identifier: String
    let journal: TransferJournal
    private let gate = Gate()
    private let config: HttpSessionConfig
    private let fixed: Fixed
    private let queue = OperationQueue()
    /// By whether the system may delay their transfers, which only a whole session can say.
    private let sessions = NvLockedState<[Bool: URLSession]>([:])

    // MARK: - Opening

    /// Opens the transfers of `identifier` for a session, continuing those an earlier one left.
    /// Fails with `InvalidArg` while another session has them.
    static func open(
        _ identifier: String,
        config: HttpSessionConfig,
        sessionId: UInt64,
        responder: ChallengeResponder,
        root: URL,
        events: TransferEvents
    ) throws -> BackgroundTransfers {
        let limit = Date() + closingLimit
        return try registry.locked {
            while let (link, phase) = registry.open[identifier] {
                switch phase {
                case .attached:
                    throw failure(.invalidArg)
                case .parked where link.fixed == Fixed(config, root: root):
                    registry.open[identifier]?.phase = .attached
                    link.responder = responder
                    link.rules = rules(of: config)
                    link.transfers.all.forEach { $0.report(to: events, sessionId: sessionId) }
                    return link
                case .parked:
                    // Running transfers cannot change their proxy or TLS versions.
                    guard !link.isBusy else { throw failure(.unsupported) }
                    registry.open[identifier]?.phase = .closing
                    link.invalidate()
                case .closing:
                    guard registry.condition.wait(until: limit) else { throw failure(.ioError) }
                }
            }
            let link = try BackgroundTransfers(identifier, config: config, responder: responder, root: root)
            try link.restore(sessionId: sessionId, events: events)
            registry.open[identifier] = (link, .attached)
            return link
        }
    }

    private init(_ identifier: String, config: HttpSessionConfig, responder: ChallengeResponder, root: URL) throws {
        self.identifier = identifier
        self.config = config
        fixed = Fixed(config, root: root)
        journal = try TransferJournal(root: root, identifier: identifier)
        queue.name = "com.nativeview.http.background"
        queue.maxConcurrentOperationCount = 1
        super.init(config: config, responder: responder)
    }

    private func restore(sessionId: UInt64, events: TransferEvents) throws {
        let (records, isNew) = journal.load()
        for var record in records {
            if !record.state.isFinished, record.state != .paused { record.state = .queued }
            let transfer = Transfer(record, sessionId: sessionId, in: transfers, journal: journal, events: events)
            transfers.insert(transfer)
            transfer.recover()
        }
        _ = try session(discretionary: false)
        // Also after damaged records, whose tasks nobody would end otherwise.
        if !isNew { _ = try session(discretionary: true) }
    }

    /// The system's session for a transfer, opened when it is first needed.
    private func session(discretionary: Bool) throws -> URLSession {
        try sessions.withLockUnchecked { sessions in
            if let session = sessions[discretionary] { return session }
            let session = URLSession(
                configuration: try SessionConfigBuilder.buildBackgroundConfiguration(
                    identifier: identifier + (discretionary ? Self.discretionarySuffix : ""),
                    discretionary: discretionary,
                    from: config
                ),
                delegate: self,
                delegateQueue: queue
            )
            sessions[discretionary] = session
            reconcile(session, discretionary: discretionary, isFinal: false)
            return session
        }
    }

    private func reconcile(_ session: URLSession, discretionary: Bool, isFinal: Bool) {
        session.getAllTasks { [self] tasks in
            queue.addOperation { [self] in
                guard join(tasks, discretionary: discretionary, isFinal: isFinal) else { return }
                DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + Self.settlingTime) { [weak self] in
                    try? self?.gate.enter { self?.reconcile(session, discretionary: discretionary, isFinal: true) }
                }
            }
        }
    }

    /// Joins the tasks the system still has with the recorded transfers. Returns whether some have none:
    /// a task that is just ending is missing for a moment before it reports, so only a second look tells.
    private func join(_ tasks: [URLSessionTask], discretionary: Bool, isFinal: Bool) -> Bool {
        let isIncomplete = try? gate.enter {
            var carried: Set<String> = []
            for task in tasks {
                guard let transfer = transfers.find(task), transfer.wantsTask else {
                    task.cancel()
                    continue
                }
                carried.insert(transfer.key)
                // What a completed task has to report is on its way.
                if task.state != .completed, !transfer.hasTask { transfer.run(task) }
            }
            let missing = transfers.all.filter {
                !carried.contains($0.key) && $0.wantsTask && !$0.hasTask && $0.record.discretionary == discretionary
            }
            if isFinal { missing.forEach { $0.lose() } }
            return !missing.isEmpty && !isFinal
        }
        return isIncomplete ?? false
    }

    // MARK: - Use

    private var isBusy: Bool { transfers.all.contains(where: \.wantsTask) }

    /// Runs `body` with the system's session for a new transfer.
    func start<Value>(discretionary: Bool, _ body: (URLSession) throws -> Value) throws -> Value {
        try gate.enter { try body(session(discretionary: discretionary)) }
    }

    /// What the system calls the sessions of `identifier`.
    static func names(of identifier: String) -> [String] { [identifier, identifier + discretionarySuffix] }

    /// Opens the session for transfers that may be delayed if the system has news from it.
    func wake(for name: String) {
        if name == identifier + Self.discretionarySuffix { try? start(discretionary: true) { _ in } }
    }

    /// Refuses background transfers that the system would not carry out as the session asks.
    static func admit(
        _ options: BackgroundTransferOptions,
        headers: [HttpHeader],
        isUpload: Bool,
        config: HttpSessionConfig
    ) throws {
        // The system follows redirects on its own. It takes cookies of the shared storage along only
        // where they belong, but a `Cookie` header everywhere.
        let carriesCookies = (headers + config.defaultHeaders).contains {
            ["cookie", "proxy-authorization"].contains($0.name.lowercased())
        }
        let hasOwnCookies = config.cookies.mode != .disabled && !SessionCookies.isShared(config.cookies)
        let refusesRedirects = !isUpload && RequestRules.redirectLimit(config.redirectPolicy) ?? 0 == 0
        guard !options.requiresCharging, !carriesCookies, !hasOwnCookies, !refusesRedirects else {
            throw failure(.unsupported)
        }
    }

    // MARK: - Closing

    /// Cancels what is unfinished. Results nobody has acknowledged stay in the journal.
    func close() {
        Self.registry.locked { Self.registry.open[identifier]?.phase = .closing }
        gate.close()
        for transfer in transfers.all { transfer.discard() }
        invalidate()
    }

    /// The engine goes away: transfers go on, and wait for a session with this identifier.
    func park() {
        transfers.all.forEach { $0.silence() }
        responder = responder.unattended()
        let isBusy = self.isBusy
        Self.registry.locked { Self.registry.open[identifier]?.phase = isBusy ? .parked : .closing }
        if !isBusy { invalidate() }
    }

    private func invalidate() {
        gate.close()
        journal.close()
        for session in sessions.withLockUnchecked({ Array($0.values) }) { session.invalidateAndCancel() }
    }

    func urlSession(_ session: URLSession, didBecomeInvalidWithError error: Error?) {
        let isLast = sessions.withLockUnchecked { sessions in
            sessions = sessions.filter { $0.value !== session }
            return sessions.isEmpty
        }
        guard isLast else { return }
        Self.registry.locked {
            Self.registry.open[identifier] = nil
            Self.registry.condition.broadcast()
        }
    }
}
