import Foundation
import NativeViewHost

/// Which default time limits apply to a task.
internal enum TimeLimitKind {
    /// Response buffered in memory: always has a total limit.
    case buffered
    /// Response delivered incrementally: only the wait for the response head is limited by default.
    /// The body of a pushed upload takes as long as its producer needs.
    case stream(pushed: Bool)
    /// Payload moved to or from a file: fails by default only when it stops making progress.
    case transfer
}

/// Time limits of one task. `URLRequest.timeoutInterval` only bounds the wait for more data, so
/// total limits need a timer.
internal struct TimeLimits {
    /// Longest wait for more data.
    let idle: TimeInterval
    /// Total time allowed, when limited.
    let total: TimeInterval?
    /// Time allowed from the last body byte sent to the response head, when limited.
    let head: TimeInterval?
    /// Whether the head limit starts with the task rather than at the end of a pushed body.
    let headStartsNow: Bool

    /// The system's own resource limit (7 days), used where no shorter limit applies.
    static let unlimited: TimeInterval = 7 * 24 * 60 * 60
    static let transferIdle = TimeInterval(NvHttpPolicy.transferIdleTimeoutMs) / 1000

    init(timeoutMs: UInt32, readTimeoutMs: UInt32 = 0, kind: TimeLimitKind) {
        let seconds = { (ms: UInt32) in ms > 0 ? TimeInterval(ms) / 1000 : nil }
        let explicit = seconds(timeoutMs)
        let read = seconds(readTimeoutMs)
        let standard = TimeInterval(NvHttpPolicy.defaultTimeoutMs) / 1000
        switch kind {
        case .buffered:
            let limit = explicit ?? standard
            (idle, total, head, headStartsNow) = (read ?? limit, limit, nil, false)
        case .stream(let pushed):
            (idle, total, head, headStartsNow) = (
                read ?? Self.unlimited, explicit, explicit == nil ? standard : nil, !pushed
            )
        case .transfer:
            (idle, total, head, headStartsNow) = (read ?? Self.transferIdle, explicit, nil, false)
        }
    }

    /// Whether a connection attempt cannot take longer than `connectTimeoutMs`. `URLSession` neither
    /// limits nor reports connecting, so only a limit that ends the whole task sooner can promise that.
    func cover(connectTimeoutMs: UInt32) -> Bool {
        guard connectTimeoutMs > 0 else { return true }
        let atLatest = min(idle, total ?? .infinity, headStartsNow ? head ?? .infinity : .infinity)
        return atLatest <= TimeInterval(connectTimeoutMs) / 1000
    }
}

/// Running timers of one task. The entry exists from `enforce` until the task completes.
internal struct TaskDeadline {
    var headLimit: TimeInterval?
    var total: DispatchWorkItem?
    var head: DispatchWorkItem?
    var expired = false
}

extension SessionDelegateBridge {
    /// Starts the timers for `task`. Call once, right before resuming it.
    func enforce(_ limits: TimeLimits, on task: URLSessionTask) {
        let total = limits.total.map { schedule(after: $0, for: task) { $0.total != nil } }
        state.withLockUnchecked {
            $0.deadlines[ObjectIdentifier(task)] = TaskDeadline(headLimit: limits.head, total: total)
        }
        if limits.headStartsNow {
            restartHeadLimit(for: task)
        }
    }

    /// Restarts the wait for the response head: called when the request made progress.
    func restartHeadLimit(for task: URLSessionTask) {
        let key = ObjectIdentifier(task)
        guard let limit = state.withLockUnchecked({ $0.deadlines[key]?.headLimit }) else { return }
        let item = schedule(after: limit, for: task) { $0.head != nil }
        let replaced = state.withLockUnchecked { s -> DispatchWorkItem? in
            // The head may have arrived since the limit was read.
            guard s.deadlines[key]?.headLimit != nil else { return item }
            defer { s.deadlines[key]?.head = item }
            return s.deadlines[key]?.head
        }
        replaced?.cancel()
    }

    /// Keeps the head limit running from here only if it is already running.
    func requestSentBytes(_ task: URLSessionTask) {
        let running = state.withLockUnchecked { $0.deadlines[ObjectIdentifier(task)]?.head != nil }
        if running {
            restartHeadLimit(for: task)
        }
    }

    /// The response head arrived: only the total limit still applies.
    func responseHeadArrived(for task: URLSessionTask) {
        let key = ObjectIdentifier(task)
        let item = state.withLockUnchecked { s -> DispatchWorkItem? in
            defer {
                s.deadlines[key]?.head = nil
                s.deadlines[key]?.headLimit = nil
            }
            return s.deadlines[key]?.head
        }
        item?.cancel()
    }

    /// Ends the timers of a completed task, reporting one stopped by them as timed out.
    func resolveCompletionError(_ error: Error?, for task: URLSessionTask) -> Error? {
        let ended = state.withLockUnchecked {
            $0.deadlines.removeValue(forKey: ObjectIdentifier(task))
        }
        ended?.total?.cancel()
        ended?.head?.cancel()
        return ended?.expired == true && error != nil ? URLError(.timedOut) : error
    }

    private func schedule(
        after delay: TimeInterval,
        for task: URLSessionTask,
        while applies: @escaping (TaskDeadline) -> Bool
    ) -> DispatchWorkItem {
        let item = DispatchWorkItem { [weak self, weak task] in
            guard let self, let task else { return }
            let key = ObjectIdentifier(task)
            let stop = self.state.withLockUnchecked { s -> Bool in
                // A task the caller is cancelling or pausing did not run out of time.
                guard let deadline = s.deadlines[key], applies(deadline),
                      task.state == .running || task.state == .suspended
                else { return false }
                s.deadlines[key]?.expired = true
                return true
            }
            if stop { task.cancel() }
        }
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + delay, execute: item)
        return item
    }
}
