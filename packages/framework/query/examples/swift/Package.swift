// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "QuerySwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "QuerySwiftExample",
            dependencies: [
                .product(name: "NativeViewQueryDirect", package: "query"),
            ]
        ),
    ]
)
