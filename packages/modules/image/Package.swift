// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewImageApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewAppleImageCore", targets: ["NativeViewAppleImageCore"]),
        .library(name: "NativeViewImageApple", targets: ["NativeViewImageApple"]),
        .library(name: "NativeViewImageSwiftUI", targets: ["NativeViewImageSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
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
            name: "NativeViewImageSwiftUI",
            dependencies: [
                "NativeViewAppleImageCore",
                "NativeViewImageApple",
                .product(name: "NativeViewMediaFit", package: "media-fit"),
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewImageSwiftUI"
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
            name: "NativeViewImageSwiftUITests",
            dependencies: [
                "NativeViewImageSwiftUI",
                "NativeViewImageApple",
                "NativeViewAppleImageCore",
                .product(name: "NativeViewMediaFit", package: "media-fit"),
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
            ],
            path: "swiftui/Tests/NativeViewImageSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
