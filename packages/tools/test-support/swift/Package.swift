// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NveSwiftUITestSupport",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveSwiftUITestSupport", targets: ["NveSwiftUITestSupport"]),
    ],
    dependencies: [
        .package(path: "../../../core/host-swift"),
        .package(path: "../../../backends/swiftui"),
    ],
    targets: [
        .target(
            name: "NveSwiftUITestSupport",
            dependencies: [
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "Sources/NveSwiftUITestSupport"
        ),
    ]
)
