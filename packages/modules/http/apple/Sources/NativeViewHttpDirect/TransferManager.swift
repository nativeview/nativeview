import CryptoKit
import Foundation
import NativeViewHost

/// Tracks foreground and out-of-process background file transfers, Apple `resumeData` pause/resume,
/// atomic destination finalization, streaming SHA-256 verification, and throttled progress events.
internal final class AppleTransferTracker: Sendable {
    typealias EmitProgressFn = @Sendable (TransferProgress) -> Void
    typealias EmitStateFn = @Sendable (TransferStateEvent) -> Void

    struct TransferRecord: @unchecked Sendable {
        var info: TransferInfo
        var task: URLSessionTask?
        var conflictPolicy: HttpConflictPolicy
        var expectedSha256: [UInt8]?
        var stagedTempUploadURL: URL?
        var isPausing: Bool = false
        var isCancelling: Bool = false
        var finalized: Bool = false
        var lastProgressEmitUptime: TimeInterval = 0
        var lastProgressEmitBytes: UInt64 = 0
        var lastMetrics: HttpTransactionMetrics?
    }

    private struct State {
        var nextId: UInt64 = 1
        var records: [String: TransferRecord] = [:]
        var taskToTransferId: [ObjectIdentifier: String] = [:]
        var resumeDestByHash: [[UInt8]: String] = [:]
        var bgCompletionHandlers: [String: @Sendable () -> Void] = [:]
    }

    private let state = NvLockedState(State())
    private let emitProgress: EmitProgressFn
    private let emitState: EmitStateFn

    init(
        emitProgress: @escaping EmitProgressFn,
        emitState: @escaping EmitStateFn
    ) {
        self.emitProgress = emitProgress
        self.emitState = emitState
    }

    func allocateTransferId(supplied: String?, prefix: String) -> String {
        if let supplied {
            let trimmed = supplied.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty {
                return trimmed
            }
        }
        return state.withLock { s in
            let id = s.nextId
            s.nextId &+= 1
            return "\(prefix)-\(id)"
        }
    }

    func registerTransfer(
        info: TransferInfo,
        task: URLSessionTask,
        conflictPolicy: HttpConflictPolicy,
        expectedSha256: [UInt8]?,
        stagedTempUploadURL: URL? = nil
    ) {
        let tid = info.transferId
        state.withLockUnchecked { s in
            s.records[tid] = TransferRecord(
                info: info,
                task: task,
                conflictPolicy: conflictPolicy,
                expectedSha256: expectedSha256,
                stagedTempUploadURL: stagedTempUploadURL
            )
            s.taskToTransferId[ObjectIdentifier(task)] = tid
        }
        emitState(TransferStateEvent(
            transferId: tid,
            state: info.state,
            statusCode: info.statusCode,
            errorMessage: info.errorMessage,
            metrics: nil
        ))
    }

    func markRunning(transferId: String) {
        let shouldEmit: Bool = state.withLockUnchecked { s in
            guard var rec = s.records[transferId], !rec.finalized, !rec.isPausing, !rec.isCancelling else {
                return false
            }
            if rec.info.state == .running { return false }
            rec.info.state = .running
            s.records[transferId] = rec
            return true
        }
        if shouldEmit {
            emitState(TransferStateEvent(transferId: transferId, state: .running))
        }
    }

    func transferId(for task: URLSessionTask) -> String? {
        state.withLockUnchecked { $0.taskToTransferId[ObjectIdentifier(task)] }
    }

    func handleWaitingForConnectivity(task: URLSessionTask) {
        guard let tid: String = state.withLockUnchecked({ s in
            guard let id = s.taskToTransferId[ObjectIdentifier(task)],
                  var rec = s.records[id],
                  !rec.finalized
            else { return nil }
            rec.info.state = .waitingForConnectivity
            s.records[id] = rec
            return id
        }) else { return }
        emitState(TransferStateEvent(transferId: tid, state: .waitingForConnectivity))
    }

    func recordMetrics(_ metrics: HttpTransactionMetrics, for task: URLSessionTask) {
        state.withLockUnchecked { s in
            guard let id = s.taskToTransferId[ObjectIdentifier(task)],
                  var rec = s.records[id]
            else { return }
            rec.lastMetrics = metrics
            s.records[id] = rec
        }
    }

    func handleProgress(
        task: URLSessionTask,
        bytesTransferred: Int64,
        totalBytesExpected: Int64
    ) {
        let now = ProcessInfo.processInfo.systemUptime
        let minIntervalSec = Double(NvHttpPolicy.progressMinIntervalMs) / 1000.0
        let minDelta = UInt64(NvHttpPolicy.progressMinBytesDelta)
        let bytes = UInt64(max(0, bytesTransferred))
        let total: UInt64? = totalBytesExpected >= 0 ? UInt64(totalBytesExpected) : nil

        let progressToEmit: TransferProgress? = state.withLockUnchecked { s in
            guard let tid = s.taskToTransferId[ObjectIdentifier(task)],
                  var rec = s.records[tid],
                  !rec.finalized
            else { return nil }
            rec.info.bytesTransferred = bytes
            if let total { rec.info.totalBytes = total }
            if rec.info.state == .queued || rec.info.state == .waitingForConnectivity {
                rec.info.state = .running
            }

            let elapsed = now - rec.lastProgressEmitUptime
            let delta = bytes >= rec.lastProgressEmitBytes ? (bytes - rec.lastProgressEmitBytes) : 0
            let isFirst = rec.lastProgressEmitUptime == 0
            let isComplete = (total != nil && bytes >= total!)
            if isFirst || isComplete || elapsed >= minIntervalSec || delta >= minDelta {
                rec.lastProgressEmitUptime = now
                rec.lastProgressEmitBytes = bytes
                s.records[tid] = rec
                return TransferProgress(transferId: tid, bytesTransferred: bytes, totalBytes: total)
            }
            s.records[tid] = rec
            return nil
        }

        if let progress = progressToEmit {
            emitProgress(progress)
        }
    }

    /// Synchronously verifies HTTP status + SHA-256 and atomically moves the downloaded file
    /// from `URLSession`'s ephemeral `location` to `destPath` before `didFinishDownloadingTo` returns.
    func handleDownloadFinished(task: URLSessionDownloadTask, location: URL) {
        let snapshot: (
            tid: String,
            destPath: String,
            conflictPolicy: HttpConflictPolicy,
            expectedSha256: [UInt8]?,
            statusCode: UInt16?,
            metrics: HttpTransactionMetrics?
        )? = state.withLockUnchecked { s in
            guard let tid = s.taskToTransferId[ObjectIdentifier(task)],
                  let rec = s.records[tid],
                  !rec.finalized,
                  let dest = rec.info.destPath
            else { return nil }
            let status = (task.response as? HTTPURLResponse).map { UInt16(clamping: $0.statusCode) }
            return (tid, dest, rec.conflictPolicy, rec.expectedSha256, status, rec.lastMetrics)
        }

        guard let snap = snapshot else { return }

        if let status = snap.statusCode, !(200..<300).contains(status) {
            finalizeTransfer(
                transferId: snap.tid,
                task: task,
                state: .failed,
                statusCode: status,
                errorMessage: "HTTP download failed with status \(status)",
                finalBytes: nil,
                metrics: snap.metrics
            )
            return
        }

        let destUrl = URL(fileURLWithPath: snap.destPath)
        let fm = FileManager.default

        if snap.conflictPolicy == .failIfExists && fm.fileExists(atPath: destUrl.path) {
            finalizeTransfer(
                transferId: snap.tid,
                task: task,
                state: .failed,
                statusCode: snap.statusCode,
                errorMessage: "destination file already exists",
                finalBytes: nil,
                metrics: snap.metrics
            )
            return
        }

        if let expected = snap.expectedSha256 {
            guard let actual = Self.streamSha256(fileURL: location), actual == expected else {
                finalizeTransfer(
                    transferId: snap.tid,
                    task: task,
                    state: .failed,
                    statusCode: snap.statusCode,
                    errorMessage: "SHA-256 integrity verification failed",
                    finalBytes: nil,
                    metrics: snap.metrics
                )
                return
            }
        }

        let fileSize = (try? fm.attributesOfItem(atPath: location.path)[.size] as? NSNumber)?.uint64Value ?? 0
        let parentDir = destUrl.deletingLastPathComponent()
        let stagingUrl = parentDir.appendingPathComponent(".\(destUrl.lastPathComponent).nvpart-\(UUID().uuidString)")

        do {
            try fm.createDirectory(at: parentDir, withIntermediateDirectories: true)
            if fm.fileExists(atPath: stagingUrl.path) {
                try fm.removeItem(at: stagingUrl)
            }
            try fm.moveItem(at: location, to: stagingUrl)
            if fm.fileExists(atPath: destUrl.path) {
                if snap.conflictPolicy == .failIfExists {
                    try? fm.removeItem(at: stagingUrl)
                    finalizeTransfer(
                        transferId: snap.tid,
                        task: task,
                        state: .failed,
                        statusCode: snap.statusCode,
                        errorMessage: "destination file already exists",
                        finalBytes: nil,
                        metrics: snap.metrics
                    )
                    return
                }
                _ = try fm.replaceItemAt(destUrl, withItemAt: stagingUrl)
            } else {
                try fm.moveItem(at: stagingUrl, to: destUrl)
            }
        } catch {
            try? fm.removeItem(at: stagingUrl)
            finalizeTransfer(
                transferId: snap.tid,
                task: task,
                state: .failed,
                statusCode: snap.statusCode,
                errorMessage: "failed to finalize downloaded file: \(error.localizedDescription)",
                finalBytes: nil,
                metrics: snap.metrics
            )
            return
        }

        emitProgress(TransferProgress(
            transferId: snap.tid,
            bytesTransferred: fileSize,
            totalBytes: fileSize
        ))
        finalizeTransfer(
            transferId: snap.tid,
            task: task,
            state: .completed,
            statusCode: snap.statusCode,
            errorMessage: nil,
            finalBytes: fileSize,
            metrics: snap.metrics
        )
    }

    func handleTaskCompleted(task: URLSessionTask, error: Error?) {
        let info: (
            tid: String,
            isUpload: Bool,
            isPausing: Bool,
            isCancelling: Bool,
            alreadyFinalized: Bool,
            stagedUrl: URL?,
            statusCode: UInt16?,
            metrics: HttpTransactionMetrics?
        )? = state.withLockUnchecked { s in
            guard let tid = s.taskToTransferId.removeValue(forKey: ObjectIdentifier(task)),
                  var rec = s.records[tid]
            else { return nil }
            let staged = rec.stagedTempUploadURL
            rec.stagedTempUploadURL = nil
            rec.task = nil
            let status = (task.response as? HTTPURLResponse).map { UInt16(clamping: $0.statusCode) }
            s.records[tid] = rec
            return (tid, rec.info.isUpload, rec.isPausing, rec.isCancelling, rec.finalized, staged, status, rec.lastMetrics)
        }

        guard let info else { return }
        if let staged = info.stagedUrl {
            try? FileManager.default.removeItem(at: staged)
        }
        if info.alreadyFinalized || info.isPausing {
            return
        }
        if info.isCancelling {
            finalizeTransfer(
                transferId: info.tid,
                task: nil,
                state: .cancelled,
                statusCode: info.statusCode,
                errorMessage: nil,
                finalBytes: nil,
                metrics: info.metrics
            )
            return
        }

        if let error {
            let nsErr = error as NSError
            if nsErr.domain == NSURLErrorDomain && nsErr.code == NSURLErrorCancelled {
                finalizeTransfer(
                    transferId: info.tid,
                    task: nil,
                    state: .cancelled,
                    statusCode: info.statusCode,
                    errorMessage: nil,
                    finalBytes: nil,
                    metrics: info.metrics
                )
            } else {
                finalizeTransfer(
                    transferId: info.tid,
                    task: nil,
                    state: .failed,
                    statusCode: info.statusCode,
                    errorMessage: error.localizedDescription,
                    finalBytes: nil,
                    metrics: info.metrics
                )
            }
            return
        }

        if info.isUpload {
            let ok = info.statusCode.map { (200..<300).contains($0) } ?? true
            finalizeTransfer(
                transferId: info.tid,
                task: nil,
                state: ok ? .completed : .failed,
                statusCode: info.statusCode,
                errorMessage: ok ? nil : "HTTP upload failed with status \(info.statusCode ?? 0)",
                finalBytes: nil,
                metrics: info.metrics
            )
        }
    }

    func pauseTransfer(
        transferId: String,
        completion: @escaping @Sendable (Result<[UInt8]?, DirectError>) -> Void
    ) {
        let extracted: (downloadTask: URLSessionDownloadTask?, destPath: String?, isUpload: Bool)? =
            state.withLockUnchecked { s in
                guard var rec = s.records[transferId] else { return nil }
                if rec.finalized || rec.info.isUpload || rec.info.state == .paused {
                    return (nil, rec.info.destPath, rec.info.isUpload)
                }
                rec.isPausing = true
                s.records[transferId] = rec
                return (rec.task as? URLSessionDownloadTask, rec.info.destPath, rec.info.isUpload)
            }

        guard let extracted else {
            completion(.failure(.status(ModStatus.notFound.rawValue)))
            return
        }
        guard !extracted.isUpload, let downloadTask = extracted.downloadTask else {
            completion(.failure(.status(ModStatus.unsupported.rawValue)))
            return
        }

        downloadTask.cancel { [weak self] resumeData in
            guard let self else {
                completion(.success(resumeData.map { Array($0) }))
                return
            }
            let bytes = resumeData.map { Array($0) }
            if let bytes, !bytes.isEmpty, let destPath = extracted.destPath {
                let hash = Array(SHA256.hash(data: bytes))
                self.state.withLockUnchecked { s in
                    s.resumeDestByHash[hash] = destPath
                }
            }
            self.finalizeTransfer(
                transferId: transferId,
                task: downloadTask,
                state: .paused,
                statusCode: nil,
                errorMessage: nil,
                finalBytes: nil,
                metrics: nil
            )
            completion(.success(bytes))
        }
    }

    func rememberedDestPath(for resumeToken: [UInt8]) -> String? {
        let hash = Array(SHA256.hash(data: resumeToken))
        return state.withLockUnchecked { $0.resumeDestByHash[hash] }
    }

    func cancelTransfer(transferId: String) throws {
        let taskToCancel: (task: URLSessionTask?, stagedUrl: URL?)? = state.withLockUnchecked { s in
            guard var rec = s.records[transferId] else { return nil }
            rec.isCancelling = true
            let t = rec.task
            let staged = rec.stagedTempUploadURL
            rec.task = nil
            rec.stagedTempUploadURL = nil
            s.records[transferId] = rec
            return (t, staged)
        }
        guard let taskToCancel else {
            throw DirectError.status(ModStatus.notFound.rawValue)
        }
        if let staged = taskToCancel.stagedUrl {
            try? FileManager.default.removeItem(at: staged)
        }
        taskToCancel.task?.cancel()
        finalizeTransfer(
            transferId: transferId,
            task: taskToCancel.task,
            state: .cancelled,
            statusCode: nil,
            errorMessage: nil,
            finalBytes: nil,
            metrics: nil
        )
    }

    func listTransfers(sessionId: UInt64) -> [TransferInfo] {
        state.withLockUnchecked { s in
            s.records.values
                .filter { $0.info.sessionId == sessionId }
                .map(\.info)
                .sorted { $0.transferId < $1.transferId }
        }
    }

    func cancelSession(_ sessionId: UInt64) {
        let ids: [String] = state.withLockUnchecked { s in
            s.records.values.filter { $0.info.sessionId == sessionId && !$0.finalized }.map(\.info.transferId)
        }
        for id in ids {
            try? cancelTransfer(transferId: id)
        }
    }

    // MARK: - Background Session Completion Handlers

    func registerBackgroundCompletionHandler(
        identifier: String,
        completionHandler: @escaping @Sendable () -> Void
    ) {
        let previous: (@Sendable () -> Void)? = state.withLockUnchecked { s in
            s.bgCompletionHandlers.updateValue(completionHandler, forKey: identifier)
        }
        // Never drop a replaced Apple background completion handler without calling it.
        if let previous {
            DispatchQueue.main.async { previous() }
        }
    }

    func ackBackgroundSession(identifier: String) {
        let handler: (@Sendable () -> Void)? = state.withLockUnchecked { s in
            s.bgCompletionHandlers.removeValue(forKey: identifier)
        }
        if let handler {
            if Thread.isMainThread {
                handler()
            } else {
                DispatchQueue.main.async { handler() }
            }
        }
    }

    // MARK: - Private Helpers

    private func finalizeTransfer(
        transferId: String,
        task: URLSessionTask?,
        state newState: HttpTransferState,
        statusCode: UInt16?,
        errorMessage: String?,
        finalBytes: UInt64?,
        metrics: HttpTransactionMetrics?
    ) {
        let shouldEmit: Bool = state.withLockUnchecked { s in
            if let task {
                s.taskToTransferId.removeValue(forKey: ObjectIdentifier(task))
            }
            guard var rec = s.records[transferId] else { return false }
            if rec.finalized { return false }
            rec.finalized = true
            rec.task = nil
            rec.info.state = newState
            if let statusCode { rec.info.statusCode = statusCode }
            rec.info.errorMessage = errorMessage
            if let finalBytes {
                rec.info.bytesTransferred = finalBytes
                rec.info.totalBytes = finalBytes
            }
            s.records[transferId] = rec
            return true
        }
        if shouldEmit {
            emitState(TransferStateEvent(
                transferId: transferId,
                state: newState,
                statusCode: statusCode,
                errorMessage: errorMessage,
                metrics: metrics
            ))
        }
    }

    static func streamSha256(fileURL: URL) -> [UInt8]? {
        guard let fh = try? FileHandle(forReadingFrom: fileURL) else { return nil }
        defer { try? fh.close() }
        var hasher = SHA256()
        do {
            while let chunk = try fh.read(upToCount: 64 * 1024), !chunk.isEmpty {
                hasher.update(data: chunk)
            }
        } catch {
            return nil
        }
        return Array(hasher.finalize())
    }
}
