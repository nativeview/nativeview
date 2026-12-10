#if !os(tvOS)
import Foundation
import UserNotifications

/// Why a notification media download was rejected.
public enum NvMediaDownloadError: Error, Equatable, Sendable {
    /// The URL (or a redirect target) is not `https://`.
    case insecureURL
    /// The URL (or a redirect target) names a loopback, private, link-local, or local-network host.
    case blockedHost
    /// More than ``NvMediaDownloader/maxRedirects`` redirects.
    case tooManyRedirects
    /// The server answered with a non-2xx status.
    case httpStatus(Int)
    /// The `Content-Type` header is missing, not allowlisted, or does not match the file signature.
    case unsupportedType(String?)
    /// The body exceeded the configured (or Apple per-type) byte limit.
    case tooLarge
    /// The transfer failed or was cancelled.
    case transfer
}

/// Media family and file extension detected from the leading bytes of a download.
struct NvSniffedMedia: Equatable, Sendable {
    let family: String
    let fileExtension: String
    let typeHint: String

    /// Exact `Content-Type` values accepted for each detected container.
    static let allowedTypes: [String: Set<String>] = [
        "jpg": ["image/jpeg"],
        "png": ["image/png"],
        "gif": ["image/gif"],
        "mp3": ["audio/mpeg", "audio/mp3"],
        "wav": ["audio/wav", "audio/x-wav", "audio/wave", "audio/vnd.wave"],
        "aiff": ["audio/aiff", "audio/x-aiff"],
        "m4a": ["audio/mp4", "audio/x-m4a", "audio/m4a"],
        "mp4": ["video/mp4"],
        "mov": ["video/quicktime"],
        "mpg": ["video/mpeg"],
    ]
    static let allDeclaredTypes: Set<String> = allowedTypes.values.reduce(into: []) { $0.formUnion($1) }

    /// Apple's documented attachment size ceilings per media family.
    var appleLimit: Int64 {
        switch family {
        case "audio": return 5 * 1024 * 1024
        case "video": return 50 * 1024 * 1024
        default: return 10 * 1024 * 1024
        }
    }

    /// Detects a supported container from `head` (first 16 bytes) that matches the declared type.
    static func sniff(_ head: [UInt8], declared mime: String?) -> NvSniffedMedia? {
        guard let mime = mime?.lowercased(), allDeclaredTypes.contains(mime) else { return nil }
        func at(_ offset: Int, _ ascii: String) -> Bool {
            let bytes = Array(ascii.utf8)
            return head.count >= offset + bytes.count && Array(head[offset..<offset + bytes.count]) == bytes
        }
        // MPEG audio frame sync: 11 set bits, and neither the reserved version nor reserved layer.
        let mpegFrame = head.count >= 2 && head[0] == 0xFF && head[1] & 0xE0 == 0xE0 &&
            head[1] & 0x18 != 0x08 && head[1] & 0x06 != 0x00
        let detected: NvSniffedMedia?
        if head.starts(with: [0xFF, 0xD8, 0xFF]) {
            detected = NvSniffedMedia(family: "image", fileExtension: "jpg", typeHint: "public.jpeg")
        } else if head.starts(with: [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
            detected = NvSniffedMedia(family: "image", fileExtension: "png", typeHint: "public.png")
        } else if at(0, "GIF87a") || at(0, "GIF89a") {
            detected = NvSniffedMedia(family: "image", fileExtension: "gif", typeHint: "com.compuserve.gif")
        } else if at(0, "ID3") || mpegFrame {
            detected = NvSniffedMedia(family: "audio", fileExtension: "mp3", typeHint: "public.mp3")
        } else if at(0, "RIFF") && at(8, "WAVE") {
            detected = NvSniffedMedia(family: "audio", fileExtension: "wav", typeHint: "com.microsoft.waveform-audio")
        } else if at(0, "FORM") && (at(8, "AIFF") || at(8, "AIFC")) {
            detected = NvSniffedMedia(family: "audio", fileExtension: "aiff", typeHint: "public.aiff-audio")
        } else if at(4, "ftyp") {
            // ISO-BMFF carries audio or video; the declared type decides.
            if allowedTypes["m4a"]!.contains(mime) {
                detected = NvSniffedMedia(family: "audio", fileExtension: "m4a", typeHint: "public.mpeg-4-audio")
            } else if mime == "video/quicktime" {
                detected = NvSniffedMedia(family: "video", fileExtension: "mov", typeHint: "com.apple.quicktime-movie")
            } else {
                detected = NvSniffedMedia(family: "video", fileExtension: "mp4", typeHint: "public.mpeg-4")
            }
        } else if head.starts(with: [0x00, 0x00, 0x01, 0xBA]) {
            detected = NvSniffedMedia(family: "video", fileExtension: "mpg", typeHint: "public.mpeg")
        } else {
            detected = nil
        }
        guard let detected, allowedTypes[detected.fileExtension]?.contains(mime) == true else { return nil }
        return detected
    }

    /// The `Content-Type` header without parameters, lowercased (`nil` when missing).
    static func declaredType(_ response: URLResponse?) -> String? {
        (response as? HTTPURLResponse)?.value(forHTTPHeaderField: "Content-Type")
            .flatMap { $0.split(separator: ";", maxSplits: 1).first?.trimmingCharacters(in: .whitespaces).lowercased() }
    }
}

/// Streams one HTTPS media file to a temporary file (never into memory), enforcing the host policy,
/// redirect limit, status, declared type, and byte limit while the body arrives, then validates the
/// file signature and wraps it in a `UNNotificationAttachment`.
final class NvMediaDownloader: NSObject, URLSessionDownloadDelegate, @unchecked Sendable {
    static let maxRedirects = 5

    private let configuration: URLSessionConfiguration
    private let maxBytes: Int64
    private let allowPrivateHosts: Bool
    private let lock = NSLock()
    private var continuation: CheckedContinuation<(URL, NvSniffedMedia), Error>?
    private var session: URLSession?
    private var failure: NvMediaDownloadError?
    private var redirects = 0
    private var responseChecked = false

    /// `allowLoopbackForTesting` lifts the host policy (local mock servers only).
    init(configuration: URLSessionConfiguration, maxBytes: Int64, allowLoopbackForTesting: Bool = false) {
        self.configuration = configuration
        self.maxBytes = max(1, maxBytes)
        self.allowPrivateHosts = allowLoopbackForTesting
    }

    func attachment(from url: URL) async throws -> UNNotificationAttachment {
        let (file, media) = try await download(url)
        do {
            return try UNNotificationAttachment(
                identifier: "nv.media",
                url: file,
                options: [UNNotificationAttachmentOptionsTypeHintKey: media.typeHint]
            )
        } catch {
            try? FileManager.default.removeItem(at: file)
            throw NvMediaDownloadError.unsupportedType(media.typeHint)
        }
    }

    private func check(_ url: URL?) -> NvMediaDownloadError? {
        guard let url, url.scheme?.lowercased() == "https" else { return .insecureURL }
        return NvMediaHostPolicy.isAllowed(url, allowPrivateHosts: allowPrivateHosts) ? nil : .blockedHost
    }

    func download(_ url: URL) async throws -> (URL, NvSniffedMedia) {
        if let error = check(url) { throw error }
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { cont in
                let session = URLSession(configuration: configuration, delegate: self, delegateQueue: nil)
                let started: Bool = lock.withLock {
                    if Task.isCancelled { return false }
                    continuation = cont
                    self.session = session
                    return true
                }
                guard started else {
                    session.invalidateAndCancel()
                    cont.resume(throwing: NvMediaDownloadError.transfer)
                    return
                }
                session.downloadTask(with: url).resume()
            }
        } onCancel: {
            complete(.failure(.transfer))
        }
    }

    private func complete(_ result: Result<(URL, NvSniffedMedia), NvMediaDownloadError>) {
        let (cont, session): (CheckedContinuation<(URL, NvSniffedMedia), Error>?, URLSession?) = lock.withLock {
            defer {
                continuation = nil
                self.session = nil
            }
            return (continuation, self.session)
        }
        session?.invalidateAndCancel()
        guard let cont else {
            // Lost the race against cancellation: nobody will take the staged file.
            if case .success(let (file, _)) = result { try? FileManager.default.removeItem(at: file) }
            return
        }
        cont.resume(with: result.mapError { $0 as Error })
    }

    private func fail(_ error: NvMediaDownloadError, cancelling task: URLSessionTask) {
        lock.withLock { failure = failure ?? error }
        task.cancel()
        complete(.failure(error))
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping @Sendable (URLRequest?) -> Void
    ) {
        let hops: Int = lock.withLock {
            redirects += 1
            return redirects
        }
        let error = hops > Self.maxRedirects ? .tooManyRedirects : check(request.url)
        if let error {
            completionHandler(nil)
            fail(error, cancelling: task)
        } else {
            completionHandler(request)
        }
    }

    /// Status and declared type are known once the first body bytes arrive: reject early so a bad
    /// response does not consume the extension's time budget.
    private func responseError(_ response: URLResponse?) -> NvMediaDownloadError? {
        if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
            return .httpStatus(http.statusCode)
        }
        let declared = NvSniffedMedia.declaredType(response)
        guard let declared, NvSniffedMedia.allDeclaredTypes.contains(declared) else {
            return .unsupportedType(declared)
        }
        return nil
    }

    func urlSession(
        _ session: URLSession,
        downloadTask: URLSessionDownloadTask,
        didWriteData bytesWritten: Int64,
        totalBytesWritten: Int64,
        totalBytesExpectedToWrite: Int64
    ) {
        let first: Bool = lock.withLock {
            defer { responseChecked = true }
            return !responseChecked
        }
        if first, let error = responseError(downloadTask.response) {
            fail(error, cancelling: downloadTask)
        } else if totalBytesWritten > maxBytes || totalBytesExpectedToWrite > maxBytes {
            fail(.tooLarge, cancelling: downloadTask)
        }
    }

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo location: URL) {
        // `location` is deleted when this returns: validate and move synchronously.
        complete(Result { try stage(location, response: downloadTask.response) }.mapError {
            $0 as? NvMediaDownloadError ?? .transfer
        })
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        let earlier: NvMediaDownloadError? = lock.withLock { failure }
        complete(.failure(earlier ?? .transfer))
    }

    private func stage(_ location: URL, response: URLResponse?) throws -> (URL, NvSniffedMedia) {
        if let error = responseError(response) { throw error }
        let fm = FileManager.default
        let size = (try? fm.attributesOfItem(atPath: location.path)[.size] as? NSNumber)?.int64Value ?? 0
        guard size <= maxBytes else { throw NvMediaDownloadError.tooLarge }
        let handle = try FileHandle(forReadingFrom: location)
        let head = [UInt8](try handle.read(upToCount: 16) ?? Data())
        try? handle.close()
        // The declared header, never `URLResponse.mimeType`: CFNetwork rewrites the latter after
        // sniffing the body, which would hide a mismatch between declared and actual type.
        let declared = NvSniffedMedia.declaredType(response)
        guard let media = NvSniffedMedia.sniff(head, declared: declared) else {
            throw NvMediaDownloadError.unsupportedType(declared)
        }
        guard size <= media.appleLimit else { throw NvMediaDownloadError.tooLarge }
        let dir = fm.temporaryDirectory.appendingPathComponent("nv-notification-media", isDirectory: true)
        try fm.createDirectory(at: dir, withIntermediateDirectories: true)
        let dest = dir.appendingPathComponent(UUID().uuidString).appendingPathExtension(media.fileExtension)
        try fm.moveItem(at: location, to: dest)
        return (dest, media)
    }
}
#endif
