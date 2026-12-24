// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewColorPickerApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewColorPickerApple", targets: ["NativeViewColorPickerApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewColorPickerApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewColorPickerApple"
        ),
        .testTarget(
            name: "NativeViewColorPickerAppleTests",
            dependencies: [
                "NativeViewColorPickerApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewColorPickerAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
