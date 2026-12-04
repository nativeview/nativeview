require "json"

package = JSON.parse(File.read(File.join(__dir__, "package.json")))

Pod::Spec.new do |s|
  s.name         = "NativeViewReactNative"
  s.version      = package["version"]
  s.summary      = package["description"]
  s.homepage     = "https://github.com/nativeview/nativeview"
  s.license      = "MIT"
  s.authors      = "NativeView"
  s.platforms    = { :ios => "15.1" }
  s.source       = { :path => "." }

  s.source_files = [
    "ios/nv-host/ios-shell/*.{h,m,mm}",
    "ios/nv-host/apple/*.{h,m,mm}",
    "ios/nv-host/apple/Sources/NativeViewAppleCore/*.m",
  ]
  s.public_header_files = [
    "ios/nv-host/ios-shell/RCTNvComponentView.h",
    "ios/nv-host/apple/NvUiKitSurfaceView.h",
    "ios/nv-host/apple/NvAppleComponentViewBase.h",
  ]
  s.preserve_paths = [
    "ios/nv-host/apple/Sources/NativeViewAppleCore/include/**/*",
  ]
  s.vendored_frameworks = "ios/NvRuntime.xcframework"
  s.frameworks = "UIKit", "Foundation", "QuartzCore", "CoreGraphics", "CoreText", "ImageIO", "Security", "CoreFoundation"
  s.libraries  = "iconv", "c++"

  shared_headers = [
    "\"$(PODS_TARGET_SRCROOT)/ios\"",
    "\"$(PODS_TARGET_SRCROOT)/ios/nv-host/include\"",
    "\"$(PODS_TARGET_SRCROOT)/ios/nv-host/apple\"",
    "\"$(PODS_TARGET_SRCROOT)/ios/nv-host/apple/Sources/NativeViewAppleCore/include\"",
    "\"$(PODS_TARGET_SRCROOT)/ios/nv-host/ios-shell\"",
  ].join(" ")

  s.user_target_xcconfig = {
    "OTHER_LDFLAGS" => "$(inherited) -ObjC",
  }

  s.pod_target_xcconfig = {
    "CLANG_CXX_LANGUAGE_STANDARD" => "c++20",
    "GCC_PREPROCESSOR_DEFINITIONS" => "$(inherited) NV_WITH_RN_FABRIC=1",
    "HEADER_SEARCH_PATHS" => shared_headers,
  }

  s.subspec "CxxHeaders" do |cxx|
    cxx.header_mappings_dir = "ios/nv-host/include"
    cxx.source_files        = "ios/nv-host/include/**/*.{h,hpp}"
    cxx.public_header_files = "ios/nv-host/include/**/*.{h,hpp}"
  end

  install_modules_dependencies(s)
end
