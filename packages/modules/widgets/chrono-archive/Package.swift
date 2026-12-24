// swift-tools-version: 6.0
import PackageDescription

// Standalone experimental Apple SwiftPM package for `.chrono-timeline` archive interception.
// Kept strictly isolated from `packages/modules/widgets/Package.swift` so App Store builds never
// link or reference private WidgetKit/Foundation interception hooks.
let package = Package(
    name: "NativeViewWidgetsChronoExperimentalApple",
    platforms: [.iOS(.v17), .macOS(.v14), .tvOS(.v17), .watchOS(.v10), .visionOS(.v2)],
    products: [
        .library(
            name: "NativeViewWidgetsChronoExperimentalApple",
            targets: ["NativeViewWidgetsChronoExperimentalApple"]
        ),
    ],
    dependencies: [
        .package(path: "../../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "CNvChronoInterceptor",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/CNvChronoInterceptor",
            publicHeadersPath: "include",
            cSettings: [
                .headerSearchPath("../../../include"),
            ]
        ),
        .target(
            name: "NativeViewWidgetsChronoExperimentalApple",
            dependencies: ["CNvChronoInterceptor"],
            path: "apple/Sources/NativeViewWidgetsChronoExperimentalApple",
            swiftSettings: [
                .define("NV_WIDGETS_CHRONO_EXPERIMENTAL"),
            ]
        ),
        .testTarget(
            name: "NativeViewWidgetsChronoExperimentalAppleTests",
            dependencies: ["NativeViewWidgetsChronoExperimentalApple"],
            path: "apple/Tests/NativeViewWidgetsChronoExperimentalAppleTests",
            swiftSettings: [
                .define("NV_WIDGETS_CHRONO_EXPERIMENTAL"),
            ]
        ),
    ],
    swiftLanguageModes: [.v6]
)
