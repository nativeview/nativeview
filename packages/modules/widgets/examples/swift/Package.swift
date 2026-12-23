// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "WidgetsSwiftExample",
    platforms: [.macOS(.v14), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .executableTarget(
            name: "WidgetsSwiftExample",
            dependencies: [
                .product(name: "NativeViewWidgetsHostApple", package: "widgets"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ]
        ),
    ],
    swiftLanguageModes: [.v6]
)
