import Darwin
import Foundation

/// Thin dynamic-symbol bridge to `nve_image_cache_*` exported by `libnve_runtime` when linked
/// into the process. Uses `nve_image_cache_lookup_retained` with `Unmanaged` retain/release so
/// concurrent GCD decode completions never race with UI lookups.
final class NveNativeImageCacheBridge: @unchecked Sendable {
    struct LookupResult {
        var status: UInt8 = 0
        var pad0: UInt8 = 0
        var bucket: UInt16 = 0
        var generation: UInt32 = 0
        var width: UInt32 = 0
        var height: UInt32 = 0
        var userHandle: UInt = 0
    }

    typealias EvictCb = @convention(c) (UInt, UnsafeMutableRawPointer?) -> Void
    private typealias CreateFn = @convention(c) (UInt32, Int, EvictCb?, UnsafeMutableRawPointer?) -> OpaquePointer?
    private typealias DestroyFn = @convention(c) (OpaquePointer?) -> Void
    private typealias LookupRetainedFn = @convention(c) (
        OpaquePointer?, UnsafePointer<UInt8>?, Int, Float, Float, UInt64,
        EvictCb?, UnsafeMutableRawPointer?, UnsafeMutableRawPointer?
    ) -> UInt8
    private typealias DeliverFn = @convention(c) (
        OpaquePointer?, UnsafePointer<UInt8>?, Int, UInt16, UInt32, UInt32, UInt32, Int, UInt, UInt64
    ) -> UInt8
    private typealias FailFn = @convention(c) (
        OpaquePointer?, UnsafePointer<UInt8>?, Int, UInt16, UInt32, UInt64
    ) -> Void
    private typealias CancelFn = @convention(c) (
        OpaquePointer?, UnsafePointer<UInt8>?, Int, UInt16, UInt32
    ) -> Void
    private typealias TrimFn = @convention(c) (OpaquePointer?, UInt8) -> UInt8
    private typealias StatsFn = @convention(c) (
        OpaquePointer?, UnsafeMutablePointer<Int>?, UnsafeMutablePointer<Int>?
    ) -> UInt8

    private struct Api {
        let create: CreateFn
        let destroy: DestroyFn
        let lookupRetained: LookupRetainedFn
        let deliver: DeliverFn
        let fail: FailFn
        let cancel: CancelFn
        let trim: TrimFn
        let stats: StatsFn
    }

    private static let api: Api? = {
        let handle = UnsafeMutableRawPointer(bitPattern: -2)  // RTLD_DEFAULT
        guard
            let pCreate = dlsym(handle, "nve_image_cache_create"),
            let pDestroy = dlsym(handle, "nve_image_cache_destroy"),
            let pLookup = dlsym(handle, "nve_image_cache_lookup_retained"),
            let pDeliver = dlsym(handle, "nve_image_cache_deliver"),
            let pFail = dlsym(handle, "nve_image_cache_fail"),
            let pCancel = dlsym(handle, "nve_image_cache_cancel"),
            let pTrim = dlsym(handle, "nve_image_cache_trim"),
            let pStats = dlsym(handle, "nve_image_cache_stats")
        else {
            return nil
        }
        return Api(
            create: unsafeBitCast(pCreate, to: CreateFn.self),
            destroy: unsafeBitCast(pDestroy, to: DestroyFn.self),
            lookupRetained: unsafeBitCast(pLookup, to: LookupRetainedFn.self),
            deliver: unsafeBitCast(pDeliver, to: DeliverFn.self),
            fail: unsafeBitCast(pFail, to: FailFn.self),
            cancel: unsafeBitCast(pCancel, to: CancelFn.self),
            trim: unsafeBitCast(pTrim, to: TrimFn.self),
            stats: unsafeBitCast(pStats, to: StatsFn.self)
        )
    }()

    private final class Box {
        let decoded: NveDecodedImage
        init(_ decoded: NveDecodedImage) { self.decoded = decoded }
    }

    private static let evictBox: EvictCb = { rawHandle, _ in
        guard let ptr = UnsafeRawPointer(bitPattern: rawHandle) else { return }
        Unmanaged<Box>.fromOpaque(ptr).release()
    }

    private static let retainBox: EvictCb = { rawHandle, rawCtx in
        guard let ptr = UnsafeRawPointer(bitPattern: rawHandle), let ctx = rawCtx else { return }
        let retained = Unmanaged<Box>.fromOpaque(ptr).retain()
        ctx.storeBytes(of: retained.toOpaque(), as: UnsafeRawPointer?.self)
    }

    private let api: Api
    private let cache: OpaquePointer

    init?(maxEntries: Int, maxBytes: Int) {
        guard let api = Self.api else { return nil }
        guard let ptr = api.create(UInt32(max(1, maxEntries)), max(1024, maxBytes), Self.evictBox, nil) else {
            return nil
        }
        self.api = api
        self.cache = ptr
    }

    deinit {
        api.destroy(cache)
    }

    func lookup(key: String, targetW: Float, targetH: Float, nowMs: UInt64) -> (LookupResult, NveDecodedImage?) {
        var res = LookupResult()
        var retainedPtr: UnsafeRawPointer?
        key.utf8CString.withUnsafeBufferPointer { buf in
            let len = max(0, buf.count - 1)
            buf.baseAddress!.withMemoryRebound(to: UInt8.self, capacity: len) { ptr in
                withUnsafeMutableBytes(of: &retainedPtr) { ctxBuf in
                    withUnsafeMutableBytes(of: &res) { resBuf in
                        _ = api.lookupRetained(cache, ptr, len, targetW, targetH, nowMs, Self.retainBox, ctxBuf.baseAddress, resBuf.baseAddress)
                    }
                }
            }
        }
        if res.status == 1, let p = retainedPtr {
            let box = Unmanaged<Box>.fromOpaque(p).takeRetainedValue()
            return (res, box.decoded)
        }
        if let p = retainedPtr {
            Unmanaged<Box>.fromOpaque(p).release()
        }
        return (res, nil)
    }

    @discardableResult
    func deliver(
        key: String, bucket: UInt16, generation: UInt32,
        width: UInt32, height: UInt32, byteCost: Int, decoded: NveDecodedImage, nowMs: UInt64
    ) -> Bool {
        let box = Unmanaged.passRetained(Box(decoded))
        let handle = UInt(bitPattern: box.toOpaque())
        let ok: UInt8 = key.utf8CString.withUnsafeBufferPointer { buf in
            let len = max(0, buf.count - 1)
            return buf.baseAddress!.withMemoryRebound(to: UInt8.self, capacity: len) { ptr in
                api.deliver(cache, ptr, len, bucket, generation, width, height, max(1, byteCost), handle, nowMs)
            }
        }
        if ok == 0 {
            box.release()
            return false
        }
        return true
    }

    func trim(level: UInt8) {
        _ = api.trim(cache, level)
    }

    func stats() -> (entries: Int, bytes: Int) {
        var entries = 0
        var bytes = 0
        _ = api.stats(cache, &entries, &bytes)
        return (entries, bytes)
    }
}
