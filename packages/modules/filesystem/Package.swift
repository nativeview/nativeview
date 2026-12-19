// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewFilesystemApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewFilesystemApple", targets: ["NativeViewFilesystemApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "FilesystemHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/FilesystemHybridAbi"
        ),
        .target(
            name: "NativeViewFilesystemAppleCore",
            path: "apple/Sources/NativeViewFilesystemAppleCore",
            cSettings: [
                .unsafeFlags(["-I", "\(Context.packageDirectory)/../../core/host-cxx/include"]),
            ],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("UniformTypeIdentifiers"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewFilesystemApple",
            dependencies: [
                "FilesystemHybridAbi",
                "NativeViewFilesystemAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewFilesystemApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewFilesystemAppleTests",
            dependencies: [
                "NativeViewFilesystemApple",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewFilesystemAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
