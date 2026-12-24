import Foundation
import NativeViewHost

/// One open session: its `URLSession`s, storages, and background transfers.
internal final class ManagedSession: Sendable {
    let id: UInt64
    let config: HttpSessionConfig
    let delegate: SessionDelegateBridge
    let urlSession: URLSession
    let urlCache: URLCache?
    let cookieStorage: HTTPCookieStorage?
    let background: BackgroundTransfers?
    /// Every task is created inside.
    let gate = Gate()
    /// Differs from `urlSession` only in whether it waits for connectivity, which no request can say.
    private let sibling = NvLockedState<URLSession?>(nil)

    var delegateQueue: OperationQueue { urlSession.delegateQueue }

    init(
        id: UInt64,
        config: HttpSessionConfig,
        delegate: SessionDelegateBridge,
        urlSession: URLSession,
        urlCache: URLCache?,
        cookieStorage: HTTPCookieStorage?,
        background: BackgroundTransfers?
    ) {
        self.id = id
        self.config = config
        self.delegate = delegate
        self.urlSession = urlSession
        self.urlCache = urlCache
        self.cookieStorage = cookieStorage
        self.background = background
    }

    /// Carries foreground transfers. Only inside the gate.
    func foreground(waitsForConnectivity: Bool) -> URLSession {
        guard waitsForConnectivity != config.constraints.waitsForConnectivity else { return urlSession }
        return sibling.withLock { sibling in
            if let sibling { return sibling }
            let configuration = urlSession.configuration
            configuration.waitsForConnectivity = waitsForConnectivity
            let created = URLSession(configuration: configuration, delegate: delegate, delegateQueue: delegateQueue)
            sibling = created
            return created
        }
    }

    /// Ends all tasks but those of background transfers. Only after closing the gate.
    func invalidate() {
        urlSession.invalidateAndCancel()
        sibling.withLock { $0 }?.invalidateAndCancel()
    }
}

/// A request, checked and completed with the settings of its session.
internal struct PreparedCall {
    let request: URLRequest
    let body: BodyStreamFactory.PreparedBody
    let limits: TimeLimits
    /// Redirects to follow; `nil` hands a 3xx response to the caller.
    let redirectLimit: UInt32?
    let cachePolicy: HttpCachePolicy

    init(
        _ req: HttpRequest,
        config: HttpSessionConfig,
        kind: (BodyStreamFactory.PreparedBody) -> TimeLimitKind
    ) throws {
        body = try BodyStreamFactory.validateAndPrepare(
            inlineBody: req.body,
            bodySource: req.bodySource,
            existingContentType: req.headers.first(where: { $0.name.lowercased() == "content-type" })?.value
        )
        limits = TimeLimits(timeoutMs: req.timeoutMs, readTimeoutMs: req.readTimeoutMs, kind: kind(body))
        guard limits.cover(connectTimeoutMs: req.connectTimeoutMs) else { throw failure(.unsupported) }
        redirectLimit = RequestRules.redirectLimit(for: req, config: config)
        cachePolicy = req.cachePolicyOverride ?? config.cache.policy
        var request = try RequestRules.request(
            url: req.url,
            method: RequestRules.method(req.method, custom: req.customMethod),
            headers: req.headers,
            body: body,
            cachePolicy: SessionConfigBuilder.mapCachePolicy(cachePolicy),
            idle: limits.idle,
            config: config
        )
        if let inline = body.inlineData {
            request.httpBody = inline
        } else if let stream = body.makeInputStream {
            request.httpBodyStream = try stream()
        }
        self.request = request
    }
}
