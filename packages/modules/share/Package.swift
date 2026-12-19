// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewShareApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewShareApple", targets: ["NativeViewShareApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "ShareHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/ShareHybridAbi"
        ),
        .target(
            name: "NativeViewShareAppleCore",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewShareAppleCore",
            cSettings: [
                .headerSearchPath("../../../cxx/include"),
                .unsafeFlags(["-I", "\(Context.packageDirectory)/../../core/host-cxx/include"]),
            ],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewShareApple",
            dependencies: [
                "ShareHybridAbi",
                "NativeViewShareAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewShareApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewShareAppleTests",
            dependencies: [
                "NativeViewShareApple",
                "ShareHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewShareAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
