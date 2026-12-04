// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveToggleApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveToggleApple", targets: ["NveToggleApple"]),
        .library(name: "NveToggleSwiftUI", targets: ["NveToggleSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NveToggleApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveToggleApple"
        ),
        .target(
            name: "NveToggleSwiftUI",
            dependencies: [
                "NveToggleApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NveToggleSwiftUI"
        ),
        .testTarget(
            name: "NveToggleAppleTests",
            dependencies: [
                "NveToggleApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveToggleAppleTests"
        ),
        .testTarget(
            name: "NveToggleSwiftUITests",
            dependencies: [
                "NveToggleSwiftUI",
                "NveToggleApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveSwiftUITestSupport", package: "swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NveToggleSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
