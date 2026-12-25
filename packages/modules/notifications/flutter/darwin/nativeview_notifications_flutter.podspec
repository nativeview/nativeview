Pod::Spec.new do |s|
  s.name             = 'nativeview_notifications_flutter'
  s.version          = '0.2.0'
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

  s.public_header_files = 'Classes/Plugin.h'

  # Published pub.dev packages ship self-contained vendored NativeViewNotificationsAppleCore sources
  # and materialized ABI/policy headers under darwin/nv_notifications_vendor/ (staged by
  # scripts/publish-pub.sh). Local monorepo dev checkouts compile against the canonical tree.
  vendor_dir = File.join(__dir__, 'nv_notifications_vendor')
  if File.directory?(vendor_dir)
    s.source_files = [
      'Classes/**/*.{h,m}',
      'nv_notifications_vendor/core/**/*.{h,m}',
    ]
    s.exclude_files = 'Classes/Core.m'
    s.preserve_paths = 'nv_notifications_vendor/include/**/*'
    header_search_paths = [
      '"$(PODS_TARGET_SRCROOT)/Classes"',
      '"$(PODS_TARGET_SRCROOT)/nv_notifications_vendor/core/include"',
      '"$(PODS_TARGET_SRCROOT)/nv_notifications_vendor/include"',
    ]
  else
    # Flutter links the plugin through `.symlinks/plugins/<name>`, so `$(PODS_TARGET_SRCROOT)/..`
    # would leave the repository; resolve the shared core and generated headers from the real path.
    s.source_files = 'Classes/**/*.{h,m}'
    module_root = File.expand_path('../..', File.realpath(__dir__))
    header_search_paths = [
      '"$(PODS_TARGET_SRCROOT)/Classes"',
      "\"#{module_root}/apple/Sources/NativeViewNotificationsAppleCore/include\"",
      "\"#{module_root}/cxx/include\"",
      "\"#{File.expand_path('../../core/host-cxx/include', module_root)}\"",
    ]
  end

  s.pod_target_xcconfig = {
    'CLANG_ENABLE_OBJC_ARC' => 'YES',
    'HEADER_SEARCH_PATHS' => header_search_paths.join(' '),
  }
end
