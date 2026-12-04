import CNvAbi
import Foundation
import NativeViewAppSceneApple
import NativeViewCameraApple
import NativeViewClipboardApple
import NativeViewDesktopMenuApple
import NativeViewFilesystemApple
import NativeViewHapticsApple
import NativeViewHost
import NativeViewLinkingApple
import NativeViewSecureStoreApple
import NativeViewSwiftUI
import NativeViewSystemEnvApple
import NativeViewVideoApple
import NativeViewWebViewApple

/// Thin SwiftUI host lifecycle container for the Apple Direct-FFI OS module leaves.
public final class NvDirectOsModules: @unchecked Sendable {
    public let clipboard: AppleClipboardHost
    public let filesystem = AppleFilesystemHost()
    public let secureStore = AppleSecureStoreHost()
    public let linking = AppleLinkingHost()
    public let systemEnv = AppleSystemEnvHost()
    public let haptics = AppleHapticsHost()
    public let desktopMenu: NvDesktopMenuAppleHost
    public let appScene = NvAppSceneAppleHost()
    public let webView = AppleWebViewHost()
    public let camera = AppleCameraHost()
    public let video = AppleVideoHost()

    private let clipboardReg: ClipboardHostRegistration
    private let filesystemReg: FilesystemHostRegistration
    private let secureStoreReg: SecureStoreHostRegistration
    private let linkingReg: LinkingHostRegistration
    private let systemEnvReg: SystemEnvHostRegistration
    private let hapticsReg: HapticsHostRegistration
    private let desktopMenuReg: DesktopMenuHostRegistration
    private let appSceneReg: AppSceneHostRegistration
    private let webViewReg: WebViewHostRegistration
    private let videoReg: VideoHostRegistration

    public init(pasteboardName: String? = nil, applyMenuToNSApp: Bool = true) {
        self.clipboard = AppleClipboardHost(pasteboardName: pasteboardName)
        self.desktopMenu = NvDesktopMenuAppleHost(applyToNSApp: applyMenuToNSApp)
        self.clipboardReg = ClipboardHostRegistration(clipboard); self.filesystemReg = FilesystemHostRegistration(filesystem)
        self.secureStoreReg = SecureStoreHostRegistration(secureStore); self.linkingReg = LinkingHostRegistration(linking)
        self.systemEnvReg = SystemEnvHostRegistration(systemEnv); self.hapticsReg = HapticsHostRegistration(haptics)
        self.desktopMenuReg = DesktopMenuHostRegistration(desktopMenu); self.appSceneReg = AppSceneHostRegistration(appScene)
        self.webViewReg = WebViewHostRegistration(webView); self.videoReg = VideoHostRegistration(video)
    }

    deinit { appScene.shutdown(); desktopMenu.shutdown(); unregisterAll() }

    @discardableResult
    public func registerAll(on session: NvRuntimeSession, wireRegisterFn: NvDirectRegisterWireBridgeFn? = nil) -> Int32 {
        registerAll(registerFn: session.directRegisterOpsFn, unregisterFn: session.directUnregisterOpsFn,
                    eventSink: session.directEventSink, wireRegisterFn: wireRegisterFn ?? session.directRegisterWireBridgeFn)
    }

    @discardableResult
    public func registerAll(
        registerFn: NvDirectRegisterOpsFn, unregisterFn: NvDirectUnregisterOpsFn?, eventSink: NvDirectEventSink,
        wireRegisterFn: NvDirectRegisterWireBridgeFn? = NvRuntimeSession.linkedWireBridgeRegisterFn()
    ) -> Int32 {
        desktopMenu.setEventSink(eventSink); appScene.setEventSink(eventSink); camera.setEventSink(eventSink)
        let codes: [Int32] = [
            clipboardReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            filesystemReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            secureStoreReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            linkingReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            systemEnvReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            hapticsReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            desktopMenuReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            appSceneReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            webViewReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            camera.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
            videoReg.register(with: registerFn, unregister: unregisterFn, wireRegister: wireRegisterFn),
        ]
        if let err = codes.first(where: { $0 < 0 }) { unregisterAll(); return err }
        linking.setEventSink(eventSink); webView.setEventSink(eventSink); video.setEventSink(eventSink)
        systemEnv.startObserving(sink: eventSink)
        return ModStatus.ok.rawValue
    }

    public func unregisterAll() {
        let nullSink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)
        systemEnv.stopObserving(); linking.setEventSink(nullSink); desktopMenu.setEventSink(nullSink)
        appScene.setEventSink(nullSink); webView.setEventSink(nullSink); camera.setEventSink(nullSink); video.setEventSink(nullSink)
        videoReg.unregister(); camera.unregister(); webViewReg.unregister(); appSceneReg.unregister(); desktopMenuReg.unregister()
        hapticsReg.unregister(); systemEnvReg.unregister(); linkingReg.unregister(); secureStoreReg.unregister()
        filesystemReg.unregister(); clipboardReg.unregister()
    }

    @discardableResult
    public func handleIncomingUrl(_ url: URL, target: NvSurfaceToken = NvSurfaceToken(surface_id: 0, reload_gen: 0)) -> Int32 {
        linking.handleIncomingUrl(url.absoluteString, target: target)
    }

    @discardableResult
    public func notifyThemeChanged() -> Int32 { systemEnv.notifyThemeChanged() }
}
