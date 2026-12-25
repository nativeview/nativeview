// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewUpdaterApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewUpdaterApple", targets: ["NativeViewUpdaterApple"]),
        .library(name: "NativeViewUpdaterDirect", targets: ["NativeViewUpdaterDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "CNvUpdaterPolicy",
            path: "apple/Sources/CNvUpdaterPolicy",
            publicHeadersPath: "include",
            cSettings: [
                .headerSearchPath("../../../cxx/include"),
            ]
        ),
        .target(
            name: "NativeViewUpdaterApple",
            dependencies: [
                "CNvUpdaterPolicy",
            ],
            path: "apple/Sources/NativeViewUpdaterApple",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS])),
                .linkedFramework("StoreKit", .when(platforms: [.iOS])),
            ]
        ),
        .target(
            name: "NativeViewUpdaterDirect",
            dependencies: [
                "NativeViewUpdaterApple",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewUpdaterDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT")],
            linkerSettings: [
                .linkedFramework("Foundation"),
            ]
        ),
        .testTarget(
            name: "NativeViewUpdaterAppleTests",
            dependencies: [
                "CNvUpdaterPolicy",
                "NativeViewUpdaterApple",
            ],
            path: "apple/Tests/NativeViewUpdaterAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
