// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "LottieSwiftExample",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .executableTarget(
            name: "LottieSwiftExample",
            dependencies: [
                .product(name: "NativeViewLottieDirect", package: "lottie"),
                .product(name: "NativeViewLottieSwiftUI", package: "lottie"),
                .product(name: "NativeViewLottieApple", package: "lottie"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Sources/LottieSwiftExample"
        ),
    ],
    swiftLanguageModes: [.v6]
)
