// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "RouterSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "RouterSwiftExample",
            dependencies: [
                .product(name: "NativeViewRouterDirect", package: "router"),
            ]
        ),
    ]
)
