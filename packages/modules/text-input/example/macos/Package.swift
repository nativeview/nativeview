// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "TextInputShowcaseApple",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "TextInputShowcaseApp", targets: ["TextInputShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../backends/swiftui"),
        .package(path: "../../../../core/host-swift"),
        .package(path: "../../../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewTextInputSwiftUI", package: "text-input"),
                .product(name: "NativeViewTextInputApple", package: "text-input"),
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "TextInputShowcaseApp",
            dependencies: ["ShowcaseKit"],
            path: "Sources/TextInputShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewTextInputSwiftUI", package: "text-input"),
                .product(name: "NativeViewTextInputApple", package: "text-input"),
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
