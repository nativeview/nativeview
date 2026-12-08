// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "VideoShowcaseApple",
    platforms: [.macOS(.v13), .iOS(.v16)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "VideoShowcaseApp", targets: ["VideoShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../../"),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewVideoApple", package: "video"),
                .product(name: "NativeViewVideoAppleCore", package: "video"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "VideoShowcaseApp",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewVideoApple", package: "video"),
            ],
            path: "Sources/App"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewVideoApple", package: "video"),
                .product(name: "NativeViewVideoAppleCore", package: "video"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
