// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewAssetsApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewAssetsAppleCore", targets: ["NativeViewAssetsAppleCore"]),
    ],
    targets: [
        .target(
            name: "NativeViewAssetsAppleCore",
            path: "apple/Sources/NativeViewAssetsAppleCore",
            publicHeadersPath: "include",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("CoreText"),
            ]
        ),
        .testTarget(
            name: "NativeViewAssetsAppleTests",
            dependencies: ["NativeViewAssetsAppleCore"],
            path: "apple/Tests/NativeViewAssetsAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
