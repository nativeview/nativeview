import Foundation
import NativeViewHost

/// A path that survives the app's data container moving, which happens when the app is updated.
internal struct StoredPath: Codable, Equatable, Sendable {
    let path: String

    private static let home = NSHomeDirectory() + "/"
    private static let marker = "~/"

    init(_ path: String) { self.path = path }

    init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        path = text.hasPrefix(Self.marker) ? Self.home + text.dropFirst(Self.marker.count) : text
    }

    func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(path.hasPrefix(Self.home) ? Self.marker + path.dropFirst(Self.home.count) : path)
    }
}

/// What is known about a transfer. For a background transfer this is what the next run of the app
/// finds: the system keeps the request itself, so its headers and body are not repeated here.
internal struct TransferRecord: Codable, Sendable {
    /// Names the record and, as `taskDescription`, the system's task. Never reused, unlike the id.
    let key: String
    /// Shared by a download and those that continue it.
    let partial: String
    let transferId: String
    let url: String
    /// File an upload sends.
    var source: StoredPath?
    /// Whether the engine made that file and deletes it.
    var ownsSource = false
    let dest: StoredPath?
    /// The destination must not exist yet.
    var exclusive = false
    var expectedSha256: Data?
    /// `RequestRules.fingerprint` of the request.
    var fingerprint: Data?
    /// Whether sending the request again after an unknown outcome is safe (RFC 9110 §9.2.2).
    let isRepeatable: Bool
    var discretionary = false
    /// When the total time limit ends.
    var deadline: Date?
    var createdAt = Date()

    var rawState = HttpTransferState.queued.rawValue
    var bytes: UInt64 = 0
    var total: UInt64?
    var status: UInt16?
    var message: String?
    /// The system's data for continuing a paused download.
    var resumeData: Data?
    /// Whether the current task continues a partial file.
    var continues = false
    /// The whole file arrived and was verified; only moving it to its destination may be missing.
    var received = false
    /// How often the transfer was started again without having moved a byte since.
    var restarts = 0

    var isUpload: Bool { dest == nil }

    var state: HttpTransferState {
        get { HttpTransferState(rawValue: rawState) ?? .queued }
        set { rawState = newValue.rawValue }
    }

    func info(sessionId: UInt64) -> TransferInfo {
        TransferInfo(
            transferId: transferId, sessionId: sessionId, url: url, isUpload: isUpload, state: state,
            bytesTransferred: bytes, totalBytes: total, destPath: dest?.path, statusCode: status, errorMessage: message
        )
    }
}

extension HttpTransferState {
    var isFinished: Bool { self == .completed || self == .failed || self == .cancelled }
}

/// What `pauseTransfer` hands out. Opaque to the app, which may keep it across runs.
internal struct ResumeToken: Codable, Sendable {
    let partial: String
    let url: String
    let dest: StoredPath
    let bytes: UInt64
    let total: UInt64?
    let fingerprint: Data?
    let resumeData: Data?

    func encoded() -> [UInt8] {
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        return (try? encoder.encode(self)).map(Array.init) ?? []
    }

    static func decode(_ bytes: [UInt8]) throws -> ResumeToken {
        do {
            return try PropertyListDecoder().decode(ResumeToken.self, from: Data(bytes))
        } catch {
            throw failure(.codec)
        }
    }
}
