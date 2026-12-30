import Foundation
import NativeViewHost

/// The transfers of one `URLSession` delegate, by the key their tasks carry as `taskDescription`.
internal final class TransferTable: Sendable {
    private let transfers = NvLockedState<[String: Transfer]>([:])

    var all: [Transfer] { transfers.withLock { Array($0.values) } }

    func insert(_ transfer: Transfer) { transfers.withLock { $0[transfer.key] = transfer } }

    func remove(_ transfer: Transfer) { _ = transfers.withLock { $0.removeValue(forKey: transfer.key) } }

    func find(_ task: URLSessionTask) -> Transfer? {
        task.taskDescription.flatMap { key in transfers.withLock { $0[key] } }
    }
}

/// Passes on what `URLSession` reports about transfers and answers its challenges. Foreground and
/// background sessions share it.
internal class TransferDelegate: NSObject, URLSessionDownloadDelegate, URLSessionDataDelegate, @unchecked Sendable {
    let transfers = TransferTable()
    private let settings: NvLockedState<(rules: TransferRules, responder: ChallengeResponder)>

    init(config: HttpSessionConfig, responder: ChallengeResponder) {
        settings = NvLockedState((Self.rules(of: config), responder))
    }

    static func rules(of config: HttpSessionConfig) -> TransferRules {
        TransferRules(
            schemePolicy: config.schemePolicy,
            redirectLimit: RequestRules.redirectLimit(config.redirectPolicy)
        )
    }

    var responder: ChallengeResponder {
        get { settings.withLock { $0.responder } }
        set { settings.withLock { $0.responder = newValue } }
    }

    var rules: TransferRules {
        get { settings.withLock { $0.rules } }
        set { settings.withLock { $0.rules = newValue } }
    }

    // MARK: - Challenges

    /// Also receives the challenges of connections, because the delegate has no method for those alone.
    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        didReceive challenge: URLAuthenticationChallenge,
        completionHandler: @escaping ChallengeResponder.Completion
    ) {
        responder.answer(challenge, refuse: { refuseTrust(for: task) }, completion: completionHandler)
    }

    /// The task is about to end as cancelled, though nobody cancelled it.
    func refuseTrust(for task: URLSessionTask) {
        transfers.find(task)?.refuse("the certificate of the server is not trusted")
    }

    // MARK: - Progress

    func urlSession(_ session: URLSession, taskIsWaitingForConnectivity task: URLSessionTask) {
        transfers.find(task)?.waits()
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        didSendBodyData bytesSent: Int64,
        totalBytesSent: Int64,
        totalBytesExpectedToSend: Int64
    ) {
        transfers.find(task)?.moved(to: totalBytesSent, of: totalBytesExpectedToSend)
    }

    func urlSession(
        _ session: URLSession,
        downloadTask: URLSessionDownloadTask,
        didWriteData bytesWritten: Int64,
        totalBytesWritten: Int64,
        totalBytesExpectedToWrite: Int64
    ) {
        transfers.find(downloadTask)?.moved(to: totalBytesWritten, of: totalBytesExpectedToWrite)
    }

    func urlSession(
        _ session: URLSession,
        downloadTask: URLSessionDownloadTask,
        didResumeAtOffset fileOffset: Int64,
        expectedTotalBytes: Int64
    ) {
        transfers.find(downloadTask)?.moved(to: fileOffset, of: expectedTotalBytes, byResuming: true)
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(transfers.find(task)?.redirect(
            from: task.currentRequest, to: request, status: response.statusCode, rules: rules
        ))
    }

    // MARK: - End

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo location: URL) {
        transfers.find(downloadTask)?.received(location, response: downloadTask.response, rules: rules)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didFinishCollecting metrics: URLSessionTaskMetrics) {
        transfers.find(task)?.collected(metrics, rules: rules)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        transfers.find(task)?.ended(task, error: error, in: session)
    }
}
