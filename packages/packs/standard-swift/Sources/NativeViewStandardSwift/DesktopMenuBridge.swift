import CNvAbi
import DesktopMenuHybridAbi
import Foundation
import NativeViewDesktopMenuApple
import NativeViewHost
import NativeViewHostAbi
import NativeViewWatchOS

/// Shared RAII bridge base registering an event-sink-bearing Apple Direct-FFI host onto an
/// `NvRuntimeSession` (`register_host_ops` / `unregister_host_ops` / `wire_bridge` /
/// `direct_event_emit`).
public class NvDirectSessionBridge<Host: AnyObject, Registration: AnyObject> {
    public let host: Host
    public let registration: Registration

    private let setSinkFn: (Host, NvDirectEventSink) -> Void
    private let shutdownFn: (Host) -> Void
    private let registerFn: (Registration, NvDirectRegisterOpsFn, NvDirectUnregisterOpsFn?, NvDirectRegisterWireBridgeFn?) -> Int32
    private let unregisterFn: (Registration) -> Void

    public init(
        host: Host,
        registration: Registration,
        setSink: @escaping (Host, NvDirectEventSink) -> Void,
        shutdown: @escaping (Host) -> Void,
        register: @escaping (Registration, NvDirectRegisterOpsFn, NvDirectUnregisterOpsFn?, NvDirectRegisterWireBridgeFn?) -> Int32,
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
        with session: NvRuntimeSession,
        wireRegisterFn: NvDirectRegisterWireBridgeFn? = nil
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
            setSinkFn(host, NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        }
        return rc
    }

    public func unregister() {
        setSinkFn(host, NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        unregisterFn(registration)
    }

    deinit {
        shutdownFn(host)
        unregisterFn(registration)
    }
}

/// Thin RAII bridge registering `NvDesktopMenuAppleHost` onto an `NvRuntimeSession`.
public final class NvDesktopMenuBridge: NvDirectSessionBridge<NvDesktopMenuAppleHost, DesktopMenuHostRegistration> {
    public init(applyToNSApp: Bool = true) {
        let host = NvDesktopMenuAppleHost(applyToNSApp: applyToNSApp)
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
