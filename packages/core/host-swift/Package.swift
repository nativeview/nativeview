// swift-tools-version:6.0
import PackageDescription

// Zero-dependency NV host runtime for Swift: XXH64 / Key64, NvBinValue codec, table & scene readers,
// the hybrid FFI runtime, and (`NativeViewHostAbi`) the C `NvValue` graphs hybrid calls borrow.
// Swift 6 language mode: strict concurrency checking is on for every target.
let package = Package(
    name: "NativeViewHost",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewHost", targets: ["NativeViewHost"]),
        // The generated C ABI (`nv codegen abi` -> host-cxx), imported in place by its module map.
        .library(name: "CNvAbi", targets: ["CNvAbi"]),
        // `NativeViewHost` parts typed by the generated C ABI; `NativeViewHost` itself stays pure Swift.
        .library(name: "NativeViewHostAbi", targets: ["NativeViewHostAbi"]),
    ],
    targets: [
        .target(name: "NativeViewHost"),
        .target(name: "CNvAbi"),
        .target(name: "NativeViewHostAbi", dependencies: ["NativeViewHost", "CNvAbi"]),
        // Test-only C mirror of the generated ABI structs (proves C-import protocol conformance).
        .target(name: "CNvHostTestABI", path: "Tests/CNvHostTestABI"),
        .testTarget(name: "NativeViewHostTests", dependencies: ["NativeViewHost", "NativeViewHostAbi", "CNvAbi", "CNvHostTestABI"]),
    ],
    swiftLanguageModes: [.v6]
)
