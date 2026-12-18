// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewSvgApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewSvgAppleCore", targets: ["NativeViewSvgAppleCore"]),
        .library(name: "NativeViewSvgApple", targets: ["NativeViewSvgApple"]),
        .library(name: "NativeViewSvgSwiftUI", targets: ["NativeViewSvgSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewSvgAppleCore",
            path: "apple/Sources/NativeViewSvgAppleCore",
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
                .linkedFramework("CoreImage", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewSvgApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewSvgApple"
        ),
        .target(
            name: "NativeViewSvgSwiftUI",
            dependencies: [
                "NativeViewSvgAppleCore",
                "NativeViewSvgApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewSvgSwiftUI"
        ),
        .testTarget(
            name: "NativeViewSvgAppleTests",
            dependencies: [
                "NativeViewSvgApple",
                "NativeViewSvgAppleCore",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewSvgAppleTests"
        ),
        .testTarget(
            name: "NativeViewSvgSwiftUITests",
            dependencies: [
                "NativeViewSvgSwiftUI",
                "NativeViewSvgApple",
                "NativeViewSvgAppleCore",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewSvgSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
