// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NativeViewWatchOS",
    platforms: [
        .watchOS(.v9),
        // Rendering is pure SwiftUI for watchOS. macOS runs `swift test`; the module leaves and the
        // standard pack build for the other platforms too, with the floors of `host-swift`.
        .macOS(.v13), .iOS(.v16), .tvOS(.v16), .visionOS(.v1),
    ],
    products: [
        .library(
            name: "NativeViewWatchOS",
            targets: ["NativeViewWatchOS"]
        ),
    ],
    dependencies: [
        // Static host runtime + the generated C ABI (`nv codegen abi`), shared by every Apple host.
        .package(path: "../../core/host-swift"),
        // Shared Apple ARC Objective-C core (CoreText typography).
        .package(path: "../apple"),
    ],
    targets: [
        .target(
            name: "NativeViewWatchOS",
            dependencies: [
                .product(name: "NativeViewAppleCore", package: "apple"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Sources/NativeViewWatchOS"
        ),
        .target(
            name: "CNvWatchOSTestAlloc",
            path: "Tests/CNvWatchOSTestAlloc"
        ),
        .testTarget(
            name: "NativeViewWatchOSTests",
            dependencies: [
                "NativeViewWatchOS",
                "CNvWatchOSTestAlloc",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Tests/NativeViewWatchOSTests"
        ),
    ]
)
