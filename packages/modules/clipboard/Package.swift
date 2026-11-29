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
            name: "NveClipboardApple",
            dependencies: [
                "ClipboardHybridAbi",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveClipboardApple"
        ),
    ],
    swiftLanguageModes: [.v6]
)
