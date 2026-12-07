// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewCanvasApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewCanvasAppleCore", targets: ["NativeViewCanvasAppleCore"]),
        .library(name: "NativeViewCanvasApple", targets: ["NativeViewCanvasApple"]),
        .library(name: "NativeViewCanvasSwiftUI", targets: ["NativeViewCanvasSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewCanvasAppleCore",
            path: "apple/Sources/NativeViewCanvasAppleCore",
            publicHeadersPath: "include",
            cSettings: [.unsafeFlags(["-I", "\(Context.packageDirectory)/../../core/host-cxx/include"])],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreGraphics"),
            ]
        ),
        .target(
            name: "NativeViewCanvasApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewCanvasApple"
        ),
        .target(
            name: "NativeViewCanvasSwiftUI",
            dependencies: [
                "NativeViewCanvasAppleCore",
                "NativeViewCanvasApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewCanvasSwiftUI"
        ),
        .testTarget(
            name: "NativeViewCanvasAppleTests",
            dependencies: [
                "NativeViewCanvasApple",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewCanvasAppleTests"
        ),
        .testTarget(
            name: "NativeViewCanvasSwiftUITests",
            dependencies: [
                "NativeViewCanvasSwiftUI",
                "NativeViewCanvasApple",
                "NativeViewCanvasAppleCore",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewCanvasSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
