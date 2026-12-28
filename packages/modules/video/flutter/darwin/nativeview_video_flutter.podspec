Pod::Spec.new do |s|
  s.name             = 'nativeview_video_flutter'
  s.version          = '0.2.0'
  s.summary          = 'Darwin (iOS & macOS) Flutter Video plugin backing FlutterVideoChannelBackend and PlatformViews with AVPlayer/AVPlayerLayer.'
  s.homepage         = 'https://nativeview.github.io/nativeview'
  s.license          = { :type => 'MIT', :file => '../LICENSE' }
  s.author           = 'NativeView'
  s.source           = { :path => '.' }

  s.swift_version         = '5.9'
  s.ios.deployment_target = '16.0'
  s.osx.deployment_target = '13.0'

  s.ios.dependency   'Flutter'
  s.osx.dependency   'FlutterMacOS'

  s.ios.frameworks   = 'AVFoundation', 'AVKit', 'CoreMedia', 'Foundation', 'QuartzCore', 'UIKit'
  s.osx.frameworks   = 'AVFoundation', 'AVKit', 'CoreMedia', 'Foundation', 'QuartzCore', 'AppKit'

  s.source_files     = 'Classes/**/*.swift'
  s.pod_target_xcconfig = {
    'DEFINES_MODULE' => 'YES',
  }
end
