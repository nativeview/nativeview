// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewColorPickerApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewColorPickerApple", targets: ["NativeViewColorPickerApple"]),
        .library(name: "NativeViewColorPickerSwiftUI", targets: ["NativeViewColorPickerSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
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
        .target(
            name: "NativeViewColorPickerSwiftUI",
            dependencies: [
                "NativeViewColorPickerApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewColorPickerSwiftUI"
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
        .testTarget(
            name: "NativeViewColorPickerSwiftUITests",
            dependencies: [
                "NativeViewColorPickerSwiftUI",
                "NativeViewColorPickerApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewColorPickerSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
