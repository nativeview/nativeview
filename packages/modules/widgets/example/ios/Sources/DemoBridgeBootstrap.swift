import CNvAbi
import CNvWidgetsScene
import Foundation
import NativeViewWidgetsProviderApple

@_silgen_name("nv_widgets_demo_init")
private func nvWidgetsDemoInit() -> Int32

private final class DemoActionDispatchNotifier: @unchecked Sendable {
    private let lock = NSLock()
    private var handler: (@Sendable () -> Void)?

    func set(_ newHandler: (@Sendable () -> Void)?) {
        lock.lock()
        handler = newHandler
        lock.unlock()
    }

    func notify() {
        lock.lock()
        let current = handler
        lock.unlock()
        current?()
    }
}

private let demoActionDispatchNotifier = DemoActionDispatchNotifier()

private func demoDispatchActionTrampoline(
    _ reqPtr: UnsafePointer<UInt8>?,
    _ reqLen: UInt32,
    _ outResult: UnsafeMutablePointer<NvBufferSlice>?
) -> Int32 {
    let rc = nv_widget_dispatch_action(reqPtr, reqLen, outResult)
    if rc == 0 {
        demoActionDispatchNotifier.notify()
    }
    return rc
}

/// Process-wide bootstrap shared by both the host `.app` and the WidgetKit `.appex`.
public enum DemoWidgetBootstrap {
    public static let appGroupId = "group.io.github.nativeview.widgets-demo"
    public static let kindTodos = "todos"
    public static let kindFocus = "focus"
    public static let kindStatus = "status"
    public static let kindCelestial = "celestial"

    /// Posted whenever a Rust widget or Live Activity action updates persisted demo state.
    public static let didUpdateStateNotification = Notification.Name(
        "io.github.nativeview.widgets-demo.didUpdateState"
    )

    private static let configuredBridge: NvWidgetCBridge = {
        _ = nvWidgetsDemoInit()
        let fns = NvWidgetCFunctions(
            configureContainer: nv_widget_configure_container,
            getTimeline: nv_widget_get_timeline,
            dispatchAction: demoDispatchActionTrampoline,
            completeHttpAction: nv_widget_complete_http_action,
            listConfigOptions: nv_widget_list_config_options,
            freeBuffer: nv_widget_free_buffer,
            batchBegin: nv_widget_batch_begin,
            batchRender: nv_widget_batch_render,
            batchResourcePayload: nv_widget_batch_resource_payload,
            batchEnd: nv_widget_batch_end
        )
        let bridge = NvWidgetCBridge(functions: fns)
        let dir = resolveContainerDirectory()
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try? bridge.configureContainer(dir.path)
        NvWidgetProviderRuntime.shared.configure(
            bridge: bridge,
            reloadTimeline: { kind in
                NvWidgetProviderRuntime.defaultReloadTimeline(kind)
                if kind == nil || kind == kindCelestial {
                    demoActionDispatchNotifier.notify()
                }
            },
            defaultConfigKind: kindTodos
        )
        return bridge
    }()

    /// Ensures the Rust widget runtime and container directory are initialized once.
    @discardableResult
    public static func ensureInitialized() -> NvWidgetCBridge {
        configuredBridge
    }

    /// Registers an optional host-app callback fired after any widget/Live Activity action commits.
    public static func setOnActionDispatched(_ handler: (@Sendable () -> Void)?) {
        demoActionDispatchNotifier.set(handler)
    }

    private static func resolveContainerDirectory() -> URL {
        if let groupURL = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: appGroupId
        ) {
            return groupURL.appendingPathComponent("nv-widgets-demo", isDirectory: true)
        }
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return base.appendingPathComponent("nv-widgets-demo", isDirectory: true)
    }
}

/// Optional process bootstrap hook invoked lazily by `NvWidgetProviderRuntime.currentBridge()`
/// when iOS cold-launches the extension or host app for an `AppIntent` before `init()` runs.
@_cdecl("nv_widget_provider_bootstrap")
public func nvWidgetProviderBootstrap() {
    _ = DemoWidgetBootstrap.ensureInitialized()
}
