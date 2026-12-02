Pod::Spec.new do |s|
  s.name             = 'nve_camera_flutter'
  s.version          = '0.1.0'
  s.summary          = 'Opt-in Darwin (iOS & macOS) Flutter camera plugin delegating to NveCameraAppleCore via zero-copy FlutterTexture.'
  s.homepage         = 'https://github.com/native-view-engine/native-view-engine'
  s.license          = { :type => 'MIT' }
  s.author           = { 'NVE' => 'dev@nve.dev' }
  s.source           = { :path => '.' }

  s.ios.deployment_target = '15.0'
  s.osx.deployment_target = '13.0'

  s.ios.dependency   'Flutter'
  s.osx.dependency   'FlutterMacOS'
  s.dependency       'NveCameraAppleCore'

  s.ios.frameworks   = 'AVFoundation', 'CoreMedia', 'CoreVideo', 'Foundation', 'QuartzCore', 'UIKit', 'ImageIO'
  s.osx.frameworks   = 'AVFoundation', 'CoreMedia', 'CoreVideo', 'Foundation', 'QuartzCore', 'AppKit', 'ImageIO'

  s.source_files        = 'Classes/**/*.{h,mm}'
  s.public_header_files = 'Classes/NveCameraFlutterPlugin.h'

  s.pod_target_xcconfig = {
    'CLANG_CXX_LANGUAGE_STANDARD' => 'c++20',
    'CLANG_ENABLE_OBJC_ARC' => 'YES',
    'HEADER_SEARCH_PATHS' => [
      '$(PODS_TARGET_SRCROOT)/Classes',
      '$(PODS_TARGET_SRCROOT)/../../apple/Sources/NveCameraAppleCore/include',
      '$(PODS_TARGET_SRCROOT)/../../cxx/include',
      '$(PODS_TARGET_SRCROOT)/../../../../core/host-cxx/include',
    ].join(' '),
  }
end
