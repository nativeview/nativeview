// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "TvSwiftExample",
    platforms: [.macOS(.v13)],
    dependencies: [
        .package(path: "../../"),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .executableTarget(
            name: "TvSwiftExample",
            dependencies: [
                .product(name: "NativeViewTvDirect", package: "tv"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ]
        ),
    ],
    swiftLanguageModes: [.v6]
)
