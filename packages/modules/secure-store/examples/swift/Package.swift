// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "SecureStoreSwiftExample",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .executableTarget(
            name: "SecureStoreSwiftExample",
            dependencies: [
                .product(name: "NativeViewSecureStoreApple", package: "secure-store"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ]
        ),
    ],
    swiftLanguageModes: [.v6]
)
