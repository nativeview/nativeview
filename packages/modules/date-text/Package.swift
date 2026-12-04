// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveDateTextApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveDateTextApple", targets: ["NveDateTextApple"]),
        .library(name: "NveDateTextSwiftUI", targets: ["NveDateTextSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NveDateTextApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveDateTextApple"
        ),
        .target(
            name: "NveDateTextSwiftUI",
            dependencies: [
                "NveDateTextApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NveDateTextSwiftUI"
        ),
        .testTarget(
            name: "NveDateTextAppleTests",
            dependencies: [
                "NveDateTextApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveDateTextAppleTests"
        ),
        .testTarget(
            name: "NveDateTextSwiftUITests",
            dependencies: [
                "NveDateTextSwiftUI",
                "NveDateTextApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveSwiftUITestSupport", package: "swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NveDateTextSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
