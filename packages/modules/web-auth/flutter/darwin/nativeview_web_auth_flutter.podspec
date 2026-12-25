Pod::Spec.new do |s|
  s.name             = 'nativeview_web_auth_flutter'
  s.version          = '0.2.0'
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

  s.public_header_files = 'Classes/Plugin.h'

  # Published pub.dev packages ship self-contained vendored NativeViewWebAuthAppleCore sources
  # and materialized ABI/policy headers under darwin/nv_web_auth_vendor/ (staged by
  # scripts/publish-pub.sh). Local monorepo dev checkouts compile against the canonical tree.
  vendor_dir = File.join(__dir__, 'nv_web_auth_vendor')
  if File.directory?(vendor_dir)
    s.source_files = [
      'Classes/**/*.{h,m}',
      'nv_web_auth_vendor/core/**/*.{h,m}',
    ]
    s.exclude_files = 'Classes/Core.m'
    s.preserve_paths = 'nv_web_auth_vendor/include/**/*'
    header_search_paths = [
      '"$(PODS_TARGET_SRCROOT)/Classes"',
      '"$(PODS_TARGET_SRCROOT)/nv_web_auth_vendor/core/include"',
      '"$(PODS_TARGET_SRCROOT)/nv_web_auth_vendor/include"',
    ]
  else
    s.source_files = 'Classes/**/*.{h,m}'
    module_root = File.expand_path('../..', File.realpath(__dir__))
    header_search_paths = [
      '"$(PODS_TARGET_SRCROOT)/Classes"',
      "\"#{module_root}/apple/Sources/NativeViewWebAuthAppleCore/include\"",
      "\"#{module_root}/cxx/include\"",
      "\"#{File.expand_path('../../core/host-cxx/include', module_root)}\"",
    ]
  end

  s.pod_target_xcconfig = {
    'CLANG_ENABLE_OBJC_ARC' => 'YES',
    'HEADER_SEARCH_PATHS' => header_search_paths.join(' '),
  }
end
