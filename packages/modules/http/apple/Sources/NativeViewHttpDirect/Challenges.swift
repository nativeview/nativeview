import Foundation
import NativeViewHost

/// Answers the TLS and authentication challenges of one session, asking the app where the session's
/// settings have no answer.
internal final class ChallengeResponder: Sendable {
    typealias Completion = (URLSession.AuthChallengeDisposition, URLCredential?) -> Void

    private struct Unchecked<Value>: @unchecked Sendable { let value: Value }

    private let tls: HttpTlsConfig
    private let identity: Unchecked<URLCredential?>
    private let proxy: ManualProxy?
    private let sessionId: UInt64
    private let coordinator: AuthChallengeCoordinator?
    private let ask: @Sendable (AuthChallenge) -> Void

    /// Fails when the session names a proxy or a client certificate that cannot be used.
    init(
        config: HttpSessionConfig,
        sessionId: UInt64,
        coordinator: AuthChallengeCoordinator,
        ask: @escaping @Sendable (AuthChallenge) -> Void
    ) throws {
        tls = config.tls
        let credential = config.tls.clientIdentity.map(AppleTlsTrust.loadClientCredential)
        if case .some(.none) = credential { throw failure(.invalidArg) }
        identity = Unchecked(value: credential.flatMap { $0 })
        proxy = try ManualProxy(config.proxy)
        self.sessionId = sessionId
        self.coordinator = coordinator
        self.ask = ask
    }

    private init(unattended other: ChallengeResponder) {
        (tls, identity, proxy, sessionId) = (other.tls, other.identity, other.proxy, other.sessionId)
        (coordinator, ask) = (nil, { _ in })
    }

    /// Answers from the settings alone, for transfers that go on without anybody to ask.
    func unattended() -> ChallengeResponder { ChallengeResponder(unattended: self) }

    /// Calls `refuse` before it ends the connection to a server it does not trust.
    func answer(_ challenge: URLAuthenticationChallenge, refuse: () -> Void, completion: @escaping Completion) {
        let space = challenge.protectionSpace
        if space.authenticationMethod == NSURLAuthenticationMethodServerTrust {
            if tls.spkiSha256Pins.isEmpty, tls.extraCaPem.isEmpty {
                completion(.performDefaultHandling, nil)
            } else if let trust = space.serverTrust,
                      AppleTlsTrust.verifyServerTrust(trust, host: space.host, tlsConfig: tls) {
                completion(.useCredential, URLCredential(trust: trust))
            } else {
                refuse()
                // Not `.rejectProtectionSpace`: the system would go on to judge the trust object itself,
                // which knows our authorities by now but not our pins.
                completion(.cancelAuthenticationChallenge, nil)
            }
            return
        }
        if space.authenticationMethod == NSURLAuthenticationMethodClientCertificate, let identity = identity.value {
            completion(.useCredential, identity)
            return
        }
        if space.isProxy(), challenge.previousFailureCount == 0, let proxy, let user = proxy.user {
            completion(.useCredential, URLCredential(user: user, password: proxy.password, persistence: .forSession))
            return
        }
        let boxed = Unchecked(value: completion)
        guard let event = coordinator?.register(
            sessionId: sessionId,
            challenge: challenge,
            completionHandler: { boxed.value($0, $1) }
        ) else {
            completion(.performDefaultHandling, nil)
            return
        }
        ask(event)
    }
}

/// Bridges `URLSession` interactive authentication challenges (`Basic`, `Digest`, `Negotiate`,
/// `NTLM`, `Proxy`, `ClientCertificate`) to async `authChallenge` events and `respondAuthChallenge`.
internal final class AuthChallengeCoordinator: Sendable {
    typealias Handler = @Sendable (URLSession.AuthChallengeDisposition, URLCredential?) -> Void

    private struct Pending {
        let sessionId: UInt64
        let handler: Handler
        let timeoutWork: DispatchWorkItem
    }

    private struct State {
        var nextId: UInt64 = 1
        var pending: [UInt64: Pending] = [:]
    }

    private let state = NvLockedState(State())
    private let timeoutQueue = DispatchQueue(label: "com.nativeview.http.auth-timeout", qos: .utility)
    private let challengeTimeoutSecs: TimeInterval

    init(challengeTimeoutSecs: TimeInterval = 30.0) {
        self.challengeTimeoutSecs = challengeTimeoutSecs
    }

    static func mapKind(for space: URLProtectionSpace) -> HttpAuthChallengeKind? {
        switch space.authenticationMethod {
        case NSURLAuthenticationMethodHTTPBasic:
            return space.isProxy() ? .proxy : .basic
        case NSURLAuthenticationMethodHTTPDigest:
            return space.isProxy() ? .proxy : .digest
        case NSURLAuthenticationMethodNegotiate:
            return .negotiate
        case NSURLAuthenticationMethodNTLM:
            return .ntlm
        case NSURLAuthenticationMethodClientCertificate:
            return .clientCert
        default:
            return nil
        }
    }

    func register(
        sessionId: UInt64,
        challenge: URLAuthenticationChallenge,
        completionHandler: @escaping Handler
    ) -> AuthChallenge? {
        let space = challenge.protectionSpace
        guard let kind = Self.mapKind(for: space) else {
            return nil
        }
        let challengeId: UInt64 = state.withLock { s in
            let id = s.nextId
            s.nextId &+= 1
            if s.nextId == 0 { s.nextId = 1 }
            let work = DispatchWorkItem { [weak self] in
                self?.expire(challengeId: id)
            }
            s.pending[id] = Pending(sessionId: sessionId, handler: completionHandler, timeoutWork: work)
            timeoutQueue.asyncAfter(deadline: .now() + challengeTimeoutSecs, execute: work)
            return id
        }
        let port = UInt16(clamping: max(0, space.port))
        return AuthChallenge(
            challengeId: challengeId,
            sessionId: sessionId,
            kind: kind,
            host: space.host,
            port: port,
            realm: space.realm,
            previousFailureCount: UInt32(clamping: max(0, challenge.previousFailureCount))
        )
    }

    func respond(challengeId: UInt64, decision: AuthChallengeDecision) throws {
        guard state.withLock({ $0.pending[challengeId] != nil }) else { throw failure(.notFound) }
        let identity = decision.clientIdentity.map(AppleTlsTrust.loadClientCredential)
        // An unusable identity leaves the challenge open for a better answer.
        if case .some(.none) = identity { throw failure(.invalidArg) }
        guard let pending = state.withLockUnchecked({ $0.pending.removeValue(forKey: challengeId) }) else {
            throw failure(.notFound)
        }
        pending.timeoutWork.cancel()

        switch decision.decision {
        case .useCredential:
            let password = URLCredential(
                user: decision.username ?? "",
                password: decision.password ?? "",
                persistence: .forSession
            )
            pending.handler(.useCredential, identity.flatMap { $0 } ?? password)
        case .performDefaultHandling:
            pending.handler(.performDefaultHandling, nil)
        case .cancelProtectionSpace:
            pending.handler(.cancelAuthenticationChallenge, nil)
        case .reject:
            pending.handler(.rejectProtectionSpace, nil)
        }
    }

    func cancelAll(forSession sessionId: UInt64) {
        let removed: [Pending] = state.withLockUnchecked { s in
            let keys = s.pending.filter { $0.value.sessionId == sessionId }.map(\.key)
            return keys.compactMap { s.pending.removeValue(forKey: $0) }
        }
        for item in removed {
            item.timeoutWork.cancel()
            item.handler(.cancelAuthenticationChallenge, nil)
        }
    }

    func cancelAll() {
        let removed: [Pending] = state.withLockUnchecked { s in
            let values = Array(s.pending.values)
            s.pending.removeAll()
            return values
        }
        for item in removed {
            item.timeoutWork.cancel()
            item.handler(.cancelAuthenticationChallenge, nil)
        }
    }

    private func expire(challengeId: UInt64) {
        guard let pending = state.withLockUnchecked({ $0.pending.removeValue(forKey: challengeId) }) else {
            return
        }
        pending.handler(.cancelAuthenticationChallenge, nil)
    }
}
