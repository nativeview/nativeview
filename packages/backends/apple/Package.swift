// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NativeViewAppleCore",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [.library(name: "NativeViewAppleCore", targets: ["NativeViewAppleCore"])],
    targets: [
        .target(
            name: "NativeViewAppleCore", path: "Sources/NativeViewAppleCore", publicHeadersPath: "include",
            cSettings: [.unsafeFlags(["-I", "\(Context.packageDirectory)/../../core/host-cxx/include"])],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("CoreText"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
        .testTarget(
            name: "NativeViewAppleCoreTests",
            dependencies: ["NativeViewAppleCore"],
            path: "Tests/NativeViewAppleCoreTests"
        ),
    ]
)
