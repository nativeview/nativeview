// swift-tools-version: 6.4
// Shared `@nve/nitro-ui` bare SwiftPM host kit (zero React Native Fabric).
// Populated with staged `ios/nve-host/` + `ios/NveRuntime.xcframework` by `nve build --kit nitro-ui`.

import Foundation
import PackageDescription

let hasNitrogenApple = FileManager.default.fileExists(
  atPath: URL(fileURLWithPath: Context.packageDirectory).appendingPathComponent("nitrogen/generated/apple").path)
let cxxSettings: [CXXSetting] = [
  .define("DEBUG", .when(configuration: .debug)), .define("NDEBUG", .when(configuration: .release)),
  .disableWarning("nullability-extension"),
]
let hostHeaderPaths = [
  ".", "nve-host/include", "nve-host/public-headers", "nve-host/apple", "nve-host/apple/Sources/NveAppleCore/include",
]
let appleCSettings: [CSetting] = hostHeaderPaths.map { .headerSearchPath($0) } + [.unsafeFlags(["-fobjc-arc"])]
let appleCxxSettings: [CXXSetting] = cxxSettings + hostHeaderPaths.map { .headerSearchPath($0) } + [.unsafeFlags(["-fobjc-arc"])]
let appleLinkerSettings: [LinkerSetting] = [
  "UIKit", "Foundation", "QuartzCore", "CoreGraphics", "CoreText", "ImageIO", "Security", "CoreFoundation",
].map { .linkedFramework($0) } + [.linkedLibrary("iconv"), .linkedLibrary("c++"), .unsafeFlags(["-ObjC"])]

var targets: [Target] = [
  .binaryTarget(name: "NveRuntime", path: "ios/NveRuntime.xcframework"),
  .target(name: "NveHost", path: "ios/nve-host/host-swift"),
  .target(
    name: "NveAppleHost", dependencies: [.target(name: "NveRuntime")], path: "ios",
    exclude: ["NveRuntime.xcframework", "nve-host/host-swift"],
    sources: ["NveRuntimeAnchor.m", "nve-host/ios-shell/RCTNveComponentView.mm", "nve-host/apple"],
    publicHeadersPath: "nve-host/public-headers",
    cSettings: appleCSettings, cxxSettings: appleCxxSettings, linkerSettings: appleLinkerSettings
  ),
]

if hasNitrogenApple {
  let nitroCore: [Target.Dependency] = [.product(name: "NitroModules", package: "nitro-core")]
  targets += [
    .target(
      name: "NveHostCxx", dependencies: nitroCore, path: "nitrogen/generated/shared/c++",
      exclude: ["include"], publicHeadersPath: "include", cxxSettings: cxxSettings
    ),
    .target(
      name: "NveHostAutolinking", dependencies: [.target(name: "NveHostCxx"), .target(name: "NveAppleHost")] + nitroCore,
      path: "nitrogen/generated/apple",
      exclude: ["NveHost-Swift-Cxx-Bridge.cpp", "NveHostAppleCxx", "NveHostAutolinking.mm", "c++/include", "swift"],
      sources: ["c++", "NveHostAutolinking.cpp"], publicHeadersPath: "c++/include",
      cxxSettings: cxxSettings + [.headerSearchPath("../../../cpp"), .headerSearchPath("../../../ios")]
    ),
  ]
}

let package = Package(
  name: "NveHost",
  platforms: [.iOS(.v16)],
  products: [
    .library(name: "NveHost", targets: hasNitrogenApple ? ["NveHostCxx", "NveHostAutolinking", "NveHost"] : ["NveHost"]),
    .library(name: "NveAppleHost", targets: ["NveAppleHost"]),
  ],
  dependencies: hasNitrogenApple ? [.package(path: "../nitro-core")] : [],
  targets: targets,
  cxxLanguageStandard: .cxx20
)
