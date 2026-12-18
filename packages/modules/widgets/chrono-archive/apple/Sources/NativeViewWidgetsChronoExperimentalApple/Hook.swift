#if NV_WIDGETS_CHRONO_EXPERIMENTAL
import CNvChronoInterceptor
import Foundation
#if canImport(SwiftUI)
import SwiftUI
#endif

/// Context passed to a splice handler when `WidgetArchiver` finishes writing a staging archive.
public struct NvChronoSpliceRequest: Sendable {
    public let dummyArchive: Data
    public let isPlaceholder: Bool
    public let widgetKind: String?
    public let widgetFamily: Int64

    public init(
        dummyArchive: Data,
        isPlaceholder: Bool,
        widgetKind: String?,
        widgetFamily: Int64
    ) {
        self.dummyArchive = dummyArchive
        self.isPlaceholder = isPlaceholder
        self.widgetKind = widgetKind
        self.widgetFamily = widgetFamily
    }
}

/// Snapshot of runtime interception counters.
public struct NvChronoHookStats: Equatable, Sendable {
    public let timelineRequestsHooked: UInt64
    public let placeholderRequestsHooked: UInt64
    public let archivesSpliced: UInt64
    public let archivesPassthrough: UInt64
    public let writeErrors: UInt64
}

private final class HandlerBox: @unchecked Sendable {
    private let lock = NSLock()
    private var handler: (@Sendable (NvChronoSpliceRequest) -> Data?)?

    func set(_ newHandler: (@Sendable (NvChronoSpliceRequest) -> Data?)?) {
        lock.lock()
        handler = newHandler
        lock.unlock()
    }

    func invoke(_ req: NvChronoSpliceRequest) -> Data? {
        lock.lock()
        let fn = handler
        lock.unlock()
        return fn?(req)
    }
}

private final class OwnedBufferBox {
    let nsData: NSData
    init(_ data: Data) { self.nsData = NSData(data: data) }
}

private let globalHandlerBox = HandlerBox()

private func releaseOwnedBuffer(_ rawCtx: UnsafeMutableRawPointer?) {
    guard let rawCtx else { return }
    Unmanaged<OwnedBufferBox>.fromOpaque(rawCtx).release()
}

private func cSpliceTrampoline(
    _ dummyPtr: UnsafePointer<UInt8>?,
    _ dummyLen: Int,
    _ isPlaceholder: Bool,
    _ widgetKindUtf8: UnsafePointer<CChar>?,
    _ widgetFamily: Int64,
    _ _: UnsafeMutableRawPointer?
) -> NvChronoOwnedBytes {
    guard let dummyPtr, dummyLen > 0 else {
        return NvChronoOwnedBytes(ptr: nil, len: 0, release_fn: nil, release_ctx: nil)
    }
    let dummyData = Data(bytes: dummyPtr, count: dummyLen)
    let kind = widgetKindUtf8.map { String(cString: $0) }
    let req = NvChronoSpliceRequest(
        dummyArchive: dummyData,
        isPlaceholder: isPlaceholder,
        widgetKind: kind,
        widgetFamily: widgetFamily
    )
    guard let out = globalHandlerBox.invoke(req), !out.isEmpty else {
        return NvChronoOwnedBytes(ptr: nil, len: 0, release_fn: nil, release_ctx: nil)
    }
    let box = OwnedBufferBox(out)
    let opaque = Unmanaged.passRetained(box).toOpaque()
    let ptr = box.nsData.bytes.assumingMemoryBound(to: UInt8.self)
    return NvChronoOwnedBytes(
        ptr: ptr,
        len: box.nsData.length,
        release_fn: releaseOwnedBuffer,
        release_ctx: opaque
    )
}

/// Experimental opt-in hook that intercepts `WidgetKit`'s `Color.clear` archive output and streams
/// Rust-compiled `0xD1561A71` `.chrono-timeline` bytes straight into `chronod`'s file descriptor.
public enum NvChronoExperimentalHook {
    /// Installs the staging-fd swizzle and binds `handler` (safe to call repeatedly; swizzles once).
    @discardableResult
    public static func install(
        handler: @escaping @Sendable (NvChronoSpliceRequest) -> Data?
    ) -> Bool {
        globalHandlerBox.set(handler)
        return nv_chrono_interceptor_install(cSpliceTrampoline, nil)
    }

    /// Reads diagnostic interception counters.
    public static func stats() -> NvChronoHookStats {
        let raw = nv_chrono_interceptor_stats()
        return NvChronoHookStats(
            timelineRequestsHooked: raw.timeline_requests_hooked,
            placeholderRequestsHooked: raw.placeholder_requests_hooked,
            archivesSpliced: raw.archives_spliced,
            archivesPassthrough: raw.archives_passthrough,
            writeErrors: raw.write_errors
        )
    }
}

#if canImport(SwiftUI)
/// Minimal `Color.clear` shell view used in `.appex` widgets whose real `DisplayList`s are spliced
/// directly into `chronod`'s `.chrono-timeline` file handle.
///
/// Includes a 1×1 sentinel `Button(intent: NvChronoActionIntent(...))` so Apple's `WidgetArchiver`
/// emits an authentic runtime-signed `LNAction` `NSKeyedArchiver` template that the Rust compiler
/// clones and substitutes per interactive NativeView button.
@available(iOS 17, macOS 14, tvOS 17, watchOS 10, *)
public struct NvChronoEmptyShellView: View {
    public nonisolated init() {}

    public var body: some View {
        ZStack {
            Color.clear
            #if canImport(AppIntents)
            Button(
                intent: NvChronoActionIntent(
                    actionId: "__NV_ACTION_ID__",
                    payload: "__NV_PAYLOAD__"
                )
            ) {
                Color.clear
            }
            .buttonStyle(.plain)
            .frame(width: 1, height: 1)
            #endif
        }
        #if canImport(WidgetKit)
        .containerBackground(.clear, for: .widget)
        #endif
    }
}
#endif
#endif
