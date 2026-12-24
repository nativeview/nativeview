// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewDatePickerApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewDatePickerApple", targets: ["NativeViewDatePickerApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewDatePickerApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewDatePickerApple"
        ),
        .testTarget(
            name: "NativeViewDatePickerAppleTests",
            dependencies: [
                "NativeViewDatePickerApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewDatePickerAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
