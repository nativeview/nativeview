// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewUpdaterApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewUpdaterDirect", targets: ["NativeViewUpdaterDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NativeViewUpdaterDirect",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewUpdaterDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT")],
            linkerSettings: [
                .linkedFramework("Foundation"),
            ]
        ),
    ],
    swiftLanguageModes: [.v6]
)
