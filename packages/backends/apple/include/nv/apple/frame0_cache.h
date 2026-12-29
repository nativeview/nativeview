#pragma once

#import <nv/apple/component_host.h>

#include <nv/generated/nv_runtime_abi.generated.h>

#include <optional>

NS_ASSUME_NONNULL_BEGIN

namespace nv::apple {

/// How the first window looks: the part of the key an Apple shell reads from its views.
struct Frame0Look {
  CGSize size = CGSizeZero;
  CGFloat scale = 1.0;
  /// The user's text size (`1.0`: default).
  CGFloat text_scale = 1.0;
  bool dark = false;
  /// Whether the user interface runs from right to left (`userInterfaceLayoutDirection`), which
  /// need not be the direction of the user's language.
  bool right_to_left = false;
};

/// The cached first frame of one app process: where it is and under which key (build, version,
/// language, launch props and [`Frame0Look`]; `NvRuntimeApi::frame0_key` decides what counts).
class Frame0Cache {
 public:
  /// No cache.
  Frame0Cache() = default;
  /// Caches in `path` (nil: no cache) the app in `dylib_path`, or the main executable when nil.
  Frame0Cache(NSString *_Nullable path, NSString *_Nullable dylib_path,
              NSDictionary<NSString *, id> *_Nullable launch_props) noexcept;

  [[nodiscard]] bool enabled() const noexcept { return path_.length > 0u; }
  [[nodiscard]] NSString *_Nullable path() const noexcept { return path_; }

  /// Key of a first frame that looks like `look`; nothing without a cache, and once the binary on
  /// disk is no longer the one this process started from.
  std::optional<NvFrame0Key> key(const Frame0Look &look) noexcept;
  /// Shows the cached frame in `host`; a miss leaves it untouched.
  bool boot(NvAppleComponentHost *_Nullable host, const Frame0Look &look) noexcept;
  /// Whether `look` has the size and scale the window had when it was booted. A desktop window that
  /// was resized or moved to another display has not: no launch opens it like that again.
  [[nodiscard]] bool opened_as(const Frame0Look &look) const noexcept;
  /// Saves what the app attached to `host` shows and returns its key.
  std::optional<NvFrame0Key> save(NvAppleComponentHost *_Nullable host, const Frame0Look &look) noexcept;

 private:
  NSString *_Nullable path_ = nil;
  NSString *_Nullable dylib_path_ = nil;
  NSDictionary<NSString *, id> *_Nullable launch_props_ = nil;
  std::optional<uint64_t> build_id_;
  Frame0Look opened_{};
};

/// Default cache file of an app: `Library/Caches/<bundle-id>/frame0.nv02`, or `nil` (removing any
/// stale cache file and `.snap` sibling) when `Info.plist` sets `NvDisableFrame0Cache` to `YES`.
NSString *_Nullable default_frame0_path(NSString *_Nullable bundle_id) noexcept;

/// Testable overload resolving `<caches_dir>/<bundle_id>/frame0.nv02` against an explicit plist dict.
NSString *_Nullable default_frame0_path_in(NSString *_Nullable bundle_id,
                                           NSString *_Nullable caches_dir,
                                           NSDictionary *_Nullable info) noexcept;

}  // namespace nv::apple

NS_ASSUME_NONNULL_END
