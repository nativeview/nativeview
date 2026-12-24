import Foundation
import NativeViewHost

/// Transfer, cache, cookie, and auth challenge operations for `AppleUrlSessionEngine`.
extension AppleUrlSessionEngine {
    // MARK: - Foreground & Background Transfers

    public func startDownload(sessionId: UInt64, req: DownloadRequest) throws -> String {
        let session = try lookupSession(sessionId)
        let destTrimmed = req.destPath.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !destTrimmed.isEmpty else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if let sha = req.expectedSha256, sha.count != 32 {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if req.conflictPolicy == .failIfExists && FileManager.default.fileExists(atPath: destTrimmed) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }

        let url = try SessionConfigBuilder.validateUrl(req.url, schemePolicy: session.config.schemePolicy)
        let methodStr = try SessionConfigBuilder.resolveMethod(method: req.method, customMethod: nil)
        let limits = TimeLimits(timeoutMs: req.timeoutMs, kind: .transfer)
        var urlReq = URLRequest(url: url, timeoutInterval: limits.idle)
        urlReq.httpMethod = methodStr
        if url.scheme?.lowercased() == "https" {
            urlReq.assumesHTTP3Capable = true
        }
        for h in req.headers {
            try SessionConfigBuilder.validateHeader(h)
            urlReq.addValue(h.value, forHTTPHeaderField: h.name)
        }

        let targetSession = try resolveTransferSession(
            for: session,
            mode: req.mode,
            constraints: req.constraints
        )
        let task = targetSession.downloadTask(with: urlReq)
        if case .background(let opts) = req.mode, let earliestMs = opts.earliestBeginUnixMs {
            task.earliestBeginDate = Date(timeIntervalSince1970: Double(earliestMs) / 1000.0)
        }

        let transferId = transfers.allocateTransferId(supplied: req.transferId, prefix: "dl")
        let info = TransferInfo(
            transferId: transferId,
            sessionId: sessionId,
            url: req.url,
            isUpload: false,
            state: .queued,
            bytesTransferred: 0,
            totalBytes: nil,
            destPath: destTrimmed,
            statusCode: nil,
            errorMessage: nil
        )
        transfers.registerTransfer(
            info: info,
            task: task,
            conflictPolicy: req.conflictPolicy,
            expectedSha256: req.expectedSha256
        )
        transfers.markRunning(transferId: transferId)
        session.delegate.enforce(limits, on: task)
        task.resume()
        return transferId
    }

    public func startUpload(sessionId: UInt64, req: UploadRequest) throws -> String {
        let session = try lookupSession(sessionId)
        let url = try SessionConfigBuilder.validateUrl(req.url, schemePolicy: session.config.schemePolicy)
        let methodStr = try SessionConfigBuilder.resolveMethod(method: req.method, customMethod: nil)
        let existingContentType = req.headers
            .first(where: { $0.name.lowercased() == "content-type" })?.value
        let prepared = try BodyStreamFactory.prepare(
            source: req.body,
            existingContentType: existingContentType
        )
        guard prepared.pushChannel == nil else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }

        let limits = TimeLimits(timeoutMs: req.timeoutMs, kind: .transfer)
        var urlReq = URLRequest(url: url, timeoutInterval: limits.idle)
        urlReq.httpMethod = methodStr
        if url.scheme?.lowercased() == "https" {
            urlReq.assumesHTTP3Capable = true
        }
        var seenLower: Set<String> = []
        for h in req.headers {
            try SessionConfigBuilder.validateHeader(h)
            urlReq.addValue(h.value, forHTTPHeaderField: h.name)
            seenLower.insert(h.name.lowercased())
        }
        if let ct = prepared.contentType, !seenLower.contains("content-type") {
            urlReq.addValue(ct, forHTTPHeaderField: "Content-Type")
        }
        if let cl = prepared.contentLength, !seenLower.contains("content-length") {
            urlReq.addValue(String(cl), forHTTPHeaderField: "Content-Length")
        }

        let targetSession = try resolveTransferSession(
            for: session,
            mode: req.mode,
            constraints: req.constraints
        )

        let task: URLSessionUploadTask
        var stagedTempUrl: URL? = nil
        if case .background = req.mode {
            let (fileUrl, isTemp) = try BodyStreamFactory.stageToFileIfNeeded(prepared)
            stagedTempUrl = isTemp ? fileUrl : nil
            task = targetSession.uploadTask(with: urlReq, fromFile: fileUrl)
        } else if let directFile = prepared.directFileURL {
            task = targetSession.uploadTask(with: urlReq, fromFile: directFile)
        } else if let inline = prepared.inlineData {
            task = targetSession.uploadTask(with: urlReq, from: inline)
        } else {
            let (fileUrl, isTemp) = try BodyStreamFactory.stageToFileIfNeeded(prepared)
            stagedTempUrl = isTemp ? fileUrl : nil
            task = targetSession.uploadTask(with: urlReq, fromFile: fileUrl)
        }

        if case .background(let opts) = req.mode, let earliestMs = opts.earliestBeginUnixMs {
            task.earliestBeginDate = Date(timeIntervalSince1970: Double(earliestMs) / 1000.0)
        }

        let transferId = transfers.allocateTransferId(supplied: req.transferId, prefix: "ul")
        let info = TransferInfo(
            transferId: transferId,
            sessionId: sessionId,
            url: req.url,
            isUpload: true,
            state: .queued,
            bytesTransferred: 0,
            totalBytes: prepared.contentLength,
            destPath: nil,
            statusCode: nil,
            errorMessage: nil
        )
        transfers.registerTransfer(
            info: info,
            task: task,
            conflictPolicy: .overwrite,
            expectedSha256: nil,
            stagedTempUploadURL: stagedTempUrl
        )
        transfers.markRunning(transferId: transferId)
        session.delegate.enforce(limits, on: task)
        task.resume()
        return transferId
    }

    public func pauseTransfer(
        requestId: UInt64,
        transferId: String,
        completion: @escaping @Sendable (Result<[UInt8]?, DirectError>) -> Void
    ) {
        _ = requestId
        transfers.pauseTransfer(transferId: transferId, completion: completion)
    }

    public func resumeTransfer(sessionId: UInt64, req: ResumeTransferRequest) throws -> String {
        let session = try lookupSession(sessionId)
        guard !req.resumeToken.isEmpty else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if let sha = req.expectedSha256, sha.count != 32 {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        let resolvedDest = req.destPath ?? transfers.rememberedDestPath(for: req.resumeToken)
        guard let destPath = resolvedDest?.trimmingCharacters(in: .whitespacesAndNewlines), !destPath.isEmpty else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if req.conflictPolicy == .failIfExists && FileManager.default.fileExists(atPath: destPath) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }

        let targetSession = try resolveTransferSession(
            for: session,
            mode: req.mode,
            constraints: req.constraints
        )
        let limits = TimeLimits(timeoutMs: req.timeoutMs, kind: .transfer)
        let task = targetSession.downloadTask(withResumeData: Data(req.resumeToken))
        if case .background(let opts) = req.mode, let earliestMs = opts.earliestBeginUnixMs {
            task.earliestBeginDate = Date(timeIntervalSince1970: Double(earliestMs) / 1000.0)
        }

        let transferId = transfers.allocateTransferId(supplied: req.transferId, prefix: "dl")
        let resumedUrl = task.originalRequest?.url?.absoluteString ?? ""
        let info = TransferInfo(
            transferId: transferId,
            sessionId: sessionId,
            url: resumedUrl,
            isUpload: false,
            state: .queued,
            bytesTransferred: 0,
            totalBytes: nil,
            destPath: destPath,
            statusCode: nil,
            errorMessage: nil
        )
        transfers.registerTransfer(
            info: info,
            task: task,
            conflictPolicy: req.conflictPolicy,
            expectedSha256: req.expectedSha256
        )
        transfers.markRunning(transferId: transferId)
        session.delegate.enforce(limits, on: task)
        task.resume()
        return transferId
    }

    public func cancelTransfer(transferId: String) throws {
        try transfers.cancelTransfer(transferId: transferId)
    }

    public func listTransfers(sessionId: UInt64) throws -> [TransferInfo] {
        _ = try lookupSession(sessionId)
        return transfers.listTransfers(sessionId: sessionId)
    }

    public func ackBackgroundSession(backgroundSessionId: String) throws {
        guard !backgroundSessionId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        transfers.ackBackgroundSession(identifier: backgroundSessionId)
    }

    // MARK: - Cache, Cookies & Auth Challenges

    public func clearCache(sessionId: UInt64) throws {
        let session = try lookupSession(sessionId)
        session.urlCache?.removeAllCachedResponses()
    }

    public func getCookies(sessionId: UInt64, url: String) throws -> [HttpCookie] {
        let session = try lookupSession(sessionId)
        let parsed = try SessionConfigBuilder.validateUrl(url, schemePolicy: .httpAndHttps)
        guard let storage = session.cookieStorage else {
            return []
        }
        let cookies = storage.cookies(for: parsed) ?? []
        return cookies.map(SessionConfigBuilder.toHttpCookie)
    }

    public func setCookie(sessionId: UInt64, url: String, cookie: HttpCookie) throws {
        let session = try lookupSession(sessionId)
        let parsed = try SessionConfigBuilder.validateUrl(url, schemePolicy: .httpAndHttps)
        guard let storage = session.cookieStorage else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        let httpCookie = try SessionConfigBuilder.fromHttpCookie(cookie, url: parsed)
        storage.setCookie(httpCookie)
        SessionConfigBuilder.persistCookiesIfNeeded(storage, config: session.config.cookies)
        if session.config.cookies.mode == .sharedWithWebView {
            SessionConfigBuilder.syncSetCookieToWebView(httpCookie)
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
        SessionConfigBuilder.persistCookiesIfNeeded(storage, config: session.config.cookies)
        if session.config.cookies.mode == .sharedWithWebView {
            SessionConfigBuilder.syncClearCookiesInWebView()
        }
    }

    public func respondAuthChallenge(challengeId: UInt64, decision: AuthChallengeDecision) throws {
        try authCoordinator.respond(challengeId: challengeId, decision: decision)
    }
}
