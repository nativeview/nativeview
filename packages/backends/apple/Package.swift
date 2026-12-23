// swift-tools-version: 5.9
import Foundation
import PackageDescription

let publicApiOnly = ProcessInfo.processInfo.environment["NV_APPLE_PUBLIC_API_ONLY"] == "1"
let coreCSettings: [CSetting] = publicApiOnly ? [.define("NV_APPLE_PUBLIC_API_ONLY", to: "1")] : []
let surfaceCSettings: [CSetting] =
    [.define("NV_APPLE_RUNTIME_DLSYM", to: "1")]
    + (publicApiOnly ? [.define("NV_APPLE_PUBLIC_API_ONLY", to: "1")] : [])
    + [.unsafeFlags(["-fobjc-arc", "-I", "\(Context.packageDirectory)/../../core/host-cxx/include"])]
let surfaceCxxSettings: [CXXSetting] =
    [.define("NV_APPLE_RUNTIME_DLSYM", to: "1")]
    + (publicApiOnly ? [.define("NV_APPLE_PUBLIC_API_ONLY", to: "1")] : [])
    + [.unsafeFlags(["-std=c++20", "-fobjc-arc", "-I", "\(Context.packageDirectory)/../../core/host-cxx/include"])]
let publicSwiftSettings: [SwiftSetting] = publicApiOnly ? [.define("NV_APPLE_PUBLIC_API_ONLY")] : []

let package = Package(
    name: "NativeViewAppleCore",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewAppleCore", targets: ["NativeViewAppleCore"]),
        .library(name: "NativeViewAppleSurface", targets: ["NativeViewAppleSurface"]),
        .library(name: "NativeViewApple", targets: ["NativeViewApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NativeViewAppleCore",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Sources/NativeViewAppleCore",
            publicHeadersPath: "include",
            cSettings: coreCSettings,
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("CoreText"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewAppleSurface",
            dependencies: [
                "NativeViewAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: ".",
            exclude: [
                "CMakeLists.txt",
                "Package.swift",
                "OffscreenCapture.mm",
                "Sources",
                "Tests",
                "appkit/WindowManager.mm",
            ],
            sources: [
                "scene",
                "component",
                "appkit/LabelField.mm",
                "appkit/SurfaceView.mm",
                "appkit/SurfaceView+DragDrop.mm",
                "uikit/SurfaceView.mm",
            ],
            publicHeadersPath: "include",
            cSettings: surfaceCSettings,
            cxxSettings: surfaceCxxSettings,
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("QuartzCore"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("CoreText"),
                .linkedFramework("ImageIO"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewApple",
            dependencies: [
                "NativeViewAppleSurface",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Sources/NativeViewApple"
        ),
        .testTarget(
            name: "NativeViewAppleCoreTests",
            dependencies: [
                "NativeViewAppleCore",
                "NativeViewApple",
                "NativeViewAppleSurface",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Tests/NativeViewAppleCoreTests",
            swiftSettings: publicSwiftSettings
        ),
    ],
    cxxLanguageStandard: .cxx20
)
