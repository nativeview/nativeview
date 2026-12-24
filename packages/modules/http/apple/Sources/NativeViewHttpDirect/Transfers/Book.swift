import Foundation
import NativeViewHost

/// Every transfer an engine knows, whichever session carries it.
internal final class TransferBook: Sendable {
    private static let capacity = 256

    private let entries = NvLockedState<[Transfer]>([])

    /// Accepts a transfer. One with the same id must have finished, and the one that owns the partial
    /// file it continues must be paused; both make way for it.
    func add(_ transfer: Transfer, continuing: Bool) throws {
        try entries.withLock { entries in
            let partial = transfer.record.partial
            let owner = entries.first { !$0.isFinished && $0.record.partial == partial }
            let namesake = entries.first { !$0.isFinished && $0.id == transfer.id }
            if let owner, !owner.isPaused { throw failure(.invalidArg) }
            if let namesake, !(continuing && namesake.isPaused) { throw failure(.invalidArg) }
            if entries.count >= Self.capacity {
                // Kept in the order they were added.
                let surplus = entries.count - Self.capacity + 1
                Self.forget(&entries, Array(entries.filter(\.isFinished).prefix(surplus)))
                guard entries.count < Self.capacity else { throw failure(.ioError) }
            }
            try transfer.accept()
            Self.forget(&entries, entries.filter { $0 === owner || $0.id == transfer.id })
            entries.append(transfer)
        }
    }

    /// Lists transfers that an earlier session has started.
    func adopt(_ transfers: [Transfer]) {
        entries.withLock { $0 += transfers.sorted { $0.record.createdAt < $1.record.createdAt } }
    }

    func find(_ id: String) throws -> Transfer {
        guard let transfer = entries.withLock({ $0.last { $0.id == id } }) else { throw failure(.notFound) }
        return transfer
    }

    func list(sessionId: UInt64) -> [TransferInfo] {
        entries.withLock { $0.map(\.info) }.filter { $0.sessionId == sessionId }
    }

    /// Forgets the finished transfers of a background session once the app has taken note of them.
    func acknowledge(sessionId: UInt64) {
        entries.withLock { entries in
            let done = entries.filter {
                let info = $0.info
                return info.sessionId == sessionId && (info.state == .completed || info.state == .failed)
            }
            Self.forget(&entries, done)
        }
    }

    /// Takes the transfers of a session that closes off the list, without touching their records.
    func release(sessionId: UInt64) {
        entries.withLock { $0.removeAll { $0.info.sessionId == sessionId } }
    }

    private static func forget(_ entries: inout [Transfer], _ forgotten: [Transfer]) {
        forgotten.forEach { $0.forget() }
        entries.removeAll { transfer in forgotten.contains { $0 === transfer } }
    }
}
