// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "SecureStoreShowcaseApple",
    platforms: [.macOS(.v13), .iOS(.v16)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "SecureStoreShowcaseApp", targets: ["SecureStoreShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../../"),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewSecureStoreApple", package: "secure-store"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "SecureStoreShowcaseApp",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewSecureStoreApple", package: "secure-store"),
            ],
            path: "Sources/App"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewSecureStoreApple", package: "secure-store"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
