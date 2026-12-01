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

    private let lock = NSLock()
    public let maxEntries: Int
    public let maxBytes: Int

    private let lru = NveImageLru()
    private let nativeBridge: NveNativeImageCacheBridge?
    private var generation: UInt64 = 1
    /// Newest generation queued or decoding per `(srcKey, bucket)`: requests dedup only against
    /// same-or-newer generations and a finishing job releases the key only if it still owns it,
    /// so a stale pre-`.critical` worker never swallows a post-trim request.
    private var inFlight: [String: UInt64] = [:]
    private var pendingJobs: Int = 0
    private var decodeCountValue: UInt64 = 0
    /// Bounded FIFO natural-size metadata (`srcKey -> oriented natural size`), mirroring Rust's
    /// `dimensions` table so lookups compute the same aspect-aware bucket the decoder inserts.
    /// `.zero` marks inline bytes whose header is unreadable (not re-read on every request).
    private var dimensions: [String: CGSize] = [:]
    private var dimensionOrder: [String] = []
    /// Request keys whose decode failed (unreadable source, or a buffer that never fits even at the
    /// clamped bucket), with the `clock` time: not decoded again on every repaint, only after
    /// `failedDecodeRetry`. Cleared by every purge.
    private var failed: [String: TimeInterval] = [:]
    /// Repaint callbacks of requests that found the queue full; woken as capacity frees up.
    private var parked: [@Sendable () -> Void] = []
    /// Time source of the failure backoff and of the wake that retries it (tests inject one).
    private let clock: any NveImageCacheClock
    /// Request keys with a retry wake scheduled for the end of their backoff (one per key).
    private var retryWakes: Set<String> = []
    /// Decodes running now (`pendingJobs` counts queued + running).
    private var runningJobs = 0
    private static let failedDecodeRetry = TimeInterval(NveImageCachePolicy.failedDecodeRetryMs) / 1000
    private static let maxFailedEntries = 256
    private static let maxParked = 1024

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
        observeSystemPressure: Bool = true,
        clock: any NveImageCacheClock = NveSystemImageCacheClock()
    ) {
        self.maxEntries = max(1, maxEntries)
        self.maxBytes = max(1, maxBytes)
        self.nativeBridge = NveNativeImageCacheBridge(maxEntries: self.maxEntries, maxBytes: self.maxBytes)
        self.clock = clock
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
        return lru.count
    }

    public var totalBytes: Int {
        lock.lock()
        defer { lock.unlock() }
        return lru.totalBytes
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
        return lru.contains(key: key)
    }

    /// Blocks until all queued/in-flight decodes completed and delivered their repaint callbacks
    /// (callbacks run inside the decode operation). Fails at once while decodes are held with
    /// queued ones (they could never start); running decodes are awaited.
    public func drain() {
        let queued = lock.withLock { pendingJobs - runningJobs }
        precondition(!(decodeQueue.isSuspended && queued > 0), "drain() with held decodes and queued jobs would never return")
        decodeQueue.waitUntilAllOperationsAreFinished()
    }

    /// Holds (`true`) or releases (`false`) queued decodes: none starts while held, so tests can
    /// fill the queue or land a purge before a decode runs. Running decodes finish.
    public func holdDecodes(_ held: Bool) {
        decodeQueue.isSuspended = held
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
            lru.trim(toBytes: maxBytes / 2)
        case .background:
            #if os(macOS)
            lru.trim(toBytes: maxBytes / 4)
            #else
            lru.trim(toBytes: 0)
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
        if let retryAt = lookup.retryAt {
            if let onDecoded {
                scheduleRetryWake(requestKey: lookup.requestKey, at: retryAt, onDecoded)
            }
            return lookup.placeholder
        }
        guard asyncAllowed, let onDecoded else {
            let decoded = decode(lookup.explicitEdge)
            lock.lock()
            defer { lock.unlock() }
            guard let decoded else {
                recordFailureLocked(lookup.requestKey)
                return lookup.placeholder
            }
            decodeCountValue &+= 1
            if !insertLocked(srcKey: srcKey, decoded: decoded) {
                recordFailureLocked(lookup.requestKey)
            }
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
        /// In-flight / failure key: the needed bucket, or a shared key until dimensions are known.
        let requestKey: String
        /// Inside a failure backoff: the clock time it ends.
        var retryAt: TimeInterval?
    }

    /// Repaints (and so retries) a failed image once its backoff ends, even if nothing else redraws.
    private func scheduleRetryWake(requestKey: String, at: TimeInterval, _ onDecoded: @escaping @Sendable () -> Void) {
        guard lock.withLock({ retryWakes.insert(requestKey).inserted }) else { return }
        clock.schedule(at: at) { [weak self] in
            guard let self else { return }
            _ = self.lock.withLock { self.retryWakes.remove(requestKey) }
            onDecoded()
        }
    }

    private func recordFailureLocked(_ requestKey: String) {
        if failed.count >= Self.maxFailedEntries { failed.removeAll(keepingCapacity: true) }
        failed[requestKey] = clock.now()
    }

    private func failureRetryAtLocked(_ requestKey: String) -> TimeInterval? {
        guard let at = failed[requestKey], clock.now() < at + Self.failedDecodeRetry else { return nil }
        return at + Self.failedDecodeRetry
    }

    /// Needed bucket: aspect-aware `computeBucket` once natural dimensions are known (identical
    /// to what the decoder inserts), else the target's max edge until the first decode lands.
    private func neededBucketLocked(srcKey: String, targetSizePx: CGSize, fit: NveImageFit) -> (Int, Int?) {
        if let natural = dimensions[srcKey], natural.width > 0 {
            let bucket = NveImageDecoder.clampBucketToBudget(
                naturalSize: natural,
                bucket: NveImageDecoder.computeBucket(naturalSize: natural, targetSizePx: targetSizePx, fit: fit),
                maxBytes: maxBytes
            )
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
        // Until natural dimensions are known every request shares one decode (which reveals them),
        // instead of keying by an aspect-blind guess the decoder would not insert.
        let requestKey = Self.cacheKey(srcKey: srcKey, bucketPx: explicitEdge == nil ? -1 : neededBucket)
        var result = Lookup(
            generation: generation, neededBucket: neededBucket, explicitEdge: explicitEdge, requestKey: requestKey
        )
        result.retryAt = failureRetryAtLocked(requestKey)
        let (hit, placeholder) = lookupBestLocked(srcKey: srcKey, neededBucket: neededBucket)
        result.hit = hit
        result.placeholder = placeholder
        return result
    }

    private func lookupBestLocked(
        srcKey: String,
        neededBucket: Int
    ) -> (hit: NveDecodedImage?, placeholder: NveDecodedImage?) {
        guard let buckets = lru.buckets(of: srcKey), !buckets.isEmpty else {
            return (nil, nil)
        }
        if buckets.contains(0), let node = lru.touch(key: Self.cacheKey(srcKey: srcKey, bucketPx: 0)) {
            return (node.decoded, nil)
        }
        if neededBucket == 0 {
            if let maxB = buckets.max(),
               let node = lru.touch(key: Self.cacheKey(srcKey: srcKey, bucketPx: maxB))
            {
                return (nil, node.decoded)
            }
            return (nil, nil)
        }
        if buckets.contains(neededBucket),
           let node = lru.touch(key: Self.cacheKey(srcKey: srcKey, bucketPx: neededBucket))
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
        if let b = bestHyst, let node = lru.touch(key: Self.cacheKey(srcKey: srcKey, bucketPx: b)) {
            node.oversized = false
            return (node.decoded, nil)
        }
        if let b = bestOver, let node = lru.touch(key: Self.cacheKey(srcKey: srcKey, bucketPx: b)) {
            // Oversized: draw it now, but decode the right size (it is evicted first under pressure).
            node.oversized = true
            return (nil, node.decoded)
        }
        if let b = bestPh, let node = lru.touch(key: Self.cacheKey(srcKey: srcKey, bucketPx: b)) {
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
        let explicitEdge = lookup.explicitEdge
        let inflightKey = lookup.requestKey
        let expectedGen = lookup.generation
        lock.lock()
        if generation != expectedGen {
            lock.unlock()
            onDecoded()  // purged since the lookup: repaint to request under the new generation
            return
        }
        if inFlight[inflightKey].map({ $0 >= expectedGen }) ?? false {
            lock.unlock()
            return  // the queued/decoding job for this key wakes the host when it lands
        }
        if pendingJobs >= Self.maxPendingJobs {
            // Park the repaint: a finishing job need not wake the host (it may fail or be over
            // budget), so capacity freeing up wakes parked requests explicitly.
            if parked.count >= Self.maxParked { parked.removeFirst() }
            parked.append(onDecoded)
            lock.unlock()
            return
        }
        inFlight[inflightKey] = expectedGen
        pendingJobs += 1
        lock.unlock()

        decodeQueue.addOperation { [weak self] in
            // No strong reference while decoding: a released cache deallocates at once.
            let started: Bool? = self.map { c in
                c.lock.lock(); defer { c.lock.unlock() }
                c.runningJobs += 1
                return c.generation == expectedGen
            }
            guard let stillCurrent = started else { return }
            let decoded = stillCurrent ? decode(explicitEdge) : nil
            guard let self else { return }

            var repaint = false
            self.lock.lock()
            if self.inFlight[inflightKey] == expectedGen {
                self.inFlight.removeValue(forKey: inflightKey)
            }
            self.pendingJobs = max(0, self.pendingJobs - 1)
            self.runningJobs -= 1
            if self.generation != expectedGen {
                repaint = true  // fenced by a purge: one repaint re-requests under the new generation
            } else if let decoded {
                self.decodeCountValue &+= 1
                // Resident: repaint to draw it. Over budget: its natural size is now known, so the
                // repaint requests a bucket clamped to the budget; the rejected key is recorded.
                if !self.insertLocked(srcKey: srcKey, decoded: decoded) {
                    self.recordFailureLocked(inflightKey)
                }
                repaint = true
            } else {
                // Failed: repaint so a placeholder turns into the failure state; that lookup
                // schedules the wake that retries it once the backoff ends.
                self.recordFailureLocked(inflightKey)
                repaint = true
            }
            let free = Self.maxPendingJobs - self.pendingJobs
            let wake = self.pendingJobs == 0 ? self.parked.count : min(self.parked.count, free)
            let woken = Array(self.parked.suffix(wake))
            self.parked.removeLast(wake)
            self.lock.unlock()
            if repaint {
                onDecoded()
            }
            woken.forEach { $0() }
        }
    }

    private func recordDimensionsLocked(srcKey: String, natural: CGSize) {
        let readable = natural.width > 0 && natural.height > 0
        if !readable && dimensions[srcKey] != nil { return }
        if dimensions.updateValue(readable ? natural : .zero, forKey: srcKey) == nil {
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
        recordDimensionsLocked(srcKey: srcKey, natural: decoded.naturalSize)
        return lru.insert(
            key: key, srcKey: srcKey, bucketPx: effBucket, decoded: decoded, byteCount: decoded.byteCount,
            maxEntries: maxEntries, maxBytes: maxBytes
        )
    }

    private func clearLocked(bumpGeneration: Bool) {
        if bumpGeneration { generation &+= 1 }
        failed.removeAll(keepingCapacity: false)
        lru.removeAll()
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
