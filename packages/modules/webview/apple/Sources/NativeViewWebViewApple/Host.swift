import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewWebViewAppleCore
import WebviewHybridAbi

private final class WebViewSinkBox: Sendable {
    private let sink = NvLockedState(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))

    func set(_ newSink: NvDirectEventSink) {
        sink.withLockUnchecked { $0 = newSink }
    }

    func get() -> NvDirectEventSink {
        sink.withLockUnchecked { $0 }
    }
}

private final class WebViewEvalBox: Sendable {
    let completion: @Sendable (Result<String, DirectError>) -> Void

    init(_ completion: @escaping @Sendable (Result<String, DirectError>) -> Void) {
        self.completion = completion
    }
}

private func decodeCString(_ ptr: UnsafePointer<CChar>?, _ len: Int) -> String {
    guard let ptr, len > 0 else { return "" }
    return ptr.withMemoryRebound(to: UInt8.self, capacity: len) { u8 in
        String(decoding: UnsafeBufferPointer(start: u8, count: len), as: UTF8.self)
    }
}

private func webViewLoadStartTrampoline(
    ctx: UnsafeMutableRawPointer?,
    surfaceId: UInt32,
    reloadGen: UInt32,
    sessionId: UInt32,
    url: UnsafePointer<CChar>?,
    urlLen: Int
) {
    guard let ctx else { return }
    let box = Unmanaged<WebViewSinkBox>.fromOpaque(ctx).takeUnretainedValue()
    let sink = box.get()
    guard sink.emit_fn != nil else { return }
    _ = WebViewHostRegistration.emitLoadStart(
        sink: sink,
        target: NvSurfaceToken(surface_id: surfaceId, reload_gen: reloadGen),
        sessionId: sessionId,
        url: decodeCString(url, urlLen)
    )
}

private func webViewLoadEndTrampoline(
    ctx: UnsafeMutableRawPointer?,
    surfaceId: UInt32,
    reloadGen: UInt32,
    sessionId: UInt32,
    url: UnsafePointer<CChar>?,
    urlLen: Int,
    canGoBack: Bool,
    canGoForward: Bool
) {
    guard let ctx else { return }
    let box = Unmanaged<WebViewSinkBox>.fromOpaque(ctx).takeUnretainedValue()
    let sink = box.get()
    guard sink.emit_fn != nil else { return }
    _ = WebViewHostRegistration.emitLoadEnd(
        sink: sink,
        target: NvSurfaceToken(surface_id: surfaceId, reload_gen: reloadGen),
        sessionId: sessionId,
        url: decodeCString(url, urlLen),
        canGoBack: canGoBack,
        canGoForward: canGoForward
    )
}

private func webViewErrorTrampoline(
    ctx: UnsafeMutableRawPointer?,
    surfaceId: UInt32,
    reloadGen: UInt32,
    sessionId: UInt32,
    code: Int32,
    msg: UnsafePointer<CChar>?,
    msgLen: Int
) {
    guard let ctx else { return }
    let box = Unmanaged<WebViewSinkBox>.fromOpaque(ctx).takeUnretainedValue()
    let sink = box.get()
    guard sink.emit_fn != nil else { return }
    _ = WebViewHostRegistration.emitError(
        sink: sink,
        target: NvSurfaceToken(surface_id: surfaceId, reload_gen: reloadGen),
        sessionId: sessionId,
        code: code,
        message: decodeCString(msg, msgLen)
    )
}

private func webViewMessageTrampoline(
    ctx: UnsafeMutableRawPointer?,
    surfaceId: UInt32,
    reloadGen: UInt32,
    sessionId: UInt32,
    body: UnsafePointer<CChar>?,
    bodyLen: Int
) {
    guard let ctx else { return }
    let box = Unmanaged<WebViewSinkBox>.fromOpaque(ctx).takeUnretainedValue()
    let sink = box.get()
    guard sink.emit_fn != nil else { return }
    _ = WebViewHostRegistration.emitMessage(
        sink: sink,
        target: NvSurfaceToken(surface_id: surfaceId, reload_gen: reloadGen),
        sessionId: sessionId,
        body: decodeCString(body, bodyLen)
    )
}

private func webViewEvalDoneTrampoline(
    ctx: UnsafeMutableRawPointer?,
    status: Int32,
    utf8: UnsafePointer<CChar>?,
    len: Int
) {
    guard let ctx else { return }
    let box = Unmanaged<WebViewEvalBox>.fromOpaque(ctx).takeRetainedValue()
    if status == Int32(NV_WEBVIEW_APPLE_OK) {
        box.completion(.success(decodeCString(utf8, len)))
    } else {
        box.completion(.failure(.status(status)))
    }
}

/// Native Apple Direct-FFI WebView leaf (`WKWebView` on macOS/iOS/visionOS; honest unsupported on
/// tvOS/watchOS) backed by `NativeViewWebViewAppleCore`.
public final class AppleWebViewHost: WebViewProvider, Sendable {
    private let registryHandle: NvOpaqueHandle
    private let ownsRegistry: Bool
    private let sinkBox = WebViewSinkBox()
    private var registry: OpaquePointer { registryHandle.raw }

    public init(isolated: Bool = false) {
        let reg = isolated
            ? nv_webview_apple_registry_create()
            : nv_webview_apple_registry_shared()
        self.registryHandle = NvOpaqueHandle(reg)
        self.ownsRegistry = isolated
    }

    deinit {
        setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        if ownsRegistry {
            nv_webview_apple_registry_destroy(registryHandle.raw)
        }
    }

    public var registryRef: OpaquePointer { registry }

    public func setEventSink(_ sink: NvDirectEventSink) {
        sinkBox.set(sink)
        if sink.emit_fn != nil {
            let cbs = NvWebViewAppleEventCallbacks(
                ctx: Unmanaged.passUnretained(sinkBox).toOpaque(),
                on_load_start: webViewLoadStartTrampoline,
                on_load_end: webViewLoadEndTrampoline,
                on_error: webViewErrorTrampoline,
                on_message: webViewMessageTrampoline
            )
            nv_webview_apple_set_event_callbacks(registry, cbs)
        } else {
            nv_webview_apple_clear_callbacks(
                registry,
                Unmanaged.passUnretained(sinkBox).toOpaque()
            )
        }
    }

    public func capabilities(surface _: NvSurfaceToken) throws -> WebViewCapabilities {
        let raw = nv_webview_apple_capabilities()
        return WebViewCapabilities(
            supported: raw.supported,
            supportsEvaluateScript: raw.supports_evaluate_script,
            supportsPostMessage: raw.supports_post_message,
            supportsHistoryQuery: raw.supports_history_query,
            supportsLoadHtml: raw.supports_load_html,
            reserved0: 0,
            reserved1: 0,
            reserved2: 0
        )
    }

    public func createSession(surface: NvSurfaceToken, config: WebViewConfig) throws -> UInt32 {
        let urlBytes = Array(config.initialUrl.utf8)
        let uaBytes = config.userAgent.map { Array($0.utf8) } ?? []
        let hasPartition = config.dataPartition != nil
        let partBytes = config.dataPartition.map { Array($0.utf8) } ?? []
        var sid: UInt32 = 0
        let st = urlBytes.withUnsafeBufferPointer { urlBuf in
            uaBytes.withUnsafeBufferPointer { uaBuf in
                partBytes.withUnsafeBufferPointer { partBuf in
                    let urlPtr = urlBuf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: urlBuf.count) { $0 }
                    let uaPtr = uaBuf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: uaBuf.count) { $0 }
                    let partPtr = partBuf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: partBuf.count) { $0 }
                    return nv_webview_apple_create_session(
                        registry,
                        surface.surface_id,
                        surface.reload_gen,
                        urlPtr,
                        urlBuf.count,
                        config.allowsBackForward,
                        config.javascriptEnabled,
                        uaPtr,
                        uaBuf.count,
                        hasPartition,
                        partPtr,
                        partBuf.count,
                        config.ephemeral,
                        &sid
                    )
                }
            }
        }
        if st != Int32(NV_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
        return sid
    }

    public func closeSession(surface: NvSurfaceToken, sessionId: UInt32) throws {
        let st = nv_webview_apple_close_session(
            registry, surface.surface_id, surface.reload_gen, sessionId
        )
        if st != Int32(NV_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    private func callSessionUtf8(
        surface: NvSurfaceToken,
        sessionId: UInt32,
        _ text: String,
        _ op: (OpaquePointer, UInt32, UInt32, UInt32, UnsafePointer<CChar>?, Int) -> Int32
    ) throws {
        var copy = text
        let st = copy.withUTF8 { buf in
            guard let base = buf.baseAddress, !buf.isEmpty else {
                return op(registry, surface.surface_id, surface.reload_gen, sessionId, nil, 0)
            }
            return base.withMemoryRebound(to: CChar.self, capacity: buf.count) { ptr in
                op(registry, surface.surface_id, surface.reload_gen, sessionId, ptr, buf.count)
            }
        }
        if st != Int32(NV_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func navigate(surface: NvSurfaceToken, sessionId: UInt32, url: String) throws {
        try callSessionUtf8(surface: surface, sessionId: sessionId, url, nv_webview_apple_navigate)
    }

    public func loadHtml(
        surface: NvSurfaceToken,
        sessionId: UInt32,
        html: String,
        baseUrl: String?
    ) throws {
        let htmlBytes = Array(html.utf8)
        let baseBytes = baseUrl.map { Array($0.utf8) } ?? []
        let st = htmlBytes.withUnsafeBufferPointer { htmlBuf in
            baseBytes.withUnsafeBufferPointer { baseBuf in
                let htmlPtr = htmlBuf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: htmlBuf.count) { $0 }
                let basePtr = baseBuf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: baseBuf.count) { $0 }
                return nv_webview_apple_load_html(
                    registry,
                    surface.surface_id,
                    surface.reload_gen,
                    sessionId,
                    htmlPtr,
                    htmlBuf.count,
                    basePtr,
                    baseBuf.count
                )
            }
        }
        if st != Int32(NV_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func reload(surface: NvSurfaceToken, sessionId: UInt32) throws {
        let st = nv_webview_apple_reload(
            registry, surface.surface_id, surface.reload_gen, sessionId
        )
        if st != Int32(NV_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func stopLoading(surface: NvSurfaceToken, sessionId: UInt32) throws {
        let st = nv_webview_apple_stop_loading(
            registry, surface.surface_id, surface.reload_gen, sessionId
        )
        if st != Int32(NV_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func goBack(surface: NvSurfaceToken, sessionId: UInt32) throws {
        let st = nv_webview_apple_go_back(
            registry, surface.surface_id, surface.reload_gen, sessionId
        )
        if st != Int32(NV_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func goForward(surface: NvSurfaceToken, sessionId: UInt32) throws {
        let st = nv_webview_apple_go_forward(
            registry, surface.surface_id, surface.reload_gen, sessionId
        )
        if st != Int32(NV_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func setAllowsBackForward(
        surface: NvSurfaceToken,
        sessionId: UInt32,
        enabled: Bool
    ) throws {
        let st = nv_webview_apple_set_allows_back_forward(
            registry, surface.surface_id, surface.reload_gen, sessionId, enabled
        )
        if st != Int32(NV_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func navigationState(
        surface: NvSurfaceToken,
        sessionId: UInt32
    ) throws -> WebViewNavigationState {
        var raw = NvWebViewAppleNavState(
            progress_bps: 0,
            can_go_back: false,
            can_go_forward: false,
            is_loading: false,
            attached: false
        )
        let st = nv_webview_apple_navigation_state(
            registry, surface.surface_id, surface.reload_gen, sessionId, &raw
        )
        if st != Int32(NV_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
        return WebViewNavigationState(
            progressBps: raw.progress_bps,
            canGoBack: raw.can_go_back,
            canGoForward: raw.can_go_forward,
            isLoading: raw.is_loading,
            attached: raw.attached
        )
    }

    public func currentUrl(surface: NvSurfaceToken, sessionId: UInt32) throws -> String {
        final class StrBox { var value = "" }
        let box = StrBox()
        let ctx = Unmanaged.passUnretained(box).toOpaque()
        let st = nv_webview_apple_current_url(
            registry,
            surface.surface_id,
            surface.reload_gen,
            sessionId,
            { ctx, ptr, len in
                guard let ctx else { return }
                let out = Unmanaged<StrBox>.fromOpaque(ctx).takeUnretainedValue()
                out.value = decodeCString(ptr, len)
            },
            ctx
        )
        if st != Int32(NV_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
        return box.value
    }

    public func postMessage(
        surface: NvSurfaceToken,
        sessionId: UInt32,
        message: String
    ) throws {
        try callSessionUtf8(surface: surface, sessionId: sessionId, message, nv_webview_apple_post_message)
    }

    public func evaluateScript(
        surface: NvSurfaceToken,
        requestId: UInt64,
        sessionId: UInt32,
        script: String,
        completion: @escaping @Sendable (Result<String, DirectError>) -> Void
    ) {
        let box = WebViewEvalBox(completion)
        let ctx = Unmanaged.passRetained(box).toOpaque()
        let bytes = Array(script.utf8)
        bytes.withUnsafeBufferPointer { buf in
            let ptr = buf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: buf.count) { $0 }
            nv_webview_apple_evaluate_script(
                registry,
                surface.surface_id,
                surface.reload_gen,
                requestId,
                sessionId,
                ptr,
                buf.count,
                webViewEvalDoneTrampoline,
                ctx
            )
        }
    }

    public func onSurfaceTeardown(surface: NvSurfaceToken) {
        nv_webview_apple_on_surface_teardown(registry, surface.surface_id, surface.reload_gen)
    }

    public func cancel(surface _: NvSurfaceToken, requestId: UInt64) {
        nv_webview_apple_cancel(registry, requestId)
    }
}
