import CNveWidgetsScene
import Foundation
import NveWidgetsProviderApple

@_silgen_name("nve_widgets_demo_init")
private func nveWidgetsDemoInit() -> Int32

/// Process-wide bootstrap shared by both the host `.app` and the WidgetKit `.appex`.
public enum DemoWidgetBootstrap {
    public static let appGroupId = "group.dev.nve.widgets-demo"
    public static let kindTodos = "todos"
    public static let kindFocus = "focus"
    public static let kindStatus = "status"

    private static let configuredBridge: NveWidgetCBridge = {
        _ = nveWidgetsDemoInit()
        let fns = NveWidgetCFunctions(
            configureContainer: nve_widget_configure_container,
            getTimeline: nve_widget_get_timeline,
            dispatchAction: nve_widget_dispatch_action,
            completeHttpAction: nve_widget_complete_http_action,
            listConfigOptions: nve_widget_list_config_options,
            freeBuffer: nve_widget_free_buffer,
            batchBegin: nve_widget_batch_begin,
            batchRender: nve_widget_batch_render,
            batchResourcePayload: nve_widget_batch_resource_payload,
            batchEnd: nve_widget_batch_end
        )
        let bridge = NveWidgetCBridge(functions: fns)
        let dir = resolveContainerDirectory()
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try? bridge.configureContainer(dir.path)
        NveWidgetProviderRuntime.shared.configure(
            bridge: bridge,
            defaultConfigKind: kindTodos
        )
        return bridge
    }()

    /// Ensures the Rust widget runtime and container directory are initialized once.
    @discardableResult
    public static func ensureInitialized() -> NveWidgetCBridge {
        configuredBridge
    }

    private static func resolveContainerDirectory() -> URL {
        if let groupURL = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: appGroupId
        ) {
            return groupURL.appendingPathComponent("nve-widgets-demo", isDirectory: true)
        }
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return base.appendingPathComponent("nve-widgets-demo", isDirectory: true)
    }
}

/// Optional process bootstrap hook invoked lazily by `NveWidgetProviderRuntime.currentBridge()`
/// when iOS cold-launches the extension for an `AppIntent` before `WidgetBundle.init()` runs.
@_cdecl("nve_widget_provider_bootstrap")
public func nveWidgetProviderBootstrap() {
    _ = DemoWidgetBootstrap.ensureInitialized()
}
