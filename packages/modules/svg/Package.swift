// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveSvgApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveSvgAppleCore", targets: ["NveSvgAppleCore"]),
        .library(name: "NveSvgApple", targets: ["NveSvgApple"]),
        .library(name: "NveSvgSwiftUI", targets: ["NveSvgSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
    ],
    targets: [
        .target(
            name: "NveSvgAppleCore",
            path: "apple/Sources/NveSvgAppleCore",
            publicHeadersPath: "include",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreGraphics"),
            ]
        ),
        .target(
            name: "NveSvgApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveSvgApple"
        ),
        .target(
            name: "NveSvgSwiftUI",
            dependencies: [
                "NveSvgAppleCore",
                "NveSvgApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NveSvgSwiftUI"
        ),
        .testTarget(
            name: "NveSvgAppleTests",
            dependencies: [
                "NveSvgApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveSvgAppleTests"
        ),
        .testTarget(
            name: "NveSvgSwiftUITests",
            dependencies: [
                "NveSvgSwiftUI",
                "NveSvgApple",
                "NveSvgAppleCore",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NveSvgSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
