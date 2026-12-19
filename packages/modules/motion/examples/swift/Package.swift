// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "MotionSwiftExample",
    platforms: [.macOS(.v13)],
    dependencies: [
        .package(path: "../../"),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .executableTarget(
            name: "MotionSwiftExample",
            dependencies: [
                .product(name: "NativeViewMotionDirect", package: "motion"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ]
        ),
    ],
    swiftLanguageModes: [.v6]
)
