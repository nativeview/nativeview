import Foundation
import NativeViewHost

/// Zero-RAM-buffering request body streaming for `File` slices, lazy disk-backed `Multipart`
/// bodies, and caller-pushed `Stream` uploads (`writeStreamChunk`).
internal enum BodyStreamFactory {
    static let ioChunkSize = 32 * 1024
    static let pushBufferSize = 64 * 1024

    struct PreparedBody: @unchecked Sendable {
        let contentLength: UInt64?
        let contentType: String?
        let inlineData: Data?
        let directFileURL: URL?
        let makeInputStream: (@Sendable () throws -> InputStream)?
        let pushChannel: PushUploadChannel?

        var hasBody: Bool {
            inlineData != nil || directFileURL != nil || makeInputStream != nil || pushChannel != nil
        }
    }

    private enum MultipartSegment: Sendable {
        case bytes([UInt8])
        case fileSlice(path: String, offset: UInt64, length: UInt64)
    }

    static func validateAndPrepare(
        inlineBody: [UInt8],
        bodySource: HttpBodySource?,
        existingContentType: String?
    ) throws -> PreparedBody {
        if let source = bodySource {
            if !inlineBody.isEmpty {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            return try prepare(source: source, existingContentType: existingContentType)
        }
        if inlineBody.isEmpty {
            return PreparedBody(
                contentLength: nil,
                contentType: nil,
                inlineData: nil,
                directFileURL: nil,
                makeInputStream: nil,
                pushChannel: nil
            )
        }
        return PreparedBody(
            contentLength: UInt64(inlineBody.count),
            contentType: nil,
            inlineData: Data(inlineBody),
            directFileURL: nil,
            makeInputStream: nil,
            pushChannel: nil
        )
    }

    static func prepare(
        source: HttpBodySource,
        existingContentType: String?
    ) throws -> PreparedBody {
        switch source {
        case .empty:
            return PreparedBody(
                contentLength: nil,
                contentType: nil,
                inlineData: nil,
                directFileURL: nil,
                makeInputStream: nil,
                pushChannel: nil
            )

        case .bytes(let bytes):
            return PreparedBody(
                contentLength: UInt64(bytes.count),
                contentType: nil,
                inlineData: Data(bytes),
                directFileURL: nil,
                makeInputStream: nil,
                pushChannel: nil
            )

        case .file(let path, let offset, let length):
            let totalSize = try fileSize(atPath: path)
            let sliceLen = try validatedFileSliceLength(path: path, offset: offset, length: length)
            let isWholeFile = offset == 0 && (length == nil || sliceLen == totalSize)
            let segments: [MultipartSegment] = [.fileSlice(path: path, offset: offset, length: sliceLen)]
            return PreparedBody(
                contentLength: sliceLen,
                contentType: nil,
                inlineData: nil,
                directFileURL: isWholeFile ? URL(fileURLWithPath: path) : nil,
                makeInputStream: { try makeBoundSegmentStream(segments: segments) },
                pushChannel: nil
            )

        case .multipart(let rawBoundary, let parts):
            let boundary = try resolveBoundary(rawBoundary)
            let (segments, totalLen) = try buildMultipartPlan(boundary: boundary, parts: parts)
            let contentType = existingContentType == nil
                ? "multipart/form-data; boundary=\(boundary)"
                : nil
            return PreparedBody(
                contentLength: totalLen,
                contentType: contentType,
                inlineData: nil,
                directFileURL: nil,
                makeInputStream: { try makeBoundSegmentStream(segments: segments) },
                pushChannel: nil
            )

        case .stream:
            let channel = PushUploadChannel(bufferSize: pushBufferSize)
            return PreparedBody(
                contentLength: nil,
                contentType: nil,
                inlineData: nil,
                directFileURL: nil,
                makeInputStream: { channel.inputStream },
                pushChannel: channel
            )
        }
    }

    /// Stages a prepared body to a disk file URL suitable for `URLSessionUploadTask(with:fromFile:)`
    /// (required for `URLSessionConfiguration.background`). Streams in 32 KiB chunks without
    /// buffering full files in RAM.
    static func stageToFileIfNeeded(_ body: PreparedBody) throws -> (url: URL, isTemporary: Bool) {
        if let direct = body.directFileURL {
            return (direct, false)
        }
        let tempDir = FileManager.default.temporaryDirectory
        let tempUrl = tempDir.appendingPathComponent("nv-http-upload-\(UUID().uuidString).tmp")
        if let inline = body.inlineData {
            do {
                try inline.write(to: tempUrl, options: .atomic)
                return (tempUrl, true)
            } catch {
                throw DirectError.status(ModStatus.ioError.rawValue)
            }
        }
        if let makeStream = body.makeInputStream {
            let input = try makeStream()
            FileManager.default.createFile(atPath: tempUrl.path, contents: nil)
            let handle: FileHandle
            do {
                handle = try FileHandle(forWritingTo: tempUrl)
            } catch {
                try? FileManager.default.removeItem(at: tempUrl)
                throw DirectError.status(ModStatus.ioError.rawValue)
            }
            defer { try? handle.close() }
            input.open()
            defer { input.close() }

            var buf = [UInt8](repeating: 0, count: ioChunkSize)
            while true {
                let n = buf.withUnsafeMutableBufferPointer { ptr -> Int in
                    guard let base = ptr.baseAddress else { return -1 }
                    return input.read(base, maxLength: ptr.count)
                }
                if n < 0 {
                    try? FileManager.default.removeItem(at: tempUrl)
                    throw DirectError.status(ModStatus.ioError.rawValue)
                }
                if n == 0 {
                    break
                }
                do {
                    try handle.write(contentsOf: buf[0..<n])
                } catch {
                    try? FileManager.default.removeItem(at: tempUrl)
                    throw DirectError.status(ModStatus.ioError.rawValue)
                }
            }
            return (tempUrl, true)
        }
        // Empty body -> zero-byte staged file
        FileManager.default.createFile(atPath: tempUrl.path, contents: Data())
        return (tempUrl, true)
    }

    // MARK: - Private Helpers

    private static func fileSize(atPath path: String) throws -> UInt64 {
        guard !path.isEmpty else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        guard FileManager.default.fileExists(atPath: path) else {
            throw DirectError.status(ModStatus.notFound.rawValue)
        }
        do {
            let attrs = try FileManager.default.attributesOfItem(atPath: path)
            guard let sizeNum = attrs[.size] as? NSNumber else {
                throw DirectError.status(ModStatus.ioError.rawValue)
            }
            return sizeNum.uint64Value
        } catch let err as DirectError {
            throw err
        } catch {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
    }

    private static func validatedFileSliceLength(
        path: String,
        offset: UInt64,
        length: UInt64?
    ) throws -> UInt64 {
        let total = try fileSize(atPath: path)
        guard offset <= total else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        let available = total - offset
        if let length {
            return min(length, available)
        }
        return available
    }

    private static func resolveBoundary(_ raw: String?) throws -> String {
        if let raw {
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty, trimmed.count <= 70,
                  !trimmed.contains("\r"), !trimmed.contains("\n")
            else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            return trimmed
        }
        return "----NativeViewFormBoundary\(UUID().uuidString.replacingOccurrences(of: "-", with: ""))"
    }

    private static func escapeQuotedParam(_ value: String) -> String {
        value
            .replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: "\"", with: "\\\"")
            .replacingOccurrences(of: "\r", with: "")
            .replacingOccurrences(of: "\n", with: "")
    }

    private static func buildMultipartPlan(
        boundary: String,
        parts: [HttpMultipartPart]
    ) throws -> (segments: [MultipartSegment], totalLength: UInt64) {
        var segments: [MultipartSegment] = []
        var totalLength: UInt64 = 0

        for part in parts {
            guard !part.name.isEmpty, !part.name.contains("\r"), !part.name.contains("\n") else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            var headerStr = "--\(boundary)\r\n"
            headerStr += "Content-Disposition: form-data; name=\"\(escapeQuotedParam(part.name))\""
            if let filename = part.filename {
                headerStr += "; filename=\"\(escapeQuotedParam(filename))\""
            }
            headerStr += "\r\n"
            if let ct = part.contentType {
                guard !ct.contains("\r"), !ct.contains("\n") else {
                    throw DirectError.status(ModStatus.invalidArg.rawValue)
                }
                headerStr += "Content-Type: \(ct)\r\n"
            }
            for h in part.headers {
                guard !h.name.isEmpty, !h.name.contains("\r"), !h.name.contains("\n"),
                      !h.value.contains("\r"), !h.value.contains("\n")
                else {
                    throw DirectError.status(ModStatus.invalidArg.rawValue)
                }
                headerStr += "\(h.name): \(h.value)\r\n"
            }
            headerStr += "\r\n"
            let headerBytes = Array(headerStr.utf8)
            segments.append(.bytes(headerBytes))
            totalLength &+= UInt64(headerBytes.count)

            switch part.source {
            case .bytes(let data):
                if !data.isEmpty {
                    segments.append(.bytes(data))
                    totalLength &+= UInt64(data.count)
                }
            case .file(let path, let offset, let length):
                let sliceLen = try validatedFileSliceLength(path: path, offset: offset, length: length)
                if sliceLen > 0 {
                    segments.append(.fileSlice(path: path, offset: offset, length: sliceLen))
                    totalLength &+= sliceLen
                }
            }

            let crlf: [UInt8] = [0x0D, 0x0A]
            segments.append(.bytes(crlf))
            totalLength &+= 2
        }

        let closing = Array("--\(boundary)--\r\n".utf8)
        segments.append(.bytes(closing))
        totalLength &+= UInt64(closing.count)
        return (segments, totalLength)
    }

    private static let streamProducerQueue = DispatchQueue(
        label: "com.nativeview.http.body-stream-producer",
        qos: .utility,
        attributes: .concurrent
    )

    private static func makeBoundSegmentStream(segments: [MultipartSegment]) throws -> InputStream {
        var inStream: InputStream?
        var outStream: OutputStream?
        Stream.getBoundStreams(
            withBufferSize: ioChunkSize,
            inputStream: &inStream,
            outputStream: &outStream
        )
        guard let input = inStream, let output = outStream else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        let boxedOutput = UncheckedStreamBox(output)
        streamProducerQueue.async {
            pumpSegments(segments, into: boxedOutput.stream)
        }
        return input
    }

    private static func pumpSegments(_ segments: [MultipartSegment], into output: OutputStream) {
        output.open()
        defer { output.close() }

        for segment in segments {
            switch segment {
            case .bytes(let bytes):
                if !writeAll(bytes, to: output) { return }

            case .fileSlice(let path, let offset, let length):
                guard let fh = try? FileHandle(forReadingFrom: URL(fileURLWithPath: path)) else {
                    return
                }
                defer { try? fh.close() }
                if offset > 0 {
                    do {
                        try fh.seek(toOffset: offset)
                    } catch {
                        return
                    }
                }
                var remaining = length
                while remaining > 0 {
                    let toRead = Int(min(remaining, UInt64(ioChunkSize)))
                    guard let chunk = try? fh.read(upToCount: toRead), !chunk.isEmpty else {
                        return
                    }
                    let arr = Array(chunk)
                    if !writeAll(arr, to: output) { return }
                    remaining &-= UInt64(arr.count)
                }
            }
        }
    }

    fileprivate static func writeAll(_ bytes: [UInt8], to output: OutputStream) -> Bool {
        guard !bytes.isEmpty else { return true }
        var sent = 0
        return bytes.withUnsafeBufferPointer { ptr in
            guard let base = ptr.baseAddress else { return false }
            while sent < ptr.count {
                let status = output.streamStatus
                if status == .closed || status == .error || status == .atEnd {
                    return false
                }
                let written = output.write(base.advanced(by: sent), maxLength: ptr.count - sent)
                if written > 0 {
                    sent += written
                } else if written == 0 {
                    return false
                } else {
                    if output.streamStatus == .error || output.streamStatus == .closed {
                        return false
                    }
                    Thread.sleep(forTimeInterval: 0.001)
                }
            }
            return true
        }
    }
}

private struct UncheckedStreamBox<S>: @unchecked Sendable {
    let stream: S
    init(_ stream: S) { self.stream = stream }
}

/// Thread-safe caller-push upload channel backed by `Stream.getBoundStreams` for `HttpBodySource.stream`.
internal final class PushUploadChannel: @unchecked Sendable {
    private struct Chunk {
        let data: [UInt8]
        let eof: Bool
    }

    let inputStream: InputStream
    private let outputStream: OutputStream
    private let cond = NSCondition()
    private var queue: [Chunk] = []
    private var eofQueued = false
    private var closed = false
    private let writerQueue = DispatchQueue(label: "com.nativeview.http.push-upload", qos: .utility)

    init(bufferSize: Int) {
        var inStream: InputStream?
        var outStream: OutputStream?
        Stream.getBoundStreams(
            withBufferSize: bufferSize,
            inputStream: &inStream,
            outputStream: &outStream
        )
        self.inputStream = inStream!
        self.outputStream = outStream!
        writerQueue.async { [weak self] in
            self?.drainLoop()
        }
    }

    func push(data: [UInt8], eof: Bool) throws {
        cond.lock()
        defer { cond.unlock() }
        if closed {
            throw DirectError.status(ModStatus.cancelled.rawValue)
        }
        if eofQueued {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        queue.append(Chunk(data: data, eof: eof))
        if eof {
            eofQueued = true
        }
        cond.broadcast()
    }

    func cancel() {
        cond.lock()
        closed = true
        queue.removeAll()
        cond.broadcast()
        cond.unlock()
    }

    private func drainLoop() {
        outputStream.open()
        defer { outputStream.close() }

        while true {
            cond.lock()
            while queue.isEmpty && !closed {
                cond.wait()
            }
            if closed {
                cond.unlock()
                return
            }
            let item = queue.removeFirst()
            cond.unlock()

            if !item.data.isEmpty {
                if !BodyStreamFactory.writeAll(item.data, to: outputStream) {
                    cond.lock()
                    closed = true
                    cond.broadcast()
                    cond.unlock()
                    return
                }
            }
            if item.eof {
                cond.lock()
                closed = true
                cond.broadcast()
                cond.unlock()
                return
            }
        }
    }
}
