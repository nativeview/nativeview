// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveFilesystemApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveFilesystemApple", targets: ["NveFilesystemApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "FilesystemHybridAbi",
            dependencies: [
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/FilesystemHybridAbi"
        ),
        .target(
            name: "NveFilesystemAppleCore",
            path: "apple/Sources/NveFilesystemAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("UniformTypeIdentifiers"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
        .target(
            name: "NveFilesystemApple",
            dependencies: [
                "FilesystemHybridAbi",
                "NveFilesystemAppleCore",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveFilesystemApple"
        ),
        .testTarget(
            name: "NveFilesystemAppleTests",
            dependencies: [
                "NveFilesystemApple",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveFilesystemAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
