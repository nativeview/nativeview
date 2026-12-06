Pod::Spec.new do |s|
  s.name             = 'nativeview_camera_flutter'
  s.version          = '0.1.0-rc.1'
  s.summary          = 'Opt-in Darwin (iOS & macOS) Flutter camera plugin delegating to NativeViewCameraAppleCore via zero-copy FlutterTexture.'
  s.homepage         = 'https://nativeview.github.io/nativeview'
  s.license          = { :type => 'MIT', :file => '../LICENSE' }
  s.author           = 'NativeView'
  s.source           = { :path => '.' }

  s.ios.deployment_target = '16.0'
  s.osx.deployment_target = '13.0'

  s.ios.dependency   'Flutter'
  s.osx.dependency   'FlutterMacOS'

  s.ios.frameworks   = 'AVFoundation', 'CoreMedia', 'CoreVideo', 'Foundation', 'QuartzCore', 'UIKit', 'ImageIO', 'VideoToolbox'
  s.osx.frameworks   = 'AVFoundation', 'CoreMedia', 'CoreVideo', 'Foundation', 'QuartzCore', 'AppKit', 'ImageIO', 'VideoToolbox'

  # Publish-time staged self-contained NativeViewCameraAppleCore sources and materialized ABI headers
  # (populated into darwin/nv_camera_vendor/ by scripts/publish-pub.sh so pub.dev consumers build
  # standalone with zero external CocoaPods dependencies or relative monorepo escapes).
  s.source_files = [
    'Classes/**/*.{h,mm}',
    'nv_camera_vendor/core/**/*.{h,m}',
  ]
  s.public_header_files = 'Classes/NvCameraFlutterPlugin.h'
  s.preserve_paths = 'nv_camera_vendor/include/**/*'

  s.pod_target_xcconfig = {
    'CLANG_CXX_LANGUAGE_STANDARD' => 'c++20',
    'CLANG_ENABLE_OBJC_ARC' => 'YES',
    'HEADER_SEARCH_PATHS' => [
      '"$(PODS_TARGET_SRCROOT)/Classes"',
      '"$(PODS_TARGET_SRCROOT)/nv_camera_vendor/core/include"',
      '"$(PODS_TARGET_SRCROOT)/nv_camera_vendor/include"',
    ].join(' '),
  }
end
