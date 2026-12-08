// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "MediaFitShowcaseApple",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "MediaFitShowcaseApp", targets: ["MediaFitShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewMediaFit", package: "media-fit"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "MediaFitShowcaseApp",
            dependencies: ["ShowcaseKit"],
            path: "Sources/MediaFitShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewMediaFit", package: "media-fit"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
