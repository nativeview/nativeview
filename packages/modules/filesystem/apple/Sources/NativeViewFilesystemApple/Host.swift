import CNvAbi
import Foundation
import NativeViewFilesystemAppleCore
import NativeViewHost

private final class StringCollector {
    var value = ""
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

private func withPackedFilters<R>(
    _ filters: [FileFilter],
    _ body: (UnsafePointer<NvFsAppleFilter>?, Int) -> R
) -> R {
    if filters.isEmpty {
        return body(nil, 0)
    }
    var nameBufs: [UnsafeMutableBufferPointer<CChar>] = []
    var extStrBufs: [UnsafeMutableBufferPointer<CChar>] = []
    var extPtrArrays: [UnsafeMutableBufferPointer<UnsafePointer<CChar>?>] = []
    var extLenArrays: [UnsafeMutableBufferPointer<Int>] = []
    var cFilters: [NvFsAppleFilter] = []
    cFilters.reserveCapacity(filters.count)

    defer {
        for b in nameBufs { b.deallocate() }
        for b in extStrBufs { b.deallocate() }
        for b in extPtrArrays { b.deallocate() }
        for b in extLenArrays { b.deallocate() }
    }

    for f in filters {
        let nBytes = Array(f.name.utf8)
        let nBuf = UnsafeMutableBufferPointer<CChar>.allocate(capacity: max(1, nBytes.count))
        for i in 0 ..< nBytes.count { nBuf[i] = CChar(bitPattern: nBytes[i]) }
        nameBufs.append(nBuf)

        let pArr = UnsafeMutableBufferPointer<UnsafePointer<CChar>?>.allocate(capacity: max(1, f.extensions.count))
        let lArr = UnsafeMutableBufferPointer<Int>.allocate(capacity: max(1, f.extensions.count))
        for (idx, ext) in f.extensions.enumerated() {
            let eBytes = Array(ext.utf8)
            let eBuf = UnsafeMutableBufferPointer<CChar>.allocate(capacity: max(1, eBytes.count))
            for i in 0 ..< eBytes.count { eBuf[i] = CChar(bitPattern: eBytes[i]) }
            extStrBufs.append(eBuf)
            pArr[idx] = UnsafePointer(eBuf.baseAddress)
            lArr[idx] = eBytes.count
        }
        extPtrArrays.append(pArr)
        extLenArrays.append(lArr)

        cFilters.append(NvFsAppleFilter(
            name: nBytes.isEmpty ? nil : UnsafePointer(nBuf.baseAddress),
            name_len: nBytes.count,
            extensions: f.extensions.isEmpty ? nil : UnsafePointer(pArr.baseAddress),
            extension_lens: f.extensions.isEmpty ? nil : UnsafePointer(lArr.baseAddress),
            extension_count: f.extensions.count
        ))
    }

    return cFilters.withUnsafeBufferPointer { buf in
        body(buf.baseAddress, buf.count)
    }
}

private func withOptUtf8<R>(_ s: String?, _ body: (UnsafePointer<CChar>?, Int) -> R) -> R {
    guard let s, !s.isEmpty else { return body(nil, 0) }
    return s.withCString { cstr in
        body(cstr, s.utf8.count)
    }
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
        let bytes = Array(raw.utf8)
        var start = 0
        var len = 0
        let ok = bytes.withUnsafeBufferPointer { buf in
            nv_fs_apple_sanitize_extension(buf.baseAddress, buf.count, &start, &len)
        }
        guard ok != 0 else { return nil }
        return String(decoding: bytes[start ..< (start + len)], as: UTF8.self)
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
