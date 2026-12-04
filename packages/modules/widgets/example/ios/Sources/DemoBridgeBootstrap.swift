import CNvWidgetsScene
import Foundation
import NativeViewWidgetsProviderApple

@_silgen_name("nv_widgets_demo_init")
private func nvWidgetsDemoInit() -> Int32

/// Process-wide bootstrap shared by both the host `.app` and the WidgetKit `.appex`.
public enum DemoWidgetBootstrap {
    public static let appGroupId = "group.io.github.nativeview.widgets-demo"
    public static let kindTodos = "todos"
    public static let kindFocus = "focus"
    public static let kindStatus = "status"

    private static let configuredBridge: NvWidgetCBridge = {
        _ = nvWidgetsDemoInit()
        let fns = NvWidgetCFunctions(
            configureContainer: nv_widget_configure_container,
            getTimeline: nv_widget_get_timeline,
            dispatchAction: nv_widget_dispatch_action,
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
            defaultConfigKind: kindTodos
        )
        return bridge
    }()

    /// Ensures the Rust widget runtime and container directory are initialized once.
    @discardableResult
    public static func ensureInitialized() -> NvWidgetCBridge {
        configuredBridge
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
/// when iOS cold-launches the extension for an `AppIntent` before `WidgetBundle.init()` runs.
@_cdecl("nv_widget_provider_bootstrap")
public func nvWidgetProviderBootstrap() {
    _ = DemoWidgetBootstrap.ensureInitialized()
}
