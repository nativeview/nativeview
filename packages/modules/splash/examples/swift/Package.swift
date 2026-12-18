// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "SplashSwiftExample",
    platforms: [.macOS(.v13), .iOS(.v16)],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .executableTarget(
            name: "SplashSwiftExample",
            dependencies: [
                .product(name: "NativeViewSplashApple", package: "splash"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ]
        ),
    ],
    swiftLanguageModes: [.v6]
)
