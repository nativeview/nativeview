// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "I18nSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
        .tvOS(.v16),
        .watchOS(.v9),
        .visionOS(.v1),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "I18nSwiftExample",
            dependencies: [
                .product(name: "NativeViewI18nDirect", package: "i18n"),
            ]
        ),
    ]
)
