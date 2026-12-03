Pod::Spec.new do |s|
  s.name             = 'NveCameraAppleCore'
  s.version          = '0.1.0'
  s.summary          = 'Canonical Apple (iOS & macOS AVFoundation) C11/ObjC camera core for NVE.'
  s.homepage         = 'https://github.com/native-view-engine/native-view-engine'
  s.license          = { :type => 'MIT' }
  s.author           = { 'NVE' => 'dev@nve.dev' }
  s.source           = { :path => '.' }

  s.ios.deployment_target = '15.0'
  s.osx.deployment_target = '13.0'

  s.ios.frameworks   = 'AVFoundation', 'CoreMedia', 'CoreVideo', 'Foundation', 'QuartzCore', 'UIKit', 'ImageIO', 'VideoToolbox'
  s.osx.frameworks   = 'AVFoundation', 'CoreMedia', 'CoreVideo', 'Foundation', 'QuartzCore', 'AppKit', 'ImageIO', 'VideoToolbox'

  s.source_files        = 'Sources/NveCameraAppleCore/**/*.{h,m}'
  s.public_header_files = 'Sources/NveCameraAppleCore/include/*.h'

  s.pod_target_xcconfig = {
    'CLANG_ENABLE_OBJC_ARC' => 'YES',
    'HEADER_SEARCH_PATHS' => [
      '$(PODS_TARGET_SRCROOT)/Sources/NveCameraAppleCore/include',
      '$(PODS_TARGET_SRCROOT)/../cxx/include',
      '$(PODS_TARGET_SRCROOT)/../../../core/host-cxx/include',
    ].join(' '),
  }
end
