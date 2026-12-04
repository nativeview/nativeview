// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveTextInputApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveTextInputApple", targets: ["NveTextInputApple"]),
        .library(name: "NveTextInputSwiftUI", targets: ["NveTextInputSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NveTextInputApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveTextInputApple"
        ),
        .target(
            name: "NveTextInputSwiftUI",
            dependencies: [
                "NveTextInputApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "swiftui/Sources/NveTextInputSwiftUI"
        ),
        .testTarget(
            name: "NveTextInputAppleTests",
            dependencies: [
                "NveTextInputApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveTextInputAppleTests"
        ),
        .testTarget(
            name: "NveTextInputSwiftUITests",
            dependencies: [
                "NveTextInputSwiftUI",
                "NveTextInputApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveSwiftUITestSupport", package: "swift"),
            ],
            path: "swiftui/Tests/NveTextInputSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
