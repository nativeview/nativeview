// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewLottieApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewLottieAppleCore", targets: ["NativeViewLottieAppleCore"]),
        .library(name: "NativeViewLottieApple", targets: ["NativeViewLottieApple"]),
        .library(name: "NativeViewLottieSwiftUI", targets: ["NativeViewLottieSwiftUI"]),
        .library(name: "NativeViewLottieDirect", targets: ["NativeViewLottieDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
    ],
    targets: [
        .target(
            name: "LottieHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/LottieHybridAbi"
        ),
        .target(
            name: "NativeViewLottieDirect",
            dependencies: [
                "LottieHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewLottieDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT"), .define("NV_MODULE_AUTOREGISTER")]
        ),
        .target(
            name: "NativeViewLottieAppleCore",
            path: "apple/Sources/NativeViewLottieAppleCore",
            publicHeadersPath: "include",
            cSettings: [.unsafeFlags(["-I", "\(Context.packageDirectory)/../../core/host-cxx/include"])],
            cxxSettings: [
                .unsafeFlags([
                    "-std=c++20",
                    "-I", "\(Context.packageDirectory)/cxx/include",
                    "-I", "\(Context.packageDirectory)/../../core/host-cxx/include",
                ]),
            ],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("QuartzCore", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("CoreVideo", .when(platforms: [.macOS])),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewLottieApple",
            dependencies: [
                "NativeViewLottieAppleCore",
                "NativeViewLottieDirect",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewLottieApple"
        ),
        .target(
            name: "NativeViewLottieSwiftUI",
            dependencies: [
                "NativeViewLottieApple",
                "NativeViewLottieAppleCore",
                "NativeViewLottieDirect",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewLottieSwiftUI"
        ),
        .testTarget(
            name: "NativeViewLottieAppleTests",
            dependencies: [
                "NativeViewLottieApple",
                "NativeViewLottieAppleCore",
                "NativeViewLottieDirect",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewLottieAppleTests"
        ),
        .testTarget(
            name: "NativeViewLottieSwiftUITests",
            dependencies: [
                "NativeViewLottieSwiftUI",
                "NativeViewLottieApple",
                "NativeViewLottieAppleCore",
                "NativeViewLottieDirect",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewLottieSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
