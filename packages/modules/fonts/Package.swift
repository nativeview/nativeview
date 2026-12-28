// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewFontsApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewFontsApple", targets: ["NativeViewFontsApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "FontsHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/FontsHybridAbi"
        ),
        .target(
            name: "NativeViewFontsApple",
            dependencies: [
                "FontsHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewFontsApple"
        ),
    ],
    swiftLanguageModes: [.v6]
)
