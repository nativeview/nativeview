import CoreGraphics
import Foundation
import NveHost

#if canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// Thread-safe O(1) doubly-linked bounded-LRU `CGImage` cache with quantized target-size buckets,
/// hysteresis reuse, off-main `ImageIO` thumbnail decoding, generation-fenced OS memory-pressure
/// trimming, and automatic system observer teardown on `deinit`.
public final class NveImageCache: @unchecked Sendable {
    public static let shared = NveImageCache()

    public static let maxImageDimension: Int = NveImageDecoder.maxImageDimension
    public static let maxRawRgbaBytes: Int = NveImageDecoder.maxRawRgbaBytes
    #if os(macOS)
    public static let defaultMaxBytes: Int = 128 * 1024 * 1024
    #else
    public static let defaultMaxBytes: Int = 48 * 1024 * 1024
    #endif
    private static let maxPendingJobs: Int = 64
    private static let maxConcurrentWorkers: Int = 4

    private final class LruNode {
        let key: String
        let srcKey: String
        let bucketPx: Int
        let decoded: NveDecodedImage
        let byteCount: Int
        var oversized: Bool = false
        var prev: LruNode?
        var next: LruNode?

        init(key: String, srcKey: String, bucketPx: Int, decoded: NveDecodedImage, byteCount: Int) {
            self.key = key
            self.srcKey = srcKey
            self.bucketPx = bucketPx
            self.decoded = decoded
            self.byteCount = byteCount
        }
    }

    private let lock = NSLock()
    public let maxEntries: Int
    public let maxBytes: Int

    private var nodes: [String: LruNode] = [:]
    private var bySrc: [String: Set<Int>] = [:]
    private var head: LruNode?
    private var tail: LruNode?
    private var totalBytesStored: Int = 0
    private var generation: UInt64 = 1
    private var inFlight: Set<String> = []
    private var activeWorkItems: Int = 0
    private var decodeCountValue: UInt64 = 0

    private let decodeQueue = DispatchQueue(
        label: "dev.nve.swiftui.image-decode",
        qos: .userInitiated,
        attributes: .concurrent
    )
    private let workerGate = DispatchSemaphore(value: NveImageCache.maxConcurrentWorkers)
    private let drainGroup = DispatchGroup()

    #if os(macOS)
    private var pressureSource: DispatchSourceMemoryPressure?
    #endif
    private var notificationTokens: [NSObjectProtocol] = []

    public init(
        maxEntries: Int = 128,
        maxBytes: Int = NveImageCache.defaultMaxBytes,
        observeSystemPressure: Bool = true
    ) {
        self.maxEntries = max(1, maxEntries)
        self.maxBytes = max(1, maxBytes)
        if observeSystemPressure {
            installSystemMemoryPressureObservers()
        }
    }

    deinit {
        #if os(macOS)
        pressureSource?.cancel()
        pressureSource = nil
        #endif
        for token in notificationTokens {
            NotificationCenter.default.removeObserver(token)
        }
        notificationTokens.removeAll()
    }

    public var count: Int {
        lock.lock()
        defer { lock.unlock() }
        return nodes.count
    }

    public var totalBytes: Int {
        lock.lock()
        defer { lock.unlock() }
        return totalBytesStored
    }

    public var decodeCount: UInt64 {
        lock.lock()
        defer { lock.unlock() }
        return decodeCountValue
    }

    public var currentGeneration: UInt64 {
        lock.lock()
        defer { lock.unlock() }
        return generation
    }

    public func contains(key: String) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return nodes[key] != nil || (bySrc[key]?.isEmpty == false)
    }

    /// Blocks until all queued/in-flight background decode work items complete (test helper).
    public func drain() {
        drainGroup.wait()
    }

    public func clear() {
        lock.lock()
        clearLocked(bumpGeneration: true)
        lock.unlock()
    }

    /// Trims resident bitmaps in response to OS memory pressure:
    /// - `.moderate`: evicts oversized buckets first, then LRU tail to `50%` byte cap.
    /// - `.background`: evicts to `0%` on iOS/mobile and `25%` on macOS.
    /// - `.critical`: purges `100%` and bumps generation to cancel in-flight stale completions.
    public func trimMemory(_ level: NveMemoryPressureLevel) {
        lock.lock()
        switch level {
        case .moderate:
            trimLocked(targetBytes: maxBytes / 2)
        case .background:
            #if os(macOS)
            trimLocked(targetBytes: maxBytes / 4)
            #else
            trimLocked(targetBytes: 0)
            #endif
        case .critical:
            clearLocked(bumpGeneration: true)
        }
        lock.unlock()
    }

    /// Returns a cached full-res `CGImage` for `source` or decodes synchronously under bounded LRU.
    public func image(for source: String) -> CGImage? {
        guard !source.isEmpty else { return nil }
        return decodedImage(for: source, targetSizePx: .zero, fit: .none_, asyncAllowed: false)?.image
    }

    /// Cached full-res `CGImage` for encoded image bytes (`ImageSrc::EncodedBytes`).
    public func image(encoded bytes: [UInt8], key: String) -> CGImage? {
        guard !bytes.isEmpty else { return nil }
        return decodedImage(encoded: bytes, key: key, targetSizePx: .zero, fit: .none_, asyncAllowed: false)?.image
    }

    /// Target-size-aware quantized lookup/decode for URI sources (`data:`, `file://`).
    public func decodedImage(
        for source: String,
        targetSizePx: CGSize,
        fit: NveImageFit,
        asyncAllowed: Bool = true,
        onDecoded: (@Sendable () -> Void)? = nil
    ) -> NveDecodedImage? {
        guard !source.isEmpty else { return nil }
        let neededBucket = requestedBucket(targetSizePx: targetSizePx, fit: fit)
        let lookup = lookupBest(srcKey: source, neededBucket: neededBucket)
        if let hit = lookup.hit {
            return hit
        }
        let isTinyInline = !source.lowercased().hasPrefix("file://")
            && source.utf8.count <= NveImageDecoder.syncInlineDecodeMaxBytes
        if !asyncAllowed || isTinyInline || onDecoded == nil {
            guard let decoded = NveImageDecoder.decode(from: source, targetSizePx: targetSizePx, fit: fit) else {
                return lookup.placeholder
            }
            recordAndInsert(srcKey: source, decoded: decoded)
            return decoded
        }
        enqueueAsync(
            srcKey: source,
            neededBucket: neededBucket,
            generation: lookup.generation,
            decode: { NveImageDecoder.decode(from: source, targetSizePx: targetSizePx, fit: fit) },
            onDecoded: onDecoded
        )
        return lookup.placeholder
    }

    /// Target-size-aware quantized lookup/decode for inline encoded bytes.
    public func decodedImage(
        encoded bytes: [UInt8],
        key: String,
        targetSizePx: CGSize,
        fit: NveImageFit,
        asyncAllowed: Bool = true,
        onDecoded: (@Sendable () -> Void)? = nil
    ) -> NveDecodedImage? {
        guard !bytes.isEmpty, !key.isEmpty else { return nil }
        let neededBucket = requestedBucket(targetSizePx: targetSizePx, fit: fit)
        let lookup = lookupBest(srcKey: key, neededBucket: neededBucket)
        if let hit = lookup.hit {
            return hit
        }
        let isTinyInline = bytes.count <= NveImageDecoder.syncInlineDecodeMaxBytes
        if !asyncAllowed || isTinyInline || onDecoded == nil {
            guard let decoded = NveImageDecoder.decodeEncodedData(Data(bytes), targetSizePx: targetSizePx, fit: fit) else {
                return lookup.placeholder
            }
            recordAndInsert(srcKey: key, decoded: decoded)
            return decoded
        }
        let dataCopy = Data(bytes)
        enqueueAsync(
            srcKey: key,
            neededBucket: neededBucket,
            generation: lookup.generation,
            decode: { NveImageDecoder.decodeEncodedData(dataCopy, targetSizePx: targetSizePx, fit: fit) },
            onDecoded: onDecoded
        )
        return lookup.placeholder
    }

    public static func decodeImage(from source: String) -> CGImage? {
        NveImageDecoder.decode(from: source, targetSizePx: .zero, fit: .none_)?.image
    }

    // MARK: - Internal O(1) Doubly-Linked LRU & Async Pool

    private static func cacheKey(srcKey: String, bucketPx: Int) -> String {
        bucketPx == 0 ? srcKey : "\(srcKey)#b\(bucketPx)"
    }

    private func requestedBucket(targetSizePx: CGSize, fit: NveImageFit) -> Int {
        if fit == .none_ || targetSizePx.width <= 0 || targetSizePx.height <= 0 {
            return 0
        }
        let maxPx = Int(ceil(max(targetSizePx.width, targetSizePx.height)))
        return NveImageDecoder.quantizeBucket(maxPx)
    }

    private func lookupBest(
        srcKey: String,
        neededBucket: Int
    ) -> (hit: NveDecodedImage?, placeholder: NveDecodedImage?, generation: UInt64) {
        lock.lock()
        defer { lock.unlock() }
        let gen = generation
        guard let buckets = bySrc[srcKey], !buckets.isEmpty else {
            return (nil, nil, gen)
        }
        if buckets.contains(0), let node = touchLocked(key: Self.cacheKey(srcKey: srcKey, bucketPx: 0)) {
            return (node.decoded, nil, gen)
        }
        if neededBucket == 0 {
            if let maxB = buckets.max(),
               let node = touchLocked(key: Self.cacheKey(srcKey: srcKey, bucketPx: maxB))
            {
                return (nil, node.decoded, gen)
            }
            return (nil, nil, gen)
        }
        if buckets.contains(neededBucket),
           let node = touchLocked(key: Self.cacheKey(srcKey: srcKey, bucketPx: neededBucket))
        {
            node.oversized = false
            return (node.decoded, nil, gen)
        }
        let maxHysteresis = neededBucket &* 2
        var bestHyst: Int?
        var bestOver: Int?
        var bestPh: Int?
        for b in buckets where b > 0 {
            if b >= neededBucket && b <= maxHysteresis {
                bestHyst = bestHyst.map { min($0, b) } ?? b
            } else if b > maxHysteresis {
                bestOver = bestOver.map { min($0, b) } ?? b
            } else {
                bestPh = bestPh.map { max($0, b) } ?? b
            }
        }
        if let b = bestHyst, let node = touchLocked(key: Self.cacheKey(srcKey: srcKey, bucketPx: b)) {
            node.oversized = false
            return (node.decoded, nil, gen)
        }
        if let b = bestOver, let node = touchLocked(key: Self.cacheKey(srcKey: srcKey, bucketPx: b)) {
            node.oversized = true
            return (node.decoded, nil, gen)
        }
        if let b = bestPh, let node = touchLocked(key: Self.cacheKey(srcKey: srcKey, bucketPx: b)) {
            return (nil, node.decoded, gen)
        }
        return (nil, nil, gen)
    }

    private func enqueueAsync(
        srcKey: String,
        neededBucket: Int,
        generation expectedGen: UInt64,
        decode: @escaping @Sendable () -> NveDecodedImage?,
        onDecoded: (@Sendable () -> Void)?
    ) {
        let inflightKey = Self.cacheKey(srcKey: srcKey, bucketPx: neededBucket)
        lock.lock()
        if inFlight.contains(inflightKey) || activeWorkItems >= Self.maxPendingJobs {
            lock.unlock()
            return
        }
        inFlight.insert(inflightKey)
        activeWorkItems += 1
        drainGroup.enter()
        lock.unlock()

        decodeQueue.async { [weak self] in
            guard let self else { return }
            self.workerGate.wait()
            defer {
                self.workerGate.signal()
                self.lock.lock()
                self.inFlight.remove(inflightKey)
                self.activeWorkItems = max(0, self.activeWorkItems - 1)
                self.lock.unlock()
                self.drainGroup.leave()
            }
            self.lock.lock()
            let stillCurrent = self.generation == expectedGen
            self.lock.unlock()
            guard stillCurrent, let decoded = decode() else { return }

            var committed = false
            self.lock.lock()
            if self.generation == expectedGen {
                self.decodeCountValue &+= 1
                self.insertLocked(srcKey: srcKey, decoded: decoded)
                committed = true
            }
            self.lock.unlock()
            if committed {
                onDecoded?()
            }
        }
    }

    private func recordAndInsert(srcKey: String, decoded: NveDecodedImage) {
        lock.lock()
        decodeCountValue &+= 1
        insertLocked(srcKey: srcKey, decoded: decoded)
        lock.unlock()
    }

    private func insertLocked(srcKey: String, decoded: NveDecodedImage) {
        let effBucket = decoded.isNaturalSize ? 0 : decoded.bucketPx
        let key = Self.cacheKey(srcKey: srcKey, bucketPx: effBucket)
        let bytes = decoded.byteCount
        if let existing = nodes[key] {
            removeNodeLocked(existing)
        }
        guard bytes <= maxBytes else { return }
        while nodes.count >= maxEntries || totalBytesStored + bytes > maxBytes {
            guard let oldest = tail else { break }
            removeNodeLocked(oldest)
        }
        let node = LruNode(key: key, srcKey: srcKey, bucketPx: effBucket, decoded: decoded, byteCount: bytes)
        pushFrontLocked(node)
        nodes[key] = node
        bySrc[srcKey, default: []].insert(effBucket)
        totalBytesStored += bytes
    }

    private func touchLocked(key: String) -> LruNode? {
        guard let node = nodes[key] else { return nil }
        if node !== head {
            unlinkLocked(node)
            pushFrontLocked(node)
        }
        return node
    }

    private func pushFrontLocked(_ node: LruNode) {
        node.prev = nil
        node.next = head
        head?.prev = node
        head = node
        if tail == nil { tail = node }
    }

    private func unlinkLocked(_ node: LruNode) {
        node.prev?.next = node.next
        node.next?.prev = node.prev
        if head === node { head = node.next }
        if tail === node { tail = node.prev }
        node.prev = nil
        node.next = nil
    }

    private func removeNodeLocked(_ node: LruNode) {
        unlinkLocked(node)
        nodes.removeValue(forKey: node.key)
        totalBytesStored = max(0, totalBytesStored - node.byteCount)
        if var set = bySrc[node.srcKey] {
            set.remove(node.bucketPx)
            if set.isEmpty { bySrc.removeValue(forKey: node.srcKey) } else { bySrc[node.srcKey] = set }
        }
    }

    private func trimLocked(targetBytes: Int) {
        // Pass 1: reclaim oversized buckets first from LRU tail.
        var cursor = tail
        while totalBytesStored > targetBytes, let node = cursor {
            cursor = node.prev
            if node.oversized { removeNodeLocked(node) }
        }
        // Pass 2: normal LRU tail eviction.
        while totalBytesStored > targetBytes, let oldest = tail {
            removeNodeLocked(oldest)
        }
    }

    private func clearLocked(bumpGeneration: Bool) {
        if bumpGeneration { generation &+= 1 }
        var cursor = head
        while let node = cursor {
            let next = node.next
            node.prev = nil
            node.next = nil
            cursor = next
        }
        head = nil
        tail = nil
        nodes.removeAll(keepingCapacity: false)
        bySrc.removeAll(keepingCapacity: false)
        totalBytesStored = 0
    }

    private func installSystemMemoryPressureObservers() {
        #if os(macOS)
        let source = DispatchSource.makeMemoryPressureSource(
            eventMask: [.warning, .critical],
            queue: DispatchQueue.global(qos: .utility)
        )
        source.setEventHandler { [weak self] in
            guard let self, let active = self.pressureSource else { return }
            let data = active.data
            if data.contains(.critical) {
                self.trimMemory(.critical)
            } else if data.contains(.warning) {
                self.trimMemory(.moderate)
            }
        }
        source.resume()
        pressureSource = source
        #endif
        #if canImport(UIKit) && !os(watchOS)
        let center = NotificationCenter.default
        let warn = center.addObserver(
            forName: UIApplication.didReceiveMemoryWarningNotification,
            object: nil,
            queue: nil
        ) { [weak self] _ in
            self?.trimMemory(.critical)
        }
        let bg = center.addObserver(
            forName: UIApplication.didEnterBackgroundNotification,
            object: nil,
            queue: nil
        ) { [weak self] _ in
            self?.trimMemory(.background)
        }
        notificationTokens.append(contentsOf: [warn, bg])
        #endif
    }
}
