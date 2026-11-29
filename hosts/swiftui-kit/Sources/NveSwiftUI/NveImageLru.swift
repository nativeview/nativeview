import Foundation

/// O(1) doubly-linked, entry- and byte-bounded LRU of decoded image buckets for `NveImageCache`,
/// indexed by cache key and by source (`srcKey -> resident buckets`). Not thread-safe: the owning
/// cache mutates it only under its lock.
final class NveImageLru {
    final class Node {
        let key: String
        let srcKey: String
        let bucketPx: Int
        let decoded: NveDecodedImage
        let byteCount: Int
        /// Served while a smaller bucket was needed: evicted first under memory pressure.
        var oversized = false
        fileprivate var prev: Node?
        fileprivate var next: Node?

        fileprivate init(key: String, srcKey: String, bucketPx: Int, decoded: NveDecodedImage, byteCount: Int) {
            self.key = key
            self.srcKey = srcKey
            self.bucketPx = bucketPx
            self.decoded = decoded
            self.byteCount = byteCount
        }
    }

    private var nodes: [String: Node] = [:]
    private var bySrc: [String: Set<Int>] = [:]
    private var head: Node?
    private var tail: Node?
    private(set) var totalBytes = 0

    var count: Int { nodes.count }

    func contains(key: String) -> Bool {
        nodes[key] != nil || bySrc[key]?.isEmpty == false
    }

    /// Resident buckets of `srcKey` (`0` = natural size).
    func buckets(of srcKey: String) -> Set<Int>? {
        bySrc[srcKey]
    }

    /// Returns the node for `key`, marking it most recently used.
    func touch(key: String) -> Node? {
        guard let node = nodes[key] else { return nil }
        if node !== head {
            unlink(node)
            pushFront(node)
        }
        return node
    }

    /// Inserts (or replaces) `key`, evicting from the tail to stay within both bounds. Returns
    /// `false` (and caches nothing) when `byteCount` alone exceeds `maxBytes`.
    func insert(
        key: String, srcKey: String, bucketPx: Int, decoded: NveDecodedImage, byteCount: Int,
        maxEntries: Int, maxBytes: Int
    ) -> Bool {
        if let existing = nodes[key] { remove(existing) }
        guard byteCount <= maxBytes else { return false }
        while nodes.count >= maxEntries || totalBytes + byteCount > maxBytes, let oldest = tail {
            remove(oldest)
        }
        let node = Node(key: key, srcKey: srcKey, bucketPx: bucketPx, decoded: decoded, byteCount: byteCount)
        pushFront(node)
        nodes[key] = node
        bySrc[srcKey, default: []].insert(bucketPx)
        totalBytes += byteCount
        return true
    }

    /// Evicts oversized buckets first, then the LRU tail, until `totalBytes <= targetBytes`.
    func trim(toBytes targetBytes: Int) {
        var cursor = tail
        while totalBytes > targetBytes, let node = cursor {
            cursor = node.prev
            if node.oversized { remove(node) }
        }
        while totalBytes > targetBytes, let oldest = tail {
            remove(oldest)
        }
    }

    func removeAll() {
        var cursor = head
        while let node = cursor {  // break the links so nodes free deterministically
            cursor = node.next
            node.prev = nil
            node.next = nil
        }
        head = nil
        tail = nil
        nodes.removeAll(keepingCapacity: false)
        bySrc.removeAll(keepingCapacity: false)
        totalBytes = 0
    }

    private func pushFront(_ node: Node) {
        node.prev = nil
        node.next = head
        head?.prev = node
        head = node
        if tail == nil { tail = node }
    }

    private func unlink(_ node: Node) {
        node.prev?.next = node.next
        node.next?.prev = node.prev
        if head === node { head = node.next }
        if tail === node { tail = node.prev }
        node.prev = nil
        node.next = nil
    }

    private func remove(_ node: Node) {
        unlink(node)
        nodes.removeValue(forKey: node.key)
        totalBytes = max(0, totalBytes - node.byteCount)
        if var set = bySrc[node.srcKey] {
            set.remove(node.bucketPx)
            if set.isEmpty { bySrc.removeValue(forKey: node.srcKey) } else { bySrc[node.srcKey] = set }
        }
    }
}
