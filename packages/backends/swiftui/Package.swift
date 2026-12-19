// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NativeViewSwiftUI",
    platforms: [
        .iOS(.v16),
        .macOS(.v13),
        .tvOS(.v16),
        .watchOS(.v9),
        .visionOS(.v1),
    ],
    products: [
        .library(
            name: "NativeViewSwiftUI",
            targets: ["NativeViewSwiftUI"]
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
            name: "NativeViewSwiftUI",
            dependencies: [
                .product(name: "NativeViewAppleCore", package: "apple"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Sources/NativeViewSwiftUI"
        ),
        .target(
            name: "CNvSwiftUITestAlloc",
            path: "Tests/CNvSwiftUITestAlloc"
        ),
        .testTarget(
            name: "NativeViewSwiftUITests",
            dependencies: [
                "NativeViewSwiftUI",
                "CNvSwiftUITestAlloc",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Tests/NativeViewSwiftUITests"
        ),
    ]
)
