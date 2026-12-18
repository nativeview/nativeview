Pod::Spec.new do |s|
  s.name             = 'nativeview_web_auth_flutter'
  s.version          = '0.1.0-rc.1'
  s.summary          = 'Darwin (iOS & macOS) Flutter web-auth plugin delegating directly to NativeViewWebAuthAppleCore.'
  s.homepage         = 'https://nativeview.github.io/nativeview'
  s.license          = { :type => 'MIT', :file => '../LICENSE' }
  s.author           = 'NativeView'
  s.source           = { :path => '.' }

  s.ios.deployment_target = '16.0'
  s.osx.deployment_target = '13.0'

  s.ios.dependency   'Flutter'
  s.osx.dependency   'FlutterMacOS'

  s.ios.frameworks   = 'Foundation', 'AuthenticationServices', 'UIKit'
  s.osx.frameworks   = 'Foundation', 'AuthenticationServices', 'AppKit'

  s.source_files        = 'Classes/**/*.{h,m}'
  s.public_header_files = 'Classes/Plugin.h'

  module_root = File.expand_path('../..', File.realpath(__dir__))
  s.pod_target_xcconfig = {
    'CLANG_ENABLE_OBJC_ARC' => 'YES',
    'HEADER_SEARCH_PATHS' => [
      '"$(PODS_TARGET_SRCROOT)/Classes"',
      "\"#{module_root}/apple/Sources/NativeViewWebAuthAppleCore/include\"",
      "\"#{module_root}/cxx/include\"",
      "\"#{File.expand_path('../../core/host-cxx/include', module_root)}\"",
    ].join(' '),
  }
end
