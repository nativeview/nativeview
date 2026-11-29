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
    private static let maxPendingJobs: Int = NveImageCachePolicy.maxPendingDecodeJobs
    private static let maxConcurrentWorkers: Int = 4
    private static let maxDimensionEntries: Int = 1024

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
    /// Newest generation queued or decoding per `(srcKey, bucket)`: requests dedup only against
    /// same-or-newer generations and a finishing job releases the key only if it still owns it,
    /// so a stale pre-`.critical` worker never swallows a post-trim request.
    private var inFlight: [String: UInt64] = [:]
    private var pendingJobs: Int = 0
    private var decodeCountValue: UInt64 = 0
    /// Bounded FIFO natural-size metadata (`srcKey -> oriented natural size`), mirroring Rust's
    /// `dimensions` table so lookups compute the same aspect-aware bucket the decoder inserts.
    private var dimensions: [String: CGSize] = [:]
    private var dimensionOrder: [String] = []

    /// Bounded worker pool: at most `maxConcurrentWorkers` decodes run, queued work holds no thread.
    private let decodeQueue: OperationQueue = {
        let queue = OperationQueue()
        queue.name = "dev.nve.swiftui.image-decode"
        queue.maxConcurrentOperationCount = NveImageCache.maxConcurrentWorkers
        queue.qualityOfService = .userInitiated
        return queue
    }()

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
        decodeQueue.cancelAllOperations()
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
        decodeQueue.waitUntilAllOperationsAreFinished()
    }

    public func clear() {
        lock.lock()
        clearLocked(bumpGeneration: true)
        dimensions.removeAll(keepingCapacity: false)
        dimensionOrder.removeAll(keepingCapacity: false)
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
        return resolve(
            srcKey: source,
            targetSizePx: targetSizePx,
            fit: fit,
            asyncAllowed: asyncAllowed && !NveImageDecoder.isTinyInlineSource(source),
            onDecoded: onDecoded
        ) { maxEdge in
            NveImageDecoder.decode(from: source, targetSizePx: targetSizePx, fit: fit, maxEdgePx: maxEdge)
        }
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
        let data = Data(bytes)
        // In-memory bytes reveal their natural size from the header for free, so even the first
        // request uses the exact aspect-aware bucket the decoder inserts.
        lock.lock()
        let dimsKnown = dimensions[key] != nil
        lock.unlock()
        if !dimsKnown {
            let natural = NveImageDecoder.encodedNaturalSize(data)
            lock.lock()
            recordDimensionsLocked(srcKey: key, natural: natural)
            lock.unlock()
        }
        return resolve(
            srcKey: key,
            targetSizePx: targetSizePx,
            fit: fit,
            asyncAllowed: asyncAllowed && !NveImageDecoder.isTinyEncoded(data),
            onDecoded: onDecoded
        ) { maxEdge in
            NveImageDecoder.decodeEncodedData(data, targetSizePx: targetSizePx, fit: fit, maxEdgePx: maxEdge)
        }
    }

    public static func decodeImage(from source: String) -> CGImage? {
        NveImageDecoder.decode(from: source, targetSizePx: .zero, fit: .none_)?.image
    }

    // MARK: - Internal O(1) Doubly-Linked LRU & Async Pool

    private static func cacheKey(srcKey: String, bucketPx: Int) -> String {
        bucketPx == 0 ? srcKey : "\(srcKey)#b\(bucketPx)"
    }

    /// Shared lookup → sync decode or async enqueue path. `decode` receives the explicit max edge
    /// (`nil` until natural dimensions are known) so the inserted bucket equals the looked-up one.
    private func resolve(
        srcKey: String,
        targetSizePx: CGSize,
        fit: NveImageFit,
        asyncAllowed: Bool,
        onDecoded: (@Sendable () -> Void)?,
        decode: @escaping @Sendable (Int?) -> NveDecodedImage?
    ) -> NveDecodedImage? {
        let lookup = lookupBest(srcKey: srcKey, targetSizePx: targetSizePx, fit: fit)
        if let hit = lookup.hit {
            return hit
        }
        guard asyncAllowed, let onDecoded else {
            guard let decoded = decode(lookup.explicitEdge) else { return lookup.placeholder }
            lock.lock()
            decodeCountValue &+= 1
            _ = insertLocked(srcKey: srcKey, decoded: decoded)
            lock.unlock()
            return decoded
        }
        enqueueAsync(srcKey: srcKey, lookup: lookup, decode: decode, onDecoded: onDecoded)
        return lookup.placeholder
    }

    private struct Lookup {
        var hit: NveDecodedImage?
        var placeholder: NveDecodedImage?
        let generation: UInt64
        let neededBucket: Int
        /// Explicit decode max edge once natural dimensions are known (`0` = natural size).
        let explicitEdge: Int?
    }

    /// Needed bucket: aspect-aware `computeBucket` once natural dimensions are known (identical
    /// to what the decoder inserts), else the target's max edge until the first decode lands.
    private func neededBucketLocked(srcKey: String, targetSizePx: CGSize, fit: NveImageFit) -> (Int, Int?) {
        if let natural = dimensions[srcKey] {
            let bucket = NveImageDecoder.computeBucket(naturalSize: natural, targetSizePx: targetSizePx, fit: fit)
            return (bucket, bucket)
        }
        if fit == .none_ || targetSizePx.width <= 0 || targetSizePx.height <= 0 {
            return (0, nil)
        }
        return (NveImageDecoder.quantizeBucket(Int(ceil(max(targetSizePx.width, targetSizePx.height)))), nil)
    }

    private func lookupBest(srcKey: String, targetSizePx: CGSize, fit: NveImageFit) -> Lookup {
        lock.lock()
        defer { lock.unlock() }
        let (neededBucket, explicitEdge) = neededBucketLocked(srcKey: srcKey, targetSizePx: targetSizePx, fit: fit)
        var result = Lookup(generation: generation, neededBucket: neededBucket, explicitEdge: explicitEdge)
        let (hit, placeholder) = lookupBestLocked(srcKey: srcKey, neededBucket: neededBucket)
        result.hit = hit
        result.placeholder = placeholder
        return result
    }

    private func lookupBestLocked(
        srcKey: String,
        neededBucket: Int
    ) -> (hit: NveDecodedImage?, placeholder: NveDecodedImage?) {
        guard let buckets = bySrc[srcKey], !buckets.isEmpty else {
            return (nil, nil)
        }
        if buckets.contains(0), let node = touchLocked(key: Self.cacheKey(srcKey: srcKey, bucketPx: 0)) {
            return (node.decoded, nil)
        }
        if neededBucket == 0 {
            if let maxB = buckets.max(),
               let node = touchLocked(key: Self.cacheKey(srcKey: srcKey, bucketPx: maxB))
            {
                return (nil, node.decoded)
            }
            return (nil, nil)
        }
        if buckets.contains(neededBucket),
           let node = touchLocked(key: Self.cacheKey(srcKey: srcKey, bucketPx: neededBucket))
        {
            node.oversized = false
            return (node.decoded, nil)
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
            return (node.decoded, nil)
        }
        if let b = bestOver, let node = touchLocked(key: Self.cacheKey(srcKey: srcKey, bucketPx: b)) {
            // Oversized: draw it now, but decode the right size (it is evicted first under pressure).
            node.oversized = true
            return (nil, node.decoded)
        }
        if let b = bestPh, let node = touchLocked(key: Self.cacheKey(srcKey: srcKey, bucketPx: b)) {
            return (nil, node.decoded)
        }
        return (nil, nil)
    }

    private func enqueueAsync(
        srcKey: String,
        lookup: Lookup,
        decode: @escaping @Sendable (Int?) -> NveDecodedImage?,
        onDecoded: @escaping @Sendable () -> Void
    ) {
        // Until natural dimensions are known every request shares one decode (which reveals them),
        // instead of keying by an aspect-blind guess the decoder would not insert.
        let explicitEdge = lookup.explicitEdge
        let inflightKey = Self.cacheKey(srcKey: srcKey, bucketPx: explicitEdge == nil ? -1 : lookup.neededBucket)
        let expectedGen = lookup.generation
        lock.lock()
        if generation != expectedGen {
            lock.unlock()
            onDecoded()  // purged since the lookup: repaint to request under the new generation
            return
        }
        let alreadyOwned = inFlight[inflightKey].map { $0 >= expectedGen } ?? false
        if alreadyOwned || pendingJobs >= Self.maxPendingJobs {
            lock.unlock()
            return  // a queued/decoding job (or one freeing a slot) wakes this immediate-mode host
        }
        inFlight[inflightKey] = expectedGen
        pendingJobs += 1
        lock.unlock()

        decodeQueue.addOperation { [weak self] in
            guard let self else { return }
            self.lock.lock()
            let stillCurrent = self.generation == expectedGen
            self.lock.unlock()
            let decoded = stillCurrent ? decode(explicitEdge) : nil

            var repaint = false
            self.lock.lock()
            if self.inFlight[inflightKey] == expectedGen {
                self.inFlight.removeValue(forKey: inflightKey)
            }
            self.pendingJobs = max(0, self.pendingJobs - 1)
            if self.generation != expectedGen {
                repaint = true  // fenced by a purge: one repaint re-requests under the new generation
            } else if let decoded {
                self.decodeCountValue &+= 1
                // Wake only when the image became resident: an over-budget result would otherwise
                // repaint, miss, and re-decode forever.
                repaint = self.insertLocked(srcKey: srcKey, decoded: decoded)
            }
            self.lock.unlock()
            if repaint {
                onDecoded()
            }
        }
    }

    private func recordDimensionsLocked(srcKey: String, natural: CGSize) {
        guard natural.width > 0, natural.height > 0 else { return }
        if dimensions.updateValue(natural, forKey: srcKey) == nil {
            dimensionOrder.append(srcKey)
            if dimensionOrder.count > Self.maxDimensionEntries {
                dimensions.removeValue(forKey: dimensionOrder.removeFirst())
            }
        }
    }

    /// Returns `true` when `decoded` became resident (`false` when it exceeds `maxBytes`).
    private func insertLocked(srcKey: String, decoded: NveDecodedImage) -> Bool {
        let effBucket = decoded.isNaturalSize ? 0 : decoded.bucketPx
        let key = Self.cacheKey(srcKey: srcKey, bucketPx: effBucket)
        let bytes = decoded.byteCount
        recordDimensionsLocked(srcKey: srcKey, natural: decoded.naturalSize)
        if let existing = nodes[key] {
            removeNodeLocked(existing)
        }
        guard bytes <= maxBytes else { return false }
        while nodes.count >= maxEntries || totalBytesStored + bytes > maxBytes {
            guard let oldest = tail else { break }
            removeNodeLocked(oldest)
        }
        let node = LruNode(key: key, srcKey: srcKey, bucketPx: effBucket, decoded: decoded, byteCount: bytes)
        pushFrontLocked(node)
        nodes[key] = node
        bySrc[srcKey, default: []].insert(effBucket)
        totalBytesStored += bytes
        return true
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
        source.setEventHandler { [weak self, weak source] in
            guard let self, let source else { return }
            let data = source.data
            if data.contains(.critical) {
                self.trimMemory(.critical)
            } else if data.contains(.warning) {
                self.trimMemory(.moderate)
            }
        }
        pressureSource = source
        source.resume()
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
