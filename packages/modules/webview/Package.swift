// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NveWebViewApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveWebViewAppleCore", targets: ["NveWebViewAppleCore"]),
    ],
    targets: [
        .target(
            name: "NveWebViewAppleCore",
            path: "apple/Sources/NveWebViewAppleCore",
            publicHeadersPath: "include",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("WebKit", .when(platforms: [.macOS, .iOS, .visionOS])),
            ]
        ),
    ]
)
