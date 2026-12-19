import Foundation
import NativeViewCameraApple
import NativeViewHost

/// Queries live macOS/iOS AVFoundation camera capabilities and devices through `CameraClient`.
@main
struct CameraSwiftExample {
    static func main() throws {
        let host = AppleCameraHost()
        host.registerDefault()

        // #region quickstart
        let camera = CameraClient()

        let caps = try camera.capabilities()
        let permission = try camera.checkPermission(false)
        let devices = try camera.listDevices()
        // #endregion quickstart

        precondition(caps.hasCamera == !devices.isEmpty)
        print("Swift CameraClient example passed: hasCamera=\(caps.hasCamera) devices=\(devices.count) perm=\(permission)")
    }
}
