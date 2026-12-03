import CNveAbi
import DesktopMenuHybridAbi
import Foundation
import NveDesktopMenuApple
import NveHost
import NveSwiftUI

/// Shared RAII bridge base registering an event-sink-bearing Apple Direct-FFI host onto an
/// `NveRuntimeSession` (`register_host_ops` / `unregister_host_ops` / `wire_bridge` /
/// `direct_event_emit`).
public class NveDirectSessionBridge<Host: AnyObject, Registration: AnyObject> {
    public let host: Host
    public let registration: Registration

    private let setSinkFn: (Host, NveDirectEventSink) -> Void
    private let shutdownFn: (Host) -> Void
    private let registerFn: (Registration, NveDirectRegisterOpsFn, NveDirectUnregisterOpsFn?, NveDirectRegisterWireBridgeFn?) -> Int32
    private let unregisterFn: (Registration) -> Void

    public init(
        host: Host,
        registration: Registration,
        setSink: @escaping (Host, NveDirectEventSink) -> Void,
        shutdown: @escaping (Host) -> Void,
        register: @escaping (Registration, NveDirectRegisterOpsFn, NveDirectUnregisterOpsFn?, NveDirectRegisterWireBridgeFn?) -> Int32,
        unregister: @escaping (Registration) -> Void
    ) {
        self.host = host
        self.registration = registration
        self.setSinkFn = setSink
        self.shutdownFn = shutdown
        self.registerFn = register
        self.unregisterFn = unregister
    }

    @discardableResult
    public func register(
        with session: NveRuntimeSession,
        wireRegisterFn: NveDirectRegisterWireBridgeFn? = nil
    ) -> Int32 {
        unregister()
        setSinkFn(host, session.directEventSink)
        let rc = registerFn(
            registration,
            session.directRegisterOpsFn,
            session.directUnregisterOpsFn,
            wireRegisterFn ?? session.directRegisterWireBridgeFn
        )
        if rc < 0 {
            setSinkFn(host, NveDirectEventSink(sink_ctx: nil, emit_fn: nil))
        }
        return rc
    }

    public func unregister() {
        setSinkFn(host, NveDirectEventSink(sink_ctx: nil, emit_fn: nil))
        unregisterFn(registration)
    }

    deinit {
        shutdownFn(host)
        unregisterFn(registration)
    }
}

/// Thin RAII bridge registering `NveDesktopMenuAppleHost` onto an `NveRuntimeSession`.
public final class NveDesktopMenuBridge: NveDirectSessionBridge<NveDesktopMenuAppleHost, DesktopMenuHostRegistration> {
    public init(applyToNSApp: Bool = true) {
        let host = NveDesktopMenuAppleHost(applyToNSApp: applyToNSApp)
        super.init(
            host: host,
            registration: DesktopMenuHostRegistration(host),
            setSink: { $0.setEventSink($1) },
            shutdown: { $0.shutdown() },
            register: { $0.register(with: $1, unregister: $2, wireRegister: $3) },
            unregister: { $0.unregister() }
        )
    }
}
