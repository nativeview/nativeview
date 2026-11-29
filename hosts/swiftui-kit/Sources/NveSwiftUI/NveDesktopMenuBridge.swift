import CNveAbi
import DesktopMenuHybridAbi
import Foundation
import NveDesktopMenuApple
import NveHost

/// Thin RAII bridge registering `NveDesktopMenuAppleHost` onto an `NveRuntimeSession`
/// via ABI v8 Direct-First Hybrid FFI (`register_host_ops` / `unregister_host_ops` /
/// `wire_bridge` / `direct_event_emit`). Stores the `unregister_host_ops` callback directly
/// inside `DesktopMenuHostRegistration` so teardown always drains `DirectHostRegistry::global()`
/// even if `session` was already deallocated.
public final class NveDesktopMenuBridge {
    public let host: NveDesktopMenuAppleHost
    public let registration: DesktopMenuHostRegistration

    public init(applyToNSApp: Bool = true) {
        self.host = NveDesktopMenuAppleHost(applyToNSApp: applyToNSApp)
        self.registration = DesktopMenuHostRegistration(host)
    }

    /// Registers the desktop-menu host ops table (and wire bridge for `nve pair`) into `session`'s
    /// Direct-FFI registry and wires `session.directEventSink` for AppKit menu/tray push events.
    @discardableResult
    public func register(
        with session: NveRuntimeSession,
        wireRegisterFn: NveDirectRegisterWireBridgeFn? = nil
    ) -> Int32 {
        unregister()
        host.setEventSink(session.directEventSink)
        let rc = registration.register(
            with: session.directRegisterOpsFn,
            unregister: session.directUnregisterOpsFn,
            wireRegister: wireRegisterFn ?? session.directRegisterWireBridgeFn
        )
        if rc < 0 {
            host.setEventSink(NveDirectEventSink(sink_ctx: nil, emit_fn: nil))
        }
        return rc
    }

    /// Clears the event sink and unregisters the desktop-menu host ops table from the runtime registry.
    public func unregister() {
        host.setEventSink(NveDirectEventSink(sink_ctx: nil, emit_fn: nil))
        registration.unregister()
    }

    deinit {
        host.shutdown()
        registration.unregister()
    }
}
