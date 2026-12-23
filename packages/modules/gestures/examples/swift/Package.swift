// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "GesturesSwiftExample",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .executableTarget(
            name: "GesturesSwiftExample",
            dependencies: [
                .product(name: "NativeViewGesturesDirect", package: "gestures"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Sources/GesturesSwiftExample"
        ),
    ],
    swiftLanguageModes: [.v6]
)
