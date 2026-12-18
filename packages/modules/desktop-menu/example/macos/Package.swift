// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "DesktopMenuShowcaseApple",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "DesktopMenuShowcaseApp", targets: ["DesktopMenuShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../../"),
        .package(path: "../../../../core/host-swift"),
        .package(path: "../../../../tools/showcase-kit/apple-ui"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewShowcase", package: "apple-ui"),
                .product(name: "NativeViewDesktopMenuApple", package: "desktop-menu"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "DesktopMenuShowcaseApp",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewDesktopMenuApple", package: "desktop-menu"),
            ],
            path: "Sources/App"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewDesktopMenuApple", package: "desktop-menu"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
