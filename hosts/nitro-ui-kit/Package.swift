// swift-tools-version: 6.0
// Shared `@nativeview/nitro-ui` bare SwiftPM host kit (zero React Native Fabric).
// Populated with staged `ios/nv-host/` + `ios/NvRuntime.xcframework` by `nv build --kit nitro-ui`.
// At npm pack time, `scripts/publish-npm.sh` rewrites the NvRuntime binary target below to a release URL and checksum.

import Foundation
import PackageDescription

let packageDirURL = URL(fileURLWithPath: Context.packageDirectory)
let hasNitrogenApple = FileManager.default.fileExists(
  atPath: packageDirURL.appendingPathComponent("nitrogen/generated/apple").path)
let scopedNitroCorePath = packageDirURL.appendingPathComponent("../../nitro-core").standardizedFileURL.path
let nitroCorePackagePath = FileManager.default.fileExists(atPath: scopedNitroCorePath)
  ? "../../nitro-core"
  : "../nitro-core"
let cxxSettings: [CXXSetting] = [
  .define("DEBUG", .when(configuration: .debug)), .define("NDEBUG", .when(configuration: .release)),
]
let hostHeaderPaths = [
  ".", "nv-host/include", "nv-host/public-headers", "nv-host/apple/include", "nv-host/apple/Sources/NativeViewAppleCore/include",
]
let appleCSettings: [CSetting] = hostHeaderPaths.map { .headerSearchPath($0) } + [.unsafeFlags(["-fobjc-arc"])]
let appleCxxSettings: [CXXSetting] = cxxSettings + hostHeaderPaths.map { .headerSearchPath($0) } + [.unsafeFlags(["-fobjc-arc", "-Wno-nullability-extension"])]
let appleLinkerSettings: [LinkerSetting] = [
  "UIKit", "Foundation", "QuartzCore", "CoreGraphics", "CoreText", "ImageIO", "Security", "CoreFoundation",
].map { .linkedFramework($0) } + [.linkedLibrary("iconv"), .linkedLibrary("c++"), .unsafeFlags(["-Xlinker", "-ObjC"])]
let nitrogenRelRoot = Array(repeating: "..", count: 3).joined(separator: "/")

var targets: [Target] = [
  .binaryTarget(name: "NvRuntime", path: "ios/NvRuntime.xcframework"),
  .target(name: "NativeViewHost", path: "ios/nv-host/host-swift"),
  .target(
    name: "NativeViewAppleHost", dependencies: [.target(name: "NvRuntime")], path: "ios",
    exclude: ["NvRuntime.xcframework", "nv-host/host-swift"],
    sources: ["RuntimeAnchor.m", "nv-host/ios-shell/RCTNvComponentView.mm", "nv-host/apple"],
    publicHeadersPath: "nv-host/public-headers",
    cSettings: appleCSettings, cxxSettings: appleCxxSettings, linkerSettings: appleLinkerSettings
  ),
]

if hasNitrogenApple {
  let nitroCore: [Target.Dependency] = [.product(name: "NitroModules", package: "nitro-core")]
  targets += [
    .target(
      name: "NativeViewHostCxx", dependencies: nitroCore, path: "nitrogen/generated/shared/c++",
      exclude: ["include"], publicHeadersPath: "include", cxxSettings: cxxSettings
    ),
    .target(
      name: "NativeViewHostAutolinking", dependencies: [.target(name: "NativeViewHostCxx"), .target(name: "NativeViewAppleHost")] + nitroCore,
      path: "nitrogen/generated/apple",
      exclude: ["NativeViewHost-Swift-Cxx-Bridge.cpp", "NvHostAppleCxx", "NativeViewHostAutolinking.mm", "c++/include", "swift"],
      sources: ["c++", "NativeViewHostAutolinking.cpp"], publicHeadersPath: "c++/include",
      cxxSettings: cxxSettings + [.headerSearchPath("\(nitrogenRelRoot)/cpp"), .headerSearchPath("\(nitrogenRelRoot)/ios")]
    ),
  ]
}

let package = Package(
  name: "NativeViewHost",
  platforms: [.iOS(.v16)],
  products: [
    .library(name: "NativeViewHost", targets: hasNitrogenApple ? ["NativeViewHostCxx", "NativeViewHostAutolinking", "NativeViewHost"] : ["NativeViewHost"]),
    .library(name: "NativeViewAppleHost", targets: ["NativeViewAppleHost"]),
  ],
  dependencies: hasNitrogenApple ? [.package(path: nitroCorePackagePath)] : [],
  targets: targets,
  cxxLanguageStandard: .cxx20
)
