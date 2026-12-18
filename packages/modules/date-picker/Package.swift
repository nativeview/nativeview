// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewDatePickerApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewDatePickerApple", targets: ["NativeViewDatePickerApple"]),
        .library(name: "NativeViewDatePickerSwiftUI", targets: ["NativeViewDatePickerSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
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
        .target(
            name: "NativeViewDatePickerSwiftUI",
            dependencies: [
                "NativeViewDatePickerApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewDatePickerSwiftUI"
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
        .testTarget(
            name: "NativeViewDatePickerSwiftUITests",
            dependencies: [
                "NativeViewDatePickerSwiftUI",
                "NativeViewDatePickerApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewDatePickerSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
