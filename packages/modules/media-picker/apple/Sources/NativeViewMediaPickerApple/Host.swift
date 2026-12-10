import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewMediaPickerAppleCore

/// Apple Direct-FFI `media-picker` leaf implementing `HybridMediaPickerHost` over the canonical
/// `NativeViewMediaPickerAppleCore` C-ABI target (iOS `PHPickerViewController` /
/// `UIImagePickerController` / iOS 17+ inline embedded picker, macOS `NSOpenPanel`).
public final class AppleMediaPickerHost: HybridMediaPickerHost, @unchecked Sendable {
    public init() {}

    public func capabilities(surface _: NvSurfaceToken) throws -> MediaPickerCapabilities {
        let c = nv_media_picker_apple_capabilities()
        return MediaPickerCapabilities(
            supportsPhotoPicker: c.supports_photo_picker != 0,
            supportsEmbeddedPicker: c.supports_embedded_picker != 0,
            supportsSystemCamera: c.supports_system_camera != 0,
            supportsVideo: c.supports_video != 0,
            supportsMultiSelect: c.supports_multi_select != 0,
            supportsOrderedSelection: c.supports_ordered_selection != 0,
            reserved0: c.reserved0,
            reserved1: c.reserved1
        )
    }

    public func pickMedia(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        opts: MediaPickerOptions,
        completion: @escaping @Sendable (Result<[PickedMedia], DirectError>) -> Void
    ) {
        final class Box: @unchecked Sendable {
            let completion: @Sendable (Result<[PickedMedia], DirectError>) -> Void
            init(_ completion: @escaping @Sendable (Result<[PickedMedia], DirectError>) -> Void) {
                self.completion = completion
            }
        }
        let boxPtr = Unmanaged.passRetained(Box(completion)).toOpaque()
        var cOpts = NvMediaPickerOptionsC(
            filter: opts.filter.rawValue,
            max_selection: opts.maxSelection,
            ordered_selection: opts.orderedSelection ? 1 : 0,
            include_thumbnails: opts.includeThumbnails ? 1 : 0,
            preselected_asset_ids: nil,
            preselected_count: 0
        )
        nv_media_picker_apple_pick_media(&cOpts, { ud, status, itemsPtr, count in
            guard let ud else { return }
            let box = Unmanaged<Box>.fromOpaque(ud).takeRetainedValue()
            if status != 0 {
                box.completion(.failure(DirectError.status(status)))
                return
            }
            var out: [PickedMedia] = []
            if let itemsPtr, count > 0 {
                out.reserveCapacity(count)
                for i in 0..<count {
                    let it = itemsPtr[i]
                    out.append(AppleMediaPickerHost.convertItem(it))
                }
            }
            box.completion(.success(out))
        }, boxPtr)
    }

    public func captureMedia(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        opts: SystemCaptureOptions,
        completion: @escaping @Sendable (Result<PickedMedia?, DirectError>) -> Void
    ) {
        final class Box: @unchecked Sendable {
            let completion: @Sendable (Result<PickedMedia?, DirectError>) -> Void
            init(_ completion: @escaping @Sendable (Result<PickedMedia?, DirectError>) -> Void) {
                self.completion = completion
            }
        }
        let boxPtr = Unmanaged.passRetained(Box(completion)).toOpaque()
        var cOpts = NvSystemCaptureOptionsC(
            mode: opts.mode.rawValue,
            facing: opts.facing.rawValue,
            max_video_duration_secs: opts.maxVideoDurationSecs
        )
        nv_media_picker_apple_capture_media(&cOpts, { ud, status, itemPtr in
            guard let ud else { return }
            let box = Unmanaged<Box>.fromOpaque(ud).takeRetainedValue()
            if status != 0 {
                box.completion(.failure(DirectError.status(status)))
                return
            }
            if let itemPtr {
                box.completion(.success(AppleMediaPickerHost.convertItem(itemPtr.pointee)))
            } else {
                box.completion(.success(nil))
            }
        }, boxPtr)
    }

    public func openEmbedded(surface _: NvSurfaceToken, opts: EmbeddedPickerOptions) throws -> UInt32 {
        var cOpts = NvEmbeddedPickerOptionsC(
            filter: opts.filter.rawValue,
            max_selection: opts.maxSelection,
            ordered_selection: opts.orderedSelection ? 1 : 0,
            continuous_selection: opts.continuousSelection ? 1 : 0,
            show_search_bar: opts.showSearchBar ? 1 : 0,
            show_albums: opts.showAlbums ? 1 : 0,
            accent_color_rgba: opts.accentColorRgba,
            preselected_asset_ids: nil,
            preselected_count: 0
        )
        var status: Int32 = 0
        let id = nv_media_picker_apple_open_embedded(&cOpts, &status)
        if status != 0 { throw DirectError.status(status) }
        return id
    }

    public func updateEmbedded(
        surface _: NvSurfaceToken,
        pickerId: UInt32,
        opts: EmbeddedPickerOptions
    ) throws {
        var cOpts = NvEmbeddedPickerOptionsC(
            filter: opts.filter.rawValue,
            max_selection: opts.maxSelection,
            ordered_selection: opts.orderedSelection ? 1 : 0,
            continuous_selection: opts.continuousSelection ? 1 : 0,
            show_search_bar: opts.showSearchBar ? 1 : 0,
            show_albums: opts.showAlbums ? 1 : 0,
            accent_color_rgba: opts.accentColorRgba,
            preselected_asset_ids: nil,
            preselected_count: 0
        )
        let status = nv_media_picker_apple_update_embedded(pickerId, &cOpts)
        if status != 0 { throw DirectError.status(status) }
    }

    public func deselectItems(
        surface _: NvSurfaceToken,
        pickerId: UInt32,
        assetIds: [String]
    ) throws {
        let cStrings = assetIds.map { strdup($0) }
        defer { cStrings.forEach { free($0) } }
        let ptrs: [UnsafePointer<CChar>?] = cStrings.map { UnsafePointer($0) }
        let status = ptrs.withUnsafeBufferPointer { buf in
            nv_media_picker_apple_deselect_items(pickerId, buf.baseAddress, buf.count)
        }
        if status != 0 { throw DirectError.status(status) }
    }

    public func closeEmbedded(surface _: NvSurfaceToken, pickerId: UInt32) throws {
        let status = nv_media_picker_apple_close_embedded(pickerId)
        if status != 0 { throw DirectError.status(status) }
    }

    private static func convertItem(_ it: NvPickedMediaC) -> PickedMedia {
        let kind: MediaKind = MediaKind(rawValue: it.kind) ?? .image
        return PickedMedia(
            assetId: it.asset_id.map { String(cString: $0) } ?? "",
            uriOrPath: it.uri_or_path.map { String(cString: $0) } ?? "",
            mimeType: it.mime_type.map { String(cString: $0) } ?? "application/octet-stream",
            kind: kind,
            width: it.width,
            height: it.height,
            durationMs: it.duration_ms,
            fileSizeBytes: it.file_size_bytes,
            thumbnailUri: it.thumbnail_uri.map { String(cString: $0) }
        )
    }
}
