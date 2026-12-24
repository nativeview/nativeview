import Foundation
import NativeViewHost

/// Body pushed by the caller (`HttpBodySource.stream`). Chunks go out in order; once
/// `maxQueuedBytes` are waiting, `write` completes only when there is room again.
internal final class PushUploadChannel: @unchecked Sendable {
    typealias Completion = @Sendable (Result<Void, DirectError>) -> Void

    private struct Chunk {
        let data: [UInt8]
        let eof: Bool
        let done: Completion
    }

    static let maxQueuedBytes = 256 * 1024
    private static let maxWaitingWrites = 1024
    private static let pipeBytes = 64 * 1024

    let inputStream: InputStream
    private let outputStream: OutputStream
    private let condition = NSCondition()
    private var queue = Fifo<[UInt8]>()
    private var queuedBytes = 0
    private var waiting = Fifo<Chunk>()
    private var eofAccepted = false
    private var eofQueued = false
    private var closed = false

    init() {
        var input: InputStream?
        var output: OutputStream?
        Stream.getBoundStreams(withBufferSize: Self.pipeBytes, inputStream: &input, outputStream: &output)
        inputStream = input!
        outputStream = output!
        let writer = DispatchQueue(label: "com.nativeview.http.push-upload", qos: .utility)
        writer.async { [self] in drain() }
    }

    func write(_ data: [UInt8], eof: Bool, completion: @escaping Completion) {
        let result: Result<Void, DirectError>? = locked {
            if closed { return .failure(failure(.cancelled)) }
            if eofAccepted { return .failure(failure(.invalidArg)) }
            let chunk = Chunk(data: data, eof: eof, done: completion)
            guard waiting.isEmpty, hasRoom(for: chunk) else {
                if waiting.count >= Self.maxWaitingWrites { return .failure(failure(.ioError)) }
                eofAccepted = eof
                waiting.append(chunk)
                return nil
            }
            eofAccepted = eof
            enqueue(chunk)
            return .success(())
        }
        if let result { completion(result) }
    }

    /// Ends the body early; whoever still waits for room is told.
    func cancel() {
        let abandoned: [Chunk] = locked {
            closed = true
            queue = Fifo()
            return waiting.removeAll()
        }
        abandoned.forEach { $0.done(.failure(failure(.cancelled))) }
    }

    private func locked<Value>(_ body: () -> Value) -> Value {
        condition.lock()
        defer {
            condition.broadcast()
            condition.unlock()
        }
        return body()
    }

    private func hasRoom(for chunk: Chunk) -> Bool {
        chunk.data.isEmpty || queuedBytes < Self.maxQueuedBytes
    }

    private func enqueue(_ chunk: Chunk) {
        if !chunk.data.isEmpty {
            queuedBytes += chunk.data.count
            queue.append(chunk.data)
        }
        eofQueued = chunk.eof
    }

    private func next() -> (data: [UInt8]?, admitted: [Chunk]) {
        condition.lock()
        defer { condition.unlock() }
        while queue.isEmpty, !eofQueued, !closed { condition.wait() }
        guard !closed, let data = queue.popFirst() else { return (nil, []) }
        queuedBytes -= data.count
        var admitted: [Chunk] = []
        while let chunk = waiting.first, hasRoom(for: chunk) {
            _ = waiting.popFirst()
            enqueue(chunk)
            admitted.append(chunk)
        }
        return (data, admitted)
    }

    private func drain() {
        outputStream.open()
        while true {
            let (data, admitted) = next()
            admitted.forEach { $0.done(.success(())) }
            guard let data, BodyStreamFactory.writeAll(data, to: outputStream) else { break }
        }
        outputStream.close()
        cancel()
    }
}
