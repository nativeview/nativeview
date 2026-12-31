#import <nv/apple/frame0_cache.h>
#import <nv/apple/privacy_screen.h>
#import <nv/apple/value_bridge.h>

#include <cmath>
#include <cstring>
#include <sys/stat.h>
#include <unistd.h>
#include <vector>

namespace nv::apple {

namespace {

NvStrSlice slice(const char *utf8) noexcept {
  return NvStrSlice{reinterpret_cast<const uint8_t *>(utf8), utf8 != nullptr ? std::strlen(utf8) : 0u};
}

/// "<short version> (<build>)" of the running app.
NSString *app_version() {
  NSBundle *bundle = NSBundle.mainBundle;
  return [NSString stringWithFormat:@"%@ (%@)",
                                    [bundle objectForInfoDictionaryKey:@"CFBundleShortVersionString"] ?: @"",
                                    [bundle objectForInfoDictionaryKey:@"CFBundleVersion"] ?: @""];
}

}  // namespace

Frame0Cache::Frame0Cache(NSString *path, NSString *dylib_path, NSDictionary<NSString *, id> *launch_props) noexcept
    : path_([path copy]), dylib_path_([dylib_path copy]), launch_props_([launch_props copy]) {}

std::optional<NvFrame0Key> Frame0Cache::key(const Frame0Look &look) noexcept {
  const NvRuntimeApi *api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  if (!enabled() || api == nullptr) return std::nullopt;
  @autoreleasepool {
    NSString *binary = dylib_path_.length > 0u ? dylib_path_ : NSBundle.mainBundle.executablePath;
    // `fileSystemRepresentation` throws for an empty path.
    if (binary.length == 0u) return std::nullopt;
    // The preferred language picks the texts, the locale the formats of dates and numbers.
    NSString *language = NSLocale.preferredLanguages.firstObject ?: @"";
    NSString *locale = [NSString stringWithFormat:@"%@ %@", language, NSLocale.currentLocale.localeIdentifier];
    NSString *version = app_version();
    ValueArena arena;
    const std::vector<NvMapEntry> props = map_entries_from_dictionary(launch_props_ ?: @{}, arena);
    NvFrame0Environment env{};
    env.binary_path = slice(binary.fileSystemRepresentation);
    env.app_version = slice(version.UTF8String);
    env.locale = slice(locale.UTF8String);
    env.launch_props = props.empty() ? nullptr : props.data();
    env.launch_prop_count = static_cast<uint32_t>(props.size());
    env.viewport_width = static_cast<float>(look.size.width);
    env.viewport_height = static_cast<float>(look.size.height);
    env.scale_factor = static_cast<float>(look.scale);
    env.text_scale = static_cast<float>(look.text_scale);
    env.color_scheme = look.dark ? NV_COLOR_SCHEME_DARK : NV_COLOR_SCHEME_LIGHT;
    env.layout_direction = look.right_to_left ? NV_LAYOUT_DIR_RTL : NV_LAYOUT_DIR_LTR;
    NvFrame0Key key{};
    if (api->frame0_key(&env, &key) != NV_RUNTIME_OK) return std::nullopt;
    if (!build_id_) build_id_ = key.app_build_id;
    return key.app_build_id == *build_id_ ? std::optional(key) : std::nullopt;
  }
}

bool Frame0Cache::boot(NvAppleComponentHost *host, const Frame0Look &look) noexcept {
  opened_ = look;
  const auto k = key(look);
  return k && [host bootFrame0FromPath:path_ appBuildId:k->app_build_id envHash:k->env_hash error:nil];
}

bool Frame0Cache::opened_as(const Frame0Look &look) const noexcept {
  return std::abs(look.size.width - opened_.size.width) < 0.5 &&
         std::abs(look.size.height - opened_.size.height) < 0.5 && std::abs(look.scale - opened_.scale) < 0.005 &&
         std::abs(look.text_scale - opened_.text_scale) < 0.005;
}

std::optional<NvFrame0Key> Frame0Cache::save(NvAppleComponentHost *host, const Frame0Look &look) noexcept {
  if (host == nil || !host.isAppAttached || host.isPaired || host.nodeCount == 0u) return std::nullopt;
  const auto k = key(look);
  if (!k || ![host saveFrame0ToPath:path_ appBuildId:k->app_build_id envHash:k->env_hash error:nil]) return std::nullopt;
  return k;
}

static bool is_safe_bundle_component(NSString *bundle_id) noexcept {
  if (bundle_id.length == 0u || [bundle_id isEqualToString:@"."] || [bundle_id isEqualToString:@".."]) return false;
  for (NSUInteger i = 0u, n = bundle_id.length; i < n; ++i) {
    const unichar c = [bundle_id characterAtIndex:i];
    if (c == '/' || c == '\\' || c == 0u) return false;
  }
  return true;
}

static void unlink_regular_file(NSString *path) noexcept {
  if (path.length == 0u) return;
  const char *fs = path.fileSystemRepresentation;
  if (fs == nullptr) return;
  // POSIX unlink(2) removes regular files/symlinks only (never recurses into directories).
  (void)::unlink(fs);
}

NSString *default_frame0_path_in(NSString *bundle_id, NSString *caches_dir, NSDictionary *info) noexcept {
  if (!is_safe_bundle_component(bundle_id) || caches_dir.length == 0u) return nil;
  NSString *bundle_dir = [caches_dir stringByAppendingPathComponent:bundle_id];
  struct stat st{};
  if (::lstat(bundle_dir.fileSystemRepresentation, &st) == 0 && (S_ISLNK(st.st_mode) || !S_ISDIR(st.st_mode))) {
    return nil;
  }
  NSString *path = [bundle_dir stringByAppendingPathComponent:@"frame0.nv02"];
  if (plist_bool_enabled(info, @"NvDisableFrame0Cache")) {
    unlink_regular_file(path);
    unlink_regular_file([path stringByAppendingString:@".snap"]);
    return nil;
  }
  return path;
}

NSString *default_frame0_path(NSString *bundle_id) noexcept {
  NSString *caches = NSSearchPathForDirectoriesInDomains(NSCachesDirectory, NSUserDomainMask, YES).firstObject;
  return default_frame0_path_in(bundle_id, caches, NSBundle.mainBundle.infoDictionary);
}

}  // namespace nv::apple

extern "C" NSString *nv_apple_resolve_frame0_path(NSString *bundle_id, NSString *caches_dir, NSDictionary *info) {
  return nv::apple::default_frame0_path_in(bundle_id, caches_dir, info);
}
