import CNveAbi
import Foundation
import NveHost
import NveHostAbi
import NveWebViewAppleCore
import WebviewHybridAbi

private final class WebViewSinkBox: @unchecked Sendable {
    private let lock = NSLock()
    private var sink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)

    func set(_ newSink: NveDirectEventSink) {
        lock.lock()
        sink = newSink
        lock.unlock()
    }

    func get() -> NveDirectEventSink {
        lock.lock()
        let copy = sink
        lock.unlock()
        return copy
    }
}

private final class WebViewEvalBox: @unchecked Sendable {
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
        target: NveSurfaceToken(surface_id: surfaceId, reload_gen: reloadGen),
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
        target: NveSurfaceToken(surface_id: surfaceId, reload_gen: reloadGen),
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
        target: NveSurfaceToken(surface_id: surfaceId, reload_gen: reloadGen),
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
        target: NveSurfaceToken(surface_id: surfaceId, reload_gen: reloadGen),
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
    if status == Int32(NVE_WEBVIEW_APPLE_OK) {
        box.completion(.success(decodeCString(utf8, len)))
    } else {
        box.completion(.failure(.status(status)))
    }
}

/// Native Apple Direct-FFI WebView leaf (`WKWebView` on macOS/iOS/visionOS; honest unsupported on
/// tvOS/watchOS) backed by `NveWebViewAppleCore`.
public final class AppleWebViewHost: HybridWebViewHost, @unchecked Sendable {
    private let registry: OpaquePointer
    private let ownsRegistry: Bool
    private let sinkBox = WebViewSinkBox()

    public init(isolated: Bool = false) {
        self.registry = isolated
            ? nve_webview_apple_registry_create()
            : nve_webview_apple_registry_shared()
        self.ownsRegistry = isolated
    }

    deinit {
        setEventSink(NveDirectEventSink(sink_ctx: nil, emit_fn: nil))
        if ownsRegistry {
            nve_webview_apple_registry_destroy(registry)
        }
    }

    public func setEventSink(_ sink: NveDirectEventSink) {
        sinkBox.set(sink)
        if sink.emit_fn != nil {
            let cbs = NveWebViewAppleEventCallbacks(
                ctx: Unmanaged.passUnretained(sinkBox).toOpaque(),
                on_load_start: webViewLoadStartTrampoline,
                on_load_end: webViewLoadEndTrampoline,
                on_error: webViewErrorTrampoline,
                on_message: webViewMessageTrampoline
            )
            nve_webview_apple_set_event_callbacks(registry, cbs)
        } else {
            nve_webview_apple_set_event_callbacks(
                registry,
                NveWebViewAppleEventCallbacks(
                    ctx: nil,
                    on_load_start: nil,
                    on_load_end: nil,
                    on_error: nil,
                    on_message: nil
                )
            )
        }
    }

    public func capabilities(surface _: NveSurfaceToken) throws -> WebViewCapabilities {
        let raw = nve_webview_apple_capabilities()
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

    public func createSession(surface: NveSurfaceToken, config: WebViewConfig) throws -> UInt32 {
        let urlBytes = Array(config.initialUrl.utf8)
        let uaBytes = config.userAgent.map { Array($0.utf8) } ?? []
        var sid: UInt32 = 0
        let st = urlBytes.withUnsafeBufferPointer { urlBuf in
            uaBytes.withUnsafeBufferPointer { uaBuf in
                let urlPtr = urlBuf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: urlBuf.count) { $0 }
                let uaPtr = uaBuf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: uaBuf.count) { $0 }
                return nve_webview_apple_create_session(
                    registry,
                    surface.surface_id,
                    surface.reload_gen,
                    urlPtr,
                    urlBuf.count,
                    config.allowsBackForward,
                    config.javascriptEnabled,
                    uaPtr,
                    uaBuf.count,
                    &sid
                )
            }
        }
        if st != Int32(NVE_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
        return sid
    }

    public func closeSession(surface: NveSurfaceToken, sessionId: UInt32) throws {
        let st = nve_webview_apple_close_session(
            registry, surface.surface_id, surface.reload_gen, sessionId
        )
        if st != Int32(NVE_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func navigate(surface: NveSurfaceToken, sessionId: UInt32, url: String) throws {
        let bytes = Array(url.utf8)
        let st = bytes.withUnsafeBufferPointer { buf in
            let ptr = buf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: buf.count) { $0 }
            return nve_webview_apple_navigate(
                registry, surface.surface_id, surface.reload_gen, sessionId, ptr, buf.count
            )
        }
        if st != Int32(NVE_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func loadHtml(
        surface: NveSurfaceToken,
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
                return nve_webview_apple_load_html(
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
        if st != Int32(NVE_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func reload(surface: NveSurfaceToken, sessionId: UInt32) throws {
        let st = nve_webview_apple_reload(
            registry, surface.surface_id, surface.reload_gen, sessionId
        )
        if st != Int32(NVE_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func stopLoading(surface: NveSurfaceToken, sessionId: UInt32) throws {
        let st = nve_webview_apple_stop_loading(
            registry, surface.surface_id, surface.reload_gen, sessionId
        )
        if st != Int32(NVE_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func goBack(surface: NveSurfaceToken, sessionId: UInt32) throws {
        let st = nve_webview_apple_go_back(
            registry, surface.surface_id, surface.reload_gen, sessionId
        )
        if st != Int32(NVE_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func goForward(surface: NveSurfaceToken, sessionId: UInt32) throws {
        let st = nve_webview_apple_go_forward(
            registry, surface.surface_id, surface.reload_gen, sessionId
        )
        if st != Int32(NVE_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func setAllowsBackForward(
        surface: NveSurfaceToken,
        sessionId: UInt32,
        enabled: Bool
    ) throws {
        let st = nve_webview_apple_set_allows_back_forward(
            registry, surface.surface_id, surface.reload_gen, sessionId, enabled
        )
        if st != Int32(NVE_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func navigationState(
        surface: NveSurfaceToken,
        sessionId: UInt32
    ) throws -> WebViewNavigationState {
        var raw = NveWebViewAppleNavState(
            progress_bps: 0,
            can_go_back: false,
            can_go_forward: false,
            is_loading: false,
            attached: false
        )
        let st = nve_webview_apple_navigation_state(
            registry, surface.surface_id, surface.reload_gen, sessionId, &raw
        )
        if st != Int32(NVE_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
        return WebViewNavigationState(
            progressBps: raw.progress_bps,
            canGoBack: raw.can_go_back,
            canGoForward: raw.can_go_forward,
            isLoading: raw.is_loading,
            attached: raw.attached
        )
    }

    public func currentUrl(surface: NveSurfaceToken, sessionId: UInt32) throws -> String {
        final class StrBox { var value = "" }
        let box = StrBox()
        let ctx = Unmanaged.passUnretained(box).toOpaque()
        let st = nve_webview_apple_current_url(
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
        if st != Int32(NVE_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
        return box.value
    }

    public func postMessage(
        surface: NveSurfaceToken,
        sessionId: UInt32,
        message: String
    ) throws {
        let bytes = Array(message.utf8)
        let st = bytes.withUnsafeBufferPointer { buf in
            let ptr = buf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: buf.count) { $0 }
            return nve_webview_apple_post_message(
                registry, surface.surface_id, surface.reload_gen, sessionId, ptr, buf.count
            )
        }
        if st != Int32(NVE_WEBVIEW_APPLE_OK) { throw DirectError.status(st) }
    }

    public func evaluateScript(
        surface: NveSurfaceToken,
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
            nve_webview_apple_evaluate_script(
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

    public func onSurfaceTeardown(surface: NveSurfaceToken) {
        nve_webview_apple_on_surface_teardown(registry, surface.surface_id, surface.reload_gen)
    }

    public func cancel(surface _: NveSurfaceToken, requestId: UInt64) {
        nve_webview_apple_cancel(registry, requestId)
    }
}
