// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewHttpApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewHttpDirect", targets: ["NativeViewHttpDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NativeViewHttpDirect",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewHttpDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT"), .define("NV_MODULE_AUTOREGISTER")],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("Security"),
                .linkedFramework("WebKit", .when(platforms: [.macOS, .iOS, .visionOS])),
            ]
        ),
        .testTarget(
            name: "NativeViewHttpDirectTests",
            dependencies: [
                "NativeViewHttpDirect",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewHttpDirectTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
