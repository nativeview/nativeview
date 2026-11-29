import CNveAbi
import DesktopMenuHybridAbi
import Foundation
import NveDesktopMenuApple
import NveHost

/// Thin RAII bridge registering `NveDesktopMenuAppleHost` onto an `NveRuntimeSession`
/// via ABI v8 Direct-First Hybrid FFI (`register_host_ops` / `unregister_host_ops` /
/// `direct_event_emit`). Zero business logic lives in `hosts/swiftui-kit`.
public final class NveDesktopMenuBridge {
    public let host: NveDesktopMenuAppleHost
    public let registration: DesktopMenuHostRegistration
    private weak var session: NveRuntimeSession?
    private var isRegistered = false

    public init(applyToNSApp: Bool = true) {
        self.host = NveDesktopMenuAppleHost(applyToNSApp: applyToNSApp)
        self.registration = DesktopMenuHostRegistration(host)
    }

    /// Registers the desktop-menu host ops table into `session`'s global Direct-FFI registry and
    /// wires `session.directEventSink` for AppKit menu/tray push events.
    @discardableResult
    public func register(with session: NveRuntimeSession) -> Int32 {
        if isRegistered { unregister() }
        host.setEventSink(session.directEventSink)
        let rc = session.registerHostOps(
            interfaceId: DesktopMenuDirectConstants.serviceId,
            schemaHash: DesktopMenuDirectConstants.schemaHash,
            ops: UnsafeRawPointer(registration.opsPointer),
            opsSize: MemoryLayout<NveModDesktopMenuHostOps>.stride
        )
        if rc >= 0 {
            self.session = session
            self.isRegistered = true
        }
        return rc
    }

    /// Unregisters the desktop-menu host ops table from the runtime registry (draining active leases).
    public func unregister() {
        guard isRegistered else { return }
        if let session {
            _ = session.unregisterHostOps(
                interfaceId: DesktopMenuDirectConstants.serviceId,
                schemaHash: DesktopMenuDirectConstants.schemaHash,
                ops: UnsafeRawPointer(registration.opsPointer)
            )
        }
        isRegistered = false
        session = nil
    }

    deinit {
        unregister()
    }
}
