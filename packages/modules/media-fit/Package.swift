// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveMediaFit",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveMediaFit", targets: ["NveMediaFit"]),
    ],
    targets: [
        .target(
            name: "NveMediaFit",
            path: "apple/Sources/NveMediaFit"
        ),
        .testTarget(
            name: "NveMediaFitTests",
            dependencies: ["NveMediaFit"],
            path: "apple/Tests/NveMediaFitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
