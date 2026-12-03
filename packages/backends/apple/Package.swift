// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NveAppleCore",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [.library(name: "NveAppleCore", targets: ["NveAppleCore"])],
    targets: [
        .target(
            name: "NveAppleCore", path: "Sources/NveAppleCore", publicHeadersPath: "include",
            cSettings: [.unsafeFlags(["-I", "\(Context.packageDirectory)/../../core/host-cxx/include"])],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("CoreText"),
                .linkedFramework("ImageIO"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
        .testTarget(
            name: "NveAppleCoreTests",
            dependencies: ["NveAppleCore"],
            path: "Tests/NveAppleCoreTests"
        ),
    ]
)
