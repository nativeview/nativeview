// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveClipboardApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveClipboardApple", targets: ["NveClipboardApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "ClipboardHybridAbi",
            dependencies: [
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/ClipboardHybridAbi"
        ),
        .target(
            name: "NveClipboardAppleCore",
            path: "apple/Sources/NveClipboardAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .visionOS])),
            ]
        ),
        .target(
            name: "NveClipboardApple",
            dependencies: [
                "ClipboardHybridAbi",
                "NveClipboardAppleCore",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveClipboardApple"
        ),
        .testTarget(
            name: "NveClipboardAppleTests",
            dependencies: [
                "NveClipboardApple",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveClipboardAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
