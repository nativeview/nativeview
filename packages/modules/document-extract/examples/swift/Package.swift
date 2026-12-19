// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "DocumentExtractSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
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
