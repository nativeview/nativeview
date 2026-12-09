require "digest"
require "fileutils"
require "json"
require "open-uri"

package = JSON.parse(File.read(File.join(__dir__, "package.json")))
NV_XCFRAMEWORK_SHA256 = "<NV_XCFRAMEWORK_SHA256>"
NV_SEMVER_RE = /\A(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z.-]+)?\z/

nv_sdk_cache_dir = lambda do |version|
  if ENV["XDG_CACHE_HOME"] && !ENV["XDG_CACHE_HOME"].empty?
    File.join(ENV["XDG_CACHE_HOME"], "nativeview", "sdk", "v#{version}")
  elsif RUBY_PLATFORM.include?("darwin")
    File.join(Dir.home, "Library", "Caches", "nativeview", "sdk", "v#{version}")
  else
    File.join(Dir.home, ".cache", "nativeview", "sdk", "v#{version}")
  end
end

ensure_nv_runtime_xcframework = lambda do |version|
  unless version.is_a?(String) && NV_SEMVER_RE.match?(version)
    raise "Invalid @nativeview/rn package version #{version.inspect}; expected strict SemVer (X.Y.Z)."
  end

  target = File.join(__dir__, "ios", "NvRuntime.xcframework")
  return if File.directory?(target)

  cache_dir = nv_sdk_cache_dir.call(version)
  candidates = []
  if ENV["NV_SDK_ROOT"] && !ENV["NV_SDK_ROOT"].empty?
    sdk_root = ENV["NV_SDK_ROOT"]
    candidates << File.join(sdk_root, "NvRuntime.xcframework")
    candidates << File.join(sdk_root, "prebuilt", "NvRuntime.xcframework")
    candidates << File.join(sdk_root, "ios", "NvRuntime.xcframework")
  end
  candidates << File.join(cache_dir, "NvRuntime.xcframework")

  if (found = candidates.find { |p| File.directory?(p) })
    FileUtils.mkdir_p(File.dirname(target))
    FileUtils.cp_r(found, target)
    return
  end

  return if ENV["NV_SKIP_XCFRAMEWORK_FETCH"] == "1"

  expected_sha = NV_XCFRAMEWORK_SHA256.downcase
  unless expected_sha.match?(/\A[0-9a-f]{64}\z/) && expected_sha != ("0" * 64)
    raise "NativeViewReactNative.podspec has an unstamped or invalid NV_XCFRAMEWORK_SHA256 " \
          "(#{NV_XCFRAMEWORK_SHA256.inspect}). Install a published @nativeview/rn release, " \
          "point NV_SDK_ROOT to a local SDK containing NvRuntime.xcframework, or set " \
          "NV_SKIP_XCFRAMEWORK_FETCH=1 to bypass auto-download."
  end

  FileUtils.mkdir_p(cache_dir)
  zip_path = File.join(cache_dir, "NvRuntime.xcframework.zip")
  url = "https://github.com/nativeview/nativeview/releases/download/v#{version}/NvRuntime.xcframework.zip"

  unless File.file?(zip_path) && Digest::SHA256.file(zip_path).hexdigest == expected_sha
    tmp_path = "#{zip_path}.tmp.#{Process.pid}"
    URI.open(url, "rb") do |src|
      File.open(tmp_path, "wb") { |dst| IO.copy_stream(src, dst) }
    end
    actual_sha = Digest::SHA256.file(tmp_path).hexdigest
    unless actual_sha == expected_sha
      FileUtils.rm_f(tmp_path)
      raise "NvRuntime.xcframework.zip SHA-256 mismatch: expected #{expected_sha}, got #{actual_sha}"
    end
    FileUtils.mv(tmp_path, zip_path)
  end

  cached_xcf = File.join(cache_dir, "NvRuntime.xcframework")
  unless File.directory?(cached_xcf)
    extract_dir = File.join(cache_dir, ".extract.#{Process.pid}")
    FileUtils.rm_rf(extract_dir)
    FileUtils.mkdir_p(extract_dir)
    begin
      ok = system("unzip", "-q", "-o", zip_path, "-d", extract_dir)
      raise "Failed to extract #{zip_path}" unless ok

      staged_xcf = File.join(extract_dir, "NvRuntime.xcframework")
      raise "Extracted archive missing NvRuntime.xcframework at #{staged_xcf}" unless File.directory?(staged_xcf)

      begin
        File.rename(staged_xcf, cached_xcf)
      rescue Errno::EEXIST, Errno::ENOTEMPTY
        raise unless File.directory?(cached_xcf)
      end
    ensure
      FileUtils.rm_rf(extract_dir)
    end
  end

  FileUtils.mkdir_p(File.dirname(target))
  FileUtils.cp_r(cached_xcf, target)
end

ensure_nv_runtime_xcframework.call(package["version"])

Pod::Spec.new do |s|
  s.name         = "NativeViewReactNative"
  s.version      = package["version"]
  s.summary      = package["description"]
  s.homepage     = "https://github.com/nativeview/nativeview"
  s.license      = "MIT"
  s.authors      = "NativeView"
  s.platforms    = { :ios => "16.0" }
  s.source       = { :path => "." }

  s.source_files = [
    "ios/nv-host/ios-shell/*.{h,m,mm}",
    "ios/nv-host/apple/{component,scene,uikit}/*.{h,m,mm}",
    "ios/nv-host/apple/include/**/*.{h,hpp}",
    "ios/nv-host/apple/Sources/NativeViewAppleCore/*.m",
  ]
  s.public_header_files = "ios/nv-host/ios-shell/RCTNvComponentView.h"
  s.preserve_paths = [
    "ios/nv-host/apple/Sources/NativeViewAppleCore/include/**/*",
  ]
  s.vendored_frameworks = "ios/NvRuntime.xcframework"
  s.frameworks = "UIKit", "Foundation", "QuartzCore", "CoreGraphics", "CoreText", "ImageIO", "Security", "CoreFoundation"
  s.libraries  = "iconv", "c++"

  shared_headers = [
    "\"$(PODS_TARGET_SRCROOT)/ios\"",
    "\"$(PODS_TARGET_SRCROOT)/ios/nv-host/include\"",
    "\"$(PODS_TARGET_SRCROOT)/ios/nv-host/apple/include\"",
    "\"$(PODS_TARGET_SRCROOT)/ios/nv-host/apple/Sources/NativeViewAppleCore/include\"",
    "\"$(PODS_TARGET_SRCROOT)/ios/nv-host/ios-shell\"",
  ].join(" ")

  s.user_target_xcconfig = {
    "OTHER_LDFLAGS" => "$(inherited) -ObjC",
  }

  s.pod_target_xcconfig = {
    "CLANG_CXX_LANGUAGE_STANDARD" => "c++20",
    "GCC_PREPROCESSOR_DEFINITIONS" => "$(inherited) NV_WITH_RN_FABRIC=1",
    "HEADER_SEARCH_PATHS" => shared_headers,
  }

  s.subspec "CxxHeaders" do |cxx|
    cxx.header_mappings_dir = "ios/nv-host/include"
    cxx.source_files        = "ios/nv-host/include/**/*.{h,hpp}"
    cxx.public_header_files = "ios/nv-host/include/**/*.{h,hpp}"
  end

  # `RCTNvComponentView.h` imports `<nv/apple/uikit_surface_view.h>`: publish the Apple backend
  # headers it exposes under their `nv/apple/` namespace.
  s.subspec "AppleHeaders" do |apple|
    apple.header_mappings_dir = "ios/nv-host/apple/include"
    apple.source_files        = "ios/nv-host/apple/include/nv/apple/{component_view_base,uikit_surface_view}.h"
    apple.public_header_files = "ios/nv-host/apple/include/nv/apple/{component_view_base,uikit_surface_view}.h"
  end

  install_modules_dependencies(s)
end
