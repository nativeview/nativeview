// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewImageApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewAppleImageCore", targets: ["NativeViewAppleImageCore"]),
        .library(name: "NativeViewImageApple", targets: ["NativeViewImageApple"]),
        .library(name: "NativeViewImageWatchOS", targets: ["NativeViewImageWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../media-fit"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewAppleImageCore",
            path: "apple/Sources/NativeViewAppleImageCore",
            publicHeadersPath: "include",
            cSettings: [
                .unsafeFlags([
                    "-I", "\(Context.packageDirectory)/../../core/host-cxx/include",
                    "-I", "\(Context.packageDirectory)/cxx/include",
                    "-I", "\(Context.packageDirectory)/../assets/cxx/include",
                ]),
            ],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("ImageIO"),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewImageApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewMediaFit", package: "media-fit"),
            ],
            path: "apple/Sources/NativeViewImageApple"
        ),
        .target(
            name: "NativeViewImageWatchOS",
            dependencies: [
                "NativeViewAppleImageCore",
                "NativeViewImageApple",
                .product(name: "NativeViewMediaFit", package: "media-fit"),
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewImageWatchOS"
        ),
        .testTarget(
            name: "NativeViewImageAppleTests",
            dependencies: [
                "NativeViewImageApple",
                .product(name: "NativeViewMediaFit", package: "media-fit"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewImageAppleTests"
        ),
        .testTarget(
            name: "NativeViewImageWatchOSTests",
            dependencies: [
                "NativeViewImageWatchOS",
                "NativeViewImageApple",
                "NativeViewAppleImageCore",
                .product(name: "NativeViewMediaFit", package: "media-fit"),
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
            ],
            path: "watchos/Tests/NativeViewImageWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
