// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NativeViewSwiftUITestSupport",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewSwiftUITestSupport", targets: ["NativeViewSwiftUITestSupport"]),
        .library(name: "NativeViewHostTestSupport", targets: ["NativeViewHostTestSupport"]),
    ],
    dependencies: [
        .package(path: "../../../core/host-swift"),
        .package(path: "../../../backends/swiftui"),
    ],
    targets: [
        .target(
            name: "NativeViewSwiftUITestSupport",
            dependencies: [
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Sources/NativeViewSwiftUITestSupport"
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
