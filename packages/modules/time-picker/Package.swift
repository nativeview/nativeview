// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewTimePickerApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewTimePickerApple", targets: ["NativeViewTimePickerApple"]),
        .library(name: "NativeViewTimePickerSwiftUI", targets: ["NativeViewTimePickerSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewTimePickerApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewTimePickerApple"
        ),
        .target(
            name: "NativeViewTimePickerSwiftUI",
            dependencies: [
                "NativeViewTimePickerApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewTimePickerSwiftUI"
        ),
        .testTarget(
            name: "NativeViewTimePickerAppleTests",
            dependencies: [
                "NativeViewTimePickerApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewTimePickerAppleTests"
        ),
        .testTarget(
            name: "NativeViewTimePickerSwiftUITests",
            dependencies: [
                "NativeViewTimePickerSwiftUI",
                "NativeViewTimePickerApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewTimePickerSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
