// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "MediaFitSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "MediaFitSwiftExample",
            dependencies: [
                .product(name: "NativeViewMediaFitDirect", package: "media-fit"),
                .product(name: "NativeViewMediaFit", package: "media-fit"),
            ]
        ),
    ]
)
