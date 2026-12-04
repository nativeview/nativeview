// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveImageApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveAppleImageCore", targets: ["NveAppleImageCore"]),
        .library(name: "NveImageApple", targets: ["NveImageApple"]),
        .library(name: "NveImageSwiftUI", targets: ["NveImageSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../media-fit"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NveAppleImageCore",
            path: "apple/Sources/NveAppleImageCore",
            publicHeadersPath: "include",
            cSettings: [
                .unsafeFlags([
                    "-I", "\(Context.packageDirectory)/../../core/host-cxx/include",
                    "-I", "\(Context.packageDirectory)/cxx/include",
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
            name: "NveImageApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveMediaFit", package: "media-fit"),
            ],
            path: "apple/Sources/NveImageApple"
        ),
        .target(
            name: "NveImageSwiftUI",
            dependencies: [
                "NveAppleImageCore",
                "NveImageApple",
                .product(name: "NveMediaFit", package: "media-fit"),
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "swiftui/Sources/NveImageSwiftUI"
        ),
        .testTarget(
            name: "NveImageAppleTests",
            dependencies: [
                "NveImageApple",
                .product(name: "NveMediaFit", package: "media-fit"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveImageAppleTests"
        ),
        .testTarget(
            name: "NveImageSwiftUITests",
            dependencies: [
                "NveImageSwiftUI",
                "NveImageApple",
                "NveAppleImageCore",
                .product(name: "NveMediaFit", package: "media-fit"),
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveSwiftUITestSupport", package: "swift"),
            ],
            path: "swiftui/Tests/NveImageSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
