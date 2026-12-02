import CoreGraphics
import Foundation
import NveAppleCore
import NveHost

/// Monotonic time source of `NveImageCache`'s failed-decode backoff and of the wake that retries
/// a failed image once that backoff ends. Tests inject a manual clock instead of sleeping.
public protocol NveImageCacheClock: Sendable {
    func now() -> TimeInterval
    func schedule(at deadline: TimeInterval, _ fire: @escaping @Sendable () -> Void)
}

/// Default clock backed by system uptime and GCD utility timers.
public struct NveSystemImageCacheClock: NveImageCacheClock {
    public init() {}
    public func now() -> TimeInterval { ProcessInfo.processInfo.systemUptime }
    public func schedule(at deadline: TimeInterval, _ fire: @escaping @Sendable () -> Void) {
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + max(0, deadline - now()), execute: fire)
    }
}

public enum NveMemoryPressureLevel: UInt8, Equatable, Sendable {
    case moderate = 1
    case background = 2
    case critical = 3
}

public struct NveDecodedImage: Sendable {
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

public struct NveImagePlacement: Equatable, Sendable {
    public let sourceRect: CGRect
    public let destRect: CGRect
    public let drawRect: CGRect

    public static func compute(destination: CGRect, imageSize: CGSize, fit: NveImageFit) -> NveImagePlacement? {
        guard destination.width > 0, destination.height > 0, imageSize.width > 0, imageSize.height > 0 else { return nil }
        let (iw, ih, dw, dh) = (imageSize.width, imageSize.height, destination.width, destination.height)
        let resolved: NveImageFit = fit == .scaleDown ? (iw > dw || ih > dh ? .contain : .none_) : fit
        switch resolved {
        case .fill:
            return NveImagePlacement(sourceRect: CGRect(x: 0, y: 0, width: iw, height: ih), destRect: destination, drawRect: destination)
        case .contain:
            let s = min(dw / iw, dh / ih)
            let (ow, oh) = (max(0, iw * s), max(0, ih * s))
            let r = CGRect(x: destination.minX + (dw - ow) * 0.5, y: destination.minY + (dh - oh) * 0.5, width: ow, height: oh)
            return NveImagePlacement(sourceRect: CGRect(x: 0, y: 0, width: iw, height: ih), destRect: r, drawRect: r)
        case .cover:
            let s = max(dw / iw, dh / ih)
            let (sw, sh) = (min(max(0, dw / s), iw), min(max(0, dh / s), ih))
            let (kw, kh) = (iw * s, ih * s)
            let dr = CGRect(x: destination.minX + (dw - kw) * 0.5, y: destination.minY + (dh - kh) * 0.5, width: kw, height: kh)
            return NveImagePlacement(sourceRect: CGRect(x: (iw - sw) * 0.5, y: (ih - sh) * 0.5, width: sw, height: sh), destRect: destination, drawRect: dr)
        case .none_, .scaleDown:
            let (ux, uy) = (destination.minX + (dw - iw) * 0.5, destination.minY + (dh - ih) * 0.5)
            let (x0, y0) = (max(ux, destination.minX), max(uy, destination.minY))
            let (x1, y1) = (min(ux + iw, destination.maxX), min(uy + ih, destination.maxY))
            let (vw, vh) = (x1 - x0, y1 - y0)
            guard vw > 0, vh > 0 else { return nil }
            return NveImagePlacement(
                sourceRect: CGRect(x: min(max(0, x0 - ux), iw), y: min(max(0, y0 - uy), ih), width: min(vw, iw), height: min(vh, ih)),
                destRect: CGRect(x: x0, y: y0, width: vw, height: vh),
                drawRect: CGRect(x: ux, y: uy, width: iw, height: ih)
            )
        }
    }
}

public enum NveImageSource: Equatable, Sendable {
    case url(String)
    case encoded([UInt8])

    public init?(resourceBytes b: [UInt8]) {
        guard b.count >= 8, (b.count & 3) == 0 else { return nil }
        let tag = UInt32(b[0]) | UInt32(b[1]) << 8 | UInt32(b[2]) << 16 | UInt32(b[3]) << 24
        let len = UInt32(b[4]) | UInt32(b[5]) << 8 | UInt32(b[6]) << 16 | UInt32(b[7]) << 24
        let maxLen: UInt32
        switch tag {
        case 0: maxLen = 256 * 1024
        case 1: maxLen = 32 * 1024 * 1024
        default: return nil
        }
        guard len <= maxLen else { return nil }
        let lenInt = Int(len)
        guard ((lenInt + 3) & ~3) == b.count - 8 else { return nil }
        for i in (8 + lenInt)..<b.count where b[i] != 0 { return nil }
        let payload = Array(b[8..<(8 + lenInt)])
        if tag == 0 {
            guard let s = String(bytes: payload, encoding: .utf8) else { return nil }
            self = .url(s)
        } else {
            self = .encoded(payload)
        }
    }
}

private func coreFit(_ fit: NveImageFit) -> NveAppleImageFit {
    switch fit {
    case .cover: return NVE_APPLE_IMAGE_FIT_COVER
    case .contain: return NVE_APPLE_IMAGE_FIT_CONTAIN
    case .fill: return NVE_APPLE_IMAGE_FIT_FILL
    case .none_: return NVE_APPLE_IMAGE_FIT_NONE
    case .scaleDown: return NVE_APPLE_IMAGE_FIT_SCALE_DOWN
    }
}

private func takeDecoded(_ d: NveAppleDecodedImage) -> NveDecodedImage? {
    guard let cg = d.image?.takeRetainedValue() else { return nil }
    return NveDecodedImage(image: cg, naturalSize: d.natural_size, bucketPx: Int(d.bucket_px), isNaturalSize: d.is_natural_size)
}

/// Thin Swift facade over `NveAppleCore`'s unified ImageIO decoder and bucket policy.
public enum NveImageDecoder {
    public static let maxImageDimension: Int = Int(NVE_APPLE_IMAGE_MAX_DIMENSION)
    public static let maxRawRgbaBytes: Int = Int(NVE_APPLE_IMAGE_MAX_RAW_RGBA_BYTES)
    public static let smallIconNaturalThresholdPx: Int = NveImageCachePolicy.smallIconNaturalThresholdPx
    public static let syncInlineDecodeMaxBytes: Int = NveImageCachePolicy.syncInlineDecodeMaxBytes
    public static let decodeBuckets: [Int] = NveImageCachePolicy.imageDecodeBuckets

    public static func quantizeBucket(_ px: Int) -> Int {
        px > 0 ? Int(nve_apple_image_quantize_bucket(UInt32(clamping: px))) : 0
    }

    public static func clampBucketToBudget(naturalSize: CGSize, bucket: Int, maxBytes: Int) -> Int {
        Int(nve_apple_image_clamp_bucket_to_budget(naturalSize, UInt16(clamping: max(0, bucket)), max(0, maxBytes)))
    }

    public static func computeBucket(naturalSize: CGSize, targetSizePx: CGSize, fit: NveImageFit) -> Int {
        Int(nve_apple_image_compute_target_bucket(naturalSize, targetSizePx, coreFit(fit)))
    }

    public static func isTinyInlineSource(_ source: String) -> Bool {
        source.utf8CString.withUnsafeBufferPointer { buf in
            nve_apple_image_is_tiny_inline_source(buf.baseAddress, max(0, buf.count - 1))
        }
    }

    public static func isTinyEncoded(_ data: Data) -> Bool {
        data.withUnsafeBytes { raw in
            nve_apple_image_is_tiny_encoded(raw.bindMemory(to: UInt8.self).baseAddress, data.count)
        }
    }

    public static func encodedNaturalSize(_ data: Data) -> CGSize {
        data.withUnsafeBytes { raw in
            nve_apple_image_encoded_natural_size(raw.bindMemory(to: UInt8.self).baseAddress, data.count)
        }
    }

    public static func decode(
        from source: String,
        targetSizePx: CGSize = .zero,
        fit: NveImageFit = .contain,
        maxEdgePx: Int? = nil
    ) -> NveDecodedImage? {
        var out = NveAppleDecodedImage()
        let ok = source.utf8CString.withUnsafeBufferPointer { buf in
            nve_apple_image_decode_source(
                buf.baseAddress, max(0, buf.count - 1), targetSizePx, coreFit(fit),
                maxEdgePx.map { Int32(clamping: $0) } ?? -1, &out
            )
        }
        return ok ? takeDecoded(out) : nil
    }

    public static func decodeEncodedData(
        _ data: Data,
        targetSizePx: CGSize = .zero,
        fit: NveImageFit = .contain,
        maxEdgePx: Int? = nil
    ) -> NveDecodedImage? {
        var out = NveAppleDecodedImage()
        let ok = data.withUnsafeBytes { raw in
            nve_apple_image_decode_data(
                raw.bindMemory(to: UInt8.self).baseAddress, data.count, targetSizePx, coreFit(fit),
                maxEdgePx.map { Int32(clamping: $0) } ?? -1, &out
            )
        }
        return ok ? takeDecoded(out) : nil
    }

    public static func decodeRawRgba(data: Data, width: Int, height: Int) -> CGImage? {
        guard width > 0, height > 0 else { return nil }
        return data.withUnsafeBytes { raw in
            nve_apple_image_create_raw_rgba(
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
    let clock: any NveImageCacheClock
    init(_ clock: any NveImageCacheClock) { self.clock = clock }
}

private struct SendablePtr: @unchecked Sendable {
    let ptr: UnsafeMutableRawPointer?
}

private func readyTrampoline(
    _ ctx: UnsafeMutableRawPointer?,
    _ status: NveAppleImageReadyStatus,
    _ img: UnsafePointer<NveAppleDecodedImage>?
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

/// Thin Swift wrapper over the canonical ARC Objective-C `NveAppleImageCacheCore` in `NveAppleCore`.
public final class NveImageCache: @unchecked Sendable {
    public static let shared = NveImageCache()
    public static let maxImageDimension: Int = NveImageDecoder.maxImageDimension
    public static let maxRawRgbaBytes: Int = NveImageDecoder.maxRawRgbaBytes
    public static let defaultMaxBytes: Int = Int(nve_apple_image_cache_default_max_bytes())
    public static let maxPendingDecodeJobs: Int = NveImageCachePolicy.maxPendingDecodeJobs
    public static let failedDecodeRetryMs: Int = NveImageCachePolicy.failedDecodeRetryMs

    public let maxEntries: Int
    public let maxBytes: Int
    private let handle: OpaquePointer

    public init(
        maxEntries: Int = 128,
        maxBytes: Int = NveImageCache.defaultMaxBytes,
        observeSystemPressure: Bool = true,
        clock: any NveImageCacheClock = NveSystemImageCacheClock()
    ) {
        self.maxEntries = max(1, maxEntries)
        self.maxBytes = max(1, maxBytes)
        var cfg = NveAppleImageCacheConfig()
        cfg.max_entries = self.maxEntries
        cfg.max_bytes = self.maxBytes
        cfg.observe_system_pressure = observeSystemPressure
        cfg.register_global = false
        if !(clock is NveSystemImageCacheClock) {
            cfg.clock_now = clockNowTrampoline
            cfg.clock_schedule = clockScheduleTrampoline
            cfg.clock_ctx = Unmanaged.passRetained(ClockBox(clock)).toOpaque()
            cfg.clock_destroy = destroyClockBox
        }
        self.handle = nve_apple_image_cache_create(&cfg)
    }

    deinit { nve_apple_image_cache_destroy(handle) }

    public var count: Int { Int(nve_apple_image_cache_stats(handle).count) }
    public var totalBytes: Int { Int(nve_apple_image_cache_stats(handle).total_bytes) }
    public var decodeCount: UInt64 { nve_apple_image_cache_stats(handle).decode_count }
    public var currentGeneration: UInt64 { nve_apple_image_cache_stats(handle).generation }

    public func contains(key: String) -> Bool {
        key.utf8CString.withUnsafeBufferPointer { buf in
            nve_apple_image_cache_contains(handle, buf.baseAddress, max(0, buf.count - 1))
        }
    }

    public func drain() {
        precondition(
            nve_apple_image_cache_drain(handle),
            "drain() with held decodes and queued jobs would never return"
        )
    }

    public func holdDecodes(_ held: Bool) { nve_apple_image_cache_set_held(handle, held) }
    public func clear() { nve_apple_image_cache_clear(handle) }

    public func trimMemory(_ level: NveMemoryPressureLevel) {
        let coreLevel: NveAppleMemoryPressureLevel = switch level {
        case .moderate: NVE_APPLE_MEMORY_PRESSURE_MODERATE
        case .background: NVE_APPLE_MEMORY_PRESSURE_BACKGROUND
        case .critical: NVE_APPLE_MEMORY_PRESSURE_CRITICAL
        }
        nve_apple_image_cache_trim(handle, coreLevel)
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
        fit: NveImageFit,
        asyncAllowed: Bool = true,
        onDecoded: (@Sendable () -> Void)? = nil
    ) -> NveDecodedImage? {
        guard !source.isEmpty else { return nil }
        let box = (asyncAllowed && onDecoded != nil) ? Unmanaged.passRetained(ReadyBox(onDecoded!)).toOpaque() : nil
        var out = NveAppleDecodedImage()
        let readyFn: NveAppleImageReadyFn = readyTrampoline
        let destroyFn: NveAppleImageCtxDestroyFn = destroyReadyBox
        let hit = source.utf8CString.withUnsafeBufferPointer { buf in
            nve_apple_image_cache_lookup_or_load_source(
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
        fit: NveImageFit,
        asyncAllowed: Bool = true,
        onDecoded: (@Sendable () -> Void)? = nil
    ) -> NveDecodedImage? {
        guard !bytes.isEmpty, !key.isEmpty else { return nil }
        let box = (asyncAllowed && onDecoded != nil) ? Unmanaged.passRetained(ReadyBox(onDecoded!)).toOpaque() : nil
        var out = NveAppleDecodedImage()
        let readyFn: NveAppleImageReadyFn = readyTrampoline
        let destroyFn: NveAppleImageCtxDestroyFn = destroyReadyBox
        let hit = key.utf8CString.withUnsafeBufferPointer { kbuf in
            bytes.withUnsafeBufferPointer { bbuf in
                nve_apple_image_cache_lookup_or_load_encoded(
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
        NveImageDecoder.decode(from: source, targetSizePx: .zero, fit: .none_)?.image
    }
}
