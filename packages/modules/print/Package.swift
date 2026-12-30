// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewPrintApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewPrintApple", targets: ["NativeViewPrintApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "PrintHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/PrintHybridAbi"
        ),
        .target(
            name: "NativeViewPrintApple",
            dependencies: [
                "PrintHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewPrintApple"
        ),
        .testTarget(
            name: "NativeViewPrintAppleTests",
            dependencies: ["NativeViewPrintApple"],
            path: "apple/Tests/NativeViewPrintAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
