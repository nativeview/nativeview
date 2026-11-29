import Foundation

/// Monotonic time source of `NveImageCache`'s failed-decode backoff and of the wake that retries
/// a failed image once that backoff ends. Tests inject a manual clock instead of sleeping.
public protocol NveImageCacheClock: Sendable {
    /// Monotonic seconds since an arbitrary origin.
    func now() -> TimeInterval
    /// Runs `fire` once `now()` reaches `deadline`, never on the caller's stack.
    func schedule(at deadline: TimeInterval, _ fire: @escaping @Sendable () -> Void)
}

/// The default clock: system uptime, with wakes scheduled on a global queue.
public struct NveSystemImageCacheClock: NveImageCacheClock {
    public init() {}

    public func now() -> TimeInterval {
        ProcessInfo.processInfo.systemUptime
    }

    public func schedule(at deadline: TimeInterval, _ fire: @escaping @Sendable () -> Void) {
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + max(0, deadline - now()), execute: fire)
    }
}
