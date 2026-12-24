// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewCanvasApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewCanvasAppleCore", targets: ["NativeViewCanvasAppleCore"]),
        .library(name: "NativeViewCanvasApple", targets: ["NativeViewCanvasApple"]),
        .library(name: "NativeViewCanvasWatchOS", targets: ["NativeViewCanvasWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewCanvasAppleCore",
            path: "apple/Sources/NativeViewCanvasAppleCore",
            publicHeadersPath: "include",
            cSettings: [.unsafeFlags(["-I", "\(Context.packageDirectory)/../../core/host-cxx/include"])],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreGraphics"),
            ]
        ),
        .target(
            name: "NativeViewCanvasApple",
            dependencies: [
                "NativeViewCanvasAppleCore",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewCanvasApple"
        ),
        .target(
            name: "NativeViewCanvasWatchOS",
            dependencies: [
                "NativeViewCanvasAppleCore",
                "NativeViewCanvasApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewCanvasWatchOS"
        ),
        .testTarget(
            name: "NativeViewCanvasAppleTests",
            dependencies: [
                "NativeViewCanvasApple",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewCanvasAppleTests"
        ),
        .testTarget(
            name: "NativeViewCanvasWatchOSTests",
            dependencies: [
                "NativeViewCanvasWatchOS",
                "NativeViewCanvasApple",
                "NativeViewCanvasAppleCore",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Tests/NativeViewCanvasWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
