import CNvAbi
import Foundation
import NativeViewFilesystemAppleCore
import NativeViewHost

private final class StringCollector {
    var value = ""
}

private final class BytesCollector {
    var value: [UInt8] = []
}

private func collectBytesTrampoline(
    ctx: UnsafeMutableRawPointer?,
    ptr: UnsafePointer<UInt8>?,
    len: Int
) {
    guard let ctx, let ptr, len > 0 else { return }
    let box = Unmanaged<BytesCollector>.fromOpaque(ctx).takeUnretainedValue()
    box.value = Array(UnsafeBufferPointer(start: ptr, count: len))
}

private final class PickCallbackBox: Sendable {
    let completion: @Sendable (Result<[String], DirectError>) -> Void
    init(_ completion: @escaping @Sendable (Result<[String], DirectError>) -> Void) {
        self.completion = completion
    }
}

private final class SaveCallbackBox: Sendable {
    let completion: @Sendable (Result<String?, DirectError>) -> Void
    init(_ completion: @escaping @Sendable (Result<String?, DirectError>) -> Void) {
        self.completion = completion
    }
}

private func collectPathTrampoline(
    ctx: UnsafeMutableRawPointer?,
    ptr: UnsafePointer<UInt8>?,
    len: Int
) {
    guard let ctx, let ptr, len > 0 else { return }
    let box = Unmanaged<StringCollector>.fromOpaque(ctx).takeUnretainedValue()
    box.value = String(decoding: UnsafeBufferPointer(start: ptr, count: len), as: UTF8.self)
}

private func pickDoneTrampoline(
    ctx: UnsafeMutableRawPointer?,
    status: Int32,
    paths: UnsafePointer<UnsafePointer<UInt8>?>?,
    lens: UnsafePointer<Int>?,
    count: Int
) {
    guard let ctx else { return }
    let box = Unmanaged<PickCallbackBox>.fromOpaque(ctx).takeRetainedValue()
    guard status == NV_FS_APPLE_OK else {
        box.completion(.failure(.status(status)))
        return
    }
    var out: [String] = []
    if let paths, let lens, count > 0 {
        out.reserveCapacity(count)
        for i in 0 ..< count {
            if let p = paths[i], lens[i] > 0 {
                out.append(String(decoding: UnsafeBufferPointer(start: p, count: lens[i]), as: UTF8.self))
            }
        }
    }
    box.completion(.success(out))
}

private func saveDoneTrampoline(
    ctx: UnsafeMutableRawPointer?,
    status: Int32,
    path: UnsafePointer<UInt8>?,
    pathLen: Int,
    hasPath: UInt8
) {
    guard let ctx else { return }
    let box = Unmanaged<SaveCallbackBox>.fromOpaque(ctx).takeRetainedValue()
    guard status == NV_FS_APPLE_OK else {
        box.completion(.failure(.status(status)))
        return
    }
    if hasPath != 0, let path, pathLen > 0 {
        let s = String(decoding: UnsafeBufferPointer(start: path, count: pathLen), as: UTF8.self)
        box.completion(.success(s))
    } else {
        box.completion(.success(nil))
    }
}

/// Packs all filter structs, extension pointer/length tables, and UTF-8 strings into a single
/// contiguous raw allocation (1 heap allocation total, down from `5 + 4*F + 2*E`).
internal func withPackedFilters<R>(
    _ filters: [FileFilter],
    _ body: (UnsafePointer<NvFsAppleFilter>?, Int) -> R
) -> R {
    if filters.isEmpty {
        return body(nil, 0)
    }
    var totalExts = 0
    var totalBytes = 0
    for f in filters {
        totalBytes += f.name.utf8.count
        totalExts += f.extensions.count
        for ext in f.extensions {
            totalBytes += ext.utf8.count
        }
    }

    let filterStride = MemoryLayout<NvFsAppleFilter>.stride
    let ptrStride = MemoryLayout<UnsafePointer<CChar>?>.stride
    let lenStride = MemoryLayout<Int>.stride
    let align = max(
        MemoryLayout<NvFsAppleFilter>.alignment,
        max(MemoryLayout<UnsafePointer<CChar>?>.alignment, MemoryLayout<Int>.alignment)
    )
    let filtersSize = filters.count * filterStride
    let ptrsOffset = (filtersSize + align - 1) & ~(align - 1)
    let ptrsSize = totalExts * ptrStride
    let lensOffset = (ptrsOffset + ptrsSize + align - 1) & ~(align - 1)
    let lensSize = totalExts * lenStride
    let bytesOffset = lensOffset + lensSize
    let slabSize = max(1, bytesOffset + totalBytes)

    let slab = UnsafeMutableRawPointer.allocate(byteCount: slabSize, alignment: align)
    defer { slab.deallocate() }

    let cFilters = slab.bindMemory(to: NvFsAppleFilter.self, capacity: filters.count)
    let extPtrs = totalExts > 0
        ? slab.advanced(by: ptrsOffset).bindMemory(to: UnsafePointer<CChar>?.self, capacity: totalExts)
        : nil
    let extLens = totalExts > 0
        ? slab.advanced(by: lensOffset).bindMemory(to: Int.self, capacity: totalExts)
        : nil
    let charBase = slab.advanced(by: bytesOffset).bindMemory(to: CChar.self, capacity: max(1, totalBytes))

    var byteCursor = 0
    var extCursor = 0
    for (fi, f) in filters.enumerated() {
        let nameStart = byteCursor
        for b in f.name.utf8 {
            charBase[byteCursor] = CChar(bitPattern: b)
            byteCursor += 1
        }
        let nameLen = byteCursor - nameStart

        let extStart = extCursor
        for ext in f.extensions {
            let eStart = byteCursor
            for b in ext.utf8 {
                charBase[byteCursor] = CChar(bitPattern: b)
                byteCursor += 1
            }
            let eLen = byteCursor - eStart
            extPtrs?[extCursor] = eLen > 0 ? UnsafePointer(charBase.advanced(by: eStart)) : nil
            extLens?[extCursor] = eLen
            extCursor += 1
        }
        let extCount = extCursor - extStart

        cFilters[fi] = NvFsAppleFilter(
            name: nameLen > 0 ? UnsafePointer(charBase.advanced(by: nameStart)) : nil,
            name_len: nameLen,
            extensions: extCount > 0 ? UnsafePointer(extPtrs!.advanced(by: extStart)) : nil,
            extension_lens: extCount > 0 ? UnsafePointer(extLens!.advanced(by: extStart)) : nil,
            extension_count: extCount
        )
    }

    return body(UnsafePointer(cFilters), filters.count)
}

private func withUtf8CBytes<R>(_ s: String, _ body: (UnsafePointer<CChar>?, Int) -> R) -> R {
    var copy = s
    return copy.withUTF8 { buf in
        guard let base = buf.baseAddress else { return body(nil, 0) }
        return base.withMemoryRebound(to: CChar.self, capacity: buf.count) { ptr in
            body(ptr, buf.count)
        }
    }
}

private func withOptUtf8<R>(_ s: String?, _ body: (UnsafePointer<CChar>?, Int) -> R) -> R {
    guard let s, !s.isEmpty else { return body(nil, 0) }
    return withUtf8CBytes(s, body)
}

/// Apple (macOS `NSFileManager`/`NSOpenPanel`/`NSSavePanel` & iOS `NSFileManager`/
/// `UIDocumentPickerViewController`) Swift 6 Direct-FFI Filesystem host leaf backed by canonical
/// `NativeViewFilesystemAppleCore`.
public final class AppleFilesystemHost: FilesystemProvider, Sendable {
    private let coreHandle: NvOpaqueHandle
    private var core: OpaquePointer { coreHandle.raw }

    public init() {
        self.coreHandle = NvOpaqueHandle(nv_fs_apple_host_create()!)
    }

    deinit {
        nv_fs_apple_host_destroy(coreHandle.raw)
    }

    public static func sanitizeExtension(_ raw: String) -> String? {
        var copy = raw
        return copy.withUTF8 { buf in
            var start = 0
            var len = 0
            let ok = nv_fs_apple_sanitize_extension(buf.baseAddress, buf.count, &start, &len)
            guard ok != 0 else { return nil }
            return String(decoding: buf[start ..< (start + len)], as: UTF8.self)
        }
    }

    public func capabilities(surface: NvSurfaceToken) throws -> FilesystemCapabilities {
        _ = surface
        var raw = NvFsAppleCapabilities()
        nv_fs_apple_capabilities(&raw)
        return FilesystemCapabilities(
            supportsAppStorage: raw.supports_app_storage != 0,
            supportsUserDirs: raw.supports_user_dirs != 0,
            supportsPickFiles: raw.supports_pick_files != 0,
            supportsPickDirectories: raw.supports_pick_directories != 0,
            supportsSaveInPlace: raw.supports_save_in_place != 0,
            supportsFileIo: raw.supports_file_io != 0,
            supportsPersistableGrants: raw.supports_persistable_grants != 0,
            supportsRawPaths: raw.supports_raw_paths != 0
        )
    }

    public func standardPath(surface: NvSurfaceToken, kind: StandardPathKind) throws -> String {
        _ = surface
        let collector = StringCollector()
        let rc = nv_fs_apple_standard_path(
            kind.rawValue,
            collectPathTrampoline,
            Unmanaged.passUnretained(collector).toOpaque()
        )
        guard rc == NV_FS_APPLE_OK, !collector.value.isEmpty else {
            throw DirectError.status(rc != NV_FS_APPLE_OK ? rc : ModStatus.ioError.rawValue)
        }
        return collector.value
    }

    public func pickFiles(
        surface: NvSurfaceToken,
        requestId: UInt64,
        opts: FilePickerOptions,
        completion: @escaping @Sendable (Result<[String], DirectError>) -> Void
    ) {
        _ = surface
        let ctx = Unmanaged.passRetained(PickCallbackBox(completion)).toOpaque()
        withOptUtf8(opts.title) { titlePtr, titleLen in
            withOptUtf8(opts.initialDir) { dirPtr, dirLen in
                withPackedFilters(opts.filters) { fPtr, fCount in
                    var cOpts = NvFsApplePickOpts(
                        title: titlePtr,
                        title_len: titleLen,
                        initial_dir: dirPtr,
                        initial_dir_len: dirLen,
                        filters: fPtr,
                        filter_count: fCount,
                        allow_multiple: opts.allowMultiple ? 1 : 0,
                        pick_directories: opts.pickDirectories ? 1 : 0,
                        parent_handle: nil
                    )
                    nv_fs_apple_pick_files_async(core, requestId, &cOpts, pickDoneTrampoline, ctx)
                }
            }
        }
    }

    public func saveFile(
        surface: NvSurfaceToken,
        requestId: UInt64,
        opts: SaveFileOptions,
        completion: @escaping @Sendable (Result<String?, DirectError>) -> Void
    ) {
        _ = surface
        let ctx = Unmanaged.passRetained(SaveCallbackBox(completion)).toOpaque()
        withOptUtf8(opts.title) { titlePtr, titleLen in
            withOptUtf8(opts.defaultName) { namePtr, nameLen in
                withOptUtf8(opts.initialDir) { dirPtr, dirLen in
                    withPackedFilters(opts.filters) { fPtr, fCount in
                        var cOpts = NvFsAppleSaveOpts(
                            title: titlePtr,
                            title_len: titleLen,
                            default_name: namePtr,
                            default_name_len: nameLen,
                            initial_dir: dirPtr,
                            initial_dir_len: dirLen,
                            filters: fPtr,
                            filter_count: fCount,
                            parent_handle: nil
                        )
                        nv_fs_apple_save_file_async(core, requestId, &cOpts, saveDoneTrampoline, ctx)
                    }
                }
            }
        }
    }

    private static let ioQueue = DispatchQueue.global(qos: .userInitiated)

    public func readFile(
        surface: NvSurfaceToken,
        requestId: UInt64,
        uri: String,
        completion: @escaping @Sendable (Result<[UInt8], DirectError>) -> Void
    ) {
        _ = surface
        Self.ioQueue.async {
            if nv_fs_apple_io_consume_cancelled(self.core, requestId) != 0 {
                completion(.failure(.status(NV_FS_APPLE_CANCELLED)))
                return
            }
            let collector = BytesCollector()
            let rc = withUtf8CBytes(uri) { ptr, len in
                nv_fs_apple_read_file(
                    self.core,
                    ptr,
                    len,
                    collectBytesTrampoline,
                    Unmanaged.passUnretained(collector).toOpaque()
                )
            }
            if rc == NV_FS_APPLE_OK {
                completion(.success(collector.value))
            } else {
                completion(.failure(.status(rc)))
            }
        }
    }

    public func writeFile(
        surface: NvSurfaceToken,
        requestId: UInt64,
        uri: String,
        data: [UInt8],
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        _ = surface
        Self.ioQueue.async {
            if nv_fs_apple_io_consume_cancelled(self.core, requestId) != 0 {
                completion(.failure(.status(NV_FS_APPLE_CANCELLED)))
                return
            }
            let rc = withUtf8CBytes(uri) { uPtr, uLen in
                data.withUnsafeBufferPointer { dBuf in
                    nv_fs_apple_write_file(self.core, uPtr, uLen, dBuf.baseAddress, dBuf.count)
                }
            }
            if rc == NV_FS_APPLE_OK {
                completion(.success(()))
            } else {
                completion(.failure(.status(rc)))
            }
        }
    }

    public func deleteFile(
        surface: NvSurfaceToken,
        requestId: UInt64,
        uri: String,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        _ = surface
        Self.ioQueue.async {
            if nv_fs_apple_io_consume_cancelled(self.core, requestId) != 0 {
                completion(.failure(.status(NV_FS_APPLE_CANCELLED)))
                return
            }
            let rc = withUtf8CBytes(uri) { uPtr, uLen in
                nv_fs_apple_delete_file(self.core, uPtr, uLen)
            }
            if rc == NV_FS_APPLE_OK {
                completion(.success(()))
            } else {
                completion(.failure(.status(rc)))
            }
        }
    }

    public func persistGrant(
        surface: NvSurfaceToken,
        requestId: UInt64,
        uri: String,
        mode: AccessMode,
        completion: @escaping @Sendable (Result<String, DirectError>) -> Void
    ) {
        _ = surface
        Self.ioQueue.async {
            if nv_fs_apple_io_consume_cancelled(self.core, requestId) != 0 {
                completion(.failure(.status(NV_FS_APPLE_CANCELLED)))
                return
            }
            let collector = StringCollector()
            let rc = withUtf8CBytes(uri) { uPtr, uLen in
                nv_fs_apple_persist_grant(
                    self.core,
                    uPtr,
                    uLen,
                    mode.rawValue,
                    collectPathTrampoline,
                    Unmanaged.passUnretained(collector).toOpaque()
                )
            }
            if rc == NV_FS_APPLE_OK && !collector.value.isEmpty {
                completion(.success(collector.value))
            } else {
                completion(.failure(.status(rc != NV_FS_APPLE_OK ? rc : ModStatus.ioError.rawValue)))
            }
        }
    }

    public func resolveGrant(
        surface: NvSurfaceToken,
        requestId: UInt64,
        token: String,
        completion: @escaping @Sendable (Result<String, DirectError>) -> Void
    ) {
        _ = surface
        Self.ioQueue.async {
            if nv_fs_apple_io_consume_cancelled(self.core, requestId) != 0 {
                completion(.failure(.status(NV_FS_APPLE_CANCELLED)))
                return
            }
            let collector = StringCollector()
            let rc = withUtf8CBytes(token) { tPtr, tLen in
                nv_fs_apple_resolve_grant(
                    self.core,
                    tPtr,
                    tLen,
                    collectPathTrampoline,
                    Unmanaged.passUnretained(collector).toOpaque()
                )
            }
            if rc == NV_FS_APPLE_OK && !collector.value.isEmpty {
                completion(.success(collector.value))
            } else {
                completion(.failure(.status(rc != NV_FS_APPLE_OK ? rc : ModStatus.ioError.rawValue)))
            }
        }
    }

    public func checkGrant(
        surface: NvSurfaceToken,
        requestId: UInt64,
        uri: String,
        mode: AccessMode,
        completion: @escaping @Sendable (Result<GrantState, DirectError>) -> Void
    ) {
        _ = surface
        Self.ioQueue.async {
            if nv_fs_apple_io_consume_cancelled(self.core, requestId) != 0 {
                completion(.failure(.status(NV_FS_APPLE_CANCELLED)))
                return
            }
            var stateRaw: UInt8 = 0
            let rc = withUtf8CBytes(uri) { uPtr, uLen in
                nv_fs_apple_check_grant(self.core, uPtr, uLen, mode.rawValue, &stateRaw)
            }
            guard rc == NV_FS_APPLE_OK, let state = GrantState(rawValue: stateRaw) else {
                completion(.failure(.status(rc != NV_FS_APPLE_OK ? rc : ModStatus.internalError.rawValue)))
                return
            }
            completion(.success(state))
        }
    }

    public func requestGrant(
        surface: NvSurfaceToken,
        requestId: UInt64,
        uri: String,
        mode: AccessMode,
        completion: @escaping @Sendable (Result<GrantState, DirectError>) -> Void
    ) {
        _ = surface
        Self.ioQueue.async {
            if nv_fs_apple_io_consume_cancelled(self.core, requestId) != 0 {
                completion(.failure(.status(NV_FS_APPLE_CANCELLED)))
                return
            }
            var stateRaw: UInt8 = 0
            let rc = withUtf8CBytes(uri) { uPtr, uLen in
                nv_fs_apple_request_grant(self.core, uPtr, uLen, mode.rawValue, &stateRaw)
            }
            guard rc == NV_FS_APPLE_OK, let state = GrantState(rawValue: stateRaw) else {
                completion(.failure(.status(rc != NV_FS_APPLE_OK ? rc : ModStatus.internalError.rawValue)))
                return
            }
            completion(.success(state))
        }
    }

    public func releaseGrant(
        surface: NvSurfaceToken,
        requestId: UInt64,
        token: String,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        _ = surface
        Self.ioQueue.async {
            if nv_fs_apple_io_consume_cancelled(self.core, requestId) != 0 {
                completion(.failure(.status(NV_FS_APPLE_CANCELLED)))
                return
            }
            let rc = withUtf8CBytes(token) { tPtr, tLen in
                nv_fs_apple_release_grant(self.core, tPtr, tLen)
            }
            if rc == NV_FS_APPLE_OK {
                completion(.success(()))
            } else {
                completion(.failure(.status(rc)))
            }
        }
    }

    public func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        _ = surface
        nv_fs_apple_cancel(core, requestId)
    }
}

private let _nvRegisterFilesystemOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: FilesystemDirectConstants.serviceId) {
        AppleFilesystemHost()
    }
}()

@inline(__always)
internal func _nvEnsureFilesystemRegistered() {
    _ = _nvRegisterFilesystemOnce
}
