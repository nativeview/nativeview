// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ShaderShowcaseApple",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "ShaderShowcaseApp", targets: ["ShaderShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../backends/swiftui"),
        .package(path: "../../../../core/host-swift"),
        .package(path: "../../../../tools/test-support/swift"),
        .package(path: "../../../../tools/showcase-kit/apple-ui"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewShowcase", package: "apple-ui"),
                .product(name: "NativeViewShaderSwiftUI", package: "shader"),
                .product(name: "NativeViewShaderApple", package: "shader"),
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "ShaderShowcaseApp",
            dependencies: ["ShowcaseKit"],
            path: "Sources/ShaderShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewShaderSwiftUI", package: "shader"),
                .product(name: "NativeViewShaderApple", package: "shader"),
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
