// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ShortcutsSwiftExample",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    dependencies: [
        .package(path: "../../"),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .executableTarget(
            name: "ShortcutsSwiftExample",
            dependencies: [
                .product(name: "NativeViewShortcutsDirect", package: "shortcuts"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ]
        ),
    ],
    swiftLanguageModes: [.v6]
)
