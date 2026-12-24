import Foundation
import NativeViewHost

/// Zero-RAM-buffering request body streaming for `File` slices, lazy disk-backed `Multipart`
/// bodies, and caller-pushed `Stream` uploads (`writeStreamChunk`).
internal enum BodyStreamFactory {
    static let ioChunkSize = 32 * 1024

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
                throw failure(.invalidArg)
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
            let channel = PushUploadChannel()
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

    /// Writes a prepared body to `file` in 32 KiB chunks, for uploads that have to come from a file.
    static func stage(_ body: PreparedBody, to file: URL) throws {
        do {
            try (body.inlineData ?? Data()).write(to: file)
            guard let input = try body.makeInputStream?() else { return }
            let handle = try FileHandle(forWritingTo: file)
            defer { try? handle.close() }
            input.open()
            defer { input.close() }
            var written: UInt64 = 0
            var chunk = [UInt8](repeating: 0, count: ioChunkSize)
            while true {
                let count = chunk.withUnsafeMutableBufferPointer { input.read($0.baseAddress!, maxLength: $0.count) }
                if count == 0, written == body.contentLength ?? written { return }
                guard count > 0 else { throw failure(.ioError) }
                try handle.write(contentsOf: chunk[..<count])
                written += UInt64(count)
            }
        } catch {
            try? FileManager.default.removeItem(at: file)
            throw failure(.ioError)
        }
    }

    // MARK: - Private Helpers

    /// Also refuses what `URLSession` would raise an exception for.
    private static func fileSize(atPath path: String) throws -> UInt64 {
        guard !path.isEmpty else { throw failure(.invalidArg) }
        var info = stat()
        guard stat(path, &info) == 0, info.st_mode & S_IFMT == S_IFREG, access(path, R_OK) == 0 else {
            throw failure(.ioError)
        }
        return UInt64(info.st_size)
    }

    private static func validatedFileSliceLength(
        path: String,
        offset: UInt64,
        length: UInt64?
    ) throws -> UInt64 {
        let total = try fileSize(atPath: path)
        guard offset <= total, length ?? 0 <= total - offset else {
            throw failure(.invalidArg)
        }
        return length ?? (total - offset)
    }

    private static func resolveBoundary(_ raw: String?) throws -> String {
        if let raw {
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty, trimmed.count <= 70,
                  !trimmed.contains("\r"), !trimmed.contains("\n")
            else {
                throw failure(.invalidArg)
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
                throw failure(.invalidArg)
            }
            var headerStr = "--\(boundary)\r\n"
            headerStr += "Content-Disposition: form-data; name=\"\(escapeQuotedParam(part.name))\""
            if let filename = part.filename {
                headerStr += "; filename=\"\(escapeQuotedParam(filename))\""
            }
            headerStr += "\r\n"
            if let ct = part.contentType {
                guard !ct.contains("\r"), !ct.contains("\n") else {
                    throw failure(.invalidArg)
                }
                headerStr += "Content-Type: \(ct)\r\n"
            }
            for h in part.headers {
                guard !h.name.isEmpty, !h.name.contains("\r"), !h.name.contains("\n"),
                      !h.value.contains("\r"), !h.value.contains("\n")
                else {
                    throw failure(.invalidArg)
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
            throw failure(.ioError)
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

    static func writeAll(_ bytes: [UInt8], to output: OutputStream) -> Bool {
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
