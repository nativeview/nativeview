// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "MdxSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "MdxSwiftExample",
            dependencies: [
                .product(name: "NativeViewMdxDirect", package: "mdx"),
            ]
        ),
    ]
)
