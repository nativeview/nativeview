Pod::Spec.new do |s|
  s.name             = 'NativeViewCameraAppleCore'
  s.version          = '0.1.0-rc.1'
  s.summary          = 'Canonical Apple (iOS & macOS AVFoundation) C11/ObjC camera core for NV.'
  s.homepage         = 'https://github.com/nativeview/nativeview'
  s.license          = { :type => 'MIT' }
  s.author           = 'NativeView'
  s.source           = { :path => '.' }

  s.ios.deployment_target = '15.0'
  s.osx.deployment_target = '13.0'

  s.ios.frameworks   = 'AVFoundation', 'CoreMedia', 'CoreVideo', 'Foundation', 'QuartzCore', 'UIKit', 'ImageIO', 'VideoToolbox'
  s.osx.frameworks   = 'AVFoundation', 'CoreMedia', 'CoreVideo', 'Foundation', 'QuartzCore', 'AppKit', 'ImageIO', 'VideoToolbox'

  s.source_files        = 'Sources/NativeViewCameraAppleCore/**/*.{h,m}'
  s.public_header_files = 'Sources/NativeViewCameraAppleCore/include/**/*.h'

  s.pod_target_xcconfig = {
    'CLANG_ENABLE_OBJC_ARC' => 'YES',
    'HEADER_SEARCH_PATHS' => [
      '$(PODS_TARGET_SRCROOT)/Sources/NativeViewCameraAppleCore/include',
      '$(PODS_TARGET_SRCROOT)/../cxx/include',
      '$(PODS_TARGET_SRCROOT)/../../../core/host-cxx/include',
    ].join(' '),
  }
end
