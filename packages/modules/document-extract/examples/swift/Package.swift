// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "DocumentExtractSwiftExample",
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
            name: "DocumentExtractSwiftExample",
            dependencies: [
                .product(name: "NativeViewDocumentExtractDirect", package: "document-extract"),
            ]
        ),
    ]
)
