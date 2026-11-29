import CNveAbi
import Foundation
import NveClipboardApple
import NveFilesystemApple
import NveHapticsApple
import NveHost
import NveLinkingApple
import NveSecureStoreApple
import NveSystemEnvApple

/// Thin SwiftUI host lifecycle container for the 6 Apple Direct-FFI OS module leaves.
///
/// All OS capability logic lives in `packages/modules/<cap>/apple/Sources/Nve<Pascal>Apple`.
/// This wrapper only instantiates the 6 leaves, registers them with `NveRuntimeApi` v8, forwards
/// OS push events into `directEventSink`, and unregisters cleanly on teardown.
public final class NveDirectOsModules: @unchecked Sendable {
    public let clipboard: AppleClipboardHost
    public let filesystem: AppleFilesystemHost
    public let secureStore: AppleSecureStoreHost
    public let linking: AppleLinkingHost
    public let systemEnv: AppleSystemEnvHost
    public let haptics: AppleHapticsHost

    private let clipboardReg: ClipboardHostRegistration
    private let filesystemReg: FilesystemHostRegistration
    private let secureStoreReg: SecureStoreHostRegistration
    private let linkingReg: LinkingHostRegistration
    private let systemEnvReg: SystemEnvHostRegistration
    private let hapticsReg: HapticsHostRegistration

    public init(pasteboardName: String? = nil) {
        self.clipboard = AppleClipboardHost(pasteboardName: pasteboardName)
        self.filesystem = AppleFilesystemHost()
        self.secureStore = AppleSecureStoreHost()
        self.linking = AppleLinkingHost()
        self.systemEnv = AppleSystemEnvHost()
        self.haptics = AppleHapticsHost()
        self.clipboardReg = ClipboardHostRegistration(clipboard)
        self.filesystemReg = FilesystemHostRegistration(filesystem)
        self.secureStoreReg = SecureStoreHostRegistration(secureStore)
        self.linkingReg = LinkingHostRegistration(linking)
        self.systemEnvReg = SystemEnvHostRegistration(systemEnv)
        self.hapticsReg = HapticsHostRegistration(haptics)
    }

    deinit {
        unregisterAll()
    }

    /// Registers all 6 leaves (and `wireToDirect` bridges for `nve pair`) against `session`.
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

    /// Registers all 6 leaves against explicit `NveRuntimeApi` v8 callbacks.
    @discardableResult
    public func registerAll(
        registerFn: NveDirectRegisterOpsFn,
        unregisterFn: NveDirectUnregisterOpsFn?,
        eventSink: NveDirectEventSink,
        wireRegisterFn: NveDirectRegisterWireBridgeFn? = NveRuntimeSession.linkedWireBridgeRegisterFn()
    ) -> Int32 {
        let codes: [Int32] = [
            clipboardReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            filesystemReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            secureStoreReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            linkingReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            systemEnvReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            hapticsReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
        ]
        if let err = codes.first(where: { $0 < 0 }) {
            unregisterAll()
            return err
        }
        linking.startObserving(sink: eventSink)
        systemEnv.startObserving(sink: eventSink)
        return ModStatus.ok.rawValue
    }

    /// Stops OS push observers and unregisters all 6 leaves cleanly.
    public func unregisterAll() {
        systemEnv.stopObserving()
        linking.stopObserving()
        hapticsReg.unregister()
        systemEnvReg.unregister()
        linkingReg.unregister()
        secureStoreReg.unregister()
        filesystemReg.unregister()
        clipboardReg.unregister()
    }

    /// Forwards an incoming SwiftUI `.onOpenURL` / `AppDelegate` deep-link URL into the runtime.
    @discardableResult
    public func handleIncomingUrl(_ url: URL) -> Int32 {
        linking.handleIncomingUrl(url.absoluteString)
    }

    /// Re-snapshots and pushes the current appearance/accessibility theme into `DirectEventHub`.
    @discardableResult
    public func notifyThemeChanged() -> Int32 {
        systemEnv.notifyThemeChanged()
    }
}
