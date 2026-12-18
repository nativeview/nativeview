import Foundation
import NativeViewCameraApple
import NativeViewHost

/// Queries live macOS/iOS AVFoundation camera capabilities and devices through `CameraClient`.
@main
struct CameraSwiftExample {
    static func main() throws {
        // #region quickstart
        let host = AppleCameraHost()
        let camera = host.client()

        let caps = try camera.capabilities()
        let permission = try camera.checkPermission(includeAudio: false)
        let devices = try camera.listDevices()
        precondition(caps.hasCamera == !devices.isEmpty)
        // #endregion quickstart
        print("Swift CameraClient example passed: hasCamera=\(caps.hasCamera) devices=\(devices.count) perm=\(permission)")
    }
}
