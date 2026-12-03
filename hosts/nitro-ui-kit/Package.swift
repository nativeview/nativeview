// swift-tools-version: 6.4
// Shared `@nve/nitro-ui` bare SwiftPM host kit (zero React Native Fabric).
// Populated with staged `ios/nve-host/` + `ios/NveRuntime.xcframework` by `nve build --kit nitro-ui`.

import PackageDescription

let cxxSettings: [CXXSetting] = [
  .define("DEBUG", .when(configuration: .debug)),
  .define("NDEBUG", .when(configuration: .release)),
  .disableWarning("nullability-extension"),
]

let package = Package(
  name: "NveNitroUi",
  platforms: [.iOS(.v16)],
  products: [
    .library(name: "NveHost", targets: ["NveHost"]),
    .library(name: "NveAppleHost", targets: ["NveAppleHost"]),
  ],
  targets: [
    .binaryTarget(
      name: "NveRuntime",
      path: "ios/NveRuntime.xcframework"
    ),
    .target(
      name: "NveHost",
      path: "ios/nve-host/host-swift"
    ),
    .target(
      name: "NveAppleHost",
      dependencies: [.target(name: "NveRuntime")],
      path: "ios",
      exclude: ["NveRuntime.xcframework", "nve-host/host-swift"],
      sources: [
        "NveRuntimeAnchor.m",
        "nve-host/ios-shell/RCTNveComponentView.mm",
        "nve-host/apple",
      ],
      publicHeadersPath: "nve-host/public-headers",
      cSettings: [
        .headerSearchPath("."),
        .headerSearchPath("nve-host/include"),
        .headerSearchPath("nve-host/public-headers"),
        .headerSearchPath("nve-host/apple"),
        .headerSearchPath("nve-host/apple/Sources/NveAppleCore/include"),
        .unsafeFlags(["-fobjc-arc"]),
      ],
      cxxSettings: cxxSettings + [
        .headerSearchPath("."),
        .headerSearchPath("nve-host/include"),
        .headerSearchPath("nve-host/public-headers"),
        .headerSearchPath("nve-host/apple"),
        .headerSearchPath("nve-host/apple/Sources/NveAppleCore/include"),
        .unsafeFlags(["-fobjc-arc"]),
      ],
      linkerSettings: [
        .linkedFramework("UIKit"),
        .linkedFramework("Foundation"),
        .linkedFramework("QuartzCore"),
        .linkedFramework("CoreGraphics"),
        .linkedFramework("CoreText"),
        .linkedFramework("ImageIO"),
        .linkedFramework("Security"),
        .linkedFramework("CoreFoundation"),
        .linkedLibrary("iconv"),
        .linkedLibrary("c++"),
        .unsafeFlags(["-ObjC"]),
      ]
    ),
  ],
  cxxLanguageStandard: .cxx20
)
