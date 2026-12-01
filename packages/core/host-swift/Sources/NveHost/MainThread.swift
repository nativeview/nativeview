import Foundation

/// Executes `body` synchronously on the main actor, running inline when already on the main
/// thread and hopping via `DispatchQueue.main.sync` otherwise.
///
/// - Precondition: Callers must not invoke `runOnMain` synchronously from inside a non-main
///   queue's `.sync` block running on the main thread.
public func runOnMain<R: Sendable>(_ body: @MainActor () throws -> R) rethrows -> R {
    if Thread.isMainThread {
        return try MainActor.assumeIsolated(body)
    }
    return try DispatchQueue.main.sync {
        try MainActor.assumeIsolated(body)
    }
}

/// Executes `body` on the main actor inline when already on the main thread, or schedules it
/// asynchronously on `DispatchQueue.main` otherwise (non-blocking for fire-and-forget / teardown).
public func runOnMainAsync(_ body: @escaping @MainActor () -> Void) {
    if Thread.isMainThread {
        MainActor.assumeIsolated(body)
    } else {
        DispatchQueue.main.async {
            MainActor.assumeIsolated(body)
        }
    }
}
