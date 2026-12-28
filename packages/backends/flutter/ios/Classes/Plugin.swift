@preconcurrency import Flutter
import UIKit

/// Minimal iOS plugin exposing the active `UIWindowScene` landscape cutout edge over
/// `io.github.nativeview/window_display_cutout`.
@objc(NvFlutterPlugin)
public final class NvFlutterPlugin: NSObject, FlutterPlugin {
    public static let channelName = "io.github.nativeview/window_display_cutout"

    private weak var channel: FlutterMethodChannel?

    public init(channel: FlutterMethodChannel? = nil) {
        self.channel = channel
        super.init()
    }

    public static func register(with registrar: FlutterPluginRegistrar) {
        let channel = FlutterMethodChannel(name: channelName, binaryMessenger: registrar.messenger())
        let instance = NvFlutterPlugin(channel: channel)
        registrar.addMethodCallDelegate(instance, channel: channel)
        registrar.publish(instance)
    }

    public func detachFromEngine(for registrar: FlutterPluginRegistrar) {
        channel?.setMethodCallHandler(nil)
        channel = nil
    }

    public func handle(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
        let method = call.method
        let run: @MainActor () -> Void = {
            guard method == "getLandscapeCutoutEdge" else {
                result(FlutterMethodNotImplemented)
                return
            }
            result(Self.landscapeCutoutEdge(for: Self.activeInterfaceOrientation()))
        }
        if Thread.isMainThread {
            MainActor.assumeIsolated(run)
        } else {
            DispatchQueue.main.async {
                MainActor.assumeIsolated(run)
            }
        }
    }

    /// Maps UIKit's `UIInterfaceOrientation` to the edge holding the sensor housing.
    /// UIKit names interface orientations after the home-button side, opposite the sensors:
    /// `.landscapeLeft` (home left) -> `"right"`; `.landscapeRight` (home right) -> `"left"`.
    public static func landscapeCutoutEdge(for orientation: UIInterfaceOrientation) -> String {
        switch orientation {
        case .landscapeLeft: return "right"
        case .landscapeRight: return "left"
        default: return "none"
        }
    }

    @MainActor
    private static func activeInterfaceOrientation() -> UIInterfaceOrientation {
        let scenes = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .filter { $0.session.role == .windowApplication }
        let scene = scenes.first(where: { $0.activationState == .foregroundActive && $0.windows.contains(where: \.isKeyWindow) })
            ?? scenes.first(where: { $0.activationState == .foregroundActive })
            ?? scenes.first(where: { $0.windows.contains(where: \.isKeyWindow) })
            ?? scenes.first(where: { $0.activationState == .foregroundInactive })
            ?? scenes.first
        return scene?.effectiveGeometry.interfaceOrientation ?? .unknown
    }
}
