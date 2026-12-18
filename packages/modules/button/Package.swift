// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewButtonApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewButtonApple", targets: ["NativeViewButtonApple"]),
        .library(name: "NativeViewButtonSwiftUI", targets: ["NativeViewButtonSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewButtonApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewButtonApple"
        ),
        .target(
            name: "NativeViewButtonSwiftUI",
            dependencies: [
                "NativeViewButtonApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewButtonSwiftUI"
        ),
        .testTarget(
            name: "NativeViewButtonAppleTests",
            dependencies: [
                "NativeViewButtonApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewButtonAppleTests"
        ),
        .testTarget(
            name: "NativeViewButtonSwiftUITests",
            dependencies: [
                "NativeViewButtonSwiftUI",
                "NativeViewButtonApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
            ],
            path: "swiftui/Tests/NativeViewButtonSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
