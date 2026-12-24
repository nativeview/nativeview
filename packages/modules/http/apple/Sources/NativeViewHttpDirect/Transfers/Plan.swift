import Foundation
import NativeViewHost

/// The options every kind of transfer has, checked against what the session and the system can do.
internal struct TransferPlan {
    let id: String
    let background: BackgroundTransferOptions?
    let constraints: HttpNetworkConstraints
    /// When the system may begin; only a background transfer waits.
    let begin: Date?
    let deadline: Date?
    private let headers: [HttpHeader]

    init(
        id: String?,
        mode: HttpTransferMode,
        constraints: HttpNetworkConstraints?,
        timeoutMs: UInt32,
        headers: [HttpHeader],
        isUpload: Bool,
        config: HttpSessionConfig
    ) throws {
        if let id, !id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            self.id = id
        } else {
            self.id = "\(isUpload ? "ul" : "dl")-\(UUID().uuidString)"
        }
        self.headers = headers
        var constraints = constraints ?? config.constraints
        if case .background(let options) = mode {
            guard config.backgroundSessionId != nil else { throw failure(.unsupported) }
            try BackgroundTransfers.admit(options, headers: headers, isUpload: isUpload, config: config)
            if options.requiresUnmetered {
                constraints.allowsCellular = false
                constraints.allowsExpensive = false
            }
            background = options
            begin = options.earliestBeginUnixMs.map { Date(timeIntervalSince1970: Double($0) / 1000) }
        } else {
            (background, begin) = (nil, nil)
        }
        self.constraints = constraints
        let start = max(begin ?? .distantPast, Date())
        deadline = TimeLimits(timeoutMs: timeoutMs, kind: .transfer).total.map(start.addingTimeInterval)
    }

    func request(
        url: String,
        method: HttpMethod,
        body: BodyStreamFactory.PreparedBody? = nil,
        config: HttpSessionConfig
    ) throws -> URLRequest {
        try RequestRules.request(
            url: url, method: RequestRules.method(method), headers: headers, body: body, constraints: constraints,
            // A transfer is about the server's current file.
            cachePolicy: .reloadIgnoringLocalCacheData, idle: TimeLimits.transferIdle, config: config
        )
    }

    func record(key: String, partial: String, request: URLRequest, dest: String?, method: HttpMethod) -> TransferRecord {
        var record = TransferRecord(
            key: key, partial: partial, transferId: id, url: request.url?.absoluteString ?? "",
            dest: dest.map(StoredPath.init), isRepeatable: method != .post && method != .patch, deadline: deadline
        )
        record.discretionary = background?.discretionary ?? false
        return record
    }

    func download(
        key: String,
        partial: String,
        request: URLRequest,
        dest: String,
        conflictPolicy: HttpConflictPolicy,
        expectedSha256: [UInt8]?
    ) throws -> TransferRecord {
        let exclusive = conflictPolicy == .failIfExists
        guard !dest.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, expectedSha256?.count ?? 32 == 32,
              !(exclusive && FileManager.default.fileExists(atPath: dest))
        else {
            throw failure(.invalidArg)
        }
        var record = record(key: key, partial: partial, request: request, dest: dest, method: .get)
        record.exclusive = exclusive
        record.expectedSha256 = expectedSha256.map { Data($0) }
        record.fingerprint = RequestRules.fingerprint(of: request, salt: partial)
        return record
    }
}
