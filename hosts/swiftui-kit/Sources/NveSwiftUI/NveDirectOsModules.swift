import CNveAbi
import Foundation
import NveClipboardApple
import NveDesktopMenuApple
import NveFilesystemApple
import NveHapticsApple
import NveHost
import NveLinkingApple
import NveSecureStoreApple
import NveSystemEnvApple

/// Thin SwiftUI host lifecycle container for the 7 Apple Direct-FFI OS module leaves.
///
/// All OS capability logic lives in `packages/modules/<cap>/apple/Sources/Nve<Pascal>Apple`.
/// This wrapper only instantiates the 7 leaves, registers them with `NveRuntimeApi` v8, forwards
/// OS push events into `directEventSink`, and unregisters cleanly on teardown.
public final class NveDirectOsModules: @unchecked Sendable {
    public let clipboard: AppleClipboardHost
    public let filesystem: AppleFilesystemHost
    public let secureStore: AppleSecureStoreHost
    public let linking: AppleLinkingHost
    public let systemEnv: AppleSystemEnvHost
    public let haptics: AppleHapticsHost
    public let desktopMenu: NveDesktopMenuAppleHost

    private let clipboardReg: ClipboardHostRegistration
    private let filesystemReg: FilesystemHostRegistration
    private let secureStoreReg: SecureStoreHostRegistration
    private let linkingReg: LinkingHostRegistration
    private let systemEnvReg: SystemEnvHostRegistration
    private let hapticsReg: HapticsHostRegistration
    private let desktopMenuReg: DesktopMenuHostRegistration

    public init(pasteboardName: String? = nil, applyMenuToNSApp: Bool = true, initialUrl: String? = nil) {
        self.clipboard = AppleClipboardHost(pasteboardName: pasteboardName)
        self.filesystem = AppleFilesystemHost()
        self.secureStore = AppleSecureStoreHost()
        self.linking = AppleLinkingHost(initialUrl: initialUrl)
        self.systemEnv = AppleSystemEnvHost()
        self.haptics = AppleHapticsHost()
        self.desktopMenu = NveDesktopMenuAppleHost(applyToNSApp: applyMenuToNSApp)
        self.clipboardReg = ClipboardHostRegistration(clipboard)
        self.filesystemReg = FilesystemHostRegistration(filesystem)
        self.secureStoreReg = SecureStoreHostRegistration(secureStore)
        self.linkingReg = LinkingHostRegistration(linking)
        self.systemEnvReg = SystemEnvHostRegistration(systemEnv)
        self.hapticsReg = HapticsHostRegistration(haptics)
        self.desktopMenuReg = DesktopMenuHostRegistration(desktopMenu)
    }

    deinit {
        desktopMenu.shutdown()
        unregisterAll()
    }

    /// Registers all 7 leaves (and `wireToDirect` bridges for `nve pair`) against `session`.
    @discardableResult
    public func registerAll(
        on session: NveRuntimeSession,
        wireRegisterFn: NveDirectRegisterWireBridgeFn? = nil
    ) -> Int32 {
        registerAll(
            registerFn: session.directRegisterOpsFn,
            unregisterFn: session.directUnregisterOpsFn,
            eventSink: session.directEventSink,
            wireRegisterFn: wireRegisterFn ?? session.directRegisterWireBridgeFn
        )
    }

    /// Registers all 7 leaves against explicit `NveRuntimeApi` v8 callbacks.
    @discardableResult
    public func registerAll(
        registerFn: NveDirectRegisterOpsFn,
        unregisterFn: NveDirectUnregisterOpsFn?,
        eventSink: NveDirectEventSink,
        wireRegisterFn: NveDirectRegisterWireBridgeFn? = NveRuntimeSession.linkedWireBridgeRegisterFn()
    ) -> Int32 {
        desktopMenu.setEventSink(eventSink)
        let codes: [Int32] = [
            clipboardReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            filesystemReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            secureStoreReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            linkingReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            systemEnvReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            hapticsReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            desktopMenuReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
        ]
        if let err = codes.first(where: { $0 < 0 }) {
            unregisterAll()
            return err
        }
        linking.startObserving(sink: eventSink)
        systemEnv.startObserving(sink: eventSink)
        return ModStatus.ok.rawValue
    }

    /// Stops OS push observers and unregisters all 7 leaves cleanly.
    public func unregisterAll() {
        systemEnv.stopObserving()
        linking.stopObserving()
        desktopMenu.setEventSink(NveDirectEventSink(sink_ctx: nil, emit_fn: nil))
        desktopMenuReg.unregister()
        hapticsReg.unregister()
        systemEnvReg.unregister()
        linkingReg.unregister()
        secureStoreReg.unregister()
        filesystemReg.unregister()
        clipboardReg.unregister()
    }

    /// Forwards an incoming SwiftUI `.onOpenURL` / `AppDelegate` deep-link URL into the runtime.
    @discardableResult
    public func handleIncomingUrl(
        _ url: URL,
        target: NveSurfaceToken = NveSurfaceToken(surface_id: 0, reload_gen: 0)
    ) -> Int32 {
        linking.handleIncomingUrl(url.absoluteString, target: target)
    }

    /// Re-snapshots and pushes the current appearance/accessibility theme into `DirectEventHub`.
    @discardableResult
    public func notifyThemeChanged() -> Int32 {
        systemEnv.notifyThemeChanged()
    }
}
