// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewWebAuthApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewWebAuthApple", targets: ["NativeViewWebAuthApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "WebAuthHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/WebAuthHybridAbi"
        ),
        .target(
            name: "NativeViewWebAuthAppleCore",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewWebAuthAppleCore",
            cSettings: [
                .headerSearchPath("../../../cxx/include"),
            ],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AuthenticationServices"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewWebAuthApple",
            dependencies: [
                "WebAuthHybridAbi",
                "NativeViewWebAuthAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewWebAuthApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewWebAuthAppleTests",
            dependencies: [
                "NativeViewWebAuthApple",
                "WebAuthHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewWebAuthAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
