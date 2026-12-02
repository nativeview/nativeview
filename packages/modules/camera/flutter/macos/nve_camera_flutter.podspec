Pod::Spec.new do |s|
  s.name             = 'nve_camera_flutter'
  s.version          = '0.1.0'
  s.summary          = 'Opt-in macOS Flutter camera plugin delegating to NveCameraAppleCore via zero-copy FlutterTexture.'
  s.homepage         = 'https://github.com/native-view-engine/native-view-engine'
  s.license          = { :type => 'MIT' }
  s.author           = { 'NVE' => 'dev@nve.dev' }
  s.source           = { :path => '.' }

  s.platform         = :osx, '13.0'
  s.dependency       'FlutterMacOS'
  s.frameworks       = 'AVFoundation', 'CoreMedia', 'CoreVideo', 'Foundation', 'QuartzCore', 'AppKit', 'ImageIO'

  s.source_files = [
    '../darwin/Classes/**/*.{h,mm}',
    '../../apple/Sources/NveCameraAppleCore/**/*.{h,m}',
  ]
  s.public_header_files = '../darwin/Classes/NveCameraFlutterPlugin.h'

  s.pod_target_xcconfig = {
    'CLANG_CXX_LANGUAGE_STANDARD' => 'c++20',
    'CLANG_ENABLE_OBJC_ARC' => 'YES',
    'HEADER_SEARCH_PATHS' => [
      '$(PODS_TARGET_SRCROOT)/../darwin/Classes',
      '$(PODS_TARGET_SRCROOT)/../../apple/Sources/NveCameraAppleCore/include',
      '$(PODS_TARGET_SRCROOT)/../../cxx/include',
      '$(PODS_TARGET_SRCROOT)/../../../../core/host-cxx/include',
    ].join(' '),
  }
end
