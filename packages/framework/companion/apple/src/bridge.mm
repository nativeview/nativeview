#import "internal.h"

#include <algorithm>
#include <cctype>
#include <cstdlib>
#include <cstring>
#include <string_view>

namespace nv::companion::apple {
namespace {

constexpr size_t kMaxPendingUrls = 16u;

bool equals_ascii_ci(std::string_view a, std::string_view b) noexcept {
  if (a.size() != b.size()) return false;
  for (size_t i = 0; i < a.size(); ++i) {
    if (std::tolower(static_cast<unsigned char>(a[i])) !=
        std::tolower(static_cast<unsigned char>(b[i]))) {
      return false;
    }
  }
  return true;
}

bool starts_with_ascii_ci(std::string_view s, std::string_view prefix) noexcept {
  if (s.size() < prefix.size()) return false;
  return equals_ascii_ci(s.substr(0, prefix.size()), prefix);
}

std::string_view trim_ascii(std::string_view s) noexcept {
  while (!s.empty() && std::isspace(static_cast<unsigned char>(s.front()))) s.remove_prefix(1);
  while (!s.empty() && std::isspace(static_cast<unsigned char>(s.back()))) s.remove_suffix(1);
  return s;
}

bool is_loopback_http_url(std::string_view s) noexcept {
  if (!starts_with_ascii_ci(s, "http://")) return false;
  std::string_view rest = s.substr(7);
  if (rest.empty()) return false;
  // Reject userinfo@ before host.
  const size_t slash = rest.find_first_of("/?#");
  std::string_view authority = slash == std::string_view::npos ? rest : rest.substr(0, slash);
  if (authority.find('@') != std::string_view::npos) return false;
  if (authority.starts_with("[::1]")) {
    return authority.size() == 5 || authority[5] == ':';
  }
  const size_t colon = authority.find(':');
  std::string_view host = colon == std::string_view::npos ? authority : authority.substr(0, colon);
  return equals_ascii_ci(host, "localhost") || host == "127.0.0.1";
}

bool is_pair_url(std::string_view raw) noexcept {
  const std::string_view s = trim_ascii(raw);
  if (!starts_with_ascii_ci(s, "nv://")) return false;
  const std::string_view rest = s.substr(5);
  const size_t sep = rest.find_first_of("/?#");
  const std::string_view cmd = sep == std::string_view::npos ? rest : rest.substr(0, sep);
  return equals_ascii_ci(cmd, "pair");
}

bool is_companion_url(std::string_view raw, bool allow_local_dev) noexcept {
  const std::string_view s = trim_ascii(raw);
  if (s.empty()) return false;
  if (starts_with_ascii_ci(s, "nv://")) {
    const std::string_view rest = s.substr(5);
    const size_t sep = rest.find_first_of("/?#");
    const std::string_view cmd = sep == std::string_view::npos ? rest : rest.substr(0, sep);
    return equals_ascii_ci(cmd, "home") ||
           equals_ascii_ci(cmd, "open") ||
           equals_ascii_ci(cmd, "pair");
  }
  if (starts_with_ascii_ci(s, "https://")) return true;
  if (allow_local_dev && is_loopback_http_url(s)) return true;
  return false;
}

uint32_t resolve_allow_local_dev() noexcept {
  if (const char *env = std::getenv("NV_COMPANION_ALLOW_LOCAL_DEV"); env != nullptr && env[0] != '\0') {
    const std::string_view v = trim_ascii(env);
    if (v == "1" || equals_ascii_ci(v, "true")) return 1u;
  }
  return 0u;
}

std::string resolve_data_root() noexcept {
  if (const char *env = std::getenv("NV_COMPANION_DATA_DIR"); env != nullptr && env[0] != '\0') {
    if (std::strcmp(env, "in-memory") == 0) return {};
    NSString *overridePath = [NSString stringWithUTF8String:env];
    if (overridePath.length > 0) {
      NSError *err = nil;
      [[NSFileManager defaultManager] createDirectoryAtPath:overridePath
                                withIntermediateDirectories:YES
                                                 attributes:nil
                                                      error:&err];
      return std::string(env);
    }
  }
  NSArray<NSString *> *paths =
      NSSearchPathForDirectoriesInDomains(NSApplicationSupportDirectory, NSUserDomainMask, YES);
  NSString *baseDir = paths.firstObject;
  if (baseDir.length == 0) {
    baseDir = NSTemporaryDirectory();
  }
  if (baseDir.length == 0) return {};
  NSString *companionDir = [baseDir stringByAppendingPathComponent:@"NativeViewCompanion"];
  NSError *err = nil;
  if (![[NSFileManager defaultManager] createDirectoryAtPath:companionDir
                                 withIntermediateDirectories:YES
                                                  attributes:nil
                                                       error:&err]) {
    NSLog(@"NvCompanionApple: failed to create data dir %@: %@", companionDir, err.localizedDescription);
    return {};
  }
  const char *utf8 = companionDir.UTF8String;
  return utf8 != nullptr ? std::string(utf8) : std::string();
}

NvStrSlice to_str_slice(std::string_view sv) noexcept {
  return NvStrSlice{
      sv.empty() ? nullptr : reinterpret_cast<const uint8_t *>(sv.data()),
      sv.size(),
  };
}

bool execute_open_url_now(std::string_view url) noexcept {
  BridgeState &st = state();
  if (st.handle == nullptr || !st.primary_attached) return false;
  const int32_t rc = nv_companion_open_url(st.handle, to_str_slice(url));
  if (rc != NV_RUNTIME_OK) {
    log_companion_error("nv_companion_open_url", rc);
  }
  if (NvAppleComponentHost *host = st.primary_host) {
    [host renderFrame];
  }
#if TARGET_OS_OSX
  macos_sync_menu_state();
#endif
  return rc == NV_RUNTIME_OK;
}

void deliver_url_on_main(std::string owned) noexcept {
  BridgeState &s = state();
  if (!s.primary_attached || s.handle == nullptr) {
    if (s.pending_urls.size() >= kMaxPendingUrls) {
      s.pending_urls.erase(s.pending_urls.begin());
    }
    s.pending_urls.push_back(std::move(owned));
    return;
  }
  (void)execute_open_url_now(owned);
}

}  // namespace

BridgeState &state() noexcept {
  static BridgeState s;
  return s;
}

void log_companion_error(const char *op, int32_t status) noexcept {
  uint8_t buf[512] = {0};
  const size_t n = nv_companion_last_error(buf, sizeof(buf));
  if (n > 0) {
    NSLog(@"NvCompanionApple: %s failed (status=%d): %s", op, status, reinterpret_cast<const char *>(buf));
  } else {
    NSLog(@"NvCompanionApple: %s failed (status=%d)", op, status);
  }
}

bool ensure_companion_created() noexcept {
  BridgeState &st = state();
  if (st.handle != nullptr) return true;
  const uint32_t allow_local = resolve_allow_local_dev();
  st.allow_local_dev.store(static_cast<int8_t>(allow_local != 0u ? 1 : 0), std::memory_order_release);
  const std::string root = resolve_data_root();
  st.handle = nv_companion_create(to_str_slice(root), allow_local);
  if (st.handle == nullptr) {
    st.allow_local_dev.store(-1, std::memory_order_release);
    log_companion_error("nv_companion_create", NV_RUNTIME_INVALID_ARG);
    return false;
  }
  return true;
}

int32_t poll_and_sync(bool notify_primary) noexcept {
  BridgeState &st = state();
  if (st.handle == nullptr || st.polling) return 0;
  st.polling = true;
  const int32_t executed = nv_companion_poll(st.handle);
  st.polling = false;
  if (executed < 0) {
    log_companion_error("nv_companion_poll", executed);
    return executed;
  }
  if (executed > 0) {
#if TARGET_OS_OSX
    macos_sync_menu_state();
#endif
    if (notify_primary) {
      __weak NvAppleComponentHost *weakPrimary = st.primary_host;
      dispatch_async(dispatch_get_main_queue(), ^{
        if (NvAppleComponentHost *primary = weakPrimary) {
          [primary renderFrame];
        }
      });
    }
  }
  return executed;
}

void drain_pending_urls() noexcept {
  BridgeState &st = state();
  if (!st.primary_attached || st.pending_urls.empty()) return;
  auto queued = std::move(st.pending_urls);
  st.pending_urls.clear();
  for (const std::string &url : queued) {
    (void)execute_open_url_now(url);
  }
}

bool bind_primary_surface(NvAppleComponentViewBase *root_view,
                          uint32_t surface_id,
                          NvCompanionAppleRegisterPluginsFn register_plugins,
                          void *register_ctx) noexcept {
  if (root_view == nil) return false;
  NvAppleComponentHost *host = root_view.nvHost;
  if (host == nil) return false;
  NvRuntimeHandle runtime_handle = host.runtimeHandle;
  if (runtime_handle == nullptr) return false;
  if (!ensure_companion_created()) return false;

  BridgeState &st = state();
  const int32_t rc = nv_companion_attach_primary(st.handle, runtime_handle);
  if (rc != NV_RUNTIME_OK) {
    log_companion_error("nv_companion_attach_primary", rc);
    return false;
  }

  if (NvAppleComponentHost *prevHost = st.primary_host; prevHost != nil && prevHost != host) {
    prevHost.onBeforeFrame = nil;
    prevHost.onAfterFrame = nil;
  }

  st.primary_view = root_view;
  st.primary_host = host;
  st.primary_surface_id = surface_id > 0u ? surface_id : 1u;
  st.register_plugins = register_plugins;
  st.register_ctx = register_ctx;
  st.primary_attached = true;

  host.onBeforeFrame = ^{
    (void)poll_and_sync(false);
  };
  host.onAfterFrame = ^{
    BridgeState &s = state();
    if (s.handle != nullptr && nv_companion_is_guest_active(s.handle) != 0u) {
      (void)poll_and_sync(false);
    }
  };

  [host adoptExternalSurfaceId:st.primary_surface_id attached:YES];
  drain_pending_urls();
  return true;
}

}  // namespace nv::companion::apple

extern "C" {

bool nv_companion_apple_open_url_utf8(const char *url_utf8) {
  if (url_utf8 == nullptr || url_utf8[0] == '\0') return false;
  using namespace nv::companion::apple;
  BridgeState &st = state();
  const int8_t cached_allow = st.allow_local_dev.load(std::memory_order_acquire);
  const bool allow_local =
      cached_allow >= 0 ? (cached_allow != 0) : (resolve_allow_local_dev() != 0u);
  const std::string_view sv(url_utf8);
  if (!is_companion_url(sv, allow_local)) return false;

  std::string owned(trim_ascii(sv));
  if ([NSThread isMainThread]) {
    deliver_url_on_main(std::move(owned));
  } else {
    __block std::string copy = std::move(owned);
    dispatch_async(dispatch_get_main_queue(), ^{
      deliver_url_on_main(std::move(copy));
    });
  }
  return true;
}

bool nv_companion_apple_open_url(NSString *url) {
  if (url.length == 0) return false;
  return nv_companion_apple_open_url_utf8(url.UTF8String);
}

bool nv_companion_apple_route_url(NSString *url, bool allow_pre_attach) {
  if (!nv_companion_apple_is_attached() && !allow_pre_attach) return false;
  return nv_companion_apple_open_url(url);
}

bool nv_companion_apple_is_pair_url(NSString *url) {
  if (url.length == 0) return false;
  const char *utf8 = url.UTF8String;
  return utf8 != nullptr && nv::companion::apple::is_pair_url(utf8);
}

bool nv_companion_apple_should_attach_for_pair(NSString *pair_connect) {
  if (nv_companion_apple_has_pending_urls()) return true;
  return pair_connect.length == 0 || nv_companion_apple_is_pair_url(pair_connect);
}

bool nv_companion_apple_is_attached(void) {
  using namespace nv::companion::apple;
  const BridgeState &st = state();
  return st.primary_attached && st.handle != nullptr;
}

bool nv_companion_apple_has_pending_urls(void) {
  return !nv::companion::apple::state().pending_urls.empty();
}

bool nv_companion_apple_go_home(void) {
  using namespace nv::companion::apple;
  BridgeState &st = state();
  if (st.handle == nullptr || !st.primary_attached) return false;
  const int32_t rc = nv_companion_go_home(st.handle);
  if (rc != NV_RUNTIME_OK) {
    log_companion_error("nv_companion_go_home", rc);
    return false;
  }
  if (NvAppleComponentHost *host = st.primary_host) {
    [host renderFrame];
  }
#if TARGET_OS_OSX
  macos_sync_menu_state();
#endif
  return true;
}

bool nv_companion_apple_reload(void) {
  using namespace nv::companion::apple;
  BridgeState &st = state();
  if (st.handle == nullptr || !st.primary_attached) return false;
  const int32_t rc = nv_companion_reload(st.handle);
  if (rc != NV_RUNTIME_OK) {
    log_companion_error("nv_companion_reload", rc);
    return false;
  }
  if (NvAppleComponentHost *host = st.primary_host) {
    [host renderFrame];
  }
#if TARGET_OS_OSX
  macos_sync_menu_state();
#endif
  return true;
}

int32_t nv_companion_apple_poll(void) {
  return nv::companion::apple::poll_and_sync(false);
}

bool nv_companion_apple_is_guest_active(void) {
  using namespace nv::companion::apple;
  return state().handle != nullptr && nv_companion_is_guest_active(state().handle) != 0u;
}

bool nv_companion_apple_is_dev_sheet_open(void) {
#if TARGET_OS_OSX
  return nv::companion::apple::macos_is_dev_sheet_open();
#else
  return nv::companion::apple::ios_is_dev_sheet_open();
#endif
}

void nv_companion_apple_teardown(void) {
  using namespace nv::companion::apple;
#if TARGET_OS_OSX
  macos_teardown_dev_sheet_and_hooks();
#else
  ios_teardown_dev_sheet();
#endif
  BridgeState &st = state();
  if (NvAppleComponentHost *host = st.primary_host) {
    host.onBeforeFrame = nil;
    host.onAfterFrame = nil;
  }
  st.primary_host = nil;
  st.primary_view = nil;
  st.primary_attached = false;
  st.register_plugins = nullptr;
  st.register_ctx = nullptr;
  st.pending_urls.clear();
  st.allow_local_dev.store(-1, std::memory_order_release);
  if (st.handle != nullptr) {
    NvCompanion *h = st.handle;
    st.handle = nullptr;
    nv_companion_destroy(h);
  }
}

void nv_companion_apple_teardown_if_primary(const void *root_view) {
  using namespace nv::companion::apple;
  if (root_view == nullptr) return;
  BridgeState &st = state();
  if (!st.primary_attached) return;
  NvAppleComponentViewBase *primary = st.primary_view;
  if (primary != nil && (__bridge const void *)primary == root_view) {
    nv_companion_apple_teardown();
  }
}

}  // extern "C"
