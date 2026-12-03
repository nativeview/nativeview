require "json"

package = JSON.parse(File.read(File.join(__dir__, "package.json")))

Pod::Spec.new do |s|
  s.name         = "NveReactNative"
  s.version      = package["version"]
  s.summary      = package["description"]
  s.homepage     = "https://github.com/nativeview/nativeview"
  s.license      = "MIT"
  s.authors      = "NativeView"
  s.platforms    = { :ios => "15.1" }
  s.source       = { :path => "." }

  s.source_files = [
    "ios/NveRuntimeAnchor.{h,m}",
    "ios/nve-host/ios-shell/*.{h,m,mm}",
    "ios/nve-host/apple/*.{h,m,mm}",
    "ios/nve-host/apple/Sources/NveAppleCore/*.m",
  ]
  s.public_header_files = [
    "ios/NveRuntimeAnchor.h",
    "ios/nve-host/ios-shell/RCTNveComponentView.h",
    "ios/nve-host/apple/NveUiKitSurfaceView.h",
    "ios/nve-host/apple/NveAppleComponentViewBase.h",
  ]
  s.preserve_paths = [
    "ios/nve-host/include/**/*",
    "ios/nve-host/apple/Sources/NveAppleCore/include/**/*",
  ]
  s.vendored_frameworks = "ios/NveRuntime.xcframework"
  s.frameworks = "UIKit", "Foundation", "QuartzCore", "CoreGraphics", "CoreText", "ImageIO", "Security", "CoreFoundation"
  s.libraries  = "iconv", "c++"

  shared_headers = [
    "\"$(PODS_TARGET_SRCROOT)/ios\"",
    "\"$(PODS_TARGET_SRCROOT)/ios/nve-host/include\"",
    "\"$(PODS_TARGET_SRCROOT)/ios/nve-host/apple\"",
    "\"$(PODS_TARGET_SRCROOT)/ios/nve-host/apple/Sources/NveAppleCore/include\"",
    "\"$(PODS_TARGET_SRCROOT)/ios/nve-host/ios-shell\"",
  ].join(" ")

  s.user_target_xcconfig = {
    "OTHER_LDFLAGS" => "$(inherited) -ObjC",
  }

  s.pod_target_xcconfig = {
    "CLANG_CXX_LANGUAGE_STANDARD" => "c++20",
    "GCC_PREPROCESSOR_DEFINITIONS" => "$(inherited) NVE_WITH_RN_FABRIC=1",
    "HEADER_SEARCH_PATHS" => shared_headers,
  }

  s.xcconfig = {
    "HEADER_SEARCH_PATHS" => [
      "\"${PODS_ROOT}/../../hosts/rn-kit/ios/nve-host/include\"",
      "\"${PODS_ROOT}/../../hosts/rn-kit/ios/nve-host/ios-shell\"",
      "\"${PODS_ROOT}/../../hosts/rn-kit/ios/nve-host/apple\"",
      "\"${PODS_ROOT}/../../hosts/rn-kit/ios/nve-host/apple/Sources/NveAppleCore/include\"",
    ].join(" "),
  }

  install_modules_dependencies(s)
end
