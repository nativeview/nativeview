// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "SystemEnvShowcaseApple",
    platforms: [.macOS(.v13), .iOS(.v16)],
    products: [
        .library(name: "ShowcaseUI", targets: ["ShowcaseUI"]),
        .executable(name: "SystemEnvShowcaseApp", targets: ["ShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "ShowcaseUI",
            dependencies: [
                .product(name: "NativeViewSystemEnvApple", package: "system-env"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Sources/ShowcaseUI"
        ),
        .executableTarget(
            name: "ShowcaseApp",
            dependencies: ["ShowcaseUI"],
            path: "Sources/ShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseTests",
            dependencies: [
                "ShowcaseUI",
                .product(name: "NativeViewSystemEnvApple", package: "system-env"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Tests/ShowcaseTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
