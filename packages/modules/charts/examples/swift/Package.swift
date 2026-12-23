// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ChartsSwiftExample",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .executableTarget(
            name: "ChartsSwiftExample",
            dependencies: [
                .product(name: "NativeViewChartsDirect", package: "charts"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Sources/ChartsSwiftExample"
        ),
    ],
    swiftLanguageModes: [.v6]
)
