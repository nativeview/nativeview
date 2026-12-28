import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import Network

/// Create one monitor per host and keep it alive with its registration.
public final class AppleNetworkHost: NetworkProvider, Sendable {
    private let monitor = NWPathMonitor()
    private let current = NvLockedState<NetworkStatus?>(nil)
    private let queue = DispatchQueue(label: "org.nativeview.network")

    public init(changed: @escaping @Sendable (NetworkStatus) -> Void = { _ in }) {
        monitor.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            let next = Self.snapshot(path)
            guard self.current.value != next else { return }
            self.current.value = next
            changed(next)
        }
        monitor.start(queue: queue)
    }

    private static func snapshot(_ path: NWPath) -> NetworkStatus {
        let link: InterfaceType = if path.usesInterfaceType(.wifi) { .wifi }
            else if path.usesInterfaceType(.cellular) { .cellular }
            else if path.usesInterfaceType(.wiredEthernet) { .ethernet }
            else if path.usesInterfaceType(.loopback) { .loopback }
            else if path.status == .satisfied { .other } else { .none }
        return NetworkStatus(online: path.status == .satisfied, link: link,
            metered: path.isExpensive, constrained: path.isConstrained, expensive: path.isExpensive)
    }

    public func status(surface: NvSurfaceToken) throws -> NetworkStatus {
        current.value ?? Self.snapshot(monitor.currentPath)
    }

    deinit { monitor.cancel() }
}

extension AppleNetworkHost {
    /// Install a provider and route its updates through the generated event encoder.
    public static func install() {
        let hub = NvLocalEventHub()
        let provider = AppleNetworkHost { snapshot in
            _ = NetworkHostRegistration.emitChanged(sink: hub.directEventSink,
                target: NvSurfaceToken(surface_id: 0, reload_gen: 0), snapshot: snapshot)
        }
        let id = NetworkDirectConstants.serviceId
        NvServiceRegistry.shared.registerEventTransport(hub, for: id)
        NvServiceRegistry.shared.registerProvider(provider, for: id)
    }
}
