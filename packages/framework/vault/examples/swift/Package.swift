// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "VaultSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "VaultSwiftExample",
            dependencies: [
                .product(name: "NativeViewVaultDirect", package: "vault"),
            ]
        ),
    ]
)
