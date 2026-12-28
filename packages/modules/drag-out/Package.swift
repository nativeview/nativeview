// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewDragOutApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewDragOutApple", targets: ["NativeViewDragOutApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "DragOutHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/DragOutHybridAbi"
        ),
        .target(
            name: "NativeViewDragOutApple",
            dependencies: [
                "DragOutHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewDragOutApple"
        ),
        .testTarget(
            name: "NativeViewDragOutAppleTests",
            dependencies: ["NativeViewDragOutApple"],
            path: "apple/Tests/NativeViewDragOutAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
