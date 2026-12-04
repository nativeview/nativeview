// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveCanvasApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveCanvasAppleCore", targets: ["NveCanvasAppleCore"]),
        .library(name: "NveCanvasApple", targets: ["NveCanvasApple"]),
        .library(name: "NveCanvasSwiftUI", targets: ["NveCanvasSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
    ],
    targets: [
        .target(
            name: "NveCanvasAppleCore",
            path: "apple/Sources/NveCanvasAppleCore",
            publicHeadersPath: "include",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreGraphics"),
            ]
        ),
        .target(
            name: "NveCanvasApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveCanvasApple"
        ),
        .target(
            name: "NveCanvasSwiftUI",
            dependencies: [
                "NveCanvasAppleCore",
                "NveCanvasApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NveCanvasSwiftUI"
        ),
        .testTarget(
            name: "NveCanvasAppleTests",
            dependencies: [
                "NveCanvasApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveCanvasAppleTests"
        ),
        .testTarget(
            name: "NveCanvasSwiftUITests",
            dependencies: [
                "NveCanvasSwiftUI",
                "NveCanvasApple",
                "NveCanvasAppleCore",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NveCanvasSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
