Pod::Spec.new do |s|
  s.name             = 'nativeview_webview_flutter'
  s.version          = '0.1.0-rc.1'
  s.summary          = 'Darwin (iOS & macOS) Flutter WebView plugin backing FlutterWebViewChannelBackend and PlatformViews with WKWebView.'
  s.homepage         = 'https://nativeview.github.io/nativeview'
  s.license          = { :type => 'MIT', :file => '../LICENSE' }
  s.author           = 'NativeView'
  s.source           = { :path => '.' }

  s.swift_version         = '5.9'
  s.ios.deployment_target = '16.0'
  s.osx.deployment_target = '13.0'

  s.ios.dependency   'Flutter'
  s.osx.dependency   'FlutterMacOS'

  s.ios.frameworks   = 'Foundation', 'UIKit', 'WebKit'
  s.osx.frameworks   = 'Foundation', 'AppKit', 'WebKit'

  s.source_files     = 'Classes/**/*.swift'
  s.pod_target_xcconfig = {
    'DEFINES_MODULE' => 'YES',
  }
end
