// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewMath",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewMathDirect", targets: ["NativeViewMathDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NativeViewMathDirect",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewMathDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT"), .define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewMathDirectTests",
            dependencies: [
                "NativeViewMathDirect",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewMathDirectTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
