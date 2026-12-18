import CNvAbi
import Foundation
import NativeViewHost
import NativeViewWidgetsHostApple

final class DemoWidgetsHostProvider: WidgetsHostProvider, @unchecked Sendable {
    var reloads: [String?] = []
    func reloadTimelines(surface: NvSurfaceToken, kind: String?) throws { reloads.append(kind) }
    func activeWidgets(surface: NvSurfaceToken) throws -> [ActiveWidgetInfo] {
        [ActiveWidgetInfo(kind: "todos", family: 1, instanceId: "todos:0", configId: nil)]
    }
    func sharedContainerDir(surface: NvSurfaceToken) throws -> String { "/tmp/nv-widgets-demo" }
    func startLiveActivity(surface: NvSurfaceToken, req: LiveActivityStartRequest) throws -> String { "act-1" }
    func updateLiveActivity(surface: NvSurfaceToken, req: LiveActivityUpdateRequest) throws {}
    func endLiveActivity(surface: NvSurfaceToken, req: LiveActivityEndRequest) throws {}
    func liveActivityCapabilities(surface: NvSurfaceToken) throws -> LiveActivityCapabilities {
        LiveActivityCapabilities(supported: true, enabled: true)
    }
    func activeLiveActivities(surface: NvSurfaceToken) throws -> [ActiveLiveActivityInfo] { [] }
}

let provider = DemoWidgetsHostProvider()
NvServiceRegistry.shared.registerProvider(provider, for: WidgetsHostDirectConstants.serviceId)

// #region quickstart
let widgets = WidgetsHostClient()
let dir = try widgets.sharedContainerDir()
try widgets.reloadTimelines("todos")
let active = try widgets.activeWidgets()
// #endregion quickstart

precondition(dir == "/tmp/nv-widgets-demo" && active.count == 1 && provider.reloads == ["todos"])
NvServiceRegistry.shared.clear()
print("Swift WidgetsHostClient example passed")
