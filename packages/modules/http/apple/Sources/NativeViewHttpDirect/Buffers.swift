import Foundation

/// First-in, first-out queue that takes elements without moving the others.
internal struct Fifo<Element> {
    private var items: [Element?] = []
    private var head = 0

    var isEmpty: Bool { head == items.count }
    var count: Int { items.count - head }
    var first: Element? { isEmpty ? nil : items[head] }

    mutating func append(_ element: Element) {
        items.append(element)
    }

    mutating func popFirst() -> Element? {
        guard !isEmpty else { return nil }
        let element = items[head].take()
        head += 1
        // Amortized: at least half of the slots are gone each time the rest moves.
        if head == items.count {
            items.removeAll(keepingCapacity: true)
            head = 0
        } else if head >= 64, head * 2 >= items.count {
            items.removeFirst(head)
            head = 0
        }
        return element
    }

    mutating func removeAll() -> [Element] {
        defer { self = Fifo() }
        return items[head...].compactMap { $0 }
    }
}

/// Received data waiting for credits, kept in the buffers it arrived in.
internal struct PendingBytes {
    private var chunks = Fifo<Data>()
    /// Bytes already taken from the first chunk.
    private var offset = 0
    private(set) var count = 0

    var isEmpty: Bool { count == 0 }

    mutating func append(_ data: Data) {
        guard !data.isEmpty else { return }
        chunks.append(data)
        count += data.count
    }

    /// Takes up to `limit` bytes, copying each of them once.
    mutating func take(_ limit: UInt64) -> [UInt8] {
        let wanted = Int(min(limit, UInt64(count)))
        guard wanted > 0 else { return [] }
        return [UInt8](unsafeUninitializedCapacity: wanted) { target, filled in
            while filled < wanted, let chunk = chunks.first {
                let length = min(chunk.count - offset, wanted - filled)
                let start = chunk.startIndex + offset
                chunk.copyBytes(to: UnsafeMutableBufferPointer(rebasing: target[filled...]), from: start..<(start + length))
                filled += length
                offset += length
                if offset == chunk.count {
                    _ = chunks.popFirst()
                    offset = 0
                }
            }
            count -= wanted
        }
    }
}
