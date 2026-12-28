Pod::Spec.new do |s|
  s.name             = 'nativeview_flutter'
  s.version          = '0.2.0'
  s.summary          = 'iOS plugin for nativeview_flutter providing landscape display-cutout orientation.'
  s.homepage         = 'https://nativeview.github.io/nativeview'
  s.license          = { :type => 'MIT', :file => '../LICENSE' }
  s.author           = 'NativeView'
  s.source           = { :path => '.' }

  s.swift_version         = '5.9'
  s.ios.deployment_target = '16.0'
  s.ios.dependency        'Flutter'
  s.ios.frameworks        = 'Foundation', 'UIKit'

  s.source_files = 'Classes/**/*.swift'
  s.pod_target_xcconfig = {
    'DEFINES_MODULE' => 'YES',
  }
end
