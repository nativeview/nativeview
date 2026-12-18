// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewDateTextApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewDateTextApple", targets: ["NativeViewDateTextApple"]),
        .library(name: "NativeViewDateTextSwiftUI", targets: ["NativeViewDateTextSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewDateTextApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewDateTextApple"
        ),
        .target(
            name: "NativeViewDateTextSwiftUI",
            dependencies: [
                "NativeViewDateTextApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewDateTextSwiftUI"
        ),
        .testTarget(
            name: "NativeViewDateTextAppleTests",
            dependencies: [
                "NativeViewDateTextApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewDateTextAppleTests"
        ),
        .testTarget(
            name: "NativeViewDateTextSwiftUITests",
            dependencies: [
                "NativeViewDateTextSwiftUI",
                "NativeViewDateTextApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewDateTextSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
