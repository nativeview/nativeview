// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewPermissionsApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewPermissionsApple", targets: ["NativeViewPermissionsApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "PermissionsHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/PermissionsHybridAbi"
        ),
        .target(
            name: "NativeViewPermissionsApple",
            dependencies: [
                "PermissionsHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewPermissionsApple"
        ),
    ],
    swiftLanguageModes: [.v6]
)
