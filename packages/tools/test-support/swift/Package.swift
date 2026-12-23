// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NativeViewWatchOSTestSupport",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewWatchOSTestSupport", targets: ["NativeViewWatchOSTestSupport"]),
        .library(name: "NativeViewHostTestSupport", targets: ["NativeViewHostTestSupport"]),
    ],
    dependencies: [
        .package(path: "../../../core/host-swift"),
        .package(path: "../../../backends/watchos"),
    ],
    targets: [
        .target(
            name: "NativeViewWatchOSTestSupport",
            dependencies: [
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Sources/NativeViewWatchOSTestSupport"
        ),
        .target(
            name: "NativeViewHostTestSupport",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Sources/NativeViewHostTestSupport"
        ),
    ]
)
