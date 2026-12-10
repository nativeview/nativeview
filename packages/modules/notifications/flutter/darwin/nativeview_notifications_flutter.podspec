Pod::Spec.new do |s|
  s.name             = 'nativeview_notifications_flutter'
  s.version          = '0.1.0-rc.1'
  s.summary          = 'Darwin (iOS & macOS) Flutter notifications plugin delegating directly to NativeViewNotificationsAppleCore.'
  s.homepage         = 'https://nativeview.github.io/nativeview'
  s.license          = { :type => 'MIT', :file => '../LICENSE' }
  s.author           = 'NativeView'
  s.source           = { :path => '.' }

  s.ios.deployment_target = '16.0'
  s.osx.deployment_target = '13.0'

  s.ios.dependency   'Flutter'
  s.osx.dependency   'FlutterMacOS'

  s.ios.frameworks   = 'Foundation', 'UserNotifications', 'UIKit'
  s.osx.frameworks   = 'Foundation', 'UserNotifications', 'AppKit'

  s.source_files        = 'Classes/**/*.{h,m}'
  s.public_header_files = 'Classes/Plugin.h'

  # Flutter links the plugin through `.symlinks/plugins/<name>`, so `$(PODS_TARGET_SRCROOT)/..`
  # would leave the repository; resolve the shared core and generated headers from the real path.
  module_root = File.expand_path('../..', File.realpath(__dir__))
  s.pod_target_xcconfig = {
    'CLANG_ENABLE_OBJC_ARC' => 'YES',
    'HEADER_SEARCH_PATHS' => [
      '"$(PODS_TARGET_SRCROOT)/Classes"',
      "\"#{module_root}/apple/Sources/NativeViewNotificationsAppleCore/include\"",
      "\"#{module_root}/cxx/include\"",
      "\"#{File.expand_path('../../core/host-cxx/include', module_root)}\"",
    ].join(' '),
  }
end
