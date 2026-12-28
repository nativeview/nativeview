// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewSensorsApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewSensorsApple", targets: ["NativeViewSensorsApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "SensorsHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/SensorsHybridAbi"
        ),
        .target(
            name: "NativeViewSensorsApple",
            dependencies: [
                "SensorsHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewSensorsApple"
        ),
    ],
    swiftLanguageModes: [.v6]
)
