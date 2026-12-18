// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewCheckboxApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewCheckboxApple", targets: ["NativeViewCheckboxApple"]),
        .library(name: "NativeViewCheckboxSwiftUI", targets: ["NativeViewCheckboxSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewCheckboxApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewCheckboxApple"
        ),
        .target(
            name: "NativeViewCheckboxSwiftUI",
            dependencies: [
                "NativeViewCheckboxApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewCheckboxSwiftUI"
        ),
        .testTarget(
            name: "NativeViewCheckboxAppleTests",
            dependencies: [
                "NativeViewCheckboxApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewCheckboxAppleTests"
        ),
        .testTarget(
            name: "NativeViewCheckboxSwiftUITests",
            dependencies: [
                "NativeViewCheckboxSwiftUI",
                "NativeViewCheckboxApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewCheckboxSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
