import Foundation
import NativeViewHost

/// Transfer, cache, cookie, and auth challenge operations for `AppleUrlSessionEngine`.
extension AppleUrlSessionEngine {
    // MARK: - Foreground & Background Transfers

    public func startDownload(sessionId: UInt64, req: DownloadRequest) throws -> String {
        let session = try lookupSession(sessionId)
        let key = UUID().uuidString
        let plan = try TransferPlan(
            id: req.transferId, mode: req.mode, constraints: req.constraints, timeoutMs: req.timeoutMs,
            headers: Self.withoutRanges(req.headers), isUpload: false, config: session.config
        )
        let request = try plan.request(url: req.url, method: req.method, config: session.config)
        let record = try plan.download(
            key: key, partial: key, request: request, dest: req.destPath, conflictPolicy: req.conflictPolicy,
            expectedSha256: req.expectedSha256
        )
        return try start(record, plan, in: session) { $0.downloadTask(with: request) }
    }

    public func startUpload(sessionId: UInt64, req: UploadRequest) throws -> String {
        let session = try lookupSession(sessionId)
        let body = try BodyStreamFactory.prepare(
            source: req.body,
            existingContentType: req.headers.first(where: { $0.name.lowercased() == "content-type" })?.value
        )
        guard body.pushChannel == nil else { throw failure(.invalidArg) }
        let plan = try TransferPlan(
            id: req.transferId, mode: req.mode, constraints: req.constraints, timeoutMs: req.timeoutMs,
            headers: req.headers, isUpload: true, config: session.config
        )
        let request = try plan.request(url: req.url, method: req.method, body: body, config: session.config)
        let key = UUID().uuidString
        // The system reads the file whenever it gets to it, so one of ours has to stay until then.
        let source = body.directFileURL
            ?? session.background?.journal.body(for: key)
            ?? FileManager.default.temporaryDirectory.appendingPathComponent("nv-http-upload-\(key).tmp")
        var record = plan.record(key: key, partial: key, request: request, dest: nil, method: req.method)
        record.source = StoredPath(source.path)
        record.ownsSource = body.directFileURL == nil
        record.total = body.contentLength ?? 0
        do {
            if record.ownsSource { try BodyStreamFactory.stage(body, to: source) }
            return try start(record, plan, in: session) { $0.uploadTask(with: request, fromFile: source) }
        } catch {
            if record.ownsSource { unlink(source.path) }
            throw error
        }
    }

    public func pauseTransfer(
        requestId: UInt64,
        transferId: String,
        completion: @escaping @Sendable (Result<[UInt8]?, DirectError>) -> Void
    ) {
        _ = requestId
        do {
            try transfers.find(transferId).pause(completion)
        } catch {
            completion(.failure(error as? DirectError ?? failure(.internalError)))
        }
    }

    public func resumeTransfer(sessionId: UInt64, req: ResumeTransferRequest) throws -> String {
        let session = try lookupSession(sessionId)
        let token = try ResumeToken.decode(req.resumeToken)
        let plan = try TransferPlan(
            id: req.transferId, mode: req.mode, constraints: req.constraints, timeoutMs: req.timeoutMs,
            headers: Self.withoutRanges(req.headers), isUpload: false, config: session.config
        )
        let request = try plan.request(url: token.url, method: .get, config: session.config)
        var record = try plan.download(
            key: UUID().uuidString, partial: token.partial, request: request, dest: req.destPath ?? token.dest.path,
            conflictPolicy: req.conflictPolicy, expectedSha256: req.expectedSha256
        )
        // The system's data repeats the first request as it was. Another one has to start over.
        let resumeData = record.fingerprint == token.fingerprint ? token.resumeData : nil
        if resumeData != nil {
            (record.continues, record.bytes, record.total) = (true, token.bytes, token.total)
        }
        let id = try start(record, plan, in: session, continuing: true) {
            resumeData.map($0.downloadTask(withResumeData:)) ?? $0.downloadTask(with: request)
        }
        if resumeData == nil { token.resumeData.map(Transfer.dropPartialFile) }
        return id
    }

    /// The engine decides where a download continues.
    private static func withoutRanges(_ headers: [HttpHeader]) -> [HttpHeader] {
        headers.filter { !["range", "if-range"].contains($0.name.lowercased()) }
    }

    private func start(
        _ record: TransferRecord,
        _ plan: TransferPlan,
        in session: ManagedSession,
        continuing: Bool = false,
        task make: (URLSession) -> URLSessionTask
    ) throws -> String {
        func launch(_ carrier: URLSession, _ table: TransferTable, _ journal: TransferJournal?) throws -> String {
            let transfer = Transfer(record, sessionId: session.id, in: table, journal: journal, events: transferEvents)
            let task = make(carrier)
            task.taskDescription = record.key
            task.earliestBeginDate = plan.begin
            do {
                try transfers.add(transfer, continuing: continuing)
            } catch {
                task.cancel()
                throw error
            }
            transfer.run(task)
            return record.transferId
        }
        return try session.gate.enter {
            guard plan.background != nil else {
                return try launch(
                    session.foreground(waitsForConnectivity: plan.constraints.waitsForConnectivity),
                    session.delegate.transfers, nil
                )
            }
            guard let background = session.background else { throw failure(.unsupported) }
            return try background.start(discretionary: record.discretionary) {
                try launch($0, background.transfers, background.journal)
            }
        }
    }

    public func cancelTransfer(transferId: String) throws {
        try transfers.find(transferId).discard()
    }

    public func listTransfers(sessionId: UInt64) throws -> [TransferInfo] {
        _ = try lookupSession(sessionId)
        return transfers.list(sessionId: sessionId)
    }

    /// Forgets the ended transfers of the session and tells the system that the app is done with the
    /// events it was woken for.
    public func ackBackgroundSession(backgroundSessionId: String) throws {
        let session = findBackground(backgroundSessionId)
        let handlers = takeWakeHandlers(for: backgroundSessionId)
        guard session != nil || !handlers.isEmpty else { throw failure(.notFound) }
        if let session { transfers.acknowledge(sessionId: session.id) }
        guard !handlers.isEmpty else { return }
        DispatchQueue.main.async { handlers.forEach { $0() } }
    }

    // MARK: - Cache, Cookies & Auth Challenges

    public func clearCache(sessionId: UInt64) throws {
        let session = try lookupSession(sessionId)
        session.urlCache?.removeAllCachedResponses()
    }

    public func getCookies(sessionId: UInt64, url: String) throws -> [HttpCookie] {
        let session = try lookupSession(sessionId)
        let parsed = try RequestRules.url(url, policy: .httpAndHttps)
        guard let storage = session.cookieStorage else {
            return []
        }
        let cookies = storage.cookies(for: parsed) ?? []
        return cookies.map(SessionCookies.toHttpCookie)
    }

    public func setCookie(sessionId: UInt64, url: String, cookie: HttpCookie) throws {
        let session = try lookupSession(sessionId)
        let parsed = try RequestRules.url(url, policy: .httpAndHttps)
        guard let storage = session.cookieStorage else { throw failure(.unsupported) }
        let httpCookie = try SessionCookies.fromHttpCookie(cookie, url: parsed)
        storage.setCookie(httpCookie)
        SessionCookies.persistCookiesIfNeeded(storage, config: session.config.cookies)
        if session.config.cookies.mode == .sharedWithWebView {
            SessionCookies.syncSetCookieToWebView(httpCookie)
        }
    }

    public func clearCookies(sessionId: UInt64) throws {
        let session = try lookupSession(sessionId)
        guard let storage = session.cookieStorage else { return }
        if let all = storage.cookies {
            for c in all {
                storage.deleteCookie(c)
            }
        }
        SessionCookies.persistCookiesIfNeeded(storage, config: session.config.cookies)
        if session.config.cookies.mode == .sharedWithWebView {
            SessionCookies.syncClearCookiesInWebView()
        }
    }

    public func respondAuthChallenge(challengeId: UInt64, decision: AuthChallengeDecision) throws {
        try authCoordinator.respond(challengeId: challengeId, decision: decision)
    }
}
