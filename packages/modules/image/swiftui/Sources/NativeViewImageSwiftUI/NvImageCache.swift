import CNvAbi
import CoreGraphics
import Foundation
import NativeViewAppleImageCore
import NativeViewHost
import NativeViewImageApple
import NativeViewMediaFit

/// Monotonic time source of `NvImageCache`'s failed-decode backoff and of the wake that retries
/// a failed image once that backoff ends. Tests inject a manual clock instead of sleeping.
public protocol NvImageCacheClock: Sendable {
    func now() -> TimeInterval
    func schedule(at deadline: TimeInterval, _ fire: @escaping @Sendable () -> Void)
}

/// Default clock backed by system uptime and GCD utility timers.
public struct NvSystemImageCacheClock: NvImageCacheClock {
    public init() {}
    public func now() -> TimeInterval { ProcessInfo.processInfo.systemUptime }
    public func schedule(at deadline: TimeInterval, _ fire: @escaping @Sendable () -> Void) {
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + max(0, deadline - now()), execute: fire)
    }
}

/// ABI-generated OS memory pressure severity (`NvMemoryPressureLevel` from `CNvAbi`).
public typealias NvMemoryPressureLevel = CNvAbi.NvMemoryPressureLevel

public extension CNvAbi.NvMemoryPressureLevel {
    static var moderate: Self { NV_MEMORY_PRESSURE_MODERATE }
    static var background: Self { NV_MEMORY_PRESSURE_BACKGROUND }
    static var critical: Self { NV_MEMORY_PRESSURE_CRITICAL }
}

public struct NvDecodedImage: Sendable {
    public let image: CGImage
    public let naturalSize: CGSize
    public let bucketPx: Int
    public let isNaturalSize: Bool

    public var byteCount: Int { max(1, image.bytesPerRow * image.height) }

    public init(image: CGImage, naturalSize: CGSize, bucketPx: Int, isNaturalSize: Bool) {
        self.image = image
        self.naturalSize = naturalSize
        self.bucketPx = bucketPx
        self.isNaturalSize = isNaturalSize
    }
}

/// CoreGraphics bridge over `NativeViewMediaFit.NvImagePlacement` computing clipped + unclipped draw rects.
public struct NvImageDrawRect: Equatable, Sendable {
    public let sourceRect: CGRect
    public let destRect: CGRect
    public let drawRect: CGRect

    public static func compute(
        destination: CGRect,
        imageSize: CGSize,
        fit: NativeViewMediaFit.NvImageFit
    ) -> NvImageDrawRect? {
        guard destination.width > 0, destination.height > 0,
              imageSize.width > 0, imageSize.height > 0,
              let unclipped = NativeViewMediaFit.NvImagePlacement.unclippedDestRect(
                  dstW: Float(destination.width),
                  dstH: Float(destination.height),
                  natW: Float(imageSize.width),
                  natH: Float(imageSize.height),
                  fit: fit
              ),
              let placed = NativeViewMediaFit.NvImagePlacement.compute(
                  dstX: Float(destination.minX),
                  dstY: Float(destination.minY),
                  dstW: Float(destination.width),
                  dstH: Float(destination.height),
                  imgW: UInt32(clamping: Int(imageSize.width.rounded())),
                  imgH: UInt32(clamping: Int(imageSize.height.rounded())),
                  fit: fit
              )
        else { return nil }
        let drawRect = CGRect(
            x: destination.minX + CGFloat(unclipped.x),
            y: destination.minY + CGFloat(unclipped.y),
            width: CGFloat(unclipped.w),
            height: CGFloat(unclipped.h)
        )
        return NvImageDrawRect(
            sourceRect: CGRect(
                x: CGFloat(placed.srcX), y: CGFloat(placed.srcY),
                width: CGFloat(placed.srcW), height: CGFloat(placed.srcH)
            ),
            destRect: CGRect(
                x: CGFloat(placed.dstX), y: CGFloat(placed.dstY),
                width: CGFloat(placed.dstW), height: CGFloat(placed.dstH)
            ),
            drawRect: drawRect
        )
    }
}

private func coreFit(_ fit: NativeViewMediaFit.NvImageFit) -> NvAppleImageFit {
    switch fit {
    case .cover: return NV_APPLE_IMAGE_FIT_COVER
    case .contain: return NV_APPLE_IMAGE_FIT_CONTAIN
    case .fill: return NV_APPLE_IMAGE_FIT_FILL
    case .none_: return NV_APPLE_IMAGE_FIT_NONE
    case .scaleDown: return NV_APPLE_IMAGE_FIT_SCALE_DOWN
    }
}

private func takeDecoded(_ d: NvAppleDecodedImage) -> NvDecodedImage? {
    guard let cg = d.image?.takeRetainedValue() else { return nil }
    return NvDecodedImage(image: cg, naturalSize: d.natural_size, bucketPx: Int(d.bucket_px), isNaturalSize: d.is_natural_size)
}

/// Thin Swift facade over `NativeViewAppleImageCore`'s unified ImageIO decoder and bucket policy.
public enum NvImageDecoder {
    public static let maxImageDimension: Int = Int(NV_APPLE_IMAGE_MAX_DIMENSION)
    public static let maxRawRgbaBytes: Int = Int(NV_APPLE_IMAGE_MAX_RAW_RGBA_BYTES)
    public static let smallIconNaturalThresholdPx: Int = NvImageCachePolicy.smallIconNaturalThresholdPx
    public static let syncInlineDecodeMaxBytes: Int = NvImageCachePolicy.syncInlineDecodeMaxBytes
    public static let decodeBuckets: [Int] = NvImageCachePolicy.imageDecodeBuckets
    public static let maxImageUrlBytes: Int = NvImageCachePolicy.maxImageUrlBytes

    public static func quantizeBucket(_ px: Int) -> Int {
        px > 0 ? Int(nv_apple_image_quantize_bucket(UInt32(clamping: px))) : 0
    }

    public static func clampBucketToBudget(naturalSize: CGSize, bucket: Int, maxBytes: Int) -> Int {
        Int(nv_apple_image_clamp_bucket_to_budget(naturalSize, UInt16(clamping: max(0, bucket)), max(0, maxBytes)))
    }

    public static func computeBucket(naturalSize: CGSize, targetSizePx: CGSize, fit: NativeViewMediaFit.NvImageFit) -> Int {
        Int(nv_apple_image_compute_target_bucket(naturalSize, targetSizePx, coreFit(fit)))
    }

    public static func isTinyInlineSource(_ source: String) -> Bool {
        source.utf8CString.withUnsafeBufferPointer { buf in
            nv_apple_image_is_tiny_inline_source(buf.baseAddress, max(0, buf.count - 1))
        }
    }

    public static func isTinyEncoded(_ data: Data) -> Bool {
        data.withUnsafeBytes { raw in
            nv_apple_image_is_tiny_encoded(raw.bindMemory(to: UInt8.self).baseAddress, data.count)
        }
    }

    public static func encodedNaturalSize(_ data: Data) -> CGSize {
        data.withUnsafeBytes { raw in
            nv_apple_image_encoded_natural_size(raw.bindMemory(to: UInt8.self).baseAddress, data.count)
        }
    }

    public static func decode(
        from source: String,
        targetSizePx: CGSize = .zero,
        fit: NativeViewMediaFit.NvImageFit = .contain,
        maxEdgePx: Int? = nil
    ) -> NvDecodedImage? {
        var out = NvAppleDecodedImage()
        let ok = source.utf8CString.withUnsafeBufferPointer { buf in
            nv_apple_image_decode_source(
                buf.baseAddress, max(0, buf.count - 1), targetSizePx, coreFit(fit),
                maxEdgePx.map { Int32(clamping: $0) } ?? -1, &out
            )
        }
        return ok ? takeDecoded(out) : nil
    }

    public static func decodeEncodedData(
        _ data: Data,
        targetSizePx: CGSize = .zero,
        fit: NativeViewMediaFit.NvImageFit = .contain,
        maxEdgePx: Int? = nil
    ) -> NvDecodedImage? {
        var out = NvAppleDecodedImage()
        let ok = data.withUnsafeBytes { raw in
            nv_apple_image_decode_data(
                raw.bindMemory(to: UInt8.self).baseAddress, data.count, targetSizePx, coreFit(fit),
                maxEdgePx.map { Int32(clamping: $0) } ?? -1, &out
            )
        }
        return ok ? takeDecoded(out) : nil
    }

    public static func decodeRawRgba(data: Data, width: Int, height: Int) -> CGImage? {
        guard width > 0, height > 0 else { return nil }
        return data.withUnsafeBytes { raw in
            nv_apple_image_create_raw_rgba(
                raw.bindMemory(to: UInt8.self).baseAddress, data.count,
                UInt32(clamping: width), UInt32(clamping: height)
            )
        }
    }
}

private final class ReadyBox {
    let cb: @Sendable () -> Void
    init(_ cb: @escaping @Sendable () -> Void) { self.cb = cb }
}

private final class ClockBox {
    let clock: any NvImageCacheClock
    init(_ clock: any NvImageCacheClock) { self.clock = clock }
}

private struct SendablePtr: @unchecked Sendable {
    let ptr: UnsafeMutableRawPointer?
}

private func readyTrampoline(
    _ ctx: UnsafeMutableRawPointer?,
    _ status: NvAppleImageReadyStatus,
    _ img: UnsafePointer<NvAppleDecodedImage>?
) {
    guard let ctx else { return }
    _ = status
    _ = img
    Unmanaged<ReadyBox>.fromOpaque(ctx).takeUnretainedValue().cb()
}

private func destroyReadyBox(_ ctx: UnsafeMutableRawPointer?) {
    guard let ctx else { return }
    Unmanaged<ReadyBox>.fromOpaque(ctx).release()
}

private func clockNowTrampoline(_ ctx: UnsafeMutableRawPointer?) -> Double {
    guard let ctx else { return ProcessInfo.processInfo.systemUptime }
    return Unmanaged<ClockBox>.fromOpaque(ctx).takeUnretainedValue().clock.now()
}

private func clockScheduleTrampoline(
    _ ctx: UnsafeMutableRawPointer?,
    _ deadline: Double,
    _ fire: @convention(c) (UnsafeMutableRawPointer?) -> Void,
    _ fireCtx: UnsafeMutableRawPointer?
) {
    guard let ctx else { return }
    let box = Unmanaged<ClockBox>.fromOpaque(ctx).takeUnretainedValue()
    let raw = SendablePtr(ptr: fireCtx)
    box.clock.schedule(at: deadline) { fire(raw.ptr) }
}

private func destroyClockBox(_ ctx: UnsafeMutableRawPointer?) {
    guard let ctx else { return }
    Unmanaged<ClockBox>.fromOpaque(ctx).release()
}

/// Thin Swift wrapper over the canonical ARC Objective-C `NvAppleImageCacheCore` in `NativeViewAppleImageCore`.
public final class NvImageCache: @unchecked Sendable {
    public static let shared = NvImageCache()
    public static let maxImageDimension: Int = NvImageDecoder.maxImageDimension
    public static let maxRawRgbaBytes: Int = NvImageDecoder.maxRawRgbaBytes
    public static let defaultMaxBytes: Int = Int(nv_apple_image_cache_default_max_bytes())
    public static let maxPendingDecodeJobs: Int = NvImageCachePolicy.maxPendingDecodeJobs
    public static let failedDecodeRetryMs: Int = NvImageCachePolicy.failedDecodeRetryMs

    public let maxEntries: Int
    public let maxBytes: Int
    private let handle: OpaquePointer

    public init(
        maxEntries: Int = 128,
        maxBytes: Int = NvImageCache.defaultMaxBytes,
        observeSystemPressure: Bool = true,
        clock: any NvImageCacheClock = NvSystemImageCacheClock()
    ) {
        self.maxEntries = max(1, maxEntries)
        self.maxBytes = max(1, maxBytes)
        var cfg = NvAppleImageCacheConfig()
        cfg.max_entries = self.maxEntries
        cfg.max_bytes = self.maxBytes
        cfg.observe_system_pressure = observeSystemPressure
        cfg.register_global = false
        if !(clock is NvSystemImageCacheClock) {
            cfg.clock_now = clockNowTrampoline
            cfg.clock_schedule = clockScheduleTrampoline
            cfg.clock_ctx = Unmanaged.passRetained(ClockBox(clock)).toOpaque()
            cfg.clock_destroy = destroyClockBox
        }
        self.handle = nv_apple_image_cache_create(&cfg)
    }

    deinit { nv_apple_image_cache_destroy(handle) }

    public var count: Int { Int(nv_apple_image_cache_stats(handle).count) }
    public var totalBytes: Int { Int(nv_apple_image_cache_stats(handle).total_bytes) }
    public var decodeCount: UInt64 { nv_apple_image_cache_stats(handle).decode_count }
    public var currentGeneration: UInt64 { nv_apple_image_cache_stats(handle).generation }

    public func contains(key: String) -> Bool {
        key.utf8CString.withUnsafeBufferPointer { buf in
            nv_apple_image_cache_contains(handle, buf.baseAddress, max(0, buf.count - 1))
        }
    }

    public func drain() {
        precondition(
            nv_apple_image_cache_drain(handle),
            "drain() with held decodes and queued jobs would never return"
        )
    }

    public func holdDecodes(_ held: Bool) { nv_apple_image_cache_set_held(handle, held) }
    public func clear() { nv_apple_image_cache_clear(handle) }

    public func trimMemory(_ level: NvMemoryPressureLevel) {
        let coreLevel: NvAppleMemoryPressureLevel = switch level {
        case NV_MEMORY_PRESSURE_MODERATE: NV_APPLE_MEMORY_PRESSURE_MODERATE
        case NV_MEMORY_PRESSURE_BACKGROUND: NV_APPLE_MEMORY_PRESSURE_BACKGROUND
        default: NV_APPLE_MEMORY_PRESSURE_CRITICAL
        }
        nv_apple_image_cache_trim(handle, coreLevel)
    }

    public func image(for source: String) -> CGImage? {
        guard !source.isEmpty else { return nil }
        return decodedImage(for: source, targetSizePx: .zero, fit: .none_, asyncAllowed: false)?.image
    }

    public func image(encoded bytes: [UInt8], key: String) -> CGImage? {
        guard !bytes.isEmpty else { return nil }
        return decodedImage(encoded: bytes, key: key, targetSizePx: .zero, fit: .none_, asyncAllowed: false)?.image
    }

    public func decodedImage(
        for source: String,
        targetSizePx: CGSize,
        fit: NativeViewMediaFit.NvImageFit,
        asyncAllowed: Bool = true,
        onDecoded: (@Sendable () -> Void)? = nil
    ) -> NvDecodedImage? {
        guard !source.isEmpty else { return nil }
        let box = (asyncAllowed && onDecoded != nil) ? Unmanaged.passRetained(ReadyBox(onDecoded!)).toOpaque() : nil
        var out = NvAppleDecodedImage()
        let readyFn: NvAppleImageReadyFn = readyTrampoline
        let destroyFn: NvAppleImageCtxDestroyFn = destroyReadyBox
        let hit = source.utf8CString.withUnsafeBufferPointer { buf in
            nv_apple_image_cache_lookup_or_load_source(
                handle, buf.baseAddress, max(0, buf.count - 1), targetSizePx, coreFit(fit),
                asyncAllowed && box != nil,
                box != nil ? readyFn : nil,
                box,
                box != nil ? destroyFn : nil,
                &out
            )
        }
        return hit ? takeDecoded(out) : nil
    }

    public func decodedImage(
        encoded bytes: [UInt8],
        key: String,
        targetSizePx: CGSize,
        fit: NativeViewMediaFit.NvImageFit,
        asyncAllowed: Bool = true,
        onDecoded: (@Sendable () -> Void)? = nil
    ) -> NvDecodedImage? {
        guard !bytes.isEmpty, !key.isEmpty else { return nil }
        let box = (asyncAllowed && onDecoded != nil) ? Unmanaged.passRetained(ReadyBox(onDecoded!)).toOpaque() : nil
        var out = NvAppleDecodedImage()
        let readyFn: NvAppleImageReadyFn = readyTrampoline
        let destroyFn: NvAppleImageCtxDestroyFn = destroyReadyBox
        let hit = key.utf8CString.withUnsafeBufferPointer { kbuf in
            bytes.withUnsafeBufferPointer { bbuf in
                nv_apple_image_cache_lookup_or_load_encoded(
                    handle, kbuf.baseAddress, max(0, kbuf.count - 1), bbuf.baseAddress, bytes.count,
                    targetSizePx, coreFit(fit),
                    asyncAllowed && box != nil,
                    box != nil ? readyFn : nil,
                    box,
                    box != nil ? destroyFn : nil,
                    &out
                )
            }
        }
        return hit ? takeDecoded(out) : nil
    }

    public static func decodeImage(from source: String) -> CGImage? {
        NvImageDecoder.decode(from: source, targetSizePx: .zero, fit: .none_)?.image
    }
}
